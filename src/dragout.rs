//! Drag entries out of SuperZip into Explorer, the desktop or any other app
//! that accepts file drops.
//!
//! winit/egui only act as drop *targets*, so the drag source is native OLE:
//!
//! 1. When a drag leaves a selected row, the selection is extracted on a
//!    worker thread into a fresh folder under `<temp>/drag/`.
//! 2. At the same time a shell data object (`SHCreateDataObject`) carrying
//!    `CF_HDROP` with the future top-level paths goes to `SHDoDragDrop`,
//!    which also draws the standard drag image. The drag starts at once, so
//!    small selections are already on disk before the pointer reaches the
//!    target.
//! 3. Our `IDropSource` holds the drop back when the button is released
//!    before extraction has finished, showing the shell progress dialog
//!    (with Cancel) after a short delay, and only then lets the target copy
//!    the files.
//!
//! Drag folders are removed when the drag is cancelled, and otherwise swept
//! once they are older than [`KEEP_FOR`] (the target may copy in the
//! background after the drop, and some apps read the files later).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use crate::app::App;
use crate::engine::{ExtractPlan, Progress};
use crate::settings::OverwritePolicy;

/// How long a dropped folder is kept for the target to finish with it.
pub const KEEP_FOR: Duration = Duration::from_secs(10 * 60);

/// How a drag ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// A target accepted the files.
    Dropped,
    /// Escape, a drop on nothing, or Cancel in the progress dialog.
    Cancelled,
    /// Extraction failed; the message is meant for a toast.
    Failed(String),
}

/// Parent of every per-drag folder.
pub fn root(temp: &Path) -> PathBuf {
    temp.join("drag")
}

/// A fresh, not yet existing per-drag folder.
fn session_dir(temp: &Path) -> PathBuf {
    root(temp).join(session_name())
}

/// The same for a file opened from an archive. Swept after [`KEEP_OPENED`].
pub fn open_dir(temp: &Path) -> PathBuf {
    opened_root(temp).join(session_name())
}

fn opened_root(temp: &Path) -> PathBuf {
    temp.join("open")
}

/// Files open in another app are in use for an unknown time.
const KEEP_OPENED: Duration = Duration::from_secs(3 * 24 * 60 * 60);

fn session_name() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{}-{stamp}-{n}", std::process::id())
}

/// Whether `p` lives inside a drag folder (our own drag dropped back on us).
pub fn is_drag_path(temp: &Path, p: &Path) -> bool {
    p.starts_with(root(temp))
}

/// Remove drag folders older than `max_age`, on a background thread.
pub fn sweep(temp: &Path, max_age: Duration) {
    let (dir, opened) = (root(temp), opened_root(temp));
    std::thread::spawn(move || {
        sweep_now(&dir, max_age);
        sweep_now(&opened, KEEP_OPENED);
    });
}

