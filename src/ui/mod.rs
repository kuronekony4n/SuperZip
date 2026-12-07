//! Shared UI helpers: colour tokens, glyphs, dialogs and small controls.

pub mod anim;
pub mod dialogs;
pub mod icons;
pub mod main;
pub mod markdown;
pub mod passman;
pub mod settings;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, RichText, Stroke, Ui, Vec2,
};

use crate::settings::Density;
use crate::tr;
use crate::theme::Palette;

// ---------------------------------------------------------------------------
// Writing direction
// ---------------------------------------------------------------------------
//
// Right-to-left languages mirror the window. egui lays rows out from the
// start of their parent's direction (`ui.horizontal` runs right to left in a
// right-aligned column), so panels and dialogs wrap their contents in
// [`dir_root`]; code that wants "the far end of the row" uses
// [`end_to_start`] instead of `Layout::right_to_left`. Text arrives already
// shaped and in visual order from `crate::i18n`.

/// Whether the interface is mirrored for a right-to-left language.
pub fn rtl() -> bool {
    crate::i18n::is_rtl()
}

/// A row that starts at the reading start (left, or right when mirrored).
pub fn start_to_end(align: egui::Align) -> egui::Layout {
    if rtl() {
        egui::Layout::right_to_left(align)
    } else {
        egui::Layout::left_to_right(align)
    }
}

/// A row packed against the reading end (right, or left when mirrored).
pub fn end_to_start(align: egui::Align) -> egui::Layout {
    if rtl() {
        egui::Layout::left_to_right(align)
    } else {
        egui::Layout::right_to_left(align)
    }
}

/// A column whose items line up on the reading start.
pub fn top_down_start() -> egui::Layout {
    egui::Layout::top_down(if rtl() { egui::Align::Max } else { egui::Align::Min })
}

/// Run `add` in a column aligned to the reading start, so rows inside it run
/// in the reading direction. A no-op for left-to-right languages.
pub fn dir_root<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    if rtl() {
        ui.with_layout(top_down_start(), add).inner
    } else {
        add(ui)
    }
}

/// x of a point `d` in from the reading start of `rect`.
pub fn x_start(rect: Rect, d: f32) -> f32 {
    if rtl() {
        rect.max.x - d
    } else {
        rect.min.x + d
    }
}

/// x of a point `d` in from the reading end of `rect`.
pub fn x_end(rect: Rect, d: f32) -> f32 {
    if rtl() {
        rect.min.x + d
    } else {
        rect.max.x - d
    }
}

/// Mirror a horizontal anchor (`LEFT_*` ↔ `RIGHT_*`) for right-to-left.
pub fn mirror_align(a: Align2) -> Align2 {
    if rtl() {
        a.flip_x()
    } else {
        a
    }
}

/// Mirror a rect horizontally inside `outer` for right-to-left.
pub fn mirror_rect(r: Rect, outer: Rect) -> Rect {
    if rtl() {
        Rect::from_x_y_ranges(outer.max.x - (r.max.x - outer.min.x)..=outer.max.x - (r.min.x - outer.min.x), r.y_range())
    } else {
        r
    }
}

/// A paragraph that wraps to the available width. Right-to-left text is
/// already in visual order, which egui would wrap from the wrong end, so it
/// is broken into lines here (see `crate::i18n::rtl::wrap`) and drawn
/// right-aligned.
pub fn para(ui: &mut Ui, text: &str, size: f32, color: Color32) -> Response {
    if rtl() && crate::i18n::rtl::has_rtl(text) {
        let max = ui.available_width().max(40.0);
        let lines = crate::i18n::rtl::wrap(text, max, |s| text_width(ui, s, size));
        ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
            ui.add(
                egui::Label::new(RichText::new(lines).size(size).color(color))
                    .halign(egui::Align::Max)
                    .wrap_mode(egui::TextWrapMode::Extend),
            )
        })
        .inner
    } else {
        ui.label(RichText::new(text).size(size).color(color))
    }
}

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

/// WCAG relative luminance of an sRGB colour.
pub fn luminance(c: Color32) -> f32 {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

/// WCAG contrast ratio between two colours (1.0 – 21.0).
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// White or near-black, whichever reads better on `bg`.
pub fn readable_on(bg: Color32) -> Color32 {
    let dark = Color32::from_rgb(17, 24, 39);
    if contrast(Color32::WHITE, bg) >= contrast(dark, bg) {
        Color32::WHITE
    } else {
        dark
    }
}

/// Keyboard focus indicator for custom-painted controls.
pub fn focus_ring(ui: &Ui, resp: &Response, rect: Rect) {
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.5),
            CornerRadius::same(8),
            Stroke::new(2.0_f32, ui.visuals().selection.stroke.color),
            egui::StrokeKind::Outside,
        );
    }
}

/// Darker edge for a glyph colour, so light fills keep a 3:1 outline on
/// light backgrounds (WCAG non-text contrast).
fn edge_of(c: Color32) -> Color32 {
    Color32::from_rgb(
        (c.r() as f32 * 0.62) as u8,
        (c.g() as f32 * 0.62) as u8,
        (c.b() as f32 * 0.62) as u8,
    )
}

/// Small folder silhouette (tree, chips): solid colour, no inner glyph.
pub fn paint_folder(ui: &Ui, rect: Rect, p: &Palette) {
    let color = on_dark(category_color(p, "", true), p.dark);
    let w = rect.width();
    let h = rect.height();
    let tab = Rect::from_min_max(
        Pos2::new(rect.min.x + w * 0.04, rect.min.y + h * 0.14),
        Pos2::new(rect.min.x + w * 0.46, rect.min.y + h * 0.40),
    );
    let body = Rect::from_min_max(
        Pos2::new(rect.min.x + w * 0.04, rect.min.y + h * 0.28),
        Pos2::new(rect.max.x - w * 0.04, rect.max.y - h * 0.12),
    );
    let r = CornerRadius::same((w * 0.14).clamp(1.0, 4.0) as u8);
    ui.painter().rect_filled(tab, r, color);
    ui.painter().rect_filled(body, r, color);
    if !p.dark {
        let edge = Stroke::new(1.0_f32, edge_of(color));
        ui.painter().rect_stroke(body, r, edge, egui::StrokeKind::Inside);
    }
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
    if is_dir {
        paint_folder(ui, rect, p);
        return;
    }
    let color = on_dark(category_color(p, ext, is_dir), p.dark);
    let r = CornerRadius::same((rect.width() * 0.26).clamp(3.0, 8.0) as u8);
    ui.painter().rect_filled(rect, r, color);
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
        readable_on(color),
    );
}

/// Larger folder/file glyph for grid views. Returns the bottom edge of
/// what was drawn, so captions can sit right under it.
pub fn paint_grid_glyph(ui: &Ui, rect: Rect, ext: &str, is_dir: bool, p: &Palette) -> f32 {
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
        if !p.dark {
            ui.painter().rect_stroke(body, CornerRadius::same(4), Stroke::new(1.0_f32, edge_of(color)), egui::StrokeKind::Inside);
        }
        body.max.y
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
            readable_on(color),
        );
        doc.max.y
    }
}

// ---------------------------------------------------------------------------
// Controls
// ---------------------------------------------------------------------------

/// Custom-painted push button with an animated hover/press state.
#[allow(clippy::too_many_arguments)]
fn painted_button(
    ui: &mut Ui,
    text: &str,
    min: Vec2,
    base: Color32,
    hover: Color32,
    fg: Color32,
    stroke: Option<(Color32, Color32)>,
    glow: Option<Color32>,
) -> Response {
    let galley = egui::WidgetText::from(RichText::new(text).color(fg)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    let pad = ui.spacing().button_padding;
    let size = (galley.size() + pad * 2.0).max(min);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), text)
    });
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let enabled = ui.is_enabled();
    let t = anim::hover_t(ui.ctx(), resp.id.with("hov"), resp.hovered() && enabled);
    let pressed = resp.is_pointer_button_down_on();
    let rect = if pressed { rect.shrink(1.0) } else { rect };
    let radius = CornerRadius::same(7);
    if !enabled {
        // Disabled: flat, low-contrast, no glow — clearly not clickable.
        let p_fill = ui.visuals().widgets.noninteractive.weak_bg_fill;
        let edge = ui.visuals().widgets.noninteractive.bg_stroke.color;
        let faint = ui.visuals().weak_text_color();
        ui.painter().rect_filled(rect, radius, p_fill);
        ui.painter()
            .rect_stroke(rect, radius, Stroke::new(1.0_f32, edge), egui::StrokeKind::Inside);
        let g = egui::WidgetText::from(RichText::new(text).color(faint)).into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Button,
        );
        ui.painter().galley(rect.center() - g.size() * 0.5, g, faint);
        return resp;
    }
    if let Some(g) = glow {
        if t > 0.01 {
            let shadow = egui::epaint::Shadow {
                offset: [0, 2],
                blur: 14,
                spread: 0,
                color: anim::with_alpha(g, t),
            };
            ui.painter().add(shadow.as_shape(rect, radius));
        }
    }
    ui.painter()
        .rect_filled(rect, radius, anim::lerp_color(base, hover, t));
    if let Some((s0, s1)) = stroke {
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(1.0_f32, anim::lerp_color(s0, s1, t)),
            egui::StrokeKind::Inside,
        );
    }
    ui.painter().galley(
        rect.center() - galley.size() * 0.5,
        galley,
        fg,
    );
    focus_ring(ui, &resp, rect);
    resp
}

