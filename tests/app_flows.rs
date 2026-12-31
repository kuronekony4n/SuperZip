//! What happens around an extraction in the app: passwords, damaged files,
//! archives inside archives and files that are already there. Drives the real
//! `App` without a window, with settings in a scratch folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::Vec2;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use superzip::app::{App, TempUse};
use superzip::engine::{self, CreatePlan, EncKind, ExtractPlan, Job, Method, Progress};
use superzip::format::Format;
use superzip::settings::SubfolderMode;

mod common;

type Ui = Harness<'static, App>;

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("superzip-flow-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("SuperZip")).unwrap();
    dir
}

fn harness(dir: &Path) -> Ui {
    let settings = serde_json::json!({
        "motion": "Off",
        "show_start_screen": false,
        "language": "English",
        "open_folder_after_extract": false,
        "use_temp_dir": true,
        "temp_dir": dir.join("temp"),
    });
    std::fs::write(dir.join("SuperZip").join("settings.json"), settings.to_string()).unwrap();
    // SAFETY: a single test thread touches the environment (one #[test]).
    unsafe {
        std::env::set_var("APPDATA", dir);
        std::env::set_var("XDG_CONFIG_HOME", dir);
    }
    Harness::builder().with_size(Vec2::new(1280.0, 820.0)).build_eframe(|cc| App::new(cc))
}

