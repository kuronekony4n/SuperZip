//! Explorer's own file-type icons, read from the Windows shell image lists.
//!
//! Archive entries are not on disk, so icons are looked up by extension
//! (`SHGFI_USEFILEATTRIBUTES`), which is exactly what Explorer shows for a
//! file of that type. Real paths (sidebar places) use their actual icon.
//!
//! Lookups run on one COM-initialised worker thread; the UI asks for an icon
//! every frame and gets `None` (draw a placeholder) until it is ready.

use std::collections::HashMap;

#[cfg(windows)]
use crossbeam_channel::unbounded;
use crossbeam_channel::{Receiver, Sender};
use eframe::egui;

/// What to show an icon for.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Subject {
    /// A file with this (lower-case) extension; empty for none.
    Ext(String),
    /// A generic closed folder.
    Folder,
    /// A real file-system path (drives, known folders).
    Path(String),
}

/// Image-list sizes the shell provides.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Bucket {
    Small,  // 16
    Large,  // 32
    XLarge, // 48
    Jumbo,  // 256
}

impl Bucket {
    /// Smallest bucket that is at least `px` physical pixels.
    pub fn for_pixels(px: f32) -> Bucket {
        if px <= 16.5 {
            Bucket::Small
        } else if px <= 32.5 {
            Bucket::Large
        } else if px <= 48.5 {
            Bucket::XLarge
        } else {
            Bucket::Jumbo
        }
    }
}

/// A decoded icon.
pub struct Bitmap {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}

enum Slot {
    Pending,
    Ready {
        texture: egui::TextureHandle,
        /// Size of the visible artwork in pixels (jumbo icons of some types
        /// are a small icon in the corner of a 256 canvas).
        native: f32,
        /// Lowest opaque row, as a fraction of the texture height.
        bottom: f32,
    },
    Failed,
}

type Key = (Subject, Bucket);
/// A finished lookup: the icon and the size of its visible artwork.
type Done = (Key, Option<(Bitmap, f32)>);

pub struct ShellIcons {
    tx: Option<Sender<Key>>,
    rx: Option<Receiver<Done>>,
    cache: HashMap<Key, Slot>,
}

impl Default for ShellIcons {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellIcons {
    pub fn new() -> Self {
        #[cfg(windows)]
        {
            let (req_tx, req_rx) = unbounded::<Key>();
            let (done_tx, done_rx) = unbounded::<Done>();
            let spawned = std::thread::Builder::new()
                .name("shell-icons".into())
                .spawn(move || imp::worker(req_rx, done_tx))
                .is_ok();
            if spawned {
                return Self { tx: Some(req_tx), rx: Some(done_rx), cache: HashMap::new() };
            }
        }
        Self { tx: None, rx: None, cache: HashMap::new() }
    }

    /// Collect finished lookups into textures. Call once per frame.
    pub fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.rx else { return };
        let mut got = false;
        while let Ok((key, result)) = rx.try_recv() {
            got = true;
            let slot = match result {
                Some((bmp, native)) => {
                    let bottom = opaque_bottom(&bmp);
                    let image = egui::ColorImage::from_rgba_unmultiplied(bmp.size, &bmp.rgba);
                    let name = format!("shellicon-{:?}-{:?}", key.0, key.1);
                    let texture = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
                    Slot::Ready { texture, native, bottom }
                }
                None => Slot::Failed,
            };
            self.cache.insert(key, slot);
        }
        if got {
            ctx.request_repaint();
        }
    }