pub fn primary_button(ui: &mut Ui, p: &Palette, text: &str) -> Response {
    painted_button(
        ui,
        text,
        Vec2::new(88.0, FIELD_H),
        p.accent,
        p.accent_hover,
        p.accent_text,
        None,
        Some(p.accent_soft),
    )
}

pub fn ghost_button(ui: &mut Ui, p: &Palette, text: &str) -> Response {
    painted_button(
        ui,
        text,
        Vec2::new(76.0, FIELD_H),
        p.surface,
        p.hover,
        p.text,
        Some((p.border, p.border_strong)),
        None,
    )
}

pub fn danger_button(ui: &mut Ui, p: &Palette, text: &str) -> Response {
    let hover = anim::lerp_color(p.danger, Color32::WHITE, if p.dark { 0.12 } else { 0.0 });
    let hover = if p.dark {
        hover
    } else {
        anim::lerp_color(p.danger, Color32::BLACK, 0.12)
    };
    painted_button(
        ui,
        text,
        Vec2::new(88.0, FIELD_H),
        p.danger,
        hover,
        readable_on(p.danger),
        None,
        Some(anim::with_alpha(p.danger, 0.35)),
    )
}

/// Rounded hover backdrop that fades in and out with the pointer.
pub fn hover_fill(ui: &Ui, rect: Rect, id: egui::Id, hovered: bool, radius: u8, color: Color32) -> f32 {
    let t = anim::hover_t(ui.ctx(), id, hovered);
    if t > 0.0 {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(radius), anim::with_alpha(color, t));
    }
    t
}

/// Flat toolbar button: vector glyph above (or beside) a label.
pub fn tool_button(ui: &mut Ui, p: &Palette, icon: icons::Icon, label: &str, large: bool) -> Response {
    let size = if large {
        Vec2::new(68.0, 52.0)
    } else {
        Vec2::new(34.0, 30.0)
    };
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    let t = hover_fill(ui, rect, resp.id.with("hov"), resp.hovered(), 8, p.hover);
    let color = anim::lerp_color(p.text_muted, p.accent, t);
    let pt = anim::hover_t_with(ui.ctx(), resp.id.with("press"), resp.is_pointer_button_down_on(), 0.08);
    let press = 1.0 - 0.14 * pt;
    let icon_size = if large { 20.0 } else { 16.0 } * press;
    // The glyph floats up a touch on hover.
    let lift = anim::slide(1.5) * t;
    let icon_rect = if large {
        Rect::from_center_size(
            Pos2::new(rect.center().x, rect.min.y + 19.0 - lift),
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
            anim::lerp_color(p.text_muted, p.text, t),
        );
    }
    focus_ring(ui, &resp, rect);
    resp.on_hover_text(label)
}

/// Toolbar dropdown trigger: icon, label and a chevron that flips while the
/// attached popup is open.
pub fn dropdown_button(ui: &mut Ui, p: &Palette, icon: icons::Icon, label: &str, id: &str) -> Response {
    let w = 16.0 + 6.0 + text_width(ui, label, 12.5) + 6.0 + 10.0 + 20.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), egui::Sense::click());
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    let t = hover_fill(ui, rect, resp.id.with("hov"), resp.hovered() || open, 8, p.hover);
    let ot = anim::hover_t_with(ui.ctx(), resp.id.with(id).with("open"), open, anim::NORMAL);
    let press = if resp.is_pointer_button_down_on() { 0.92 } else { 1.0 };
    let c = anim::lerp_color(p.text_muted, p.text, t);
    let icon_rect = Rect::from_center_size(Pos2::new(rect.min.x + 18.0, rect.center().y), Vec2::splat(16.0 * press));
    icons::paint(ui, icon_rect, icon, anim::lerp_color(c, p.accent, t), p.bg, 1.4);
    ui.painter().text(Pos2::new(rect.min.x + 32.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(12.5), c);
    icons::paint_rotated(
        ui.painter(),
        Rect::from_center_size(Pos2::new(rect.max.x - 13.0, rect.center().y + 1.0), Vec2::splat(10.0)),
        icons::Icon::ChevronDown,
        anim::with_alpha(c, 0.8),
        ot * std::f32::consts::PI,
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, label));
    focus_ring(ui, &resp, rect);
    resp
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
            RichText::new(crate::i18n::t(label)).size(13.0).color(p.text_muted),
            |ui| {
                menu_enter(ui);
                add(ui);
            },
        );
    });
}

// ---------------------------------------------------------------------------
// Menus
// ---------------------------------------------------------------------------

/// What sits in the left-hand mark column of a menu row.
#[derive(Clone, Copy, PartialEq)]
pub enum MenuMark {
    None,
    Check(bool),
    Radio(bool),
}

/// Icon shown next to a menu label, picked from the label text so every
/// menu gets consistent icons without repeating them at each call site.
pub fn menu_icon_for(label: &str) -> Option<icons::Icon> {
    use icons::Icon::*;
    let l = label.trim_end_matches('…').trim_end_matches("...").to_lowercase();
    let pick = |words: &[&str]| words.iter().any(|w| l.starts_with(w));
    Some(if pick(&["open folder", "open containing", "show in", "open output"]) {
        Folder
    } else if pick(&["open archive", "open"]) && !l.contains("with") {
        Open
    } else if pick(&["extract"]) {
        Extract
    } else if pick(&["new"]) {
        New
    } else if pick(&["add"]) {
        Add
    } else if pick(&["delete", "remove"]) {
        Delete
    } else if pick(&["rename"]) {
        Rename
    } else if pick(&["test"]) {
        Test
    } else if pick(&["find", "search"]) {
        Search
    } else if pick(&["select", "invert"]) {
        SelectAll
    } else if pick(&["copy"]) {
        Copy
    } else if pick(&["cut"]) {
        Cut
    } else if pick(&["paste"]) {
        Paste
    } else if pick(&["refresh", "reload"]) {
        Refresh
    } else if pick(&["settings", "options", "preferences"]) {
        Gear
    } else if pick(&["exit", "quit"]) {
        Exit
    } else if pick(&["close archive", "close window", "close tab"]) {
        Close
    } else if pick(&["about"]) {
        Info
    } else if pick(&["help", "keyboard", "shortcuts"]) {
        Help
    } else if pick(&["password", "manage passwords", "encrypt"]) {
        Key
    } else if pick(&["comment", "archive comment"]) {
        Comment
    } else if pick(&["repair", "recover"]) {
        Wrench
    } else if pick(&["sfx", "convert", "split", "self-extract", "create sfx"]) {
        Archive
    } else if pick(&["properties", "info"]) {
        Info
    } else if pick(&["preview pane"]) {
        PreviewPane
    } else if pick(&["treeview", "folder tree", "navigation"]) {
        DetailsPane
    } else if pick(&["status bar"]) {
        Rows
    } else if pick(&["toolbar"]) {
        View
    } else if pick(&["columns", "file list"]) {
        Columns
    } else if pick(&["sort"]) {
        Sort
    } else if pick(&["theme", "dark", "light"]) {
        Moon
    } else if pick(&["accent", "colour", "color"]) {
        Palette
    } else if pick(&["language"]) {
        Globe
    } else if pick(&["scan", "virus", "check malware", "antimalware"]) {
        Shield
    } else if pick(&["export", "import"]) {
        Save
    } else if pick(&["code page", "encoding"]) {
        Globe
    } else if pick(&["recent", "history", "clear history"]) {
        History
    } else if pick(&["view", "preview", "play"]) {
        View
    } else if pick(&["save"]) {
        Save
    } else {
        return None;
    })
}

/// Explorer-style menu row: mark column (check / bullet), icon, label and a
/// right-aligned shortcut. `label` may carry the shortcut after a tab
/// ("Open…\tCtrl+O"). Colours follow the current visuals, so it works in
/// any menu without passing the palette around.
pub fn menu_row(
    ui: &mut Ui,
    icon: Option<icons::Icon>,
    label: &str,
    mark: MenuMark,
    enabled: bool,
) -> Response {
    menu_row_impl(ui, icon, label, mark, enabled, false)
}

/// Narrowest a menu gets, and where its width comes from: every row reports
/// what it needs, and all rows draw at the widest need seen last frame. The
/// popup therefore hugs its content instead of growing to its max width.
const MENU_MIN_WIDTH: f32 = 160.0;

fn menu_width(ui: &Ui, needed: f32) -> f32 {
    let id = ui.id().with("menu_width");
    let frame = ui.ctx().cumulative_frame_nr();
    ui.ctx().data_mut(|d| {
        // (frame, widest this frame, widest last frame)
        let e = d.get_temp_mut_or_insert_with(id, || (frame, 0.0f32, 0.0f32));
        if e.0 != frame {
            e.2 = e.1;
            e.1 = 0.0;
            e.0 = frame;
        }
        e.1 = e.1.max(needed);
        needed.max(e.2).max(MENU_MIN_WIDTH)
    })
}

