//! Writes the app icon as PNGs in the hicolor layout, for the Linux packages:
//! `cargo run --release --example export_icons -- <icons-dir>`

fn main() {
    let root = std::path::PathBuf::from(std::env::args_os().nth(1).expect("usage: export_icons <dir>"));
    for size in [16u32, 24, 32, 48, 64, 128, 256, 512] {
        let dir = root.join(format!("{size}x{size}/apps"));
        std::fs::create_dir_all(&dir).expect("create icon folder");
        let rgba = superzip::icon_art::render_icon(size);
        image::save_buffer(dir.join("superzip.png"), &rgba, size, size, image::ExtendedColorType::Rgba8)
            .expect("write icon");
    }
}