    /// Texture for `subject` to draw at `px` physical pixels, the size of its
    /// visible artwork, and where the artwork ends (fraction of the height).
    /// `None` while loading or if unavailable.
    pub fn get(&mut self, subject: Subject, px: f32) -> Option<(egui::TextureId, f32, f32)> {
        let tx = self.tx.as_ref()?;
        let bucket = Bucket::for_pixels(px);
        let key = (subject, bucket);
        match self.cache.get(&key) {
            Some(Slot::Ready { texture, native, bottom }) => return Some((texture.id(), *native, *bottom)),
            Some(_) => {}
            None => {
                self.cache.insert(key.clone(), Slot::Pending);
                let _ = tx.send(key.clone());
            }
        }
        // While a bigger size loads, borrow any smaller one already decoded.
        let (subject, _) = key;
        [Bucket::XLarge, Bucket::Large, Bucket::Small].into_iter().find_map(|b| match self.cache.get(&(subject.clone(), b)) {
            Some(Slot::Ready { texture, native, bottom }) if b != bucket => Some((texture.id(), *native, *bottom)),
            _ => None,
        })
    }
}

/// Lowest row with visible pixels, as a fraction of the height.
fn opaque_bottom(b: &Bitmap) -> f32 {
    let [w, h] = b.size;
    for y in (0..h).rev() {
        if (0..w).any(|x| b.rgba[(y * w + x) * 4 + 3] > 8) {
            return (y + 1) as f32 / h.max(1) as f32;
        }
    }
    1.0
}

