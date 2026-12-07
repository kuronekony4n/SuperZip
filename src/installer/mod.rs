//! Per-user installer behind `SuperZip-Setup-<version>.exe`.
//!
//! Everything lives under the current user (`%LOCALAPPDATA%\Programs` and
//! HKCU), so setup never needs admin rights. Install:
//!
//! * copies `superzip.exe`, `sz.exe`, `superzip-sfx.exe` (and `uninstall.exe`)
//! * registers the archive types; becomes their default where Windows
//!   allows (a default the user picked themselves is kept, see
//!   [`Report::kept_by_user`])
//! * adds the Explorer context menu (SuperZip submenu on archives, "Add to
//!   archive" on files and folders)
//! * Start menu / desktop shortcuts, user PATH, and the Installed apps entry
//!
//! Uninstall undoes exactly that, giving types back to the app that owned
//! them before. All registry paths hang off [`Options::reg_root`] so tests
//! can run against a throwaway key.
//!
//! The setup exe is the setup program followed by a zip of the binaries and
//! a 16-byte trailer (zip offset + magic); see [`make_installer`].

pub mod reg;
pub mod shortcut;
pub mod window;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::{tk, tr, trf};

pub const APP: &str = "SuperZip";
pub const BINARIES: &[&str] = &["superzip.exe", "sz.exe", "superzip-sfx.exe"];
pub const UNINSTALLER: &str = "uninstall.exe";

/// Types SuperZip becomes the default for.
pub const OWNED_EXTS: &[&str] = &[
    ".zip", ".zipx", ".7z", ".rar", ".tar", ".tgz", ".gz", ".tbz", ".tbz2", ".bz2", ".xz", ".txz", ".zst",
    ".tzst", ".lzh", ".lha", ".cab", ".alz", ".egg", ".zpaq", ".001",
];
/// Types that only get "Open with" and the context menu; double-click keeps
/// its Windows behaviour (mounting a disc image).
pub const EXTRA_EXTS: &[&str] = &[".iso"];

const MAGIC: &[u8; 8] = b"SZSETUP1";

#[derive(Clone, Debug)]
pub struct Options {
    pub install_dir: PathBuf,
    /// Registry root under HKCU, normally `Software`.
    pub reg_root: String,
    /// Folder for the Start menu shortcut (`None`: no shortcut).
    pub start_menu: Option<PathBuf>,
    /// Folder for the desktop shortcut (`None`: no shortcut).
    pub desktop: Option<PathBuf>,
    pub associate: bool,
    pub context_menu: bool,
    pub add_to_path: bool,
    /// Tell Explorer and other apps about the changes.
    pub notify: bool,
}

impl Options {
    /// The normal per-user install.
    pub fn for_user() -> Self {
        Self {
            install_dir: default_install_dir(),
            reg_root: "Software".into(),
            start_menu: start_menu_dir(),
            desktop: None,
            associate: true,
            context_menu: true,
            add_to_path: true,
            notify: true,
        }
    }

    fn classes(&self) -> String {
        format!("{}\\Classes", self.reg_root)
    }
    fn state_key(&self) -> String {
        format!("{}\\{APP}\\Setup", self.reg_root)
    }
    fn uninstall_key(&self) -> String {
        format!("{}\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{APP}", self.reg_root)
    }
    fn cap_key(&self) -> String {
        format!("{}\\{APP}\\Capabilities", self.reg_root)
    }
    pub fn exe(&self) -> PathBuf {
        self.install_dir.join("superzip.exe")
    }
    /// The real user profile (as opposed to a test root).
    fn is_live(&self) -> bool {
        self.reg_root.eq_ignore_ascii_case("Software")
    }
}

pub fn default_install_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Programs")
        .join(APP)
}

pub fn start_menu_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Microsoft\\Windows\\Start Menu\\Programs"))
}

pub fn desktop_dir() -> Option<PathBuf> {
    crate::app::desktop_dir().or_else(|| std::env::var_os("USERPROFILE").map(|u| PathBuf::from(u).join("Desktop")))
}

