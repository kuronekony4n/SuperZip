//! Shared UI helpers: colour tokens, glyphs, dialogs and small controls.

pub mod dialogs;
pub mod icons;
pub mod main;
pub mod passman;
pub mod settings;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, RichText, Stroke, Ui, Vec2,
};

use crate::settings::Density;
use crate::theme::Palette;

// ---------------------------------------------------------------------------
// Colours by file category
// ---------------------------------------------------------------------------

pub fn category_color(p: &Palette, ext: &str, is_dir: bool) -> Color32 {
    if is_dir {
        return if p.dark {
            Color32::from_rgb(234, 179, 8)
        } else {
            Color32::from_rgb(217, 154, 6)
        };
    }
    let base: (u8, u8, u8) = match ext {
        "zip" | "zipx" | "7z" | "rar" | "tar" | "tgz" | "tbz" | "gz" | "bz2" | "xz" | "zst"
        | "lzh" | "cab" | "alz" | "egg" | "zpaq" | "lha" => (245, 158, 11),
        "iso" | "img" => (6, 182, 212),
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "ico" | "heic"
        | "svg" => (139, 92, 246),
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "flv" => (244, 63, 94),
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus" => (13, 148, 136),
        "pdf" => (220, 38, 38),
        "doc" | "docx" | "odt" | "rtf" => (37, 99, 235),
        "xls" | "xlsx" | "csv" | "ods" => (16, 185, 129),
        "ppt" | "pptx" | "odp" => (234, 88, 12),
        "txt" | "md" | "log" | "ini" | "cfg" | "json" | "xml" | "yml" | "yaml" | "toml" => {
            (100, 116, 139)
        }
        "rs" | "c" | "h" | "cpp" | "hpp" | "cs" | "js" | "ts" | "py" | "go" | "java" | "php"
        | "rb" | "sh" | "ps1" | "html" | "css" => (99, 102, 241),
        "exe" | "msi" | "dll" | "sys" | "com" | "cmd" => (71, 85, 105),
        "ttf" | "otf" | "woff" | "woff2" => (192, 38, 211),
        "db" | "sqlite" | "dat" => (120, 113, 108),
        _ => (148, 163, 184),
    };
    Color32::from_rgb(base.0, base.1, base.2)
}

/// Slightly lifted version for dark backgrounds.
pub fn on_dark(c: Color32, dark: bool) -> Color32 {
    if !dark {
        return c;
    }
    Color32::from_rgb(
        (c.r() as u16 + 28).min(255) as u8,
        (c.g() as u16 + 28).min(255) as u8,
        (c.b() as u16 + 28).min(255) as u8,
    )
}

// ---------------------------------------------------------------------------
// Glyphs
// ---------------------------------------------------------------------------

/// Rounded badge with the file extension.
pub fn paint_type_chip(ui: &Ui, rect: Rect, ext: &str, is_dir: bool, p: &Palette) {
    let color = on_dark(category_color(p, ext, is_dir), p.dark);
    let r = CornerRadius::same((rect.width() * 0.26).clamp(3.0, 8.0) as u8);
    ui.painter().rect_filled(rect, r, color);
    if is_dir {
        // Folder silhouette: a tab on the left and a wider body below it.
        let tab = Rect::from_min_max(
            Pos2::new(rect.min.x + rect.width() * 0.16, rect.min.y + rect.height() * 0.20),
            Pos2::new(rect.min.x + rect.width() * 0.58, rect.min.y + rect.height() * 0.42),
        );
        let body = Rect::from_min_max(
            Pos2::new(rect.min.x + rect.width() * 0.12, rect.min.y + rect.height() * 0.34),
            Pos2::new(rect.min.x + rect.width() * 0.88, rect.min.y + rect.height() * 0.80),
        );
        ui.painter().rect_filled(tab, CornerRadius::same(1), Color32::WHITE);
        ui.painter().rect_filled(body, CornerRadius::same(2), Color32::WHITE);
        return;
    }
    let label = if ext.is_empty() {
        "·".to_string()
    } else {
        ext.chars().take(3).collect::<String>().to_uppercase()
    };
    let size = (rect.height() * 0.40).clamp(7.0, 12.0);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(size),
        Color32::WHITE,
    );
}

