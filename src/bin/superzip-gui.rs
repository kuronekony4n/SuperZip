//! SuperZip GUI entry point.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use superzip::app::App;
use superzip::settings::Settings;

fn main() -> eframe::Result<()> {
    // Explorer starts one process per selected item for "Add to archive";
    // merge them so the user gets a single dialog.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--add") {
        let mine: Vec<std::path::PathBuf> = args[1..].iter().map(std::path::PathBuf::from).collect();
        match superzip::cli_actions::gather_add_paths(&mine) {
            Some(all) => {
                let mut merged = vec!["--add".to_string()];
                merged.extend(all.iter().map(|p| p.to_string_lossy().into_owned()));
                superzip::cli_actions::set_args(merged);
            }
            None => return Ok(()),
        }
    }
    let settings = Settings::load();
    let icon = superzip::theme::make_icon(64);

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("SuperZip")
        // Lets the desktop match the window to superzip.desktop.
        .with_app_id("superzip")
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
