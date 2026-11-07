//! Visual theme: palettes, egui style, fonts and the window icon.

use eframe::egui::{
    self, epaint::Shadow, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Vec2,
};

use crate::settings::{Accent, Density, Settings, ThemeMode};

fn c(rgb: (u8, u8, u8)) -> Color32 {
    Color32::from_rgb(rgb.0, rgb.1, rgb.2)
}

fn a(rgb: (u8, u8, u8), alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(rgb.0, rgb.1, rgb.2, alpha)
}

#[derive(Clone, Debug)]
pub struct Palette {
    pub dark: bool,    pub bg: Color32,
    pub surface: Color32,
    pub surface_alt: Color32,
    pub surface_sunken: Color32,
    pub sidebar: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub text_faint: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_text: Color32,
    pub accent_soft: Color32,
    pub selection: Color32,
    pub hover: Color32,
    pub header: Color32,
    pub danger: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub shadow: Color32,
}

pub fn palette(dark: bool, accent: Accent) -> Palette {    let acc = if dark {
        accent.dark_rgb()
    } else {
        accent.light_rgb()
    };
    if dark {
        Palette {
            dark,
            bg: c((15, 17, 21)),
            surface: c((23, 26, 32)),
            surface_alt: c((30, 34, 41)),
            surface_sunken: c((18, 20, 25)),
            sidebar: c((20, 23, 28)),
            border: c((42, 47, 57)),
            border_strong: c((58, 65, 78)),
            text: c((230, 232, 236)),
            text_muted: c((156, 163, 175)),
            text_faint: c((110, 118, 132)),
            accent: c(acc),
            accent_hover: c(lighten(acc, 26)),
            accent_text: c((12, 14, 18)),
            accent_soft: a(acc, 40),
            selection: a(acc, 62),
            hover: c((37, 42, 51)),
            header: c((27, 31, 38)),
            danger: c((248, 113, 113)),
            success: c((52, 211, 153)),
            warning: c((251, 191, 36)),
            shadow: Color32::from_black_alpha(120),
        }
    } else {
        Palette {
            dark,
            bg: c((246, 247, 249)),
            surface: c((255, 255, 255)),
            surface_alt: c((249, 250, 251)),
            surface_sunken: c((240, 242, 245)),
            sidebar: c((251, 252, 253)),
            border: c((226, 230, 236)),
            border_strong: c((205, 211, 220)),
            text: c((24, 28, 35)),
            text_muted: c((97, 106, 120)),
            text_faint: c((140, 149, 162)),
            accent: c(acc),
            accent_hover: c(darken(acc, 18)),
            accent_text: c((255, 255, 255)),
            accent_soft: a(acc, 26),
            selection: a(acc, 38),
            hover: c((241, 244, 248)),
            header: c((250, 251, 253)),
            danger: c((220, 38, 38)),
            success: c((5, 150, 105)),
            warning: c((180, 83, 9)),
            shadow: Color32::from_black_alpha(28),
        }
    }
}

fn lighten(rgb: (u8, u8, u8), by: u8) -> (u8, u8, u8) {
    (
        rgb.0.saturating_add(by),
        rgb.1.saturating_add(by),
        rgb.2.saturating_add(by),
    )
}

fn darken(rgb: (u8, u8, u8), by: u8) -> (u8, u8, u8) {
    (
        rgb.0.saturating_sub(by),
        rgb.1.saturating_sub(by),
        rgb.2.saturating_sub(by),
    )
}

pub fn is_dark_now(_ctx: &egui::Context, mode: ThemeMode) -> bool {    match mode {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::System => !crate::platform::system_prefers_light(),
    }
}

fn widget_visuals(fill: Color32, weak: Color32, stroke: Color32, text: Color32) -> egui::style::WidgetVisuals {
    egui::style::WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: weak,
        bg_stroke: Stroke::new(1.0_f32, stroke),
        corner_radius: CornerRadius::same(7),
        fg_stroke: Stroke::new(1.0_f32, text),
        expansion: 0.0,
    }
}

