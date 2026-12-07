//! Windows AMSI (Antimalware Scan Interface) integration.
//!
//! Enabled by the "Check malware before extraction" setting. On other
//! platforms every scan reports `Unavailable`.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScanVerdict {
    Clean,
    Detected,
    Unavailable,
    Failed,
}

impl ScanVerdict {
    pub fn label(&self) -> &'static str {
        match self {
            ScanVerdict::Clean => crate::tk!("No malware detected"),
            ScanVerdict::Detected => crate::tk!("Malware detected"),
            ScanVerdict::Unavailable => crate::tk!("Antimalware scanning is unavailable"),
            ScanVerdict::Failed => crate::tk!("The scan failed"),
        }
    }
}

/// Scan a buffer that is about to be written to disk.
#[cfg(windows)]
pub fn scan(buf: &[u8], name: &str) -> ScanVerdict {
    use windows_sys::Win32::System::Antimalware::{
        AmsiInitialize, AmsiScanBuffer, AmsiUninitialize, AMSI_RESULT,
    };

    let app: Vec<u16> = "SuperZip\0".encode_utf16().collect();
    let content: Vec<u16> = format!("{name}\0").encode_utf16().collect();
    let mut context: *mut core::ffi::c_void = core::ptr::null_mut();
    let hr = unsafe { AmsiInitialize(app.as_ptr(), &mut context) };
    if hr < 0 || context.is_null() {
        return ScanVerdict::Unavailable;
    }
    let mut result: AMSI_RESULT = 0;
    let rc = unsafe {
        AmsiScanBuffer(
            context,
            buf.as_ptr() as *const core::ffi::c_void,
            buf.len() as u32,
            content.as_ptr(),
            core::ptr::null_mut(),
            &mut result,
        )
    };
    unsafe { AmsiUninitialize(context) };
    if rc < 0 {
        return ScanVerdict::Failed;
    }
    // AMSI_RESULT_DETECTED == 32768
    if result >= 32768 {
        ScanVerdict::Detected
    } else {
        ScanVerdict::Clean
    }
}

#[cfg(not(windows))]
pub fn scan(_buf: &[u8], _name: &str) -> ScanVerdict {
    ScanVerdict::Unavailable
}

/// Scan a file on disk.
pub fn scan_file(path: &std::path::Path) -> ScanVerdict {
    const MAX: u64 = 64 * 1024 * 1024;
    let Ok(meta) = std::fs::metadata(path) else {
        return ScanVerdict::Failed;
    };
    if meta.len() > MAX {
        return ScanVerdict::Unavailable;
    }
    match std::fs::read(path) {
        Ok(bytes) => scan(&bytes, &path.to_string_lossy()),
        Err(_) => ScanVerdict::Failed,
    }
}
