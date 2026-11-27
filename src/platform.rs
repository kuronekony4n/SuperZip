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

/// Title-bar colours: dark mode flag, caption background, caption text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TitleBar {
    pub dark: bool,
    pub caption: (u8, u8, u8),
    pub text: (u8, u8, u8),
}

static MAIN_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static LAST_TITLE_BAR: std::sync::Mutex<Option<TitleBar>> = std::sync::Mutex::new(None);

/// Remember the app window (from eframe), so the title bar can be styled
/// without searching for it.
pub fn set_main_window(hwnd: isize) {
    MAIN_HWND.store(hwnd, std::sync::atomic::Ordering::Relaxed);
}

/// The colours most recently requested for the title bar (tests use this;
/// the DWM itself can't be inspected headlessly).
pub fn last_title_bar() -> Option<TitleBar> {
    *LAST_TITLE_BAR.lock().unwrap()
}

/// Paint the native title bar to match the app theme: dark-mode frame,
/// caption colour and caption text colour (Windows 11; Windows 10 honours
/// the dark-mode flag only).
pub fn apply_title_bar(bar: TitleBar) {
    *LAST_TITLE_BAR.lock().unwrap() = Some(bar);
    #[cfg(windows)]
    {
        let Some(hwnd) = find_main_window() else { return };
        use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
        let set = |attr: u32, value: u32| unsafe {
            DwmSetWindowAttribute(hwnd, attr, &value as *const u32 as *const core::ffi::c_void, 4);
        };
        // 20 = DWMWA_USE_IMMERSIVE_DARK_MODE (19 on builds before 20H1).
        for attr in [20u32, 19] {
            set(attr, bar.dark as u32);
        }
        // COLORREF is 0x00BBGGRR. 35 = DWMWA_CAPTION_COLOR, 36 = DWMWA_TEXT_COLOR.
        let rgb = |(r, g, b): (u8, u8, u8)| (r as u32) | ((g as u32) << 8) | ((b as u32) << 16);
        set(35, rgb(bar.caption));
        set(36, rgb(bar.text));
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
    let known = MAIN_HWND.load(std::sync::atomic::Ordering::Relaxed);
    if known != 0 {
        return Some(known as HWND);
    }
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

/// Open a web address in the default browser (or mail client for
/// `mailto:`). Only these schemes are accepted; anything else is refused.
pub fn open_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    if !["http://", "https://", "ftp://", "mailto:"].iter().any(|s| lower.starts_with(s))
        || url.chars().any(|c| c.is_control())
    {
        return false;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let verb: Vec<u16> = "open\0".encode_utf16().collect();
        let target: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        rc as isize > 32
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open").arg(url).spawn().is_ok()
    }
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
