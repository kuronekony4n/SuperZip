//! `SuperZip-Setup-<version>.exe`: installs SuperZip for the current user.
//!
//! ```text
//! SuperZip-Setup.exe                         setup window
//! SuperZip-Setup.exe --silent [options]      install without a window
//!     --dir <folder>  --desktop  --no-associate  --no-context-menu  --no-path
//! uninstall.exe --uninstall [--silent]       remove SuperZip
//! superzip-setup.exe --make-installer <out.exe> --source <folder>
//!                                            build the setup file (build.ps1 -Package)
//! --source <folder> also lets a development build install from target\release.
//! ```
//!
//! The logic lives in `superzip::installer`; this file is the window and
//! the command line around it.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
use std::path::PathBuf;

#[cfg(windows)]
use superzip::installer::window::{self, Mode};
#[cfg(windows)]
use superzip::installer::{self, Options, Source};

/// Other systems install through their packages (see packaging/linux).
#[cfg(not(windows))]
fn main() {
    eprintln!("superzip-setup is only for Windows");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() {
    // Setup runs before SuperZip has settings: speak the Windows display
    // language when a translation for it is bundled.
    superzip::i18n::set_language(&superzip::i18n::system_language());
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |f: &str| args.iter().any(|a| a.eq_ignore_ascii_case(f));
    let value = |f: &str| {
        args.iter().position(|a| a.eq_ignore_ascii_case(f)).and_then(|i| args.get(i + 1)).cloned()
    };
    let silent = has("--silent") || has("/S");
    if silent || has("--make-installer") {
        attach_console();
    }

    let me = std::env::current_exe().ok().and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
    let (stub, payload) = match installer::split_payload(&me) {
        Some((s, p)) => (s.to_vec(), Some(p.to_vec())),
        None => (me.clone(), None),
    };

    if let Some(out) = value("--make-installer") {
        let Some(src) = value("--source") else { fail("--make-installer needs --source <folder>") };
        match installer::make_installer(&stub, &PathBuf::from(src), &PathBuf::from(&out)) {
            Ok(()) => println!("wrote {out}"),
            Err(e) => fail(&e),
        }
        return;
    }

    let source = value("--source").map(PathBuf::from);
    let mut opts = Options::for_user();
    // Testing hooks: install into a throwaway registry key / shortcut folder.
    // PATH and Explorer notifications only ever apply to the real profile.
    if let Some(root) = value("--reg-root") {
        opts.reg_root = root;
    }
    if let Some(dir) = value("--start-menu") {
        opts.start_menu = Some(PathBuf::from(dir));
    }
    if has("--uninstall") {
        if let Some(dir) = installer::installed_dir(&opts.reg_root) {
            opts.install_dir = dir;
        }
        if silent {
            match installer::uninstall(&opts) {
                Ok(pending) => {
                    installer::delete_after_exit(&pending, &opts.install_dir);
                    println!("SuperZip has been uninstalled.");
                }
                Err(e) => fail(&e),
            }
            return;
        }
        window::run(Mode::Uninstall, opts, stub, None, None);
        return;
    }

    if let Some(dir) = value("--dir") {
        opts.install_dir = PathBuf::from(dir);
    } else if let Some(dir) = installer::installed_dir(&opts.reg_root) {
        opts.install_dir = dir; // updating: keep the folder
    }
    if silent {
        opts.desktop = if has("--desktop") { installer::desktop_dir() } else { None };
        opts.associate = !has("--no-associate");
        opts.context_menu = !has("--no-context-menu");
        opts.add_to_path = !has("--no-path");
        let src = match (&source, &payload) {
            (Some(dir), _) => Source::Dir(dir.clone()),
            (None, Some(p)) => Source::Payload(p),
            (None, None) => fail("this setup file has no program files inside; use --source <folder>"),
        };
        match installer::install(&opts, &src, Some(&stub), &mut |_, _| {}) {
            Ok(report) => {
                println!("SuperZip {} installed to {}", env!("CARGO_PKG_VERSION"), opts.install_dir.display());
                if !report.kept_by_user.is_empty() {
                    println!(
                        "These types keep the app you chose earlier; switch them in Settings > Default apps > SuperZip: {}",
                        report.kept_by_user.join(" ")
                    );
                }
            }
            Err(e) => fail(&e),
        }
        return;
    }
    window::run(Mode::Install, opts, stub, payload, source);
}

#[cfg(windows)]
fn fail(msg: &str) -> ! {
    eprintln!("error: {msg}");
    std::process::exit(1);
}

/// Print to the console we were started from (the exe has no console of
/// its own in release builds).
#[cfg(windows)]
fn attach_console() {
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}