/// Larger folder/file glyph for grid views.
pub fn paint_grid_glyph(ui: &Ui, rect: Rect, ext: &str, is_dir: bool, p: &Palette) {
    if is_dir {
        let color = on_dark(category_color(p, "", true), p.dark);
        let tab = Rect::from_min_size(
            Pos2::new(rect.min.x + rect.width() * 0.08, rect.min.y + rect.height() * 0.22),
            Vec2::new(rect.width() * 0.42, rect.height() * 0.12),
        );
        ui.painter().rect_filled(tab, CornerRadius::same(3), color);
        let body = Rect::from_min_size(
            Pos2::new(rect.min.x + rect.width() * 0.08, rect.min.y + rect.height() * 0.30),
            Vec2::new(rect.width() * 0.84, rect.height() * 0.48),
        );
        ui.painter().rect_filled(body, CornerRadius::same(4), color);
    } else {
        let color = on_dark(category_color(p, ext, false), p.dark);
        let doc = Rect::from_min_size(
            Pos2::new(rect.min.x + rect.width() * 0.22, rect.min.y + rect.height() * 0.12),
            Vec2::new(rect.width() * 0.56, rect.height() * 0.72),
        );
        ui.painter().rect_filled(doc, CornerRadius::same(4), color);
        let label = if ext.is_empty() {
            "?".to_string()
        } else {
            ext.chars().take(4).collect::<String>().to_uppercase()
        };
        ui.painter().text(
            doc.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional((rect.height() * 0.20).clamp(8.0, 14.0)),
            Color32::WHITE,
        );
    }
}

// ---------------------------------------------------------------------------
// Controls
// ---------------------------------------------------------------------------

pub fn primary_button(ui: &mut Ui, p: &Palette, text: &str) -> Response {
    let btn = egui::Button::new(RichText::new(text).color(p.accent_text).strong())
        .fill(p.accent)
        .corner_radius(CornerRadius::same(7))
        .min_size(Vec2::new(84.0, 30.0));
    ui.add(btn)
}

pub fn ghost_button(ui: &mut Ui, p: &Palette, text: &str) -> Response {
    let btn = egui::Button::new(RichText::new(text).color(p.text))
        .fill(p.surface_alt)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(7))
        .min_size(Vec2::new(76.0, 30.0));
    ui.add(btn)
}

pub fn danger_button(ui: &mut Ui, p: &Palette, text: &str) -> Response {
    let btn = egui::Button::new(RichText::new(text).color(Color32::WHITE).strong())
        .fill(p.danger)
        .corner_radius(CornerRadius::same(7))
        .min_size(Vec2::new(76.0, 30.0));
    ui.add(btn)
}

/// Flat toolbar button: vector glyph above (or beside) a label.
pub fn tool_button(ui: &mut Ui, p: &Palette, icon: icons::Icon, label: &str, large: bool) -> Response {
    let size = if large {
        Vec2::new(68.0, 52.0)
    } else {
        Vec2::new(34.0, 30.0)
    };
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), p.hover);
    }
    let color = if hovered { p.accent } else { p.text_muted };
    let icon_size = if large { 20.0 } else { 16.0 };
    let icon_rect = if large {
        Rect::from_center_size(
            Pos2::new(rect.center().x, rect.min.y + 19.0),
            Vec2::splat(icon_size),
        )
    } else {
        Rect::from_center_size(rect.center(), Vec2::splat(icon_size))
    };
    icons::paint(ui, icon_rect, icon, color, p.bg, 1.5);
    if large {
        ui.painter().text(
            Pos2::new(rect.center().x, rect.max.y - 12.0),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(10.0),
            if hovered { p.text } else { p.text_muted },
        );
    }
    resp.on_hover_text(label)
}

