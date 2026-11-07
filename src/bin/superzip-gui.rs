//! SuperZip GUI entry point.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use superzip::app::App;
use superzip::settings::Settings;

fn main() -> eframe::Result<()> {
    let settings = Settings::load();
    let icon = superzip::theme::make_icon(64);

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("SuperZip")
        .with_inner_size([
            settings.window_size[0].max(900.0),
            settings.window_size[1].max(600.0),
        ])
        .with_min_inner_size([860.0, 540.0])
        .with_icon(icon);
    if settings.window_maximized {
        viewport = viewport.with_maximized(true);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "SuperZip",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}
