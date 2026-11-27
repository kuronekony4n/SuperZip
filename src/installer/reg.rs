//! Small wrapper over the HKEY_CURRENT_USER registry API.
//!
//! Every path is relative to HKCU (e.g. `Software\Classes\.zip`); the
//! installer never touches HKLM, so no admin rights are needed.

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW,
    RegQueryInfoKeyW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE,
    REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE,
};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

fn create(path: &str) -> Result<Key, String> {
    let mut h: HKEY = std::ptr::null_mut();
    let p = wide(path);
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            p.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_WRITE,
            std::ptr::null(),
            &mut h,
            std::ptr::null_mut(),
        )
    };
    if rc == ERROR_SUCCESS {
        Ok(Key(h))
    } else {
        Err(format!("cannot create registry key HKCU\\{path} (error {rc})"))
    }
}

fn open(path: &str, write: bool) -> Option<Key> {
    let mut h: HKEY = std::ptr::null_mut();
    let p = wide(path);
    let access = if write { KEY_READ | KEY_WRITE } else { KEY_READ };
    let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, p.as_ptr(), 0, access, &mut h) };
    (rc == ERROR_SUCCESS).then_some(Key(h))
}

fn set_raw(path: &str, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> Result<(), String> {
    let k = create(path)?;
    let n = wide(name);
    let rc = unsafe { RegSetValueExW(k.0, n.as_ptr(), 0, kind, data.as_ptr(), data.len() as u32) };
    if rc == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("cannot write HKCU\\{path}\\{name} (error {rc})"))
    }
}

fn str_bytes(value: &str) -> Vec<u8> {
    wide(value).iter().flat_map(|c| c.to_le_bytes()).collect()
}

/// Write a string value; `name` "" is the key's default value.
pub fn set_str(path: &str, name: &str, value: &str) -> Result<(), String> {
    set_raw(path, name, REG_SZ, &str_bytes(value))
}

/// Write a string keeping REG_EXPAND_SZ (for PATH-like values).
pub fn set_expand_str(path: &str, name: &str, value: &str) -> Result<(), String> {
    set_raw(path, name, REG_EXPAND_SZ, &str_bytes(value))
}

pub fn set_dword(path: &str, name: &str, value: u32) -> Result<(), String> {
    set_raw(path, name, REG_DWORD, &value.to_le_bytes())
}

/// Zero-length REG_BINARY, the form `OpenWithProgids` entries use.
pub fn set_empty_binary(path: &str, name: &str) -> Result<(), String> {
    set_raw(path, name, REG_BINARY, &[])
}

/// Make sure a key exists (no values).
pub fn ensure_key(path: &str) -> Result<(), String> {
    create(path).map(|_| ())
}

/// String value (REG_SZ / REG_EXPAND_SZ, unexpanded) and whether it was
/// REG_EXPAND_SZ. `None` when the key or value is missing.
pub fn get_str_typed(path: &str, name: &str) -> Option<(String, bool)> {
    let k = open(path, false)?;
    let n = wide(name);
    let mut kind: REG_VALUE_TYPE = 0;
    let mut len: u32 = 0;
    unsafe {
        if RegQueryValueExW(k.0, n.as_ptr(), std::ptr::null(), &mut kind, std::ptr::null_mut(), &mut len) != ERROR_SUCCESS {
            return None;
        }
    }
    if kind != REG_SZ && kind != REG_EXPAND_SZ {
        return None;
    }
    let mut buf = vec![0u16; (len as usize).div_ceil(2) + 1];
    let mut bytes = (buf.len() * 2) as u32;
    let rc = unsafe {
        RegQueryValueExW(k.0, n.as_ptr(), std::ptr::null(), &mut kind, buf.as_mut_ptr() as *mut u8, &mut bytes)
    };
    if rc != ERROR_SUCCESS {
        return None;
    }
    let chars = (bytes as usize / 2).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..chars]);
    Some((s.trim_end_matches('\0').to_string(), kind == REG_EXPAND_SZ))
}

pub fn get_str(path: &str, name: &str) -> Option<String> {
    get_str_typed(path, name).map(|(s, _)| s)
}

/// True if the value exists, whatever its type.
pub fn has_value(path: &str, name: &str) -> bool {
    let Some(k) = open(path, false) else { return false };
    let n = wide(name);
    unsafe {
        RegQueryValueExW(k.0, n.as_ptr(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut())
            == ERROR_SUCCESS
    }
}

pub fn key_exists(path: &str) -> bool {
    open(path, false).is_some()
}

pub fn delete_value(path: &str, name: &str) {
    if let Some(k) = open(path, true) {
        let n = wide(name);
        unsafe {
            RegDeleteValueW(k.0, n.as_ptr());
        }
    }
}

/// Delete a key and everything under it.
pub fn delete_tree(path: &str) {
    let (parent, leaf) = match path.rsplit_once('\\') {
        Some(x) => x,
        None => return,
    };
    if let Some(k) = open(parent, true) {
        let l = wide(leaf);
        unsafe {
            RegDeleteTreeW(k.0, l.as_ptr());
            RegDeleteKeyW(k.0, l.as_ptr());
        }
    }
}

/// Delete a key only if it has no values and no subkeys (one we may have
/// created as a container; never removes other apps' data).
pub fn delete_if_empty(path: &str) {
    let Some(k) = open(path, false) else { return };
    let (mut subkeys, mut values) = (0u32, 0u32);
    let rc = unsafe {
        RegQueryInfoKeyW(
            k.0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
            &mut subkeys,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut values,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    drop(k);
    if rc == ERROR_SUCCESS && subkeys == 0 && values == 0 {
        delete_tree(path);
    }
}
