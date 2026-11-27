//! Small Windows platform helpers: system theme, title bar colour, recycle bin.

/// Whether Windows is configured to use light mode for applications.
pub fn system_prefers_light() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
            REG_DWORD,
        };
        let path: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
            .encode_utf16()
            .collect();
        let name: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
        let mut key: HKEY = std::ptr::null_mut();
        let rc = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                0,
                KEY_READ,
                &mut key,
            )
        };
        if rc != 0 {
            return true;
        }
        let mut value: u32 = 1;
        let mut size: u32 = 4;
        let mut ty: u32 = 0;
        let rc = unsafe {
            RegQueryValueExW(
                key,
                name.as_ptr(),
                std::ptr::null_mut(),
                &mut ty,
                &mut value as *mut u32 as *mut u8,
                &mut size,
            )
        };
        unsafe { RegCloseKey(key) };
        if rc != 0 || ty != REG_DWORD {
            return true;
        }
        value != 0
    }
    #[cfg(not(windows))]
    {
        true
    }
}

/// Paint the native title bar to match the app theme.
pub fn apply_title_bar(dark: bool, caption: Option<(u8, u8, u8)>) {
    #[cfg(windows)]
    {
        let Some(hwnd) = find_main_window() else { return };
        use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
        // 20 = DWMWA_USE_IMMERSIVE_DARK_MODE (19 on older builds)
        let flag: i32 = if dark { 1 } else { 0 };
        for attr in [20u32, 19u32] {
            unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    attr,
                    &flag as *const i32 as *const core::ffi::c_void,
                    std::mem::size_of::<i32>() as u32,
                );
            }
        }
        if let Some((r, g, b)) = caption {
            // COLORREF is 0x00BBGGRR
            let color: u32 = (r as u32) | ((g as u32) << 8) | ((b as u32) << 16);
            for attr in [35u32, 34u32] {
                unsafe {
                    DwmSetWindowAttribute(
                        hwnd,
                        attr,
                        &color as *const u32 as *const core::ffi::c_void,
                        std::mem::size_of::<u32>() as u32,
                    );
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (dark, caption);
    }
}

/// SuperZip's main window (the first visible top-level window we own).
#[cfg(windows)]
pub fn main_window() -> Option<windows_sys::Win32::Foundation::HWND> {
    find_main_window()
}

#[cfg(windows)]
fn find_main_window() -> Option<windows_sys::Win32::Foundation::HWND> {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
    };

    struct Search {
        pid: u32,
        found: Option<HWND>,
    }

    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> i32 {
        let search = &mut *(lparam as *mut Search);
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == search.pid {
            search.found = Some(hwnd);
            return 0;
        }
        1
    }

    let mut search = Search {
        pid: std::process::id(),
        found: None,
    };
    unsafe {
        EnumWindows(Some(callback), &mut search as *mut Search as LPARAM);
    }
    search.found
}

/// Move a file to the Recycle Bin. Returns `false` when unsupported.
pub fn move_to_recycle_bin(path: &std::path::Path) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Shell::{
            SHFileOperationW, FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_SILENT,
            SHFILEOPSTRUCTW,
        };
        let mut from: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().collect();
        from.push(0);
        from.push(0);
        let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
        op.wFunc = FO_DELETE as u32;
        op.pFrom = from.as_ptr();
        op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT) as u16;
        let rc = unsafe { SHFileOperationW(&mut op) };
        rc == 0 && op.fAnyOperationsAborted == 0
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        false
    }
}

/// False when Windows "Animation effects" is turned off (Settings >
/// Accessibility > Visual effects); SuperZip then drops movement.
pub fn system_animations_enabled() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION,
        };
        let mut on: i32 = 1;
        // SAFETY: SPI_GETCLIENTAREAANIMATION writes a BOOL into `on`.
        let ok = unsafe {
            SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut on as *mut i32 as *mut _, 0)
        };
        ok == 0 || on != 0
    }
    #[cfg(not(windows))]
    {
        true
    }
}