fn menu_row_impl(
    ui: &mut Ui,
    icon: Option<icons::Icon>,
    label: &str,
    mark: MenuMark,
    enabled: bool,
    submenu: bool,
) -> Response {
    let (text, shortcut) = match label.split_once('\t') {
        Some((t, s)) => (t, s),
        None => (label, ""),
    };
    // The icon is picked from the English text, then the label is translated.
    let icon = icon.or_else(|| menu_icon_for(text));
    let text = crate::i18n::t(text);
    let rtl = crate::i18n::is_rtl();
    let v = ui.visuals().clone();
    let text_col = v.override_text_color.unwrap_or(v.widgets.inactive.fg_stroke.color);
    let muted = v.widgets.noninteractive.fg_stroke.color;
    let accent = v.selection.stroke.color;
    let hover_col = v.widgets.hovered.weak_bg_fill;
    let font = FontId::proportional(13.0);
    let label_w = text_width(ui, text, 13.0);
    let short_w = if shortcut.is_empty() { 0.0 } else { text_width(ui, shortcut, 12.0) + 28.0 };
    let arrow_w = if submenu { 22.0 } else { 0.0 };
    let needed = 56.0 + label_w + short_w + arrow_w + 14.0;
    let width = menu_width(ui, needed);
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 30.0), sense);
    // Right-to-left menus mirror: mark and icon on the right, shortcut and
    // submenu arrow on the left. `x(d)` is `d` points in from the start edge.
    let x = |d: f32| if rtl { rect.max.x - d } else { rect.min.x + d };
    let (start_align, end_align) = if rtl {
        (Align2::RIGHT_CENTER, Align2::LEFT_CENTER)
    } else {
        (Align2::LEFT_CENTER, Align2::RIGHT_CENTER)
    };
    let hovered = enabled && resp.hovered();
    let t = anim::hover_t(ui.ctx(), resp.id.with("hov"), hovered);
    let pill = rect.shrink2(Vec2::new(0.0, 1.0));
    if t > 0.0 {
        ui.painter().rect_filled(pill, CornerRadius::same(6), anim::with_alpha(hover_col, t));
        // Accent tick on the left edge grows in with the hover.
        let h = (pill.height() - 14.0) * t;
        ui.painter().rect_filled(
            Rect::from_center_size(Pos2::new(x(2.0), pill.center().y), Vec2::new(3.0, h.max(0.0))),
            CornerRadius::same(2),
            anim::with_alpha(accent, t),
        );
    }
    let alpha = if enabled { 1.0 } else { 0.4 };
    let fg = anim::with_alpha(text_col, alpha);
    // Mark column.
    let mark_c = Pos2::new(x(14.0), rect.center().y);
    match mark {
        MenuMark::Check(on) | MenuMark::Radio(on) => {
            let mt = anim::hover_t_with(ui.ctx(), resp.id.with("mark"), on, anim::NORMAL);
            if mt > 0.0 {
                if matches!(mark, MenuMark::Radio(_)) {
                    ui.painter().circle_filled(mark_c, 3.2 * mt, anim::with_alpha(accent, alpha * mt));
                } else {
                    icons::paint(
                        ui,
                        Rect::from_center_size(mark_c, Vec2::splat(12.0 * (0.6 + 0.4 * mt))),
                        icons::Icon::Check,
                        anim::with_alpha(accent, alpha * mt),
                        Color32::TRANSPARENT,
                        1.4,
                    );
                }
            }
        }
        MenuMark::None => {}
    }
    // Icon column.
    if let Some(icon) = icon {
        let lift = anim::slide(1.0) * t;
        icons::paint(
            ui,
            Rect::from_center_size(Pos2::new(x(36.0 + lift), rect.center().y), Vec2::splat(16.0)),
            icon,
            anim::with_alpha(anim::lerp_color(muted, accent, t), alpha),
            Color32::TRANSPARENT,
            1.4,
        );
    }
    ui.painter().text(Pos2::new(x(56.0), rect.center().y), start_align, text, font, fg);
    if submenu {
        let chevron = if rtl { icons::Icon::ChevronLeft } else { icons::Icon::ChevronRight };
        icons::paint(
            ui,
            Rect::from_center_size(Pos2::new(x(width - 14.0 + anim::slide(1.5) * t), rect.center().y), Vec2::splat(10.0)),
            chevron,
            anim::with_alpha(muted, alpha),
            Color32::TRANSPARENT,
            1.3,
        );
    }
    if !shortcut.is_empty() {
        ui.painter().text(
            Pos2::new(x(width - 10.0 - arrow_w), rect.center().y),
            end_align,
            shortcut,
            FontId::proportional(12.0),
            anim::with_alpha(muted, alpha * 0.85),
        );
    }
    let text_owned = text.to_owned();
    resp.widget_info(|| match mark {
        MenuMark::Check(on) => egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, on, &text_owned),
        MenuMark::Radio(on) => egui::WidgetInfo::selected(egui::WidgetType::RadioButton, enabled, on, &text_owned),
        MenuMark::None => egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, &text_owned),
    });
    resp
}

/// Plain menu command.
pub fn mi(ui: &mut Ui, label: impl AsRef<str>) -> Response {
    menu_row(ui, None, label.as_ref(), MenuMark::None, true)
}

/// Menu command that may be disabled.
pub fn mi_enabled(ui: &mut Ui, enabled: bool, label: impl AsRef<str>) -> Response {
    menu_row(ui, None, label.as_ref(), MenuMark::None, enabled)
}

/// Menu toggle; flips `value` and reports `changed()` like a checkbox.
pub fn mi_check(ui: &mut Ui, value: &mut bool, label: impl AsRef<str>) -> Response {
    let mut resp = menu_row(ui, None, label.as_ref(), MenuMark::Check(*value), true);
    if resp.clicked() {
        *value = !*value;
        resp.mark_changed();
    }
    resp
}

/// Menu choice among several (bullet when selected).
pub fn mi_radio(ui: &mut Ui, selected: bool, label: impl AsRef<str>) -> Response {
    menu_row(ui, None, label.as_ref(), MenuMark::Radio(selected), true)
}

/// Thin divider between menu groups.
pub fn menu_sep(ui: &mut Ui) {
    let col = ui.visuals().widgets.noninteractive.bg_stroke.color;
    let w = menu_width(ui, 0.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 9.0), egui::Sense::hover());
    ui.painter().rect_filled(
        Rect::from_center_size(rect.center(), Vec2::new(rect.width() - 12.0, 1.0)),
        0,
        col,
    );
}

/// Submenu entry styled like the other rows (icon, label, chevron). The
/// content closure should start with [`menu_enter`].
pub fn submenu<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let resp = menu_row_impl(ui, None, label, MenuMark::None, true, true);
    egui::containers::menu::SubMenu::new().show(ui, &resp, add).map(|r| r.inner)
}

/// Fade a freshly opened popup/menu in and settle it a few pixels into
/// place. Call first thing inside the menu closure.
pub fn menu_enter(ui: &mut Ui) {
    let t = anim::appear_t(ui.ctx(), ui.id().with("menu_in"), anim::FAST);
    ui.set_opacity(t);
    if t < 1.0 {
        ui.add_space(-anim::slide(4.0) * (1.0 - t));
    }
    ui.spacing_mut().item_spacing.y = 0.0;
}

/// Checkbox with an animated fill and a check mark that pops in. Same
/// contract as `ui.checkbox` (toggles `value`, `changed()` on click).
pub fn check(ui: &mut Ui, value: &mut bool, text: impl Into<egui::WidgetText>) -> Response {
    let v = ui.visuals().clone();
    let accent = v.selection.stroke.color;
    let border = v.widgets.inactive.bg_stroke.color;
    let hover_col = v.widgets.hovered.weak_bg_fill;
    let text_col = v.override_text_color.unwrap_or(v.widgets.inactive.fg_stroke.color);
    let box_size = 18.0;
    let gap = 8.0;
    let wrap_w = (ui.available_width() - box_size - gap).max(40.0);
    let galley = text.into().into_galley(ui, Some(egui::TextWrapMode::Wrap), wrap_w, egui::TextStyle::Button);
    let size = Vec2::new(box_size + gap + galley.size().x, galley.size().y.max(box_size) + 4.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if resp.clicked() {
        *value = !*value;
        resp.mark_changed();
    }
    let on = *value;
    let ht = anim::hover_t(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let ct = anim::hover_t_with(ui.ctx(), resp.id.with("on"), on, anim::NORMAL);
    let pt = anim::hover_t_with(ui.ctx(), resp.id.with("press"), resp.is_pointer_button_down_on(), 0.08);
    let bx = Rect::from_center_size(
        Pos2::new(rect.min.x + box_size * 0.5, rect.center().y),
        Vec2::splat(box_size * (1.0 - 0.1 * pt)),
    );
    let radius = CornerRadius::same(5);
    if ht > 0.0 {
        ui.painter().rect_filled(bx.expand(4.0 * ht), CornerRadius::same(7), anim::with_alpha(hover_col, ht));
    }
    ui.painter().rect_filled(bx, radius, anim::with_alpha(accent, ct));
    ui.painter().rect_stroke(
        bx,
        radius,
        Stroke::new(1.2_f32, anim::lerp_color(anim::lerp_color(border, accent, ht * 0.6), accent, ct)),
        egui::StrokeKind::Inside,
    );
    if ct > 0.01 {
        icons::paint(
            ui,
            Rect::from_center_size(bx.center(), Vec2::splat(13.0 * (0.5 + 0.5 * ct))),
            icons::Icon::Check,
            anim::with_alpha(readable_on(accent), ct),
            Color32::TRANSPARENT,
            1.8,
        );
    }
    let text_pos = Pos2::new(bx.max.x + gap, rect.center().y - galley.size().y * 0.5);
    ui.painter().galley(text_pos, galley.clone(), text_col);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), on, galley.text()));
    focus_ring(ui, &resp, bx.expand(2.0));
    resp
}

