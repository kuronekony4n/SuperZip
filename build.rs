//! Embeds the app icon into `superzip.exe` so Explorer, shortcuts and the
//! Start menu show it.
//!
//! The icon is drawn by `src/icon_art.rs` (shared with the app). Rather than
//! depending on a resource compiler (`rc.exe` is often missing), this writes
//! the compiled `.res` file directly and hands it to MSVC's `link.exe`, which
//! accepts `.res` inputs natively.

#[path = "src/icon_art.rs"]
#[allow(dead_code)]
mod icon_art;

use std::path::PathBuf;

/// Icon sizes stored in the .exe; Windows picks the best match per DPI.
const SIZES: &[u32] = &[16, 20, 24, 32, 40, 48, 64, 96, 128, 256];

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const LANG_EN_US: u16 = 0x0409;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon_art.rs");
    bundle_langs();

    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os != "windows" {
        return;
    }
    if env != "msvc" {
        println!("cargo:warning=app icon not embedded: only the MSVC linker accepts .res files directly");
        return;
    }

    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("superzip-icon.res");
    std::fs::write(&out, build_res()).expect("write icon .res");
    // The app and its installer get the icon; the CLI and SFX stub stay plain.
    for bin in ["superzip", "superzip-setup"] {
        println!("cargo:rustc-link-arg-bin={bin}={}", out.display());
    }
}

/// A complete 32-bit `.res` file: the empty leading entry, one RT_ICON per
/// size and one RT_GROUP_ICON (id 1) listing them.
fn build_res() -> Vec<u8> {
    let mut res = Vec::new();
    // Every .res starts with an empty entry that marks the file format.
    push_entry(&mut res, 0, 0, &[], 0, 0);

    let mut group = Vec::new();
    group.extend_from_slice(&0u16.to_le_bytes()); // reserved
    group.extend_from_slice(&1u16.to_le_bytes()); // type: icon
    group.extend_from_slice(&(SIZES.len() as u16).to_le_bytes());

    for (i, &size) in SIZES.iter().enumerate() {
        let id = (i + 1) as u16;
        let rgba = icon_art::render_icon(size);
        // Large sizes as PNG (compact); small ones as classic DIBs for the
        // widest compatibility with icon APIs.
        let data = if size >= 96 { png(size, &rgba) } else { dib(size, &rgba) };
        push_entry(&mut res, RT_ICON, id, &data, 0x1010, LANG_EN_US);

        let dim = if size >= 256 { 0 } else { size as u8 }; // 0 means 256
        group.push(dim);
        group.push(dim);
        group.push(0); // colour count
        group.push(0); // reserved
        group.extend_from_slice(&1u16.to_le_bytes()); // planes
        group.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        group.extend_from_slice(&(data.len() as u32).to_le_bytes());
        group.extend_from_slice(&id.to_le_bytes());
    }
    push_entry(&mut res, RT_GROUP_ICON, 1, &group, 0x1030, LANG_EN_US);
    res
}

/// One resource with an ordinal type and name (type 0 is the empty leading
/// entry every .res file starts with).
fn push_entry(res: &mut Vec<u8>, type_id: u16, name_id: u16, data: &[u8], flags: u16, lang: u16) {
    res.extend_from_slice(&(data.len() as u32).to_le_bytes()); // DataSize
    res.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize
    // Type and name as ordinals: 0xFFFF followed by the id.
    for v in [type_id, name_id] {
        res.extend_from_slice(&0xFFFFu16.to_le_bytes());
        res.extend_from_slice(&v.to_le_bytes());
    }
    res.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    res.extend_from_slice(&flags.to_le_bytes()); // MemoryFlags
    res.extend_from_slice(&lang.to_le_bytes()); // LanguageId
    res.extend_from_slice(&0u32.to_le_bytes()); // Version
    res.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    res.extend_from_slice(data);
    while res.len() % 4 != 0 {
        res.push(0);
    }
}

/// Icon image as a DIB: BITMAPINFOHEADER (double height), bottom-up BGRA
/// rows, then the 1-bpp AND mask.
fn dib(size: u32, rgba: &[u8]) -> Vec<u8> {
    let n = size as usize;
    let mut d = Vec::new();
    d.extend_from_slice(&40u32.to_le_bytes()); // biSize
    d.extend_from_slice(&(size as i32).to_le_bytes()); // biWidth
    d.extend_from_slice(&((size * 2) as i32).to_le_bytes()); // biHeight: XOR + AND
    d.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    d.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    d.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    let mask_stride = n.div_ceil(32) * 4;
    d.extend_from_slice(&((n * n * 4 + mask_stride * n) as u32).to_le_bytes()); // biSizeImage
    d.extend_from_slice(&[0u8; 16]); // resolution and palette fields
    for y in (0..n).rev() {
        for x in 0..n {
            let p = &rgba[(y * n + x) * 4..(y * n + x) * 4 + 4];
            d.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
        }
    }
    for y in (0..n).rev() {
        let mut row = vec![0u8; mask_stride];
        for x in 0..n {
            if rgba[(y * n + x) * 4 + 3] == 0 {
                row[x / 8] |= 0x80 >> (x % 8);
            }
        }
        d.extend_from_slice(&row);
    }
    d
}

fn png(size: u32, rgba: &[u8]) -> Vec<u8> {
    let mut buf = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut buf, size, size);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().expect("png header");
        w.write_image_data(rgba).expect("png data");
    }
    buf
}

/// Compiles every `langs/*.lang` file into the program: `LANGS` holds the
/// translations (file stem, text) and `TEMPLATE` the generated English.lang.
fn bundle_langs() {
    println!("cargo:rerun-if-changed=langs");
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("langs");
    let mut langs: Vec<(String, PathBuf)> = Vec::new();
    let mut template = None;
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("lang") {
                continue;
            }
            println!("cargo:rerun-if-changed={}", p.display());
            let stem = p.file_stem().unwrap().to_string_lossy().into_owned();
            if stem == "English" {
                template = Some(p);
            } else {
                langs.push((stem, p));
            }
        }
    }
    langs.sort();
    let mut code = String::from("pub static LANGS: &[(&str, &str)] = &[\n");
    for (stem, p) in &langs {
        code.push_str(&format!("    ({stem:?}, include_str!({:?})),\n", p.display().to_string()));
    }
    code.push_str("];\n");
    match template {
        Some(p) => code.push_str(&format!("pub static TEMPLATE: &str = include_str!({:?});\n", p.display().to_string())),
        None => code.push_str("pub static TEMPLATE: &str = \"\";\n"),
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("bundled_langs.rs");
    std::fs::write(out, code).expect("write bundled_langs.rs");
}