/// Where the program files come from.
pub enum Source<'a> {
    /// Zip payload carried by the setup exe.
    Payload(&'a [u8]),
    /// A folder with the built binaries (development installs).
    Dir(PathBuf),
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Types that still open with an app the user chose themselves; they
    /// switch in Settings > Default apps.
    pub kept_by_user: Vec<String>,
}

fn prog_id(ext: &str) -> String {
    format!("{APP}{ext}") // e.g. SuperZip.zip
}

fn quote(p: &Path) -> String {
    format!("\"{}\"", p.display())
}

// ---------------------------------------------------------------------------
// Payload
// ---------------------------------------------------------------------------

/// Split a setup exe into (setup program, zip payload).
pub fn split_payload(exe: &[u8]) -> Option<(&[u8], &[u8])> {
    if exe.len() < 16 || &exe[exe.len() - 8..] != MAGIC {
        return None;
    }
    let mut off = [0u8; 8];
    off.copy_from_slice(&exe[exe.len() - 16..exe.len() - 8]);
    let off = u64::from_le_bytes(off) as usize;
    (off <= exe.len() - 16).then(|| (&exe[..off], &exe[off..exe.len() - 16]))
}

/// Build a setup exe: `stub` (this program, without payload) + a zip of
/// the binaries in `dir` + trailer.
pub fn make_installer(stub: &[u8], dir: &Path, out: &Path) -> Result<(), String> {
    let mut zip_bytes = Vec::new();
    {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut zip_bytes));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Zstd)
            .compression_level(Some(19))
            .large_file(true);
        for name in BINARIES {
            let data = std::fs::read(dir.join(name)).map_err(|e| format!("{name}: {e}"))?;
            z.start_file(*name, opts).map_err(|e| e.to_string())?;
            z.write_all(&data).map_err(|e| e.to_string())?;
        }
        z.finish().map_err(|e| e.to_string())?;
    }
    let mut f = std::fs::File::create(out).map_err(|e| format!("{}: {e}", out.display()))?;
    f.write_all(stub).map_err(|e| e.to_string())?;
    f.write_all(&zip_bytes).map_err(|e| e.to_string())?;
    f.write_all(&(stub.len() as u64).to_le_bytes()).map_err(|e| e.to_string())?;
    f.write_all(MAGIC).map_err(|e| e.to_string())?;
    Ok(())
}

fn read_binary(source: &Source, name: &str) -> Result<Vec<u8>, String> {
    match source {
        Source::Dir(dir) => std::fs::read(dir.join(name)).map_err(|e| format!("{name}: {e}")),
        Source::Payload(bytes) => {
            let mut z = zip::ZipArchive::new(std::io::Cursor::new(*bytes)).map_err(|e| trf!("damaged setup file: {}", e))?;
            let mut f = z.by_name(name).map_err(|e| trf!("{} missing from setup: {}", name, e))?;
            let mut out = Vec::with_capacity(f.size() as usize);
            f.read_to_end(&mut out).map_err(|e| format!("{name}: {e}"))?;
            Ok(out)
        }
    }
}

fn write_file(path: &Path, data: &[u8]) -> Result<(), String> {
    std::fs::write(path, data).map_err(|e| {
        // 32 = sharing violation: the file is in use.
        if e.raw_os_error() == Some(32) || e.kind() == std::io::ErrorKind::PermissionDenied {
            trf!("{} is in use. Close SuperZip and try again.", path.display())
        } else {
            trf!("cannot write {}: {}", path.display(), e)
        }
    })
}

// ---------------------------------------------------------------------------
// Install
// ---------------------------------------------------------------------------

