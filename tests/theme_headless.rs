//! Theme switching (headless): the native title bar must end on the new
//! theme, and scroll bars must not render as a solid bar in the opposite
//! theme's colour.

use std::time::Duration;

use eframe::egui::{self, Color32, Vec2};
use egui_kittest::Harness;
use superzip::app::App;
use superzip::platform::last_title_bar;
use superzip::settings::ThemeMode;

fn luma(c: Color32) -> f32 {
    (0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32) / 255.0
}

/// What egui paints for an idle scroll handle over the panel.
fn idle_handle(ctx: &egui::Context) -> Color32 {
    let style = ctx.style();
    let s = &style.spacing.scroll;
    let w = &style.visuals.widgets.inactive;
    let handle = if s.foreground_color { w.fg_stroke.color } else { w.bg_fill };
    let a = if s.floating { s.dormant_handle_opacity } else { 1.0 };
    let bg = style.visuals.panel_fill;
    let mix = |x: u8, y: u8| (x as f32 * (1.0 - a) + y as f32 * a).round() as u8;
    Color32::from_rgb(mix(bg.r(), handle.r()), mix(bg.g(), handle.g()), mix(bg.b(), handle.b()))
}

fn settle(h: &mut Harness<'static, App>) {
    // The theme crossfade runs on wall-clock time.
    for _ in 0..30 {
        h.step();
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[test]
fn title_bar_and_scroll_bars_follow_the_theme() {
    let dir = std::env::temp_dir().join(format!("sz-theme-test-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("SuperZip")).unwrap();
    std::fs::write(dir.join("SuperZip/settings.json"), r#"{"theme_mode":"Dark","show_start_screen":false}"#).unwrap();
    unsafe {
        std::env::set_var("APPDATA", &dir);
        std::env::set_var("XDG_CONFIG_HOME", &dir);
    }
    let mut h = Harness::builder()
        .with_size(Vec2::new(1000.0, 700.0))
        .with_step_dt(1.0 / 60.0)
        .build_eframe(|cc| App::new(cc));
    settle(&mut h);

    for mode in [ThemeMode::Light, ThemeMode::Dark, ThemeMode::Light, ThemeMode::Dark] {
        let ctx = h.ctx.clone();
        h.state_mut().set_theme(mode, &ctx);
        settle(&mut h);
        let dark = mode == ThemeMode::Dark;
        let want = h.state().palette_target.title_bar(dark);
        assert_eq!(last_title_bar(), Some(want), "{mode:?}: title bar must end on the new theme");
        let caption = Color32::from_rgb(want.caption.0, want.caption.1, want.caption.2);
        let text = Color32::from_rgb(want.text.0, want.text.1, want.text.2);
        if dark {
            assert!(luma(caption) < 0.3 && luma(text) > 0.7, "dark caption with light text");
        } else {
            assert!(luma(caption) > 0.7 && luma(text) < 0.3, "light caption with dark text");
        }

        let handle = luma(idle_handle(&h.ctx));
        let bg = luma(h.ctx.style().visuals.panel_fill);
        let contrast = (handle - bg).abs();
        assert!(contrast > 0.05, "{mode:?}: scroll handle must be visible ({handle:.2} on {bg:.2})");
        if dark {
            assert!(handle < 0.45, "{mode:?}: idle handle {handle:.2} is a glaring light bar");
        } else {
            assert!(handle > 0.55, "{mode:?}: idle handle {handle:.2} is a heavy dark bar");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
