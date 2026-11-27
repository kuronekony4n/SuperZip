//! Drive the setup and uninstall windows headlessly (egui_kittest, no
//! window opens) against a throwaway registry key and temp folders.

#![cfg(windows)]

use std::path::PathBuf;
use std::time::Duration;

use eframe::egui::Vec2;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use superzip::installer::window::{Mode, Page, SetupApp};
use superzip::installer::{self, reg, Options};

fn harness(mode: Mode, opts: Options, source: Option<PathBuf>) -> Harness<'static, SetupApp> {
    Harness::builder()
        .with_size(Vec2::new(560.0, 440.0))
        .with_step_dt(1.0 / 60.0)
        .build_eframe(move |cc| SetupApp::new(cc, mode, opts, b"UNINSTALLER".to_vec(), None, source))
}

fn wait_for(h: &mut Harness<'static, SetupApp>, done: impl Fn(&Page) -> bool) {
    for _ in 0..500 {
        h.step();
        if done(&h.state().page) {
            h.step();
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out, page is {:?}", h.state().page);
}

#[test]
fn setup_window_installs_and_uninstalls() {
    let tmp = std::env::temp_dir().join(format!("sz-setup-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let src = tmp.join("src");
    std::fs::create_dir_all(&src).unwrap();
    for b in installer::BINARIES {
        std::fs::write(src.join(b), b"fake").unwrap();
    }
    let opts = Options {
        install_dir: tmp.join("prog"),
        reg_root: format!("Software\\SuperZipSetupUiTest-{}", std::process::id()),
        start_menu: Some(tmp.join("start")),
        desktop: None,
        associate: true,
        context_menu: true,
        add_to_path: false,
        notify: false,
    };
    reg::delete_tree(&opts.reg_root);

    // --- install ---------------------------------------------------------
    let mut h = harness(Mode::Install, opts.clone(), Some(src.clone()));
    h.step();
    assert!(h.query_by_label("Open archives (zip, 7z, rar, tar, ...) with SuperZip").is_some());
    assert!(h.query_by_label("Add SuperZip to the Explorer right-click menu").is_some());
    h.get_by_label("Install").click();
    wait_for(&mut h, |p| matches!(p, Page::Done(_) | Page::Failed(_)));
    if let Page::Failed(e) = &h.state().page {
        panic!("install failed: {e}");
    }
    assert!(h.query_by_label("SuperZip is installed.").is_some());
    for b in installer::BINARIES.iter().chain([&installer::UNINSTALLER]) {
        assert!(opts.install_dir.join(b).exists(), "{b} installed");
    }
    assert!(tmp.join("start").join("SuperZip.lnk").exists());
    assert_eq!(reg::get_str(&format!("{}\\Classes\\.zip", opts.reg_root), "").as_deref(), Some("SuperZip.zip"));
    drop(h);

    // --- uninstall -------------------------------------------------------
    let mut h = harness(Mode::Uninstall, opts.clone(), None);
    h.step();
    assert!(h.query_by_label("Remove SuperZip from this PC?").is_some());
    h.get_by_label("Uninstall").click();
    wait_for(&mut h, |p| matches!(p, Page::Removed | Page::Failed(_)));
    if let Page::Failed(e) = &h.state().page {
        panic!("uninstall failed: {e}");
    }
    assert!(h.query_by_label("SuperZip has been removed from this PC.").is_some());
    assert!(!opts.install_dir.exists(), "install folder removed");
    assert!(!tmp.join("start").join("SuperZip.lnk").exists());
    assert!(!reg::key_exists(&format!("{}\\Classes\\.zip", opts.reg_root)));

    reg::delete_tree(&opts.reg_root);
    let _ = std::fs::remove_dir_all(&tmp);
}