/// Flat menu button in the top bar (no chunky button frame).
pub fn menu_button(
    ui: &mut Ui,
    p: &Palette,
    label: &str,
    add: impl FnOnce(&mut Ui),
) {
    ui.scope(|ui| {
        let v = &mut ui.style_mut().visuals.widgets;
        for w in [
            &mut v.inactive,
            &mut v.hovered,
            &mut v.active,
            &mut v.open,
        ] {
            w.weak_bg_fill = Color32::TRANSPARENT;
            w.bg_fill = Color32::TRANSPARENT;
            w.bg_stroke = Stroke::NONE;
            w.expansion = 0.0;
        }
        v.hovered.weak_bg_fill = p.hover;
        v.hovered.bg_fill = p.hover;
        v.active.weak_bg_fill = p.hover;
        v.active.bg_fill = p.hover;
        v.open.weak_bg_fill = p.hover;
        v.open.bg_fill = p.hover;
        ui.menu_button(
            RichText::new(label).size(13.0).color(p.text_muted),
            add,
        );
    });
}

/// Disclosure row: chevron plus a label, used for "More options" sections.
pub fn expand_button(ui: &mut Ui, p: &Palette, label: &str, expanded: bool) -> bool {
    let size = Vec2::new(text_width(ui, label, 12.5) + 26.0, 24.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), p.hover);
    }
    let caret = Rect::from_min_size(
        Pos2::new(rect.min.x + 4.0, rect.center().y - 7.0),
        Vec2::splat(14.0),
    );
    icons::paint(
        ui,
        caret,
        if expanded {
            icons::Icon::ChevronDown
        } else {
            icons::Icon::ChevronRight
        },
        if resp.hovered() { p.accent } else { p.text_muted },
        p.surface,
        1.3,
    );
    ui.painter().text(
        Pos2::new(rect.min.x + 22.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.5),
        if resp.hovered() { p.text } else { p.text_muted },
    );
    resp.clicked()
}

pub fn hline(ui: &mut Ui, p: &Palette) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0, p.border);
}

pub fn section_label(ui: &mut Ui, p: &Palette, text: &str) {
    ui.label(
        RichText::new(text.to_uppercase())
            .size(10.5)
            .color(p.text_faint)
            .strong(),
    );
}

pub fn kv_line(ui: &mut Ui, p: &Palette, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).size(11.5).color(p.text_faint));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(value).size(11.5).color(p.text));
        });
    });
}

// ---------------------------------------------------------------------------
// Dialog scaffolding
// ---------------------------------------------------------------------------

/// A dimmed, centred dialog with a custom header.
/// Returns `(close_requested, content_result)`.
pub fn dialog<R>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    p: &Palette,
    width: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> (bool, R) {
    // Dim the background and swallow interaction.
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::new((id, "dim")))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .interactable(true)
        .show(ctx, |ui| {
            ui.painter().rect_filled(
                screen,
                0,
                if p.dark {
                    Color32::from_black_alpha(150)
                } else {
                    Color32::from_black_alpha(70)
                },
            );
            ui.allocate_response(screen.size(), egui::Sense::click_and_drag());
        });

    let mut closed = false;
    let mut result: Option<R> = None;
    egui::Window::new(format!("sz_dlg_{id}"))
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .fixed_size(Vec2::new(width, 0.0))
        .frame(
            egui::Frame::new()
                .fill(p.surface)
                .stroke(Stroke::new(1.0_f32, p.border_strong))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(egui::Margin::same(0))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 14],
                    blur: 40,
                    spread: 0,
                    color: p.shadow,
                }),
        )
        .show(ctx, |ui| {
            ui.set_width(width);
            // Header
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.vertical(|ui| {
                    ui.add_space(11.0);
                    ui.label(RichText::new(title).size(14.5).strong().color(p.text));
                    ui.add_space(10.0);
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.add_space(9.0);
                        let (rect, resp) = ui
                            .allocate_exact_size(Vec2::new(26.0, 26.0), egui::Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(6),
                                p.hover,
                            );
                        }
                        icons::paint(
                            ui,
                            rect.shrink(6.0),
                            icons::Icon::Close,
                            if resp.hovered() { p.text } else { p.text_muted },
                            p.surface,
                            1.5,
                        );
                        if resp.clicked() {
                            closed = true;
                        }
                    });
                });
            });
            let width_avail = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width_avail, 1.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 0, p.border);

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.vertical(|ui| {
                    ui.set_width((width - 32.0).max(200.0));
                    result = Some(add(ui));
                });
            });
            ui.add_space(14.0);
        });

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        closed = true;
    }
    (closed, result.unwrap())
}