/// Apply the whole visual style for the current settings.
pub fn apply(ctx: &egui::Context, settings: &Settings, system_dark: bool) {
    let dark = match settings.theme_mode {
        ThemeMode::System => system_dark,
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
    };
    let p = palette(dark, settings.accent);

    let mut style = (*ctx.style()).clone();
    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.dark_mode = dark;
    v.panel_fill = p.bg;
    v.window_fill = p.surface;
    v.extreme_bg_color = p.surface_sunken;
    v.faint_bg_color = p.surface_alt;
    v.window_stroke = Stroke::new(1.0_f32, p.border);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    v.hyperlink_color = p.accent;
    v.override_text_color = Some(p.text);
    v.selection = egui::style::Selection {
        bg_fill: p.selection,
        stroke: Stroke::new(1.0_f32, p.accent),
    };
    v.window_shadow = Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: p.shadow,
    };
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: p.shadow,
    };

    v.widgets.noninteractive =
        widget_visuals(p.surface, p.surface, p.border, p.text_muted);
    v.widgets.inactive = widget_visuals(p.surface_alt, p.surface_alt, p.border, p.text);
    v.widgets.hovered = widget_visuals(p.hover, p.hover, p.border_strong, p.text);
    v.widgets.active = widget_visuals(p.accent_soft, p.accent_soft, p.accent, p.text);
    v.widgets.open = widget_visuals(p.surface_alt, p.surface_alt, p.border_strong, p.text);
    // Softer, rounder controls.
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
        &mut v.widgets.noninteractive,
    ] {
        w.corner_radius = CornerRadius::same(6);
        w.expansion = 0.0;
    }
    v.widgets.inactive.corner_radius = CornerRadius::same(6);
    v.selection.bg_fill = p.accent_soft;
    v.selection.stroke = Stroke::new(1.0_f32, p.accent);
    v.hyperlink_color = p.accent;
    v.window_stroke = Stroke::new(1.0_f32, p.border_strong);

    style.visuals = v;

    // Spacing -------------------------------------------------------------
    let row = settings.density.row_height();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(11.0, 5.0);
    style.spacing.menu_margin = egui::Margin::same(6);
    style.spacing.window_margin = egui::Margin::same(12);
    style.spacing.indent = 16.0;
    style.spacing.interact_size = Vec2::new(36.0, (row - 6.0).max(20.0));
    style.spacing.slider_width = 128.0;
    style.spacing.combo_width = 150.0;
    style.spacing.icon_width = 15.0;
    style.spacing.icon_width_inner = 8.0;
    style.spacing.icon_spacing = 7.0;
    style.spacing.scroll.bar_width = 10.0;
    style.spacing.scroll.floating = false;
    style.animation_time = 0.12;

    // Typography ----------------------------------------------------------
    let s = settings.font_scale.clamp(0.8, 1.6);
    let mut text_styles = std::collections::BTreeMap::new();
    text_styles.insert(TextStyle::Heading, FontId::new(18.0 * s, FontFamily::Proportional));
    text_styles.insert(TextStyle::Body, FontId::new(13.5 * s, FontFamily::Proportional));
    text_styles.insert(TextStyle::Button, FontId::new(13.0 * s, FontFamily::Proportional));
    text_styles.insert(TextStyle::Small, FontId::new(11.5 * s, FontFamily::Proportional));
    text_styles.insert(TextStyle::Monospace, FontId::new(12.5 * s, FontFamily::Monospace));
    style.text_styles = text_styles;

    ctx.set_style(style);
}

/// Load a UI font. Uses Segoe UI on Windows when available so the app blends
/// in with the rest of the desktop; otherwise egui's bundled fonts are used.
pub fn install_fonts(ctx: &egui::Context, settings: &Settings) {
    if !settings.use_system_font {
        return;
    }
    let mut fonts = egui::FontDefinitions::default();
    let mut extra: Vec<&str> = Vec::new();

    for (name, path) in [
        ("segoe", "C:/Windows/Fonts/segoeui.ttf"),
        ("segoe-b", "C:/Windows/Fonts/segoeuib.ttf"),
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert(name.to_owned(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
            extra.push(name);
        }
    }
    // CJK fallback so file names in Japanese / Chinese / Korean are readable.
    for (name, path) in [
        ("cjk", "C:/Windows/Fonts/msyh.ttc"),
        ("cjk2", "C:/Windows/Fonts/simsun.ttc"),
        ("kr", "C:/Windows/Fonts/malgun.ttf"),
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert(name.to_owned(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
            extra.push(name);
        }
    }

    if extra.is_empty() {
        return;
    }

    if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
        let mut new_list = Vec::new();
        if fonts.font_data.contains_key("segoe") {
            new_list.push("segoe".to_string());
        }
        new_list.extend(list.iter().cloned());
        new_list.extend(extra.iter().map(|s| s.to_string()));
        *list = new_list;
    }
    if let Some(list) = fonts.families.get_mut(&FontFamily::Monospace) {
        list.extend(extra.iter().map(|s| s.to_string()));
    }
    ctx.set_fonts(fonts);
}

/// Programmatically drawn window icon (no binary assets in the repo).
pub fn make_icon(size: u32) -> egui::IconData {
    let s = size as f32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let radius = s * 0.22;
    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            // Rounded square coverage.
            let dx = (px - radius).max(0.0) + (px - (s - radius)).min(0.0);
            let dy = (py - radius).max(0.0) + (py - (s - radius)).min(0.0);
            let inside = dx * dx + dy * dy <= radius * radius || (px > radius && px < s - radius) || (py > radius && py < s - radius);
            if !inside {
                continue;
            }
            // Vertical gradient from indigo to blue.
            let t = py / s;
            let r = (58.0 * (1.0 - t) + 37.0 * t) as u8;
            let g = (72.0 * (1.0 - t) + 99.0 * t) as u8;
            let b = (196.0 * (1.0 - t) + 235.0 * t) as u8;
            let mut col = [r, g, b, 255];
            // Three white "archive layers".
            let bar_h = (s * 0.075).max(1.0);
            for (i, off) in [0.40f32, 0.545, 0.69].iter().enumerate() {
                let cy = s * off;
                let half_w = if i == 0 { s * 0.20 } else { s * 0.26 };
                if (py - cy).abs() <= bar_h * 0.5 && (px - s * 0.5).abs() <= half_w {
                    col = [255, 255, 255, 255];
                }
            }
            let idx = ((y * size + x) * 4) as usize;
            rgba[idx..idx + 4].copy_from_slice(&col);
        }
    }
    egui::IconData {
        rgba,
        width: size,
        height: size,
    }
}

/// Row background colour helper, shared by every list-ish view.
pub fn row_bg(p: &Palette, selected: bool, hovered: bool, zebra: bool) -> Color32 {
    if selected {
        p.selection
    } else if hovered {
        p.hover
    } else if zebra {
        p.surface_alt
    } else {
        Color32::TRANSPARENT
    }
}

pub fn density_padding(d: Density) -> Vec2 {
    match d {
        Density::Comfortable => Vec2::new(10.0, 6.0),
        Density::Compact => Vec2::new(7.0, 3.0),
    }
}

impl Palette {
    /// Surface colour as RGB, used for the native caption colour.
    pub fn surface_rgb(&self) -> (u8, u8, u8) {
        (self.surface.r(), self.surface.g(), self.surface.b())
    }
}