/// Install with `opts`. `uninstaller` is the setup program itself (without
/// payload), saved as `uninstall.exe`. `progress` gets (0..1, step label).
pub fn install(
    opts: &Options,
    source: &Source,
    uninstaller: Option<&[u8]>,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<Report, String> {
    progress(0.02, tr!("Copying program files"));
    std::fs::create_dir_all(&opts.install_dir).map_err(|e| trf!("cannot create {}: {}", opts.install_dir.display(), e))?;
    for (i, name) in BINARIES.iter().enumerate() {
        let data = read_binary(source, name)?;
        write_file(&opts.install_dir.join(name), &data)?;
        progress(0.05 + 0.45 * (i + 1) as f32 / BINARIES.len() as f32, tr!("Copying program files"));
    }
    if let Some(stub) = uninstaller {
        write_file(&opts.install_dir.join(UNINSTALLER), stub)?;
    }

    // Start from a clean slate (also tidies the old PowerShell installer's
    // entries), restoring defaults we had taken over.
    remove_registration(opts);

    if opts.associate {
        progress(0.6, tr!("Registering file types"));
        register_types(opts)?;
    }
    if opts.context_menu {
        progress(0.72, tr!("Adding the Explorer context menu"));
        add_context_menu(opts)?;
    }
    progress(0.82, tr!("Creating shortcuts"));
    let state = opts.state_key();
    reg::set_str(&state, "InstallDir", &opts.install_dir.to_string_lossy())?;
    for (dir, name) in [(&opts.start_menu, "StartMenuShortcut"), (&opts.desktop, "DesktopShortcut")] {
        if let Some(dir) = dir {
            let lnk = dir.join(format!("{APP}.lnk"));
            shortcut::create(&lnk, &opts.exe(), crate::i18n::t_plain(tk!("SuperZip archive manager")))?;
            reg::set_str(&state, name, &lnk.to_string_lossy())?;
        }
    }
    if opts.add_to_path && opts.is_live() {
        progress(0.88, tr!("Adding sz to PATH"));
        if path_add(&opts.install_dir)? {
            reg::set_dword(&state, "AddedToPath", 1)?;
        }
    }
    progress(0.94, tr!("Registering with Windows"));
    add_uninstall_entry(opts)?;
    if opts.notify && opts.is_live() {
        notify_shell();
    }
    progress(1.0, tr!("Done"));

    let mut report = Report::default();
    if opts.associate && opts.is_live() {
        report.kept_by_user = OWNED_EXTS
            .iter()
            .filter(|e| user_choice(e).is_some_and(|p| p != prog_id(e)))
            .map(|e| e.to_string())
            .collect();
    }
    Ok(report)
}

/// The app a type opens with because the user picked it (Windows protects
/// this choice from programs).
pub fn user_choice(ext: &str) -> Option<String> {
    reg::get_str(&format!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FileExts\\{ext}\\UserChoice"), "ProgId")
}

fn register_types(opts: &Options) -> Result<(), String> {
    let classes = opts.classes();
    let exe = opts.exe();
    let icon = format!("{},0", quote(&exe));
    let open = format!("{} \"%1\"", quote(&exe));
    let state = opts.state_key();
    for ext in OWNED_EXTS.iter().chain(EXTRA_EXTS) {
        let id = prog_id(ext);
        let name = crate::i18n::tf_plain(tk!("{} archive"), &[&ext.trim_start_matches('.').to_uppercase()]);
        reg::set_str(&format!("{classes}\\{id}"), "", &name)?;
        reg::set_str(&format!("{classes}\\{id}"), "FriendlyTypeName", &name)?;
        reg::set_str(&format!("{classes}\\{id}\\DefaultIcon"), "", &icon)?;
        reg::set_str(&format!("{classes}\\{id}\\shell\\open\\command"), "", &open)?;
        reg::set_empty_binary(&format!("{classes}\\{ext}\\OpenWithProgids"), &id)?;
        if OWNED_EXTS.contains(ext) {
            // Take the per-user default, remembering what was there.
            let key = format!("{classes}\\{ext}");
            if let Some(prev) = reg::get_str(&key, "").filter(|p| !p.is_empty() && *p != id) {
                reg::set_str(&format!("{state}\\PreviousDefaults"), ext, &prev)?;
            }
            reg::set_str(&key, "", &id)?;
        }
    }
    // "Open with" entry and SuperZip's page in Settings > Default apps.
    let app = format!("{classes}\\Applications\\superzip.exe");
    reg::set_str(&app, "FriendlyAppName", APP)?;
    reg::set_str(&format!("{app}\\DefaultIcon"), "", &icon)?;
    reg::set_str(&format!("{app}\\shell\\open\\command"), "", &open)?;
    let cap = opts.cap_key();
    reg::set_str(&cap, "ApplicationName", APP)?;
    reg::set_str(&cap, "ApplicationDescription", crate::i18n::t_plain(tk!("Fast all-in-one archive manager")))?;
    reg::set_str(&cap, "ApplicationIcon", &icon)?;
    for ext in OWNED_EXTS.iter().chain(EXTRA_EXTS) {
        reg::set_str(&format!("{app}\\SupportedTypes"), ext, "")?;
        reg::set_str(&format!("{cap}\\FileAssociations"), ext, &prog_id(ext))?;
    }
    reg::set_str(&format!("{}\\RegisteredApplications", opts.reg_root), APP, &cap)?;
    Ok(())
}

/// Context-menu verbs on archives: (registry key, English label, switch).
const ARCHIVE_VERBS: &[(&str, &str, &str)] = &[
    ("1open", crate::tk!("Open with SuperZip"), ""),
    ("2extracthere", crate::tk!("Extract here"), "--extract-here "),
    ("3extractto", crate::tk!("Extract to folder"), "--extract-to-folder "),
    ("4extract", crate::tk!("Extract files..."), "--extract "),
    ("5test", crate::tk!("Test archive"), "--test "),
];
const ADD_VERB: &str = crate::tk!("Add to archive with SuperZip...");

fn add_context_menu(opts: &Options) -> Result<(), String> {
    let classes = opts.classes();
    let exe = quote(&opts.exe());
    let icon = format!("{exe},0");
    for ext in OWNED_EXTS.iter().chain(EXTRA_EXTS) {
        // SystemFileAssociations applies whichever app owns the type, so the
        // submenu shows even for files Windows still opens itself.
        let menu = format!("{classes}\\SystemFileAssociations\\{ext}\\shell\\{APP}");
        reg::delete_tree(&menu);
        reg::set_str(&menu, "MUIVerb", APP)?;
        reg::set_str(&menu, "Icon", &icon)?;
        reg::set_str(&menu, "SubCommands", "")?;
        for (key, label, switch) in ARCHIVE_VERBS {
            let cmd = format!("{exe} {switch}\"%1\"");
            reg::set_str(&format!("{menu}\\shell\\{key}"), "MUIVerb", crate::i18n::t_plain(label))?;
            reg::set_str(&format!("{menu}\\shell\\{key}\\command"), "", &cmd)?;
        }
    }
    for target in ["*", "Directory"] {
        let key = format!("{classes}\\{target}\\shell\\{APP}.Add");
        reg::set_str(&key, "MUIVerb", crate::i18n::t_plain(ADD_VERB))?;
        reg::set_str(&key, "Icon", &icon)?;
        reg::set_str(&format!("{key}\\command"), "", &format!("{exe} --add \"%1\""))?;
    }
    Ok(())
}

/// Rewrite the labels of an installed context menu in the current interface
/// language. Does nothing when the context menu is not installed.
pub fn relabel_context_menu(reg_root: &str) {
    let classes = format!("{reg_root}\\Classes");
    for target in ["*", "Directory"] {
        let key = format!("{classes}\\{target}\\shell\\{APP}.Add");
        if reg::key_exists(&key) {
            let _ = reg::set_str(&key, "MUIVerb", crate::i18n::t_plain(ADD_VERB));
        }
    }
    for ext in OWNED_EXTS.iter().chain(EXTRA_EXTS) {
        let menu = format!("{classes}\\SystemFileAssociations\\{ext}\\shell\\{APP}");
        for (key, label, _) in ARCHIVE_VERBS {
            let verb = format!("{menu}\\shell\\{key}");
            if reg::key_exists(&verb) {
                let _ = reg::set_str(&verb, "MUIVerb", crate::i18n::t_plain(label));
            }
        }
    }
}

fn add_uninstall_entry(opts: &Options) -> Result<(), String> {
    let key = opts.uninstall_key();
    let un = opts.install_dir.join(UNINSTALLER);
    let cmd = format!("{} --uninstall", quote(&un));
    reg::set_str(&key, "DisplayName", APP)?;
    reg::set_str(&key, "DisplayIcon", &format!("{},0", quote(&opts.exe())))?;
    reg::set_str(&key, "DisplayVersion", env!("CARGO_PKG_VERSION"))?;
    reg::set_str(&key, "Publisher", APP)?;
    reg::set_str(&key, "InstallLocation", &opts.install_dir.to_string_lossy())?;
    reg::set_str(&key, "UninstallString", &cmd)?;
    reg::set_str(&key, "QuietUninstallString", &format!("{cmd} --silent"))?;
    let kb: u64 = std::fs::read_dir(&opts.install_dir)
        .map(|rd| rd.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum())
        .unwrap_or(0)
        / 1024;
    reg::set_dword(&key, "EstimatedSize", kb.min(u32::MAX as u64) as u32)?;
    reg::set_dword(&key, "NoModify", 1)?;
    reg::set_dword(&key, "NoRepair", 1)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Uninstall
// ---------------------------------------------------------------------------

/// What a previous install recorded, if any.
pub fn installed_dir(reg_root: &str) -> Option<PathBuf> {
    reg::get_str(&format!("{reg_root}\\{APP}\\Setup"), "InstallDir").map(PathBuf::from)
}

/// Remove everything [`install`] added. Files that cannot be deleted now
/// (the running uninstaller itself) are returned for deferred removal.
pub fn uninstall(opts: &Options) -> Result<Vec<PathBuf>, String> {
    let state = opts.state_key();
    let dir = installed_dir(&opts.reg_root).unwrap_or_else(|| opts.install_dir.clone());
    // Refuse while SuperZip itself is running from the install folder.
    let exe = dir.join("superzip.exe");
    if exe.exists() && std::fs::OpenOptions::new().write(true).open(&exe).is_err() {
        return Err(tr!("SuperZip is running. Close it and try again.").into());
    }

    remove_registration(opts);
    for name in ["StartMenuShortcut", "DesktopShortcut"] {
        if let Some(lnk) = reg::get_str(&state, name) {
            let _ = std::fs::remove_file(lnk);
        }
    }
    if reg::has_value(&state, "AddedToPath") && opts.is_live() {
        path_remove(&dir);
    }
    reg::delete_tree(&format!("{}\\{APP}", opts.reg_root));
    reg::delete_tree(&opts.uninstall_key());
    if opts.notify && opts.is_live() {
        notify_shell();
    }

    let mut pending = Vec::new();
    for name in BINARIES.iter().chain(std::iter::once(&UNINSTALLER)) {
        let p = dir.join(name);
        if p.exists() && std::fs::remove_file(&p).is_err() {
            pending.push(p);
        }
    }
    let _ = std::fs::remove_dir(&dir); // only if empty
    Ok(pending)
}

/// File types and context menu (everything in Classes). Restores the
/// defaults we took over. Also removes the old PowerShell installer's
/// ProgIds (`SuperZipZIP`, ...).
fn remove_registration(opts: &Options) {
    let classes = opts.classes();
    let prev_key = format!("{}\\PreviousDefaults", opts.state_key());
    for ext in OWNED_EXTS.iter().chain(EXTRA_EXTS) {
        let id = prog_id(ext);
        let key = format!("{classes}\\{ext}");
        if reg::get_str(&key, "").as_deref() == Some(id.as_str()) {
            match reg::get_str(&prev_key, ext) {
                Some(prev) => {
                    let _ = reg::set_str(&key, "", &prev);
                }
                None => reg::delete_value(&key, ""),
            }
        }
        let legacy = format!("{APP}{}", ext.trim_start_matches('.').to_uppercase());
        for name in [&id, &legacy] {
            reg::delete_value(&format!("{key}\\OpenWithProgids"), name);
            reg::delete_tree(&format!("{classes}\\{name}"));
        }
        reg::delete_if_empty(&format!("{key}\\OpenWithProgids"));
        reg::delete_if_empty(&key);
        let sfa = format!("{classes}\\SystemFileAssociations\\{ext}");
        reg::delete_tree(&format!("{sfa}\\shell\\{APP}"));
        reg::delete_if_empty(&format!("{sfa}\\shell"));
        reg::delete_if_empty(&sfa);
    }
    for target in ["*", "Directory"] {
        reg::delete_tree(&format!("{classes}\\{target}\\shell\\{APP}.Add"));
        reg::delete_if_empty(&format!("{classes}\\{target}\\shell"));
        reg::delete_if_empty(&format!("{classes}\\{target}"));
    }
    reg::delete_tree(&format!("{classes}\\Applications\\superzip.exe"));
    reg::delete_value(&format!("{}\\RegisteredApplications", opts.reg_root), APP);
    reg::delete_tree(&opts.cap_key());
}

// ---------------------------------------------------------------------------
// PATH and shell notifications
// ---------------------------------------------------------------------------

fn path_entries() -> (Vec<String>, bool) {
    match reg::get_str_typed("Environment", "Path") {
        Some((s, expand)) => (s.split(';').filter(|p| !p.is_empty()).map(str::to_string).collect(), expand),
        None => (Vec::new(), true),
    }
}

fn same_dir(a: &str, b: &Path) -> bool {
    a.trim_end_matches('\\').eq_ignore_ascii_case(b.to_string_lossy().trim_end_matches('\\'))
}

/// Add `dir` to the user PATH. Returns true if it was added.
fn path_add(dir: &Path) -> Result<bool, String> {
    let (mut parts, expand) = path_entries();
    if parts.iter().any(|p| same_dir(p, dir)) {
        return Ok(false);
    }
    parts.push(dir.to_string_lossy().into_owned());
    let joined = parts.join(";");
    if expand {
        reg::set_expand_str("Environment", "Path", &joined)?;
    } else {
        reg::set_str("Environment", "Path", &joined)?;
    }
    broadcast_environment();
    Ok(true)
}

fn path_remove(dir: &Path) {
    let (parts, expand) = path_entries();
    let kept: Vec<String> = parts.iter().filter(|p| !same_dir(p, dir)).cloned().collect();
    if kept.len() != parts.len() {
        let joined = kept.join(";");
        let _ = if expand { reg::set_expand_str("Environment", "Path", &joined) } else { reg::set_str("Environment", "Path", &joined) };
        broadcast_environment();
    }
}

/// Tell running programs (Explorer, new terminals) that PATH changed.
fn broadcast_environment() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};
    let s: Vec<u16> = "Environment".encode_utf16().chain(std::iter::once(0)).collect();
    let mut result = 0usize;
    unsafe {
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, s.as_ptr() as isize, SMTO_ABORTIFHUNG, 2000, &mut result);
    }
}

/// Refresh file-type icons and menus in Explorer.
fn notify_shell() {
    use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null());
    }
}

/// Delete files (and then their folder) once this process has exited,
/// using a hidden `cmd` that waits a moment first.
pub fn delete_after_exit(files: &[PathBuf], dir: &Path) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut script = String::from("ping 127.0.0.1 -n 3 > nul");
    for f in files {
        script.push_str(&format!(" & del /f /q \"{}\"", f.display()));
    }
    script.push_str(&format!(" & rmdir \"{}\"", dir.display()));
    let _ = std::process::Command::new("cmd.exe")
        .raw_arg(format!("/c {script}"))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

#[cfg(test)]
mod tests;