fn sweep_now(dir: &Path, max_age: Duration) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    let now = SystemTime::now();
    for entry in read.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        let age = meta
            .modified()
            .ok()
            .and_then(|m| now.duration_since(m).ok())
            .unwrap_or_default();
        if meta.is_dir() && age >= max_age {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Archive members to extract for the selected `keys` (folder keys end in
/// `/` and pull in everything below them).
pub fn expand_selection<'a>(
    names: impl Iterator<Item = &'a str>,
    keys: &HashSet<String>,
) -> HashSet<String> {
    let mut out = HashSet::new();
    for name in names {
        let hit = keys.contains(name)
            || keys.contains(&format!("{}/", name.trim_end_matches('/')))
            || name
                .match_indices('/')
                .any(|(i, _)| keys.contains(&name[..=i]));
        if hit {
            out.insert(name.to_string());
        }
    }
    out
}

/// Top-level paths handed to the drop target, one per selected key.
pub fn top_level_paths(dest: &Path, keys: &HashSet<String>) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = keys
        .iter()
        .filter_map(|k| crate::engine::destination(dest, k.trim_end_matches('/'), false))
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

/// Drop the hover/drop events our own drag produces when it passes over or
/// lands on SuperZip, so it doesn't offer to add the files to the archive.
pub fn filter_own_drops(ctx: &egui::Context, temp: &Path) {
    let own = |p: &Option<PathBuf>| p.as_deref().is_some_and(|p| is_drag_path(temp, p));
    let any = ctx.input(|i| {
        i.raw.hovered_files.iter().any(|f| own(&f.path))
            || i.raw.dropped_files.iter().any(|f| own(&f.path))
    });
    if any {
        ctx.input_mut(|i| {
            i.raw.hovered_files.retain(|f| !own(&f.path));
            i.raw.dropped_files.retain(|f| !own(&f.path));
        });
    }
}

impl App {
    /// Start a drag of the current selection; blocks until the drop is done.
    pub fn start_drag_out(&mut self) {
        let Some(info) = self.archive.clone() else { return };
        let keys = self.selection.clone();
        if keys.is_empty() {
            return;
        }
        let names = expand_selection(info.entries.iter().map(|e| e.name.as_str()), &keys);
        if names.is_empty() {
            return;
        }
        let password_missing = info.ctx.password.as_deref().is_none_or(str::is_empty);
        if password_missing && info.entries.iter().any(|e| e.encrypted && names.contains(&e.name)) {
            // Then the files can be dragged.
            self.ask_unlock(crate::app::AfterUnlock::Nothing);
            return;
        }
        if self.settings.scan_before_extract
            && crate::amsi::scan_file(&info.path) == crate::amsi::ScanVerdict::Detected
        {
            self.toast("Malware has been detected in the archive. Extraction cancelled.", true);
            return;
        }

        let temp = self.settings.temp_path();
        sweep(&temp, KEEP_FOR);
        let dest = session_dir(&temp);
        let paths = top_level_paths(&dest, &keys);
        if paths.is_empty() {
            return;
        }
        // Empty stand-ins let the shell draw real icons for the drag image;
        // they must exist before the worker starts writing over them.
        if let Err(e) = create_placeholders(&dest, &keys) {
            let _ = std::fs::remove_dir_all(&dest);
            self.toast(&format!("Cannot prepare the dragged files: {e}"), true);
            return;
        }
        let plan = ExtractPlan {
            dest: dest.clone(),
            all: false,
            names,
            overwrite: OverwritePolicy::Overwrite,
            flat: false,
            password: info.ctx.password.clone(),
            delete_after: false,
        };
        let progress = crate::jobs::spawn_extract(info, plan);

        match run(&paths, &progress) {
            Outcome::Dropped => {}
            Outcome::Cancelled => discard(progress, dest),
            Outcome::Failed(msg) => {
                discard(progress, dest);
                self.toast(&format!("Drag and drop failed: {msg}"), true);
            }
        }
    }
}

/// Create an empty folder or file for every top-level dragged item.
fn create_placeholders(dest: &Path, keys: &HashSet<String>) -> std::io::Result<()> {
    for k in keys {
        let Some(p) = crate::engine::destination(dest, k.trim_end_matches('/'), false) else {
            continue;
        };
        if k.ends_with('/') {
            std::fs::create_dir_all(&p)?;
        } else {
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::File::create(&p)?;
        }
    }
    Ok(())
}

/// Stop the extraction and delete its folder once the worker has let go.
fn discard(progress: Arc<Progress>, dest: PathBuf) {
    progress.cancel.store(true, Ordering::SeqCst);
    std::thread::spawn(move || {
        while !progress.finished.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = std::fs::remove_dir_all(&dest);
    });
}

#[cfg(windows)]
/// Extraction result once the worker has finished: `Ok` or the error text.
fn extraction_result(progress: &Progress) -> Option<Result<(), String>> {
    if !progress.finished.load(Ordering::SeqCst) {
        return None;
    }
    let guard = progress.result.lock().unwrap_or_else(|e| e.into_inner());
    Some(match guard.as_ref() {
        Some(Ok(_)) | None => Ok(()),
        Some(Err(e)) => Err(e.clone()),
    })
}

#[cfg(not(windows))]
pub fn run(_paths: &[PathBuf], _progress: &Arc<Progress>) -> Outcome {
    Outcome::Cancelled
}

#[cfg(windows)]
pub use win::run;

#[cfg(windows)]
mod win {
    //! Hand-written COM glue: `windows-sys` has the functions and constants
    //! but no interface vtables.

    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use windows_sys::core::{BOOL, GUID, HRESULT};
    use windows_sys::Win32::Foundation::{
        DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, E_NOINTERFACE, GlobalFree,
        E_POINTER, HWND, S_OK,
    };
    use windows_sys::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, DVASPECT_CONTENT, TYMED_HGLOBAL};
    use windows_sys::Win32::System::DataExchange::RegisterClipboardFormatW;
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GHND};
    use windows_sys::Win32::System::Ole::{OleInitialize, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY};
    use windows_sys::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows_sys::Win32::UI::Shell::{
        ILCreateFromPathW, ILFindLastID, ILFree, SHCreateDataObject, SHDoDragDrop, CLSID_ProgressDialog, DROPFILES,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        LoadCursorW, PeekMessageW, PostMessageW, SetCursor, IDC_WAIT, MSG, PM_NOREMOVE, WM_LBUTTONUP,
    };

    use super::{extraction_result, Outcome, Progress};

    const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
    const IID_IDATAOBJECT: GUID = GUID::from_u128(0x0000010e_0000_0000_c000_000000000046);
    const IID_IDROPSOURCE: GUID = GUID::from_u128(0x00000121_0000_0000_c000_000000000046);
    const IID_IPROGRESSDIALOG: GUID = GUID::from_u128(0xebbc7c04_315e_11d2_b62f_006097df5bd4);
    const MK_LBUTTON: u32 = 0x0001;
    const MK_RBUTTON: u32 = 0x0002;
    /// Wait this long after the drop before showing the progress dialog.
    const DIALOG_DELAY: Duration = Duration::from_millis(250);

    // ---- minimal COM layouts -------------------------------------------

    #[repr(C)]
    struct FormatEtc {
        cf_format: u16,
        ptd: *mut c_void,
        dw_aspect: u32,
        lindex: i32,
        tymed: u32,
    }

    #[repr(C)]
    struct StgMedium {
        tymed: u32,
        hglobal: *mut c_void,
        unk_for_release: *mut c_void,
    }

    #[repr(C)]
    struct IUnknownVtbl {
        query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
    }

    /// `IDataObject` up to `SetData`, the last method we call.
    #[repr(C)]
    struct IDataObjectVtbl {
        base: IUnknownVtbl,
        get_data: usize,
        get_data_here: usize,
        query_get_data: usize,
        get_canonical_format_etc: usize,
        set_data: unsafe extern "system" fn(*mut c_void, *const FormatEtc, *const StgMedium, BOOL) -> HRESULT,
    }

    #[repr(C)]
    struct IProgressDialogVtbl {
        base: IUnknownVtbl,
        start: unsafe extern "system" fn(*mut c_void, HWND, *mut c_void, u32, *const c_void) -> HRESULT,
        stop: unsafe extern "system" fn(*mut c_void) -> HRESULT,
        set_title: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
        set_animation: usize,
        has_user_cancelled: unsafe extern "system" fn(*mut c_void) -> BOOL,
        set_progress: usize,
        set_progress64: unsafe extern "system" fn(*mut c_void, u64, u64) -> HRESULT,
        set_line: unsafe extern "system" fn(*mut c_void, u32, *const u16, BOOL, *const c_void) -> HRESULT,
        set_cancel_msg: unsafe extern "system" fn(*mut c_void, *const u16, *const c_void) -> HRESULT,
        timer: usize,
    }

    /// Calls `Release` on drop.
    struct ComPtr(*mut c_void);

    impl ComPtr {
        /// # Safety
        /// The pointer must be a live COM object whose vtable starts with `V`.
        unsafe fn vtbl<V>(&self) -> &V {
            &**(self.0 as *const *const V)
        }
    }

    impl Drop for ComPtr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: we own one reference to a live COM object.
                unsafe { (self.vtbl::<IUnknownVtbl>().release)(self.0) };
            }
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    // ---- IDropSource ----------------------------------------------------

    #[repr(C)]
    struct IDropSourceVtbl {
        base: IUnknownVtbl,
        query_continue_drag: unsafe extern "system" fn(*mut c_void, BOOL, u32) -> HRESULT,
        give_feedback: unsafe extern "system" fn(*mut c_void, DROPEFFECT) -> HRESULT,
    }

    #[repr(C)]
    struct DropSource {
        vtbl: *const IDropSourceVtbl,
        refs: AtomicU32,
        hwnd: HWND,
        progress: Arc<Progress>,
        /// Why the drag was refused, if it was.
        failure: RefCell<Option<String>>,
    }

    static DROP_SOURCE_VTBL: IDropSourceVtbl = IDropSourceVtbl {
        base: IUnknownVtbl { query_interface: ds_query_interface, add_ref: ds_add_ref, release: ds_release },
        query_continue_drag: ds_query_continue_drag,
        give_feedback: ds_give_feedback,
    };

    unsafe extern "system" fn ds_query_interface(this: *mut c_void, riid: *const GUID, out: *mut *mut c_void) -> HRESULT {
        if out.is_null() || riid.is_null() {
            return E_POINTER;
        }
        let iid = &*riid;
        if guid_eq(iid, &IID_IUNKNOWN) || guid_eq(iid, &IID_IDROPSOURCE) {
            ds_add_ref(this);
            *out = this;
            S_OK
        } else {
            *out = std::ptr::null_mut();
            E_NOINTERFACE
        }
    }

    unsafe extern "system" fn ds_add_ref(this: *mut c_void) -> u32 {
        (*(this as *const DropSource)).refs.fetch_add(1, Ordering::SeqCst) + 1
    }

    unsafe extern "system" fn ds_release(this: *mut c_void) -> u32 {
        let left = (*(this as *const DropSource)).refs.fetch_sub(1, Ordering::SeqCst) - 1;
        if left == 0 {
            drop(Box::from_raw(this as *mut DropSource));
        }
        left
    }

    unsafe extern "system" fn ds_query_continue_drag(this: *mut c_void, escape: BOOL, keys: u32) -> HRESULT {
        let me = &*(this as *const DropSource);
        if escape != 0 || keys & MK_RBUTTON != 0 {
            return DRAGDROP_S_CANCEL;
        }
        // Extraction already failed: no point carrying on.
        if let Some(Err(e)) = extraction_result(&me.progress) {
            *me.failure.borrow_mut() = Some(e);
            return DRAGDROP_S_CANCEL;
        }
        if keys & MK_LBUTTON != 0 {
            return S_OK;
        }
        // Released: the target may only see the files once they are complete.
        match wait_for_extraction(me) {
            Ok(()) => DRAGDROP_S_DROP,
            Err(Some(e)) => {
                *me.failure.borrow_mut() = Some(e);
                DRAGDROP_S_CANCEL
            }
            Err(None) => DRAGDROP_S_CANCEL,
        }
    }

    unsafe extern "system" fn ds_give_feedback(_this: *mut c_void, _effect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }

    fn guid_eq(a: &GUID, b: &GUID) -> bool {
        a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
    }

    /// Block until the worker is done. `Err(None)` means the user cancelled.
    fn wait_for_extraction(me: &DropSource) -> Result<(), Option<String>> {
        let started = Instant::now();
        let mut dialog: Option<ProgressDialog> = None;
        loop {
            if let Some(r) = extraction_result(&me.progress) {
                return r.map_err(Some);
            }
            // SAFETY: plain Win32 calls on this (the UI) thread.
            unsafe {
                SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_WAIT));
                // Peeking keeps Windows from flagging the window as hung and
                // delivers sent messages; nothing is removed from the queue.
                let mut msg: MSG = std::mem::zeroed();
                PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
            }
            if dialog.is_none() && started.elapsed() >= DIALOG_DELAY {
                dialog = ProgressDialog::start(me.hwnd);
            }
            if let Some(d) = &dialog {
                if d.cancelled() {
                    me.progress.cancel.store(true, Ordering::SeqCst);
                    return Err(None);
                }
                d.update(&me.progress);
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    // ---- shell progress dialog -----------------------------------------

    struct ProgressDialog(ComPtr);

    impl ProgressDialog {
        fn start(hwnd: HWND) -> Option<Self> {
            let mut ptr: *mut c_void = std::ptr::null_mut();
            // SAFETY: standard COM activation on an OLE-initialised thread.
            let hr = unsafe {
                CoCreateInstance(&CLSID_ProgressDialog, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &IID_IPROGRESSDIALOG, &mut ptr)
            };
            if hr < 0 || ptr.is_null() {
                return None;
            }
            let d = ProgressDialog(ComPtr(ptr));
            // PROGDLG_AUTOTIME | PROGDLG_NOMINIMIZE
            const FLAGS: u32 = 0x2 | 0x8;
            let title = wide("SuperZip");
            let line = wide("Extracting files for drag and drop...");
            let cancel = wide("Cancelling...");
            // SAFETY: `ptr` is an IProgressDialog; strings outlive the calls.
            unsafe {
                let v = d.0.vtbl::<IProgressDialogVtbl>();
                (v.set_title)(ptr, title.as_ptr());
                (v.set_line)(ptr, 1, line.as_ptr(), 0, std::ptr::null());
                (v.set_cancel_msg)(ptr, cancel.as_ptr(), std::ptr::null());
                if (v.start)(ptr, hwnd, std::ptr::null_mut(), FLAGS, std::ptr::null()) < 0 {
                    return None;
                }
            }
            Some(d)
        }

        fn update(&self, p: &Progress) {
            let total = p.bytes_total.load(Ordering::Relaxed).max(1);
            let done = p.bytes_done.load(Ordering::Relaxed).min(total);
            let current = p.current.lock().map(|g| g.split(" | ").next().unwrap_or("").to_string()).unwrap_or_default();
            let current = wide(&current);
            // SAFETY: live IProgressDialog; the string outlives the call.
            unsafe {
                let v = self.0.vtbl::<IProgressDialogVtbl>();
                (v.set_progress64)(self.0 .0, done, total);
                (v.set_line)(self.0 .0, 2, current.as_ptr(), 1, std::ptr::null());
            }
        }

        fn cancelled(&self) -> bool {
            // SAFETY: live IProgressDialog.
            unsafe { (self.0.vtbl::<IProgressDialogVtbl>().has_user_cancelled)(self.0 .0) != 0 }
        }
    }

    impl Drop for ProgressDialog {
        fn drop(&mut self) {
            // SAFETY: live IProgressDialog; Release follows in ComPtr::drop.
            unsafe { (self.0.vtbl::<IProgressDialogVtbl>().stop)(self.0 .0) };
        }
    }

    // ---- data object ----------------------------------------------------

    /// A movable HGLOBAL holding `bytes`.
    fn hglobal(bytes: &[u8]) -> Option<*mut c_void> {
        // SAFETY: allocate, copy, unlock; ownership passes to the caller.
        unsafe {
            let h = GlobalAlloc(GHND, bytes.len());
            if h.is_null() {
                return None;
            }
            let p = GlobalLock(h) as *mut u8;
            if p.is_null() {
                GlobalFree(h);
                return None;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
            GlobalUnlock(h);
            Some(h)
        }
    }

    /// `DROPFILES` header followed by the double-NUL-terminated wide paths.
    fn hdrop_bytes(paths: &[PathBuf]) -> Vec<u8> {
        let header = std::mem::size_of::<DROPFILES>();
        let df = DROPFILES { pFiles: header as u32, pt: Default::default(), fNC: 0, fWide: 1 };
        let mut out = Vec::with_capacity(header + paths.len() * 128);
        // SAFETY: DROPFILES is plain old data.
        out.extend_from_slice(unsafe { std::slice::from_raw_parts(&df as *const DROPFILES as *const u8, header) });
        for p in paths {
            for u in p.as_os_str().to_string_lossy().encode_utf16().chain(std::iter::once(0)) {
                out.extend_from_slice(&u.to_le_bytes());
            }
        }
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    /// Hand `bytes` to the data object under clipboard format `cf`.
    fn set_hglobal(obj: &ComPtr, cf: u16, bytes: &[u8]) -> bool {
        let Some(h) = hglobal(bytes) else { return false };
        let fmt = FormatEtc { cf_format: cf, ptd: std::ptr::null_mut(), dw_aspect: DVASPECT_CONTENT, lindex: -1, tymed: TYMED_HGLOBAL as u32 };
        let med = StgMedium { tymed: TYMED_HGLOBAL as u32, hglobal: h, unk_for_release: std::ptr::null_mut() };
        // SAFETY: `obj` is an IDataObject; with fRelease the object owns `h` on success.
        let hr = unsafe { (obj.vtbl::<IDataObjectVtbl>().set_data)(obj.0, &fmt, &med, 1) };
        if hr < 0 {
            // SAFETY: still ours when SetData failed.
            unsafe { GlobalFree(h) };
            return false;
        }
        true
    }

    /// Absolute item ID list for an existing path; freed on drop.
    struct Pidl(*mut ITEMIDLIST);

    impl Pidl {
        fn from_path(p: &std::path::Path) -> Option<Self> {
            let w = wide(&p.to_string_lossy());
            // SAFETY: NUL-terminated wide path.
            let pidl = unsafe { ILCreateFromPathW(w.as_ptr()) };
            (!pidl.is_null()).then_some(Pidl(pidl))
        }
    }

    impl Drop for Pidl {
        fn drop(&mut self) {
            // SAFETY: allocated by ILCreateFromPathW.
            unsafe { ILFree(self.0) };
        }
    }

    /// A shell data object describing `paths` as shell items, which gives
    /// targets `CFSTR_SHELLIDLIST` and lets the shell draw a real drag image.
    /// Needs the items to exist and share one parent; otherwise empty.
    fn shell_data_object(paths: &[PathBuf]) -> Option<ComPtr> {
        let parent = paths.first()?.parent()?;
        let items = if paths.iter().all(|p| p.parent() == Some(parent)) {
            Pidl::from_path(parent).and_then(|folder| {
                let full: Option<Vec<Pidl>> = paths.iter().map(|p| Pidl::from_path(p)).collect();
                full.map(|f| (folder, f))
            })
        } else {
            None
        };
        let mut ptr: *mut c_void = std::ptr::null_mut();
        let hr = match &items {
            Some((folder, full)) => {
                // SAFETY: child IDs point into `full`, which outlives the call
                // (SHCreateDataObject copies them).
                let children: Vec<*const ITEMIDLIST> =
                    full.iter().map(|p| unsafe { ILFindLastID(p.0) } as *const ITEMIDLIST).collect();
                unsafe {
                    SHCreateDataObject(folder.0, children.len() as u32, children.as_ptr(), std::ptr::null_mut(), &IID_IDATAOBJECT, &mut ptr)
                }
            }
            // SAFETY: an empty shell data object; it stores whatever SetData gives it.
            None => unsafe {
                SHCreateDataObject(std::ptr::null(), 0, std::ptr::null(), std::ptr::null_mut(), &IID_IDATAOBJECT, &mut ptr)
            },
        };
        (hr >= 0 && !ptr.is_null()).then_some(ComPtr(ptr))
    }

    fn data_object(paths: &[PathBuf]) -> Option<ComPtr> {
        let obj = shell_data_object(paths)?;
        if !set_hglobal(&obj, CF_HDROP, &hdrop_bytes(paths)) {
            return None;
        }
        // Ask targets to copy (never move) out of our temp folder.
        let name = wide("Preferred DropEffect");
        // SAFETY: NUL-terminated wide string.
        let cf = unsafe { RegisterClipboardFormatW(name.as_ptr()) };
        if cf != 0 {
            set_hglobal(&obj, cf as u16, &DROPEFFECT_COPY.to_le_bytes());
        }
        Some(obj)
    }

    /// Run a modal OLE drag of `paths` while `progress` extracts them.
    pub fn run(paths: &[PathBuf], progress: &Arc<Progress>) -> Outcome {
        // SAFETY: idempotent on the UI thread (winit has usually done it).
        unsafe { OleInitialize(std::ptr::null()) };
        let Some(obj) = data_object(paths) else {
            return Outcome::Failed("cannot create the drag data".into());
        };
        let hwnd = crate::platform::main_window().unwrap_or(std::ptr::null_mut());
        let source = Box::into_raw(Box::new(DropSource {
            vtbl: &DROP_SOURCE_VTBL,
            refs: AtomicU32::new(1),
            hwnd,
            progress: progress.clone(),
            failure: RefCell::new(None),
        }));
        let mut effect: DROPEFFECT = 0;
        // SAFETY: both objects are live for the duration of the call.
        let hr = unsafe { SHDoDragDrop(std::ptr::null_mut(), obj.0, source as *mut c_void, DROPEFFECT_COPY, &mut effect) };
        // SAFETY: we still hold our own reference to `source`.
        let failure = unsafe { (*source).failure.borrow_mut().take() };
        // SAFETY: drop our reference.
        unsafe { ds_release(source as *mut c_void) };
        drop(obj);

        // OLE captured the mouse, so winit never saw the button go up and
        // egui would think the row is still being dragged.
        if !hwnd.is_null() {
            // SAFETY: posting to our own window.
            unsafe { PostMessageW(hwnd, WM_LBUTTONUP, 0, 0) };
        }

        if let Some(e) = failure {
            return Outcome::Failed(e);
        }
        if hr == DRAGDROP_S_DROP && effect != 0 {
            Outcome::Dropped
        } else {
            Outcome::Cancelled
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(keys: &[&str]) -> HashSet<String> {
        keys.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn folder_keys_pull_in_their_contents() {
        let names = ["a/", "a/x.txt", "a/b/", "a/b/y.txt", "ab.txt", "c.txt"];
        let got = expand_selection(names.iter().copied(), &set(&["a/", "c.txt"]));
        assert_eq!(got, set(&["a/", "a/x.txt", "a/b/", "a/b/y.txt", "c.txt"]));
    }

    #[test]
    fn nested_folder_key_keeps_siblings_out() {
        let names = ["a/x.txt", "a/b/y.txt", "a/bb/z.txt"];
        let got = expand_selection(names.iter().copied(), &set(&["a/b/"]));
        assert_eq!(got, set(&["a/b/y.txt"]));
    }

    #[test]
    fn top_level_paths_mirror_the_archive_layout() {
        let dest = Path::new("T");
        let got = top_level_paths(dest, &set(&["a/b/", "a/c.txt"]));
        assert_eq!(got, vec![dest.join("a").join("b"), dest.join("a").join("c.txt")]);
    }

    #[test]
    fn own_drag_paths_are_recognised() {
        let temp = Path::new("C:/tmp/SuperZip");
        assert!(is_drag_path(temp, &root(temp).join("1-2-3").join("x.txt")));
        assert!(!is_drag_path(temp, Path::new("C:/tmp/SuperZip/x.txt")));
    }
}