/// Run frames until no archive is loading and no job is running.
fn settle(h: &mut Ui) {
    for _ in 0..1000 {
        h.step();
        if h.state().pending_open.is_none() && !h.state().busy() {
            h.step();
            h.step();
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("still busy");
}

fn open(h: &mut Ui, path: &Path) {
    h.state_mut().open_archive(path.to_path_buf());
    settle(h);
    assert!(h.state().has_archive(), "{} did not open", path.display());
}

/// Type into the password dialog and press OK.
fn password(h: &mut Ui, value: &str) {
    h.state_mut().dialogs.password.as_mut().expect("no password dialog").value = value.into();
    h.step();
    h.get_by_label("OK").click();
    h.step();
    settle(h);
}

fn write(dir: &Path, files: &[(&str, &[u8])]) -> Vec<PathBuf> {
    std::fs::create_dir_all(dir).unwrap();
    let paths = files.iter().map(|(name, data)| {
        let p = dir.join(name);
        std::fs::write(&p, data).unwrap();
        p
    });
    paths.collect()
}

fn create(target: &Path, format: Format, files: &[PathBuf], password: Option<&str>) {
    let plan = CreatePlan {
        target: target.to_path_buf(),
        format,
        method: Method::default_for(format),
        password: password.map(Into::into),
        encryption: match (password, format) {
            (None, _) => EncKind::None,
            _ => EncKind::Aes256,
        },
        ..Default::default()
    };
    let inputs = engine::build_inputs(files, &[]).unwrap();
    engine::create(&plan, &inputs, &Job::new(Arc::new(Progress::default()))).unwrap();
}

#[test]
fn extraction_flows() {
    let dir = scratch();
    let files = write(&dir.join("in"), &[("one.txt", b"first file"), ("two.txt", b"second file")]);
    let mut h = harness(&dir);
    let read = |p: PathBuf| std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));

    // An encrypted archive: the chosen folder survives the password prompt,
    // wrong passwords ask again, and a good one is asked for only once.
    for (name, format) in [("locked.zip", Format::Zip), ("locked.7z", Format::SevenZ)] {
        let archive = dir.join(name);
        create(&archive, format, &files, Some("secret"));
        open(&mut h, &archive);
        // The preview offers to unlock the archive when it sees this message.
        let info = h.state().archive.clone().unwrap();
        let e = engine::read_entry(&info, "one.txt").unwrap_err().to_string();
        assert_eq!(e, superzip::error::NEED_PASSWORD, "{name}");
        let chosen = dir.join(format!("{name} chosen"));
        h.state_mut().begin_extract(ExtractPlan::all_to(&chosen), SubfolderMode::None);
        h.step();
        password(&mut h, "wrong");
        let dlg = h.state().dialogs.password.as_ref().unwrap_or_else(|| panic!("{name}: took a wrong password"));
        assert_eq!(dlg.error.as_deref(), Some("The password is incorrect."), "{name}");
        password(&mut h, "secret");
        assert!(h.state().dialogs.password.is_none(), "{name}");
        assert_eq!(read(chosen.join("one.txt")), b"first file", "{name}");
        assert!(!dir.join("one.txt").exists(), "{name}: extracted next to the archive");

        let again = dir.join(format!("{name} again"));
        h.state_mut().begin_extract(ExtractPlan::all_to(&again), SubfolderMode::None);
        settle(&mut h);
        assert!(h.state().dialogs.password.is_none(), "{name}: asked twice");
        assert_eq!(read(again.join("two.txt")), b"second file", "{name}");
    }

    // Testing one asks for the password too.
    open(&mut h, &dir.join("locked.zip"));
    h.state_mut().test_archive();
    h.step();
    password(&mut h, "secret");
    assert!(h.state().dialogs.problems.is_none());
    assert!(h.state().toasts.iter().any(|t| t.text.starts_with("No errors found")));

    // One damaged file: listed by name, and the other one is there.
    let mut rar = common::rar5(&vec![("bad.txt", b"spoiled contents".to_vec()), ("good.txt", b"fine".to_vec())]);
    let at = rar.windows(7).position(|w| w == b"spoiled").unwrap();
    rar[at] ^= 1;
    // The name is wrong on purpose: contents decide what an archive is.
    let archive = write(&dir, &[("download.zip", &rar)]).remove(0);
    open(&mut h, &archive);
    assert_eq!(h.state().archive.as_ref().unwrap().format, Format::Rar5);
    let out = dir.join("damaged");
    h.state_mut().begin_extract(ExtractPlan::all_to(&out), SubfolderMode::None);
    settle(&mut h);
    let problems = h.state().dialogs.problems.as_ref().expect("nothing said about the damage");
    assert_eq!(problems.lines.len(), 1, "{:?}", problems.lines);
    assert!(problems.lines[0].starts_with("bad.txt"), "{:?}", problems.lines);
    assert_eq!(problems.title, "Some files could not be extracted");
    assert_eq!(read(out.join("good.txt")), b"fine");
    h.get_by_label("OK").click();
    h.step();
    h.step();
    assert!(h.state().dialogs.problems.is_none());

    // An archive inside an archive extracts next to the outer one, not into
    // the temp folder it was unpacked to.
    let inner = dir.join("in").join("inner.zip");
    create(&inner, Format::Zip, &files, None);
    std::fs::create_dir_all(dir.join("outer")).unwrap();
    let outer = dir.join("outer").join("outer.tar.gz");
    create(&outer, Format::Tgz, &[inner], None);
    open(&mut h, &outer);
    h.state_mut().open_entry("inner.zip", TempUse::Nested);
    settle(&mut h);
    settle(&mut h);
    let info = h.state().archive.clone().unwrap();
    assert!(info.find("one.txt").is_some(), "{:?}", info.entry_names());
    assert!(info.path.starts_with(dir.join("temp")));
    h.state_mut().extract_to_subfolder();
    settle(&mut h);
    let folder = dir.join("outer").join("inner");
    assert_eq!(read(folder.join("one.txt")), b"first file");
    let recent = h.state().settings.recent.clone();
    assert!(recent.iter().all(|r| !Path::new(r).starts_with(dir.join("temp"))), "{recent:?}");

    // Files that are already there are not replaced without asking.
    std::fs::write(folder.join("one.txt"), b"edited since").unwrap();
    h.state_mut().extract_to_subfolder();
    settle(&mut h);
    assert!(h.state().dialogs.duplicate.is_some(), "replaced files without asking");
    assert_eq!(read(folder.join("one.txt")), b"edited since");

    // "Extract here" from Explorer closes the window when done, but not
    // after it was cancelled at that question.
    h.state_mut().close_top_dialog();
    h.state_mut().cli_action = Some(superzip::cli_actions::CliAction::ExtractToFolder);
    h.step();
    h.step();
    assert!(h.state().dialogs.duplicate.is_some() && h.state().exit_after_job);
    h.state_mut().close_top_dialog();
    h.step();
    h.step();
    assert!(!h.state().exit_after_job);

    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}