#[cfg(windows)]
mod imp {
    use super::{Bitmap, Bucket, Done, Key, Subject};
    use crossbeam_channel::{Receiver, Sender};
    use std::ffi::c_void;
    use windows_sys::core::{GUID, HRESULT};
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, DIB_RGB_COLORS,
    };
    use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
    use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    use windows_sys::Win32::UI::Shell::{
        SHGetFileInfoW, SHGetImageList, SHFILEINFOW, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES, SHIL_EXTRALARGE,
        SHIL_JUMBO, SHIL_LARGE, SHIL_SMALL,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

    const IID_IIMAGELIST: GUID = GUID::from_u128(0x46eb5926_582e_4017_9fdf_e8998daa0950);
    const ILD_TRANSPARENT: u32 = 0x1;

    /// `IImageList` up to `GetIcon`, the only method we call.
    #[repr(C)]
    struct IImageListVtbl {
        query_interface: usize,
        add_ref: usize,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        add: usize,
        replace_icon: usize,
        set_overlay_image: usize,
        replace: usize,
        add_masked: usize,
        draw: usize,
        remove: usize,
        get_icon: unsafe extern "system" fn(*mut c_void, i32, u32, *mut HICON) -> HRESULT,
    }

    pub fn worker(rx: Receiver<Key>, tx: Sender<Done>) {
        unsafe {
            CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        }
        while let Ok(key) = rx.recv() {
            let result = unsafe { lookup(&key.0, key.1) };
            if tx.send((key, result)).is_err() {
                break;
            }
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn lookup(subject: &Subject, bucket: Bucket) -> Option<(Bitmap, f32)> {
        let (name, attrs, flags) = match subject {
            Subject::Ext(ext) if ext.is_empty() => ("file".to_string(), FILE_ATTRIBUTE_NORMAL, SHGFI_USEFILEATTRIBUTES),
            Subject::Ext(ext) => (format!("file.{ext}"), FILE_ATTRIBUTE_NORMAL, SHGFI_USEFILEATTRIBUTES),
            Subject::Folder => ("folder".to_string(), FILE_ATTRIBUTE_DIRECTORY, SHGFI_USEFILEATTRIBUTES),
            Subject::Path(p) => (p.clone(), 0, 0),
        };
        let w = wide(&name);
        let mut info: SHFILEINFOW = std::mem::zeroed();
        let ok = SHGetFileInfoW(
            w.as_ptr(),
            attrs,
            &mut info,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX | flags,
        );
        if ok == 0 {
            return None;
        }
        let bmp = icon_from_list(info.iIcon, bucket)?;
        let native = visible_extent(&bmp);
        // Some types only ship a small icon; the jumbo list then holds it in
        // the top-left corner. Use the 48px artwork instead, drawn at its size.
        if bucket == Bucket::Jumbo && native <= 64.0 {
            let small = icon_from_list(info.iIcon, Bucket::XLarge)?;
            let n = visible_extent(&small).max(32.0);
            return Some((small, n));
        }
        let size = bmp_size(&bmp);
        Some((bmp, size))
    }

    fn bmp_size(b: &Bitmap) -> f32 {
        b.size[0].max(b.size[1]) as f32
    }

    /// Largest x/y extent (from the top-left) of non-transparent pixels.
    fn visible_extent(b: &Bitmap) -> f32 {
        let [w, h] = b.size;
        let mut max = 0usize;
        for y in 0..h {
            for x in 0..w {
                if b.rgba[(y * w + x) * 4 + 3] > 8 {
                    max = max.max(x + 1).max(y + 1);
                }
            }
        }
        max as f32
    }

    unsafe fn icon_from_list(index: i32, bucket: Bucket) -> Option<Bitmap> {
        let shil = match bucket {
            Bucket::Small => SHIL_SMALL,
            Bucket::Large => SHIL_LARGE,
            Bucket::XLarge => SHIL_EXTRALARGE,
            Bucket::Jumbo => SHIL_JUMBO,
        };
        let mut list: *mut c_void = std::ptr::null_mut();
        if SHGetImageList(shil as i32, &IID_IIMAGELIST, &mut list) < 0 || list.is_null() {
            return None;
        }
        let vtbl = *(list as *const *const IImageListVtbl);
        let mut hicon: HICON = std::ptr::null_mut();
        let hr = ((*vtbl).get_icon)(list, index, ILD_TRANSPARENT, &mut hicon);
        ((*vtbl).release)(list);
        if hr < 0 || hicon.is_null() {
            return None;
        }
        let bmp = hicon_to_rgba(hicon);
        DestroyIcon(hicon);
        bmp
    }

    unsafe fn hicon_to_rgba(hicon: HICON) -> Option<Bitmap> {
        let mut ii: ICONINFO = std::mem::zeroed();
        if GetIconInfo(hicon, &mut ii) == 0 {
            return None;
        }
        let result = (|| {
            if ii.hbmColor.is_null() {
                return None;
            }
            let mut bm: BITMAP = std::mem::zeroed();
            if GetObjectW(ii.hbmColor, std::mem::size_of::<BITMAP>() as i32, &mut bm as *mut _ as *mut c_void) == 0 {
                return None;
            }
            let (w, h) = (bm.bmWidth.max(1) as usize, bm.bmHeight.abs().max(1) as usize);
            let mut color = read_bits(ii.hbmColor, w, h)?;
            // Icons without an alpha channel carry transparency in the mask.
            if color.chunks_exact(4).all(|px| px[3] == 0) {
                let mask = read_bits(ii.hbmMask, w, h);
                for (i, px) in color.chunks_exact_mut(4).enumerate() {
                    let transparent = mask.as_ref().map(|m| m[i * 4] != 0).unwrap_or(false);
                    px[3] = if transparent { 0 } else { 255 };
                }
            }
            // BGRA → RGBA.
            for px in color.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
            Some(Bitmap { size: [w, h], rgba: color })
        })();
        if !ii.hbmColor.is_null() {
            DeleteObject(ii.hbmColor);
        }
        if !ii.hbmMask.is_null() {
            DeleteObject(ii.hbmMask);
        }
        result
    }

    unsafe fn read_bits(hbm: windows_sys::Win32::Graphics::Gdi::HBITMAP, w: usize, h: usize) -> Option<Vec<u8>> {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        if dc.is_null() {
            return None;
        }
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32), // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut buf = vec![0u8; w * h * 4];
        let lines = GetDIBits(dc, hbm, 0, h as u32, buf.as_mut_ptr() as *mut c_void, &mut bi, DIB_RGB_COLORS);
        DeleteDC(dc);
        (lines > 0).then_some(buf)
    }
}