/// Disclosure row: chevron plus a label, used for "More options" sections.
pub fn expand_button(ui: &mut Ui, p: &Palette, label: &str, expanded: bool) -> bool {
    let size = Vec2::new(text_width(ui, label, 12.5) + 26.0, 24.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let t = hover_fill(ui, rect, resp.id.with("hov"), resp.hovered(), 6, p.hover);
    let caret = Rect::from_min_size(
        Pos2::new(rect.min.x + 4.0, rect.center().y - 7.0),
        Vec2::splat(14.0),
    );
    // Crossfade the two chevrons as the section opens.
    let open_t = anim::hover_t_with(ui.ctx(), resp.id.with("open"), expanded, anim::NORMAL);
    let caret_color = anim::lerp_color(p.text_muted, p.accent, t);
    if open_t < 1.0 {
        icons::paint(ui, caret, icons::Icon::ChevronRight, anim::with_alpha(caret_color, 1.0 - open_t), p.surface, 1.3);
    }
    if open_t > 0.0 {
        icons::paint(ui, caret, icons::Icon::ChevronDown, anim::with_alpha(caret_color, open_t), p.surface, 1.3);
    }
    ui.painter().text(
        Pos2::new(rect.min.x + 22.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.5),
        anim::lerp_color(p.text_muted, p.text, t),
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
        ui.with_layout(crate::ui::end_to_start(egui::Align::Center), |ui| {
            ui.label(RichText::new(value).size(11.5).color(p.text));
        });
    });
}

// ---------------------------------------------------------------------------
// Dialog scaffolding
// ---------------------------------------------------------------------------

/// Horizontal padding inside dialogs (header, body and footer line up on it).
pub const DLG_PAD: f32 = 20.0;
/// Height of single-line inputs and the buttons placed next to them.
pub const FIELD_H: f32 = 32.0;

/// Colour family for header icons and notices.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Tone {
    #[default]
    Accent,
    Danger,
    Warning,
    Success,
}

pub fn tone_color(p: &Palette, tone: Tone) -> Color32 {
    match tone {
        Tone::Accent => p.accent,
        Tone::Danger => p.danger,
        Tone::Warning => p.warning,
        Tone::Success => p.success,
    }
}

/// Optional header decoration for [`dialog_with`].
#[derive(Clone, Copy, Default)]
pub struct DialogHead<'a> {
    pub icon: Option<icons::Icon>,
    pub subtitle: Option<&'a str>,
    pub tone: Tone,
    /// Hide the close button and ignore Esc (progress windows).
    pub no_close: bool,
    /// Dim the background without blocking clicks on it.
    pub pass_through: bool,
}

impl<'a> DialogHead<'a> {
    pub fn icon(icon: icons::Icon) -> Self {
        Self { icon: Some(icon), ..Self::default() }
    }
    pub fn subtitle(mut self, s: &'a str) -> Self {
        self.subtitle = Some(s);
        self
    }
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }
    pub fn no_close(mut self) -> Self {
        self.no_close = true;
        self
    }
    pub fn pass_through(mut self) -> Self {
        self.pass_through = true;
        self
    }
}

/// Which dialog was drawn last (= on top) in the previous frame, so only
/// that one reacts to Esc / Enter when dialogs are stacked.
#[derive(Clone, Default)]
struct DialogStack {
    frame: u64,
    cur: Option<egui::Id>,
    prev: Option<egui::Id>,
}

fn claim_top(ctx: &egui::Context, id: egui::Id) -> bool {
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| {
        let s = d.get_temp_mut_or_default::<DialogStack>(egui::Id::new("sz_dlg_stack"));
        if s.frame != frame {
            s.prev = s.cur.take();
            s.frame = frame;
        }
        s.cur = Some(id);
        s.prev.is_none_or(|p| p == id)
    })
}

const ENTER_KEY: &str = "sz_dlg_enter";
/// Where a pinned footer goes while the dialog body scrolls.
const PIN_KEY: &str = "sz_dlg_pin";
const TEXT_FOCUS_KEY: &str = "sz_text_focus";

/// Remember which kind of text field has keyboard focus, so Enter only
/// triggers the primary action from single-line fields.
fn note_text_focus(ui: &Ui, resp: &Response, multiline: bool) {
    if resp.has_focus() || resp.lost_focus() {
        let frame = ui.ctx().cumulative_frame_nr();
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new(TEXT_FOCUS_KEY), (frame, multiline)));
    }
}

fn enter_allowed(ctx: &egui::Context) -> bool {
    if !ctx.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.is_none()) {
        return false;
    }
    let frame = ctx.cumulative_frame_nr();
    let text = ctx.data(|d| d.get_temp::<(u64, bool)>(egui::Id::new(TEXT_FOCUS_KEY)));
    let in_single_line = matches!(text, Some((f, false)) if f + 1 >= frame);
    let in_multi_line = matches!(text, Some((f, true)) if f + 1 >= frame);
    let focused = ctx.memory(|m| m.focused());
    // A focused button / checkbox handles Enter itself.
    !in_multi_line && (focused.is_none() || in_single_line)
}

/// A dimmed, centred dialog with a title header.
/// Returns `(close_requested, content_result)`.
pub fn dialog<R>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    p: &Palette,
    width: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> (bool, R) {
    dialog_with(ctx, id, title, DialogHead::default(), p, width, add)
}

/// [`dialog`] with an icon and/or subtitle in the header.
///
/// Layout: header (icon, title, subtitle, close button), body padded by
/// [`DLG_PAD`], and — when the body ends with [`dialog_footer`] — a tinted
/// footer band that runs to the card's edges. Height always fits the
/// content. Esc closes the top-most dialog; Enter runs its
/// [`primary_action`].
pub fn dialog_with<R>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    head: DialogHead,
    p: &Palette,
    width: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> (bool, R) {
    let win_id = egui::Id::new(("sz_dlg", id));
    let top = claim_top(ctx, win_id);
    // Entrance: the backdrop fades while the card rises into place.
    let appear = anim::appear_t(ctx, egui::Id::new((id, "appear")), anim::NORMAL);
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
                anim::with_alpha(
                    if p.dark {
                        Color32::from_black_alpha(150)
                    } else {
                        Color32::from_black_alpha(80)
                    },
                    appear,
                ),
            );
            if !head.pass_through {
                ui.allocate_response(screen.size(), egui::Sense::click_and_drag());
            }
        });

    let enter = top && enter_allowed(ctx);
    let mut closed = false;
    let mut result: Option<R> = None;
    let width = width.min(screen.width() - 32.0).max(280.0);
    // Centre on the size measured last frame. (egui's anchor uses a stale
    // size while the content changes height, leaving the card off-centre.)
    let size_id = win_id.with("card_size");
    let size: Vec2 = ctx
        .data(|d| d.get_temp(size_id))
        .unwrap_or(Vec2::new(width, 240.0));
    let pos = Pos2::new(
        screen.center().x - size.x * 0.5,
        (screen.center().y - size.y * 0.5).max(screen.min.y + 8.0)
            + anim::slide(12.0) * (1.0 - appear),
    );
    let shown = egui::Window::new(format!("sz_dlg_{id}"))
        .id(win_id)
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .default_width(width)
        .frame(
            egui::Frame::new()
                .fill(p.surface)
                .stroke(Stroke::new(1.0_f32, p.border_strong))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(egui::Margin::same(0))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 16],
                    blur: 48,
                    spread: 0,
                    color: p.shadow,
                }),
        )
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 8.0;
            // Check boxes: square-ish corners (so they never read as radio
            // buttons) and a 3:1 outline against the card.
            {
                let v = &mut ui.style_mut().visuals.widgets;
                for w in [&mut v.inactive, &mut v.hovered, &mut v.active] {
                    w.corner_radius = CornerRadius::same(4);
                }
                v.inactive.bg_stroke = Stroke::new(1.0_f32, p.text_faint);
                v.inactive.bg_fill = if p.dark { p.surface_sunken } else { p.surface };
                v.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent);
            }
            // Thin overlay scroll bars: a faint pill that firms up on hover
            // (egui's solid bar paints a full-strength text-colour slab).
            {
                let sc = &mut ui.style_mut().spacing.scroll;
                *sc = egui::style::ScrollStyle::floating();
                sc.bar_width = 8.0;
                sc.floating_width = 4.0;
                sc.bar_inner_margin = 2.0;
                sc.bar_outer_margin = 2.0;
                sc.handle_min_length = 24.0;
                sc.foreground_color = true;
                sc.dormant_background_opacity = 0.0;
                sc.active_background_opacity = 0.0;
                sc.interact_background_opacity = 0.0;
                sc.dormant_handle_opacity = 0.22;
                sc.active_handle_opacity = 0.35;
                sc.interact_handle_opacity = 0.55;
            }
            if dialog_header(ui, p, title, &head, width) {
                closed = true;
            }
            ctx.data_mut(|d| d.insert_temp(egui::Id::new(ENTER_KEY), enter));
            // Taller than the window? Scroll the body and pin the footer
            // to the bottom of the card. Only then: a ScrollArea is capped
            // at the window's previous height, which would otherwise stop
            // the dialog from growing to fit its content.
            let header_h = if head.subtitle.is_some() { 66.0 } else { 54.0 };
            let max_body = (screen.height() - 64.0 - header_h).max(160.0);
            let measured_id = win_id.with("body_h");
            let footer_id = win_id.with("footer_h");
            let last_h: f32 = ctx.data(|d| d.get_temp(measured_id)).unwrap_or(0.0);
            let footer_h: f32 = ctx.data(|d| d.get_temp(footer_id)).unwrap_or(64.0);
            let scroll = last_h > max_body;
            let body = |ui: &mut Ui| {
                let r = egui::Frame::new()
                    .inner_margin(egui::Margin {
                        left: DLG_PAD as i8,
                        right: DLG_PAD as i8,
                        top: 2,
                        bottom: if scroll { 12 } else { 16 },
                    })
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        dir_root(ui, add)
                    });
                // Full height including the footer, whether pinned or not.
                let h = r.response.rect.height() + if scroll { footer_h } else { 0.0 };
                ctx.data_mut(|d| d.insert_temp(measured_id, h));
                r.inner
            };
            result = Some(if scroll {
                let scroll_h = (max_body - footer_h).max(80.0);
                let top_y = ui.cursor().min.y;
                let x = ui.max_rect().x_range();
                let pin = Rect::from_x_y_ranges(x, top_y + scroll_h..=top_y + scroll_h + footer_h);
                ctx.data_mut(|d| d.insert_temp(egui::Id::new(PIN_KEY), Some((pin, footer_id))));
                let r = egui::ScrollArea::vertical()
                    .id_salt("dlg_body")
                    .max_height(scroll_h)
                    .min_scrolled_height(scroll_h)
                    .auto_shrink([false, false])
                    .show(ui, body)
                    .inner;
                ctx.data_mut(|d| d.insert_temp::<Option<(Rect, egui::Id)>>(egui::Id::new(PIN_KEY), None));
                ui.allocate_exact_size(Vec2::new(width, footer_h), egui::Sense::hover());
                r
            } else {
                body(ui)
            });
            ctx.data_mut(|d| d.insert_temp(egui::Id::new(ENTER_KEY), false));
        });
    if let Some(r) = shown {
        let new_size = r.response.rect.size();
        if (new_size - size).length() > 0.5 {
            ctx.data_mut(|d| d.insert_temp(size_id, new_size));
            ctx.request_repaint();
        }
    }

    if top
        && !head.no_close
        && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        && !egui::Popup::is_any_open(ctx)
    {
        closed = true;
    }
    (closed, result.unwrap())
}