/// Footer row with right aligned buttons.
pub fn dialog_footer(ui: &mut Ui, p: &Palette, add: impl FnOnce(&mut Ui)) {
    ui.add_space(6.0);
    hline(ui, p);
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add);
    });
}

// ---------------------------------------------------------------------------
// Misc
// ---------------------------------------------------------------------------

pub fn density_gap(d: Density) -> f32 {
    match d {
        Density::Comfortable => 6.0,
        Density::Compact => 3.0,
    }
}

pub fn text_width(ui: &Ui, text: &str, size: f32) -> f32 {
    ui.painter()
        .layout_no_wrap(
            text.to_string(),
            FontId::proportional(size),
            Color32::WHITE,
        )
        .size()
        .x
}

/// Truncate a string with an ellipsis to roughly fit `width` pixels.
pub fn ellipsize(ui: &Ui, text: &str, size: f32, width: f32) -> String {
    if text_width(ui, text, size) <= width {
        return text.to_string();
    }
    let mut out = String::new();
    for ch in text.chars() {
        let mut candidate = out.clone();
        candidate.push(ch);
        candidate.push('…');
        if text_width(ui, &candidate, size) > width {
            break;
        }
        out.push(ch);
    }
    out.push('…');
    out
}

/// A thin progress bar painted without widget state.
pub fn paint_progress(ui: &Ui, rect: Rect, fraction: f32, p: &Palette) {
    ui.painter()
        .rect_filled(rect, CornerRadius::same(2), p.surface_sunken);
    let f = fraction.clamp(0.0, 1.0);
    if f > 0.0 {
        let w = (rect.width() * f).max(2.0);
        let bar = Rect::from_min_size(rect.min, Vec2::new(w, rect.height()));
        ui.painter()
            .rect_filled(bar, CornerRadius::same(2), p.accent);
    }
}

/// Centred hint text used by empty states.
pub fn empty_state(ui: &mut Ui, p: &Palette, title: &str, subtitle: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() * 0.28);
        // Simple layered box drawing.
        let (rect, _) = ui.allocate_exact_size(Vec2::new(84.0, 64.0), egui::Sense::hover());
        let layer1 = Rect::from_min_size(
            Pos2::new(rect.min.x + 8.0, rect.min.y + 6.0),
            Vec2::new(56.0, 40.0),
        );
        let layer2 = Rect::from_min_size(
            Pos2::new(rect.min.x + 16.0, rect.min.y + 14.0),
            Vec2::new(56.0, 40.0),
        );
        ui.painter()
            .rect_filled(layer1, CornerRadius::same(6), p.border);
        ui.painter()
            .rect_filled(layer2, CornerRadius::same(6), p.surface_alt);
        ui.painter().rect_stroke(
            layer2,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, p.border_strong),
            egui::StrokeKind::Inside,
        );
        ui.add_space(14.0);
        ui.label(RichText::new(title).size(15.0).strong().color(p.text));
        ui.add_space(4.0);
        ui.label(RichText::new(subtitle).size(12.0).color(p.text_muted));
    });
}
