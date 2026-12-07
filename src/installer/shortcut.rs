//! Create `.lnk` shortcuts through the shell's `IShellLinkW` (minimal COM
//! layouts, same approach as `dragout.rs`).

use std::ffi::c_void;
use std::path::Path;

use crate::trf;

use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};

const CLSID_SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
const IID_ISHELL_LINK_W: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
const IID_IPERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);

#[repr(C)]
struct IUnknownVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

/// `IShellLinkW` in vtable order, up to `SetPath`.
#[repr(C)]
struct IShellLinkWVtbl {
    base: IUnknownVtbl,
    get_path: usize,
    get_id_list: usize,
    set_id_list: usize,
    get_description: usize,
    set_description: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    get_working_directory: usize,
    set_working_directory: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    get_arguments: usize,
    set_arguments: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    get_hotkey: usize,
    set_hotkey: usize,
    get_show_cmd: usize,
    set_show_cmd: usize,
    get_icon_location: usize,
    set_icon_location: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT,
    set_relative_path: usize,
    resolve: usize,
    set_path: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
}

/// `IPersistFile` in vtable order, up to `Save`.
#[repr(C)]
struct IPersistFileVtbl {
    base: IUnknownVtbl,
    get_class_id: usize,
    is_dirty: usize,
    load: usize,
    save: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT,
}

fn wide(p: &str) -> Vec<u16> {
    p.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Write a shortcut at `lnk` that starts `target` (icon taken from it).
pub fn create(lnk: &Path, target: &Path, description: &str) -> Result<(), String> {
    if let Some(dir) = lnk.parent() {
        std::fs::create_dir_all(dir).map_err(|e| trf!("cannot create {}: {}", dir.display(), e))?;
    }
    let target_s = target.to_string_lossy().into_owned();
    let workdir = target.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    unsafe {
        // Fine if COM is already initialised on this thread.
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let mut link: *mut c_void = std::ptr::null_mut();
        let hr = CoCreateInstance(&CLSID_SHELL_LINK, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &IID_ISHELL_LINK_W, &mut link);
        if hr < 0 || link.is_null() {
            return Err(trf!("cannot create shortcut object ({})", format!("0x{hr:08x}")));
        }
        let vt = &**(link as *const *const IShellLinkWVtbl);
        let result = (|| {
            let check = |hr: HRESULT, what: &str| if hr < 0 { Err(trf!("shortcut {} failed ({})", what, format!("0x{hr:08x}"))) } else { Ok(()) };
            check((vt.set_path)(link, wide(&target_s).as_ptr()), "SetPath")?;
            check((vt.set_working_directory)(link, wide(&workdir).as_ptr()), "SetWorkingDirectory")?;
            check((vt.set_arguments)(link, wide("").as_ptr()), "SetArguments")?;
            check((vt.set_description)(link, wide(description).as_ptr()), "SetDescription")?;
            check((vt.set_icon_location)(link, wide(&target_s).as_ptr(), 0), "SetIconLocation")?;
            let mut file: *mut c_void = std::ptr::null_mut();
            check((vt.base.query_interface)(link, &IID_IPERSIST_FILE, &mut file), "QueryInterface")?;
            let pf = &**(file as *const *const IPersistFileVtbl);
            let hr = (pf.save)(file, wide(&lnk.to_string_lossy()).as_ptr(), 1);
            (pf.base.release)(file);
            check(hr, "Save")
        })();
        (vt.base.release)(link);
        result
    }
}