/// Header row: optional icon tile, title (+ subtitle) and a close button.
/// Returns `true` when the close button was clicked.
fn dialog_header(ui: &mut Ui, p: &Palette, title: &str, head: &DialogHead, width: f32) -> bool {
    let height = if head.subtitle.is_some() { 66.0 } else { 54.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
    // Laid out left to right, then mirrored for right-to-left languages.
    let mx = |x: f32| if rtl() { rect.max.x - (x - rect.min.x) } else { x };
    let start = mirror_align(Align2::LEFT_CENTER);
    let mut x = rect.min.x + DLG_PAD;
    let cy = rect.center().y + 2.0;
    if let Some(icon) = head.icon {
        let tint = tone_color(p, head.tone);
        let tile = mirror_rect(Rect::from_min_size(Pos2::new(x, cy - 17.0), Vec2::splat(34.0)), rect);
        ui.painter().rect_filled(
            tile,
            CornerRadius::same(9),
            anim::with_alpha(tint, if p.dark { 0.16 } else { 0.10 }),
        );
        icons::paint(ui, tile.shrink(8.0), icon, tint, p.surface, 1.6);
        x = rect.min.x + DLG_PAD + 34.0 + 12.0;
    }
    let close_ltr = Rect::from_center_size(
        Pos2::new(rect.max.x - 28.0, rect.min.y + 27.0),
        Vec2::splat(28.0),
    );
    let text_w = if head.no_close { rect.max.x - DLG_PAD - x } else { close_ltr.min.x - 8.0 - x };
    let close = mirror_rect(close_ltr, rect);
    let title_y = if head.subtitle.is_some() { cy - 9.0 } else { cy };
    let shown = ellipsize(ui, title, 15.0, text_w);
    // egui ships one weight; overdraw by half a pixel for a semibold title.
    for dx in [0.0, 0.45] {
        ui.painter().text(
            Pos2::new(mx(x + dx), title_y),
            start,
            &shown,
            FontId::proportional(15.0),
            p.text,
        );
    }
    if let Some(sub) = head.subtitle {
        ui.painter().text(
            Pos2::new(mx(x), cy + 11.0),
            start,
            ellipsize(ui, sub, 12.0, text_w),
            FontId::proportional(12.0),
            p.text_muted,
        );
    }
    if head.no_close {
        return false;
    }
    let resp = ui
        .interact(close, ui.id().with("dlg_close"), egui::Sense::click())
        .on_hover_text(tr!("Close (Esc)"));
    let t = hover_fill(ui, close, resp.id.with("hov"), resp.hovered(), 7, p.hover);
    icons::paint(
        ui,
        close.shrink(8.0),
        icons::Icon::Close,
        anim::lerp_color(p.text_muted, p.text, t),
        p.surface,
        1.5,
    );
    resp.clicked()
}

/// Footer band with right-aligned buttons (add them primary first: the
/// layout runs right to left).
pub fn dialog_footer(ui: &mut Ui, p: &Palette, right: impl FnOnce(&mut Ui)) {
    dialog_footer_split(ui, p, |_| {}, right);
}

/// Footer band with extra controls on the left (e.g. "Reset") and the
/// action buttons on the right (primary first, right to left).
pub fn dialog_footer_split(
    ui: &mut Ui,
    p: &Palette,
    left: impl FnOnce(&mut Ui),
    right: impl FnOnce(&mut Ui),
) {
    let pinned = ui
        .ctx()
        .data(|d| d.get_temp::<Option<(Rect, egui::Id)>>(egui::Id::new(PIN_KEY)))
        .flatten();
    let band_fill = if p.dark { p.surface_sunken } else { p.surface_alt };
    let row = |ui: &mut Ui| {
        ui.horizontal(|ui| {
            ui.set_min_height(FIELD_H);
            ui.spacing_mut().item_spacing.x = 8.0;
            left(ui);
            ui.with_layout(crate::ui::end_to_start(egui::Align::Center), right);
        });
    };
    if let Some((rect, height_id)) = pinned {
        // Body is scrolling: draw the footer in its reserved strip at the
        // bottom of the card, outside the scroll area.
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(DLG_PAD, 0.0)))
                .layout(crate::ui::top_down_start()),
        );
        child.set_clip_rect(rect);
        let band = Rect::from_min_max(
            Pos2::new(rect.min.x + 1.0, rect.min.y),
            Pos2::new(rect.max.x - 1.0, rect.max.y - 1.0),
        );
        child
            .painter()
            .rect_filled(band, CornerRadius { nw: 0, ne: 0, sw: 11, se: 11 }, band_fill);
        child
            .painter()
            .hline(band.x_range(), rect.min.y, Stroke::new(1.0_f32, p.border));
        child.add_space(8.0);
        row(&mut child);
        let h = child.min_rect().max.y - rect.min.y + 16.0;
        ui.ctx().data_mut(|d| d.insert_temp(height_id, h));
        return;
    }
    ui.add_space(10.0);
    let band_idx = ui.painter().add(egui::Shape::Noop);
    let top = ui.cursor().min.y;
    ui.add_space(8.0);
    row(ui);
    // The band spans the whole card: undo the body padding on three sides.
    let inner = ui.max_rect();
    let band = Rect::from_min_max(
        Pos2::new(inner.min.x - DLG_PAD + 1.0, top),
        Pos2::new(inner.max.x + DLG_PAD - 1.0, ui.min_rect().max.y + 16.0 - 1.0),
    );
    ui.painter().set(
        band_idx,
        egui::epaint::RectShape::filled(band, CornerRadius { nw: 0, ne: 0, sw: 11, se: 11 }, band_fill),
    );
    ui.painter().hline(band.x_range(), top, Stroke::new(1.0_f32, p.border));
}

/// The dialog's main button. Also fires on Enter (from a single-line
/// field or with nothing focused) when the dialog is on top.
pub fn primary_action(ui: &mut Ui, p: &Palette, text: &str) -> bool {
    let clicked = primary_button(ui, p, text).clicked();
    let enter = ui.is_enabled()
        && ui.ctx().data_mut(|d| {
            let v = d.get_temp::<bool>(egui::Id::new(ENTER_KEY)).unwrap_or(false);
            d.insert_temp(egui::Id::new(ENTER_KEY), false);
            v
        });
    clicked || enter
}

// ---------------------------------------------------------------------------
// Form helpers (shared by every dialog)
// ---------------------------------------------------------------------------

/// Field label above a control.
pub fn field_label(ui: &mut Ui, p: &Palette, text: &str) {
    para(ui, text, 12.5, p.text_muted);
}

/// Labelled control: label, the control, then an optional hint below.
pub fn field<R>(
    ui: &mut Ui,
    p: &Palette,
    label: &str,
    hint_text: Option<&str>,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        field_label(ui, p, label);
        let r = add(ui);
        if let Some(h) = hint_text {
            hint(ui, p, h);
        }
        r
    })
    .inner
}

/// Secondary explanation text.
pub fn hint(ui: &mut Ui, p: &Palette, text: &str) {
    para(ui, text, 11.5, p.text_faint);
}

/// Body copy at the top of a dialog.
pub fn lead(ui: &mut Ui, p: &Palette, text: &str) {
    para(ui, text, 13.0, p.text_muted);
}

