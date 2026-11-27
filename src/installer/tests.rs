//! Install/uninstall against a throwaway HKCU key and temp folders. PATH and
//! shell notifications are off, so the real profile is never touched.

use super::*;

struct Sandbox {
    opts: Options,
    tmp: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let tmp = std::env::temp_dir().join(format!("sz-setup-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("src")).unwrap();
        for b in BINARIES {
            std::fs::write(tmp.join("src").join(b), format!("fake {b}")).unwrap();
        }
        let opts = Options {
            install_dir: tmp.join("prog"),
            reg_root: format!("Software\\SuperZipSetupTest-{tag}-{}", std::process::id()),
            start_menu: Some(tmp.join("start")),
            desktop: Some(tmp.join("desktop")),
            associate: true,
            context_menu: true,
            add_to_path: false,
            notify: false,
        };
        reg::delete_tree(&opts.reg_root);
        Self { opts, tmp }
    }

    fn classes(&self) -> String {
        self.opts.classes()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        reg::delete_tree(&self.opts.reg_root);
        let _ = std::fs::remove_dir_all(&self.tmp);
    }
}

#[test]
fn install_then_uninstall_round_trip() {
    let sb = Sandbox::new("rt");
    let c = sb.classes();
    // Another app owned .7z before us; uninstall must hand it back.
    reg::set_str(&format!("{c}\\.7z"), "", "7-Zip.7z").unwrap();

    let mut steps = Vec::new();
    let report = install(&sb.opts, &Source::Dir(sb.tmp.join("src")), Some(b"UNINSTALLER"), &mut |p, s| {
        steps.push((p, s.to_string()))
    })
    .expect("install");
    assert!(report.kept_by_user.is_empty(), "sandbox has no user choices");
    assert_eq!(steps.last().map(|s| s.0), Some(1.0));

    let prog = &sb.opts.install_dir;
    for b in BINARIES {
        assert_eq!(std::fs::read_to_string(prog.join(b)).unwrap(), format!("fake {b}"));
    }
    assert_eq!(std::fs::read(prog.join(UNINSTALLER)).unwrap(), b"UNINSTALLER");
    assert!(sb.tmp.join("start").join("SuperZip.lnk").exists(), "start menu shortcut");
    assert!(sb.tmp.join("desktop").join("SuperZip.lnk").exists(), "desktop shortcut");

    // File types.
    assert_eq!(reg::get_str(&format!("{c}\\.zip"), "").as_deref(), Some("SuperZip.zip"));
    assert_eq!(reg::get_str(&format!("{c}\\.7z"), "").as_deref(), Some("SuperZip.7z"));
    assert!(reg::get_str(&format!("{c}\\.iso"), "").is_none(), ".iso keeps its Windows default");
    assert!(reg::has_value(&format!("{c}\\.iso\\OpenWithProgids"), "SuperZip.iso"));
    let exe = prog.join("superzip.exe");
    assert_eq!(
        reg::get_str(&format!("{c}\\SuperZip.rar\\shell\\open\\command"), "").unwrap(),
        format!("\"{}\" \"%1\"", exe.display())
    );
    // Context menu.
    let menu = format!("{c}\\SystemFileAssociations\\.zip\\shell\\SuperZip");
    assert_eq!(reg::get_str(&menu, "SubCommands").as_deref(), Some(""));
    assert_eq!(
        reg::get_str(&format!("{menu}\\shell\\2extracthere\\command"), "").unwrap(),
        format!("\"{}\" --extract-here \"%1\"", exe.display())
    );
    assert!(reg::get_str(&format!("{c}\\*\\shell\\SuperZip.Add\\command"), "").unwrap().contains("--add"));
    assert!(reg::key_exists(&format!("{c}\\Directory\\shell\\SuperZip.Add")));
    // Installed apps entry.
    let un = sb.opts.uninstall_key();
    assert!(reg::get_str(&un, "UninstallString").unwrap().ends_with("uninstall.exe\" --uninstall"));
    assert_eq!(reg::get_str(&un, "DisplayVersion").as_deref(), Some(env!("CARGO_PKG_VERSION")));

    // Installing again (an update) must not lose the previous owner.
    install(&sb.opts, &Source::Dir(sb.tmp.join("src")), Some(b"UNINSTALLER"), &mut |_, _| {}).unwrap();

    let pending = uninstall(&sb.opts).expect("uninstall");
    assert!(pending.is_empty(), "nothing is running in the test: {pending:?}");
    assert!(!prog.exists(), "install folder removed");
    assert!(!sb.tmp.join("start").join("SuperZip.lnk").exists());
    assert!(!sb.tmp.join("desktop").join("SuperZip.lnk").exists());
    assert_eq!(reg::get_str(&format!("{c}\\.7z"), "").as_deref(), Some("7-Zip.7z"), "previous owner restored");
    assert!(!reg::key_exists(&format!("{c}\\.zip")), "empty type keys removed");
    assert!(!reg::key_exists(&format!("{c}\\SuperZip.zip")));
    assert!(!reg::key_exists(&menu));
    assert!(!reg::key_exists(&format!("{c}\\*\\shell\\SuperZip.Add")));
    assert!(!reg::key_exists(&un));
    assert!(!reg::key_exists(&format!("{}\\SuperZip", sb.opts.reg_root)));
}

#[test]
fn options_off_means_no_registration() {
    let sb = Sandbox::new("off");
    let mut opts = sb.opts.clone();
    opts.associate = false;
    opts.context_menu = false;
    opts.desktop = None;
    install(&opts, &Source::Dir(sb.tmp.join("src")), None, &mut |_, _| {}).unwrap();
    let c = sb.classes();
    assert!(!reg::key_exists(&format!("{c}\\.zip")));
    assert!(!reg::key_exists(&format!("{c}\\SystemFileAssociations")));
    assert!(!sb.tmp.join("desktop").join("SuperZip.lnk").exists());
    assert!(reg::key_exists(&opts.uninstall_key()), "always uninstallable");
    uninstall(&opts).unwrap();
}

#[test]
fn payload_round_trip() {
    let sb = Sandbox::new("pl");
    let out = sb.tmp.join("setup.exe");
    make_installer(b"STUB-PROGRAM", &sb.tmp.join("src"), &out).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    let (stub, zip) = split_payload(&bytes).expect("payload found");
    assert_eq!(stub, b"STUB-PROGRAM");
    for b in BINARIES {
        assert_eq!(read_binary(&Source::Payload(zip), b).unwrap(), format!("fake {b}").into_bytes());
    }
    assert!(split_payload(b"no payload here at all").is_none());
}