/// Shared look for text inputs: sunken fill, visible border, accent ring on focus.
fn input_style(ui: &mut Ui, p: &Palette) {
    let v = &mut ui.style_mut().visuals;
    v.extreme_bg_color = if p.dark { p.surface_sunken } else { p.surface };
    let rest = Stroke::new(1.0_f32, p.border_strong);
    v.widgets.inactive.bg_stroke = rest;
    v.widgets.noninteractive.bg_stroke = rest;
    v.widgets.hovered.bg_stroke =
        Stroke::new(1.0_f32, anim::lerp_color(p.border_strong, p.accent, 0.45));
    v.selection.stroke = Stroke::new(1.5_f32, p.accent);
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.noninteractive,
    ] {
        w.corner_radius = CornerRadius::same(7);
    }
}

fn input_width(ui: &Ui, width: f32) -> f32 {
    if width.is_finite() {
        width.min(ui.available_width())
    } else {
        ui.available_width()
    }
}

/// Single-line text input. `width` may be `f32::INFINITY` (fill the row).
pub fn text_input(
    ui: &mut Ui,
    p: &Palette,
    value: &mut String,
    width: f32,
    placeholder: &str,
) -> Response {
    ui.scope(|ui| {
        input_style(ui, p);
        let w = input_width(ui, width);
        let resp = ui.add(
            egui::TextEdit::singleline(value)
                .hint_text(RichText::new(placeholder).color(p.text_faint))
                .desired_width(w - 20.0)
                .min_size(Vec2::new(w, FIELD_H))
                .vertical_align(egui::Align::Center)
                .margin(egui::Margin::symmetric(10, 7)),
        );
        note_text_focus(ui, &resp, false);
        resp
    })
    .inner
}

/// Password input with a show / hide toggle inside the field.
pub fn password_input(
    ui: &mut Ui,
    p: &Palette,
    value: &mut String,
    show: &mut bool,
    width: f32,
    placeholder: &str,
) -> Response {
    ui.scope(|ui| {
        input_style(ui, p);
        let w = input_width(ui, width);
        let resp = ui.add(
            egui::TextEdit::singleline(value)
                .password(!*show)
                .hint_text(RichText::new(placeholder).color(p.text_faint))
                .desired_width(w - 46.0)
                .min_size(Vec2::new(w, FIELD_H))
                .vertical_align(egui::Align::Center)
                .margin(egui::Margin { left: 10, right: 36, top: 7, bottom: 7 }),
        );
        note_text_focus(ui, &resp, false);
        let eye = Rect::from_center_size(
            Pos2::new(resp.rect.max.x - 18.0, resp.rect.center().y),
            Vec2::splat(26.0),
        );
        let er = ui
            .interact(eye, resp.id.with("eye"), egui::Sense::click())
            .on_hover_text(if *show { tr!("Hide password") } else { tr!("Show password") });
        let t = hover_fill(ui, eye, er.id.with("hov"), er.hovered(), 6, p.hover);
        paint_eye(ui, eye.shrink(6.0), !*show, anim::lerp_color(p.text_faint, p.text, t));
        if er.clicked() {
            *show = !*show;
        }
        resp
    })
    .inner
}

/// Eye glyph for the password toggle; `slashed` when the text is hidden.
fn paint_eye(ui: &Ui, rect: Rect, slashed: bool, color: Color32) {
    let c = rect.center();
    let (rx, ry) = (rect.width() * 0.5, rect.height() * 0.30);
    let stroke = Stroke::new(1.4_f32, color);
    let mut top = Vec::new();
    let mut bottom = Vec::new();
    for i in 0..=16 {
        let a = std::f32::consts::PI * i as f32 / 16.0;
        top.push(Pos2::new(c.x - rx * a.cos(), c.y - ry * a.sin()));
        bottom.push(Pos2::new(c.x - rx * a.cos(), c.y + ry * a.sin()));
    }
    ui.painter().add(egui::Shape::line(top, stroke));
    ui.painter().add(egui::Shape::line(bottom, stroke));
    ui.painter().circle_stroke(c, ry * 0.75, stroke);
    if slashed {
        ui.painter().line_segment(
            [
                Pos2::new(rect.min.x + 1.0, rect.max.y - 1.0),
                Pos2::new(rect.max.x - 1.0, rect.min.y + 1.0),
            ],
            stroke,
        );
    }
}

/// Multi-line text input. Enter inserts a newline here instead of
/// triggering the dialog's primary action.
pub fn text_area(
    ui: &mut Ui,
    p: &Palette,
    value: &mut String,
    rows: usize,
    placeholder: &str,
) -> Response {
    ui.scope(|ui| {
        input_style(ui, p);
        let resp = ui.add(
            egui::TextEdit::multiline(value)
                .hint_text(RichText::new(placeholder).color(p.text_faint))
                .desired_rows(rows)
                .desired_width(f32::INFINITY)
                .margin(egui::Margin::symmetric(10, 8)),
        );
        note_text_focus(ui, &resp, true);
        resp
    })
    .inner
}

/// Text input with a "Browse…" button on the same row.
/// Returns `true` when Browse was clicked.
pub fn path_input(ui: &mut Ui, p: &Palette, value: &mut String, placeholder: &str) -> bool {
    let mut browse = false;
    ui.horizontal(|ui| {
        let btn_w = (text_width(ui, tr!("Browse…"), 13.0) + 22.0).max(76.0);
        let w = ui.available_width() - btn_w - ui.spacing().item_spacing.x;
        text_input(ui, p, value, w, placeholder);
        browse = ghost_button(ui, p, tr!("Browse…")).clicked();
    });
    browse
}

/// Two equal-width columns with a 16 px gap (fields side by side).
pub fn two_columns(ui: &mut Ui, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    let gap = 16.0;
    let w = ((ui.available_width() - gap) / 2.0).floor();
    // Fixed-width children are placed in reading order (the first column
    // on the right when mirrored); `vertical` + `set_width` would shrink
    // towards the left edge in a right-to-left row.
    let h = ui.available_height();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        ui.allocate_ui_with_layout(Vec2::new(w, h), top_down_start(), |ui| {
            ui.set_width(w);
            left(ui);
        });
        ui.allocate_ui_with_layout(Vec2::new(w, h), top_down_start(), |ui| {
            ui.set_width(w);
            right(ui);
        });
    });
}

/// Painted slider: thin rail, accent fill, round knob, value text on the
/// right. Drag, click, or use the arrow / Home / End keys when focused.
/// Returns `true` when the value changed.
#[allow(clippy::too_many_arguments)]
pub fn slider<N: egui::emath::Numeric>(
    ui: &mut Ui,
    p: &Palette,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    step: f64,
    width: f32,
    value_w: f32,
    label: impl Fn(f64) -> String,
) -> bool {
    let (lo, hi) = (range.start().to_f64(), range.end().to_f64());
    let snap = |v: f64| (((v - lo) / step).round() * step + lo).clamp(lo, hi);
    let mut v = value.to_f64();
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let w = input_width(ui, width) - value_w - 10.0;
        let (rect, resp) =
            ui.allocate_exact_size(Vec2::new(w.max(60.0), 26.0), egui::Sense::click_and_drag());
        let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width() - 18.0, 4.0));
        if resp.is_pointer_button_down_on() || resp.dragged() || resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let t = ((pos.x - track.min.x) / track.width()).clamp(0.0, 1.0) as f64;
                let nv = snap(lo + t * (hi - lo));
                if nv != v {
                    v = nv;
                    changed = true;
                }
            }
            resp.request_focus();
        }
        if resp.has_focus() {
            let (dec, inc, home, end) = ui.input(|i| {
                (
                    i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::ArrowDown),
                    i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::ArrowUp),
                    i.key_pressed(egui::Key::Home),
                    i.key_pressed(egui::Key::End),
                )
            });
            let nv = if home {
                lo
            } else if end {
                hi
            } else if dec {
                snap(v - step)
            } else if inc {
                snap(v + step)
            } else {
                v
            };
            if nv != v {
                v = nv;
                changed = true;
            }
        }
        let t = if hi > lo { ((v - lo) / (hi - lo)) as f32 } else { 0.0 };
        let knob = Pos2::new(track.min.x + track.width() * t, track.center().y);
        let h = anim::hover_t(ui.ctx(), resp.id.with("hov"), resp.hovered() || resp.dragged());
        let painter = ui.painter();
        painter.rect_filled(track, CornerRadius::same(2), p.border_strong);
        painter.rect_filled(
            Rect::from_min_max(track.min, Pos2::new(knob.x, track.max.y)),
            CornerRadius::same(2),
            p.accent,
        );
        if h > 0.0 {
            painter.circle_filled(knob, 13.0, anim::with_alpha(p.accent_glow, h));
        }
        painter.circle_filled(knob, 8.0, if p.dark { p.text } else { p.surface });
        painter.circle_stroke(knob, 8.0, Stroke::new(2.0_f32, p.accent));
        if resp.has_focus() {
            painter.circle_stroke(knob, 11.5, Stroke::new(1.5_f32, p.accent));
        }
        resp.widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), v, label(v)));
        let (vr, _) = ui.allocate_exact_size(Vec2::new(value_w, 26.0), egui::Sense::hover());
        ui.painter().text(
            vr.left_center(),
            Align2::LEFT_CENTER,
            label(v),
            FontId::proportional(12.5),
            p.text,
        );
    });
    if changed {
        *value = N::from_f64(v);
    }
    changed
}

/// Rounded panel grouping related options.
pub fn card<R>(ui: &mut Ui, p: &Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(p.surface_alt)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 7.0;
            add(ui)
        })
        .inner
}

/// Titled group: a small caption above a [`card`].
pub fn group<R>(ui: &mut Ui, p: &Palette, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(2.0);
    section_label(ui, p, title);
    card(ui, p, add)
}

/// Selectable row with a radio dot, a title and an optional description.
pub fn choice(ui: &mut Ui, p: &Palette, selected: bool, title: &str, desc: Option<&str>) -> Response {
    let enabled = ui.is_enabled();
    let h = if desc.is_some() { 50.0 } else { 38.0 };
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), h), egui::Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::RadioButton, enabled, selected, title)
    });
    let t = anim::hover_t(ui.ctx(), resp.id.with("hov"), resp.hovered() && enabled);
    let s = anim::hover_t(ui.ctx(), resp.id.with("sel"), selected);
    let fill = anim::lerp_color(anim::lerp_color(p.surface, p.hover, t), p.accent_glow, s);
    let border = anim::lerp_color(anim::lerp_color(p.border, p.border_strong, t), p.accent, s);
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(9), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(9),
        Stroke::new(1.0 + 0.5 * s, border),
        egui::StrokeKind::Inside,
    );
    let dot = Pos2::new(x_start(rect, 20.0), rect.center().y);
    painter.circle_stroke(
        dot,
        7.5,
        Stroke::new(1.5_f32, anim::lerp_color(p.border_strong, p.accent, s)),
    );
    if s > 0.0 {
        painter.circle_filled(dot, 4.0 * s, p.accent);
    }
    let fg = if enabled { p.text } else { p.text_faint };
    let tx = x_start(rect, 38.0);
    let start = mirror_align(Align2::LEFT_CENTER);
    match desc {
        Some(d) => {
            painter.text(
                Pos2::new(tx, rect.center().y - 9.0),
                start,
                title,
                FontId::proportional(13.0),
                fg,
            );
            painter.text(
                Pos2::new(tx, rect.center().y + 10.0),
                start,
                ellipsize(ui, d, 11.5, rect.width() - 38.0 - 10.0),
                FontId::proportional(11.5),
                p.text_faint,
            );
        }
        None => {
            painter.text(
                Pos2::new(tx, rect.center().y),
                start,
                title,
                FontId::proportional(13.0),
                fg,
            );
        }
    }
    focus_ring(ui, &resp, rect);
    resp
}

/// Segmented control: one pill per option, the selected one raised.
/// Returns `true` when the value changed.
pub fn segmented<T: PartialEq + Copy>(
    ui: &mut Ui,
    p: &Palette,
    value: &mut T,
    options: &[(T, &str)],
) -> bool {
    segmented_sized(ui, p, value, options, 30.0, 12.5, 14.0)
}

/// Compact [`segmented`] for toolbars inside panes.
pub fn segmented_small<T: PartialEq + Copy>(
    ui: &mut Ui,
    p: &Palette,
    value: &mut T,
    options: &[(T, &str)],
) -> bool {
    segmented_sized(ui, p, value, options, 24.0, 11.5, 9.0)
}

fn segmented_sized<T: PartialEq + Copy>(
    ui: &mut Ui,
    p: &Palette,
    value: &mut T,
    options: &[(T, &str)],
    height: f32,
    font: f32,
    pad: f32,
) -> bool {
    let mut changed = false;
    let widths: Vec<f32> = options
        .iter()
        .map(|(_, l)| text_width(ui, l, font) + pad * 2.0)
        .collect();
    let total: f32 = widths.iter().sum::<f32>() + 6.0;
    let (outer, _) = ui.allocate_exact_size(Vec2::new(total, height), egui::Sense::hover());
    ui.painter()
        .rect_filled(outer, CornerRadius::same(8), p.surface_sunken);
    ui.painter().rect_stroke(
        outer,
        CornerRadius::same(8),
        Stroke::new(1.0_f32, p.border),
        egui::StrokeKind::Inside,
    );
    let mut x = outer.min.x + 3.0;
    for (i, ((opt, label), w)) in options.iter().zip(widths).enumerate() {
        let r = Rect::from_min_size(
            Pos2::new(x, outer.min.y + 3.0),
            Vec2::new(w, outer.height() - 6.0),
        );
        x += w;
        let id = ui.id().with(("seg", *label, i));
        let resp = ui.interact(r, id, egui::Sense::click());
        let selected = *value == *opt;
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::RadioButton, ui.is_enabled(), selected, *label)
        });
        let s = anim::hover_t(ui.ctx(), id.with("sel"), selected);
        let h = anim::hover_t(ui.ctx(), id.with("hov"), resp.hovered());
        if s > 0.0 {
            let fill = anim::with_alpha(if p.dark { p.hover } else { p.surface }, s);
            ui.painter().rect_filled(r, CornerRadius::same(6), fill);
            ui.painter().rect_stroke(
                r,
                CornerRadius::same(6),
                Stroke::new(1.0_f32, anim::with_alpha(p.border_strong, s)),
                egui::StrokeKind::Inside,
            );
        }
        let fg = anim::lerp_color(anim::lerp_color(p.text_muted, p.text, h), p.text, s);
        ui.painter()
            .text(r.center(), Align2::CENTER_CENTER, *label, FontId::proportional(font), fg);
        focus_ring(ui, &resp, r);
        if resp.clicked() && !selected {
            *value = *opt;
            changed = true;
        }
    }
    changed
}

/// Small pill that toggles an option (e.g. "Wrap" above a text preview).
/// Returns `true` when clicked; the caller flips the value.
pub fn pill_toggle(ui: &mut Ui, p: &Palette, label: &str, on: bool, tip: &str) -> bool {
    let w = text_width(ui, label, 11.5) + 20.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), on, label));
    let h = anim::hover_t(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let s = anim::hover_t(ui.ctx(), resp.id.with("on"), on);
    let radius = CornerRadius::same(6);
    let base = anim::lerp_color(Color32::TRANSPARENT, p.hover, h);
    ui.painter().rect_filled(rect, radius, anim::lerp_color(base, p.accent_soft, s));
    let edge = anim::lerp_color(anim::lerp_color(p.border, p.border_strong, h), anim::with_alpha(p.accent, 0.6), s);
    ui.painter()
        .rect_stroke(rect, radius, Stroke::new(1.0_f32, edge), egui::StrokeKind::Inside);
    let fg = anim::lerp_color(anim::lerp_color(p.text_muted, p.text, h), p.accent, s);
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(11.5), fg);
    focus_ring(ui, &resp, rect);
    resp.on_hover_text(tip).clicked()
}

/// Square icon button for pane toolbars, with an outline like [`pill_toggle`].
/// After a click it can show a check mark for a moment (`confirm`), e.g. for Copy.
pub fn pane_icon_button(ui: &mut Ui, p: &Palette, icon: icons::Icon, tip: &str, confirm: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::click());
    let h = anim::hover_t(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let radius = CornerRadius::same(6);
    ui.painter()
        .rect_filled(rect, radius, anim::lerp_color(Color32::TRANSPARENT, p.hover, h));
    ui.painter().rect_stroke(
        rect,
        radius,
        Stroke::new(1.0_f32, anim::lerp_color(p.border, p.border_strong, h)),
        egui::StrokeKind::Inside,
    );
    let done_id = resp.id.with("done");
    let now = ui.input(|i| i.time);
    let done_at = ui.ctx().data(|d| d.get_temp::<f64>(done_id));
    let showing = confirm && done_at.is_some_and(|t| now - t < 1.4);
    let (glyph, fg) = if showing {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        (icons::Icon::Check, p.success)
    } else {
        (icon, anim::lerp_color(p.text_muted, p.text, h))
    };
    icons::paint(ui, Rect::from_center_size(rect.center(), Vec2::splat(13.0)), glyph, fg, p.surface, 1.4);
    focus_ring(ui, &resp, rect);
    let clicked = resp
        .on_hover_text(if showing { tr!("Copied") } else { tip })
        .clicked();
    if clicked && confirm {
        ui.ctx().data_mut(|d| d.insert_temp(done_id, now));
    }
    clicked
}

/// Tinted message strip (errors, warnings, results).
pub fn notice(ui: &mut Ui, p: &Palette, tone: Tone, text: &str) {
    let tint = tone_color(p, tone);
    egui::Frame::new()
        .fill(anim::with_alpha(tint, if p.dark { 0.13 } else { 0.08 }))
        .stroke(Stroke::new(
            1.0_f32,
            anim::with_alpha(tint, if p.dark { 0.35 } else { 0.30 }),
        ))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin { left: 10, right: 12, top: 8, bottom: 8 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), egui::Sense::hover());
                icons::paint(ui, r, icons::Icon::Info, tint, p.surface, 1.4);
                if rtl() {
                    ui.vertical(|ui| para(ui, text, 12.5, p.text));
                } else {
                    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(p.text)).wrap());
                }
            });
        });
}

/// Small read-only key / value row (About, summaries); long values wrap.
pub fn kv_row(ui: &mut Ui, p: &Palette, key: &str, value: &str) {
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::new(84.0, 18.0), egui::Sense::hover());
        ui.painter().text(
            r.left_center(),
            Align2::LEFT_CENTER,
            key,
            FontId::proportional(12.5),
            p.text_faint,
        );
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(value).size(12.5).color(p.text)).wrap());
        });
    });
}

/// Drop-down styled like the text inputs (same height and border).
pub fn combo<R>(
    ui: &mut Ui,
    p: &Palette,
    id_salt: impl std::hash::Hash,
    selected: impl Into<egui::WidgetText>,
    width: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    ui.scope(|ui| {
        input_style(ui, p);
        let v = &mut ui.style_mut().visuals.widgets;
        v.inactive.weak_bg_fill = if p.dark { p.surface_sunken } else { p.surface };
        v.hovered.weak_bg_fill = p.hover;
        v.open.weak_bg_fill = p.hover;
        v.open.bg_stroke = Stroke::new(1.0_f32, p.accent);
        ui.spacing_mut().interact_size.y = FIELD_H;
        ui.spacing_mut().button_padding = Vec2::new(10.0, 6.0);
        let w = input_width(ui, width);
        egui::ComboBox::from_id_salt(id_salt)
            .selected_text(selected)
            .width(w)
            .height(320.0)
            .show_ui(ui, add)
            .inner
    })
    .inner
}

/// Give `resp` keyboard focus the first frame it is shown (dialogs open
/// with the cursor in their main field, but Tab still moves on).
pub fn autofocus(ui: &Ui, resp: &Response) {
    let frame = ui.ctx().cumulative_frame_nr();
    let key = resp.id.with("autofocus");
    // (first frame shown, last frame shown); restarts after a gap.
    let (start, _) = ui.ctx().data_mut(|d| {
        let e = d.get_temp_mut_or_insert_with(key, || (frame, frame));
        if e.1 + 1 < frame {
            e.0 = frame;
        }
        e.1 = frame;
        *e
    });
    // Retry for a few frames: a new window's first frame is an invisible
    // sizing pass and egui can drop focus requested there.
    if frame - start <= 3 && !resp.has_focus() {
        resp.request_focus();
    }
}

/// Pill-shaped tag; never wraps (laid out as one galley).
pub fn chip(ui: &mut Ui, p: &Palette, text: &str) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(11.5), p.text_muted);
    let size = galley.size() + Vec2::new(18.0, 8.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(255),
        if p.dark { p.surface_alt } else { p.surface_sunken },
    );
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(255),
        Stroke::new(1.0_f32, p.border),
        egui::StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, p.text_muted);
    resp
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

/// Advance width of one monospace character at `size`.
pub fn text_width_mono(ui: &Ui, size: f32) -> f32 {
    ui.painter()
        .layout_no_wrap("0000000000".into(), FontId::monospace(size), Color32::WHITE)
        .size()
        .x
        / 10.0
}

/// Truncate a string with an ellipsis to roughly fit `width` pixels.
pub fn ellipsize(ui: &Ui, text: &str, size: f32, width: f32) -> String {
    if text_width(ui, text, size) <= width {
        return text.to_string();
    }
    // Right-to-left text is in visual order: its logical start is on the
    // right, so keep the right end and put the ellipsis on the left.
    if rtl() && crate::i18n::rtl::has_rtl(text) {
        let mut kept: Vec<char> = Vec::new();
        for ch in text.chars().rev() {
            let candidate: String = std::iter::once('…').chain(std::iter::once(ch)).chain(kept.iter().rev().copied()).collect();
            if text_width(ui, &candidate, size) > width {
                break;
            }
            kept.push(ch);
        }
        return std::iter::once('…').chain(kept.into_iter().rev()).collect();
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
    paint_progress_anim(ui, rect, fraction, p, false, false);
}

/// Progress bar with optional live effects: a light sweep across the fill
/// while `running`, or a gliding segment when the total is unknown.
pub fn paint_progress_anim(
    ui: &Ui,
    rect: Rect,
    fraction: f32,
    p: &Palette,
    running: bool,
    indeterminate: bool,
) {
    let radius = CornerRadius::same((rect.height() * 0.5).min(255.0) as u8);
    ui.painter().rect_filled(rect, radius, p.surface_sunken);
    if indeterminate {
        let t = anim::clock(ui.ctx());
        let seg = rect.width() * 0.28;
        let phase = (t * 0.8).fract();
        let x = rect.min.x - seg + (rect.width() + seg) * egui::emath::easing::cubic_in_out(phase);
        let bar = Rect::from_min_max(
            Pos2::new(x.max(rect.min.x), rect.min.y),
            Pos2::new((x + seg).min(rect.max.x), rect.max.y),
        );
        if bar.width() > 0.0 {
            ui.painter().rect_filled(bar, radius, p.accent);
        }
        return;
    }
    let f = fraction.clamp(0.0, 1.0);
    if f <= 0.0 {
        return;
    }
    let w = (rect.width() * f).max(rect.height());
    let bar = Rect::from_min_size(rect.min, Vec2::new(w, rect.height()));
    ui.painter().rect_filled(bar, radius, p.accent);
    if running && anim::enabled() {
        // Soft white band sweeping left to right across the filled part.
        let t = anim::clock(ui.ctx());
        let band = 90.0_f32.min(bar.width());
        let phase = (t / 1.6).fract();
        let cx = bar.min.x - band + (bar.width() + band * 2.0) * phase;
        let clip = bar.shrink2(Vec2::new(rect.height() * 0.35, 0.0));
        gradient_band(
            &ui.painter().with_clip_rect(clip),
            Rect::from_min_max(Pos2::new(cx - band * 0.5, bar.min.y), Pos2::new(cx + band * 0.5, bar.max.y)),
            Color32::from_white_alpha(if p.dark { 70 } else { 90 }),
        );
    }
}

/// Horizontal transparent → colour → transparent band.
pub fn gradient_band(painter: &egui::Painter, rect: Rect, color: Color32) {
    let mut mesh = egui::Mesh::default();
    let clear = Color32::TRANSPARENT;
    let xs = [rect.min.x, rect.center().x, rect.max.x];
    let cs = [clear, color, clear];
    for (x, c) in xs.iter().zip(cs) {
        mesh.colored_vertex(Pos2::new(*x, rect.min.y), c);
        mesh.colored_vertex(Pos2::new(*x, rect.max.y), c);
    }
    for i in 0..2u32 {
        let b = i * 2;
        mesh.add_triangle(b, b + 1, b + 2);
        mesh.add_triangle(b + 1, b + 3, b + 2);
    }
    painter.add(mesh);
}

/// Dashed rounded outline (drop zones). Corners are drawn as solid arcs.
pub fn dashed_rect(painter: &egui::Painter, rect: Rect, radius: f32, stroke: Stroke, dash: f32, gap: f32, offset: f32) {
    let r = radius.min(rect.width() * 0.5).min(rect.height() * 0.5);
    let edges = [
        (Pos2::new(rect.min.x + r, rect.min.y), Pos2::new(rect.max.x - r, rect.min.y)),
        (Pos2::new(rect.max.x, rect.min.y + r), Pos2::new(rect.max.x, rect.max.y - r)),
        (Pos2::new(rect.max.x - r, rect.max.y), Pos2::new(rect.min.x + r, rect.max.y)),
        (Pos2::new(rect.min.x, rect.max.y - r), Pos2::new(rect.min.x, rect.min.y + r)),
    ];
    for (a, b) in edges {
        painter.extend(egui::Shape::dashed_line_with_offset(&[a, b], stroke, &[dash], &[gap], offset));
    }
    let corners = [
        (Pos2::new(rect.max.x - r, rect.min.y + r), -90.0_f32),
        (Pos2::new(rect.max.x - r, rect.max.y - r), 0.0),
        (Pos2::new(rect.min.x + r, rect.max.y - r), 90.0),
        (Pos2::new(rect.min.x + r, rect.min.y + r), 180.0),
    ];
    for (c, start) in corners {
        let pts: Vec<Pos2> = (0..=8)
            .map(|i| {
                let a = (start + i as f32 * 90.0 / 8.0).to_radians();
                Pos2::new(c.x + r * a.cos(), c.y + r * a.sin())
            })
            .collect();
        painter.add(egui::Shape::line(pts, stroke));
    }
}

/// Animated check mark inside a filled circle; `t` draws it from 0 to 1.
pub fn paint_check_badge(painter: &egui::Painter, center: Pos2, radius: f32, t: f32, fill: Color32, fg: Color32) {
    let t = t.clamp(0.0, 1.0);
    let grow = egui::emath::easing::back_out((t * 1.6).min(1.0));
    painter.circle_filled(center, radius * grow, fill);
    let tick = ((t - 0.35) / 0.65).clamp(0.0, 1.0);
    if tick <= 0.0 {
        return;
    }
    let a = center + Vec2::new(-0.42, 0.02) * radius;
    let b = center + Vec2::new(-0.12, 0.32) * radius;
    let c = center + Vec2::new(0.44, -0.30) * radius;
    let stroke = Stroke::new((radius * 0.16).max(1.5), fg);
    let first = (tick / 0.4).min(1.0);
    painter.line_segment([a, a + (b - a) * first], stroke);
    if tick > 0.4 {
        let second = (tick - 0.4) / 0.6;
        painter.line_segment([b, b + (c - b) * second], stroke);
    }
}

/// Centred hint text used by empty states.
pub fn empty_state(ui: &mut Ui, p: &Palette, title: &str, subtitle: &str) {
    let t = anim::appear_t(ui.ctx(), ui.id().with(("empty", title)), anim::SLOW);
    ui.vertical_centered(|ui| {
        ui.multiply_opacity(t);
        ui.add_space(ui.available_height() * 0.28 + anim::slide(10.0) * (1.0 - t));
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
