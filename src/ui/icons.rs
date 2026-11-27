//! Interface icons.
//!
//! Icons come from the system icon font (Segoe Fluent Icons on Windows 11,
//! Segoe MDL2 Assets on Windows 10), loaded at runtime like Segoe UI, so they
//! match Explorer exactly and stay crisp at any size. When neither font is
//! present the icons are painted from egui primitives instead.

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, Align2, Color32, FontFamily, FontId, Pos2, Rect, Shape, Stroke, Ui, Vec2};

static FONT_READY: AtomicBool = AtomicBool::new(false);

/// Font family name the icon font is registered under.
pub const FAMILY: &str = "icons";

/// Called by `theme::install_fonts` once the icon font is registered.
pub fn set_font_ready(ready: bool) {
    FONT_READY.store(ready, Ordering::Relaxed);
}

pub fn font_ready() -> bool {
    FONT_READY.load(Ordering::Relaxed)
}

pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FAMILY.into()))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Open,
    Extract,
    New,
    Add,
    Delete,
    Test,
    Find,
    Columns,
    Refresh,
    Gear,
    Sun,
    Moon,
    Home,
    Desktop,
    Documents,
    Downloads,
    Folder,
    ChevronRight,
    ChevronLeft,
    ChevronDown,
    Close,
    Check,
    Lock,
    Archive,
    Search,
    Info,
    Save,
    Edit,
    Plus,
    Minus,
    Grid,
    Rows,
    ArrowUp,
    Back,
    Forward,
    View,
    PreviewPane,
    DetailsPane,
    ViewDetails,
    ViewSmall,
    ViewMedium,
    ViewLarge,
    ViewXL,
    Copy,
    Cut,
    Paste,
    SelectAll,
    Sort,
    Filter,
    More,
    Help,
    Key,
    Comment,
    Warning,
    Rename,
    Picture,
    Music,
    Video,
    Document,
    Wrench,
    Palette,
    Globe,
    Shield,
    Exit,
    History,
    Play,
    Pause,
    ZoomIn,
    ZoomOut,
    Fullscreen,
    Bullet,
    Volume,
    Mute,
}

impl Icon {
    /// Codepoint in Segoe Fluent Icons / Segoe MDL2 Assets.
    pub fn glyph(self) -> char {
        let cp: u32 = match self {
            Icon::Open => 0xE838,
            Icon::Folder => 0xE8B7,
            Icon::Extract => 0xE896,
            Icon::New => 0xE8F4,
            Icon::Add => 0xE8E5,
            Icon::Delete => 0xE74D,
            Icon::Test => 0xE9D5,
            Icon::Find | Icon::Search => 0xE721,
            Icon::Columns => 0xE8FD,
            Icon::Refresh => 0xE72C,
            Icon::Gear => 0xE713,
            Icon::Sun => 0xE706,
            Icon::Moon => 0xE708,
            Icon::Home => 0xE80F,
            Icon::Desktop => 0xE7F4,
            Icon::Documents | Icon::Document => 0xE8A5,
            Icon::Downloads => 0xE896,
            Icon::ChevronRight => 0xE76C,
            Icon::ChevronLeft => 0xE76B,
            Icon::ChevronDown => 0xE70D,
            Icon::Close => 0xE711,
            Icon::Check => 0xE73E,
            Icon::Lock => 0xE72E,
            Icon::Archive => 0xF012,
            Icon::Info => 0xE946,
            Icon::Save => 0xE74E,
            Icon::Edit => 0xE70F,
            Icon::Plus => 0xE710,
            Icon::Minus => 0xE738,
            Icon::Grid => 0xF0E2,
            Icon::Rows => 0xE8FD,
            Icon::ArrowUp => 0xE74A,
            Icon::Back => 0xE72B,
            Icon::Forward => 0xE72A,
            Icon::View => 0xE890,
            Icon::PreviewPane => 0xE89F,
            Icon::DetailsPane => 0xE8A0,
            Icon::ViewDetails => 0xE8FD,
            Icon::ViewSmall => 0xE71D,
            Icon::ViewMedium => 0xF0E2,
            Icon::ViewLarge => 0xE91B,
            Icon::ViewXL => 0xF16B,
            Icon::Copy => 0xE8C8,
            Icon::Cut => 0xE8C6,
            Icon::Paste => 0xE77F,
            Icon::SelectAll => 0xE8B3,
            Icon::Sort => 0xE8CB,
            Icon::Filter => 0xE71C,
            Icon::More => 0xE712,
            Icon::Help => 0xE897,
            Icon::Key => 0xE8D7,
            Icon::Comment => 0xE90A,
            Icon::Warning => 0xE7BA,
            Icon::Rename => 0xE8AC,
            Icon::Picture => 0xE8B9,
            Icon::Music => 0xE8D6,
            Icon::Video => 0xE714,
            Icon::Wrench => 0xE90F,
            Icon::Palette => 0xE790,
            Icon::Globe => 0xE909,
            Icon::Shield => 0xEA18,
            Icon::Exit => 0xE7E8,
            Icon::History => 0xE81C,
            Icon::Play => 0xE768,
            Icon::Pause => 0xE769,
            Icon::ZoomIn => 0xE8A3,
            Icon::ZoomOut => 0xE71F,
            Icon::Fullscreen => 0xE740,
            Icon::Bullet => 0xE915,
            Icon::Volume => 0xE767,
            Icon::Mute => 0xE74F,
        };
        char::from_u32(cp).unwrap_or('?')
    }

    /// Closest hand-drawn icon, for systems without the icon font.
    fn vector_fallback(self) -> Icon {
        match self {
            Icon::Back => Icon::ChevronLeft,
            Icon::Forward => Icon::ChevronRight,
            Icon::View | Icon::ViewMedium | Icon::ViewLarge | Icon::ViewXL | Icon::SelectAll => Icon::Grid,
            Icon::ViewDetails | Icon::ViewSmall | Icon::Sort | Icon::Filter => Icon::Rows,
            Icon::PreviewPane | Icon::DetailsPane | Icon::Comment | Icon::Help | Icon::Warning => Icon::Info,
            Icon::Copy | Icon::Paste | Icon::Document | Icon::Picture | Icon::Music | Icon::Video => Icon::New,
            Icon::Cut | Icon::Exit => Icon::Close,
            Icon::More | Icon::Bullet => Icon::Minus,
            Icon::Volume | Icon::Mute => Icon::Info,
            Icon::Key | Icon::Shield => Icon::Lock,
            Icon::Rename => Icon::Edit,
            Icon::Wrench | Icon::Palette | Icon::Globe => Icon::Gear,
            Icon::History => Icon::Refresh,
            Icon::Play | Icon::Pause | Icon::Fullscreen => Icon::ChevronRight,
            Icon::ZoomIn | Icon::ZoomOut => Icon::Search,
            other => other,
        }
    }
}

fn pt(r: Rect, x: f32, y: f32) -> Pos2 {
    Pos2::new(r.min.x + r.width() * x, r.min.y + r.height() * y)
}

/// Paint `icon` centred inside `rect`.
pub fn paint(ui: &Ui, rect: Rect, icon: Icon, color: Color32, bg: Color32, w: f32) {
    paint_with(ui.painter(), rect, icon, color, bg, w);
}

/// Same as [`paint`], on any painter (layers, overlays).
pub fn paint_with(p: &egui::Painter, rect: Rect, icon: Icon, color: Color32, bg: Color32, w: f32) {
    if font_ready() {
        let size = rect.width().min(rect.height()).max(1.0);
        // The icon fonts put the glyph square on the em box, so centring on
        // the row box (ascent+descent) needs no correction beyond rounding.
        p.text(rect.center(), Align2::CENTER_CENTER, icon.glyph(), font(size), color);
        return;
    }
    paint_vector(p, rect, icon.vector_fallback(), color, bg, w);
}

/// Paint `icon` rotated by `angle` radians about the centre of `rect`.
pub fn paint_rotated(p: &egui::Painter, rect: Rect, icon: Icon, color: Color32, angle: f32) {
    if !font_ready() || angle.abs() < 1e-3 {
        let icon = if !font_ready() && angle > std::f32::consts::FRAC_PI_4 && icon == Icon::ChevronRight {
            Icon::ChevronDown
        } else {
            icon
        };
        paint_with(p, rect, icon, color, Color32::TRANSPARENT, 1.3);
        return;
    }
    let size = rect.width().min(rect.height()).max(1.0);
    let galley = p.layout_no_wrap(icon.glyph().to_string(), font(size), color);
    let half = galley.size() * 0.5;
    let rot = egui::emath::Rot2::from_angle(angle);
    let pos = rect.center() - rot * half;
    p.add(egui::epaint::TextShape::new(pos, galley, color).with_angle(angle));
}

fn paint_vector(p: &egui::Painter, rect: Rect, icon: Icon, color: Color32, bg: Color32, w: f32) {
    let stroke = Stroke::new(w, color);
    let r = rect.shrink(rect.width() * 0.12);
    match icon {
        Icon::Open | Icon::Folder => {
            // Folder: body plus tab.
            let tab = Rect::from_min_max(pt(r, 0.04, 0.26), pt(r, 0.44, 0.40));
            p.rect_filled(tab, 1.5, color);
            let body = Rect::from_min_max(pt(r, 0.04, 0.34), pt(r, 0.96, 0.84));
            p.rect_filled(body, 2.0, color);
            // Lighter inner fold for depth.
            let inner = Rect::from_min_max(pt(r, 0.14, 0.44), pt(r, 0.90, 0.76));
            p.rect_filled(inner, 1.5, bg.gamma_multiply(0.35));
        }
        Icon::Extract => {
            // Down arrow into a tray.
            p.line_segment([pt(r, 0.5, 0.06), pt(r, 0.5, 0.56)], stroke);
            p.add(Shape::convex_polygon(
                vec![pt(r, 0.28, 0.46), pt(r, 0.72, 0.46), pt(r, 0.5, 0.72)],
                color,
                Stroke::NONE,
            ));
            p.line_segment([pt(r, 0.10, 0.86), pt(r, 0.90, 0.86)], stroke);
        }
        Icon::New => {
            // Rounded square outline with a plus.
            p.rect_stroke(
                Rect::from_min_max(pt(r, 0.06, 0.06), pt(r, 0.94, 0.94)),
                3.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            p.line_segment([pt(r, 0.5, 0.26), pt(r, 0.5, 0.74)], stroke);
            p.line_segment([pt(r, 0.26, 0.5), pt(r, 0.74, 0.5)], stroke);
        }
        Icon::Add | Icon::Plus => {
            p.line_segment([pt(r, 0.5, 0.12), pt(r, 0.5, 0.88)], stroke);
            p.line_segment([pt(r, 0.12, 0.5), pt(r, 0.88, 0.5)], stroke);
        }
        Icon::Minus => {
            p.line_segment([pt(r, 0.12, 0.5), pt(r, 0.88, 0.5)], stroke);
        }
        Icon::Delete => {
            // Lid, handle, body and two ribs.
            p.line_segment([pt(r, 0.14, 0.22), pt(r, 0.86, 0.22)], stroke);
            p.line_segment([pt(r, 0.36, 0.22), pt(r, 0.36, 0.10)], stroke);
            p.line_segment([pt(r, 0.36, 0.10), pt(r, 0.64, 0.10)], stroke);
            p.line_segment([pt(r, 0.64, 0.10), pt(r, 0.64, 0.22)], stroke);
            p.line_segment([pt(r, 0.22, 0.22), pt(r, 0.30, 0.90)], stroke);
            p.line_segment([pt(r, 0.78, 0.22), pt(r, 0.70, 0.90)], stroke);
            p.line_segment([pt(r, 0.30, 0.90), pt(r, 0.70, 0.90)], stroke);
            p.line_segment([pt(r, 0.44, 0.36), pt(r, 0.46, 0.78)], stroke);
            p.line_segment([pt(r, 0.56, 0.36), pt(r, 0.54, 0.78)], stroke);
        }
        Icon::Test | Icon::Check => {
            p.line_segment([pt(r, 0.14, 0.54), pt(r, 0.40, 0.80)], stroke);
            p.line_segment([pt(r, 0.40, 0.80), pt(r, 0.88, 0.22)], stroke);
        }
        Icon::Find | Icon::Search => {
            let c = pt(r, 0.42, 0.42);
            p.circle_stroke(c, r.width() * 0.30, stroke);
            p.line_segment([pt(r, 0.66, 0.66), pt(r, 0.92, 0.92)], stroke);
        }
        Icon::Columns => {
            for x in [0.14f32, 0.40, 0.66] {
                let bar = Rect::from_min_max(pt(r, x, 0.12), pt(r, x + 0.20, 0.88));
                p.rect_stroke(bar, 2.0, stroke, egui::StrokeKind::Inside);
            }
        }
        Icon::Refresh => {
            // Three quarter arc plus an arrow head.
            let c = pt(r, 0.5, 0.5);
            let radius = r.width() * 0.36;
            let mut points = Vec::new();
            let start = -0.5f32;
            let sweep = std::f32::consts::TAU * 0.78;
            for i in 0..=28 {
                let a = start + sweep * (i as f32 / 28.0);
                points.push(Pos2::new(c.x + radius * a.cos(), c.y + radius * a.sin()));
            }
            p.add(Shape::line(points.clone(), stroke));
            let tip = points.last().copied().unwrap_or(c);
            p.add(Shape::convex_polygon(
                vec![
                    Pos2::new(tip.x - 1.0, tip.y - r.width() * 0.16),
                    Pos2::new(tip.x + r.width() * 0.16, tip.y + 1.0),
                    Pos2::new(tip.x - r.width() * 0.10, tip.y + r.width() * 0.12),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Gear => {
            // Cog: an outline with 8 square teeth and a hole in the middle,
            // deliberately unlike the sun's separate rays.
            let c = pt(r, 0.5, 0.5);
            let (outer, inner) = (r.width() * 0.48, r.width() * 0.34);
            let teeth = 8;
            let mut pts = Vec::with_capacity(teeth * 4);
            for i in 0..teeth {
                let base = std::f32::consts::TAU * (i as f32 / teeth as f32);
                let step = std::f32::consts::TAU / teeth as f32;
                for (frac, rad) in [(0.0, inner), (0.18, outer), (0.50, outer), (0.68, inner)] {
                    let a = base + step * frac;
                    pts.push(Pos2::new(c.x + rad * a.cos(), c.y + rad * a.sin()));
                }
            }
            p.add(Shape::closed_line(pts, stroke));
            p.circle_stroke(c, r.width() * 0.14, stroke);
        }
        Icon::Sun => {
            // Solid disc with short rays.
            let c = pt(r, 0.5, 0.5);
            p.circle_filled(c, r.width() * 0.20, color);
            let ray = Stroke::new(w.max(1.6), color);
            for i in 0..8 {
                let a = std::f32::consts::TAU * (i as f32 / 8.0);
                let inner = Pos2::new(c.x + r.width() * 0.33 * a.cos(), c.y + r.width() * 0.33 * a.sin());
                let outer = Pos2::new(c.x + r.width() * 0.47 * a.cos(), c.y + r.width() * 0.47 * a.sin());
                p.line_segment([inner, outer], ray);
            }
        }
        Icon::Moon => {
            // Crescent: full disc, then punch out with the background colour.
            let c = pt(r, 0.46, 0.52);
            p.circle_filled(c, r.width() * 0.38, color);
            p.circle_filled(
                Pos2::new(c.x + r.width() * 0.20, c.y - r.width() * 0.16),
                r.width() * 0.34,
                bg,
            );
        }
        Icon::Home => {
            p.add(Shape::line(
                vec![pt(r, 0.08, 0.50), pt(r, 0.50, 0.12), pt(r, 0.92, 0.50)],
                stroke,
            ));
            p.line_segment([pt(r, 0.20, 0.46), pt(r, 0.20, 0.90)], stroke);
            p.line_segment([pt(r, 0.80, 0.46), pt(r, 0.80, 0.90)], stroke);
            p.line_segment([pt(r, 0.20, 0.90), pt(r, 0.80, 0.90)], stroke);
        }
        Icon::Desktop => {
            p.rect_stroke(
                Rect::from_min_max(pt(r, 0.06, 0.14), pt(r, 0.94, 0.68)),
                2.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            p.line_segment([pt(r, 0.50, 0.68), pt(r, 0.50, 0.86)], stroke);
            p.line_segment([pt(r, 0.28, 0.88), pt(r, 0.72, 0.88)], stroke);
        }
        Icon::Documents => {
            p.rect_stroke(
                Rect::from_min_max(pt(r, 0.18, 0.06), pt(r, 0.82, 0.94)),
                2.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            for y in [0.34f32, 0.50, 0.66] {
                p.line_segment([pt(r, 0.30, y), pt(r, 0.70, y)], stroke);
            }
        }
        Icon::Downloads => {
            p.line_segment([pt(r, 0.5, 0.10), pt(r, 0.5, 0.58)], stroke);
            p.add(Shape::convex_polygon(
                vec![pt(r, 0.30, 0.48), pt(r, 0.70, 0.48), pt(r, 0.5, 0.74)],
                color,
                Stroke::NONE,
            ));
            p.line_segment([pt(r, 0.16, 0.90), pt(r, 0.84, 0.90)], stroke);
        }
        Icon::ChevronRight => {
            p.add(Shape::line(
                vec![pt(r, 0.36, 0.16), pt(r, 0.68, 0.50), pt(r, 0.36, 0.84)],
                stroke,
            ));
        }
        Icon::ChevronLeft => {
            p.add(Shape::line(
                vec![pt(r, 0.64, 0.16), pt(r, 0.32, 0.50), pt(r, 0.64, 0.84)],
                stroke,
            ));
        }
        Icon::ChevronDown => {
            p.add(Shape::line(
                vec![pt(r, 0.16, 0.36), pt(r, 0.50, 0.68), pt(r, 0.84, 0.36)],
                stroke,
            ));
        }
        Icon::Close => {
            p.line_segment([pt(r, 0.18, 0.18), pt(r, 0.82, 0.82)], stroke);
            p.line_segment([pt(r, 0.82, 0.18), pt(r, 0.18, 0.82)], stroke);
        }
        Icon::Lock => {
            p.rect_stroke(
                Rect::from_min_max(pt(r, 0.18, 0.46), pt(r, 0.82, 0.92)),
                2.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            let c = pt(r, 0.5, 0.46);
            let radius = r.width() * 0.20;
            let mut pts = Vec::new();
            for i in 0..=16 {
                let a = std::f32::consts::PI + std::f32::consts::PI * (i as f32 / 16.0);
                pts.push(Pos2::new(c.x + radius * a.cos(), c.y + radius * a.sin()));
            }
            p.add(Shape::line(pts, stroke));
        }
        Icon::Archive => {
            p.rect_stroke(
                Rect::from_min_max(pt(r, 0.10, 0.10), pt(r, 0.90, 0.90)),
                2.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            p.line_segment([pt(r, 0.10, 0.36), pt(r, 0.90, 0.36)], stroke);
            p.line_segment([pt(r, 0.42, 0.52), pt(r, 0.58, 0.52)], stroke);
        }
        Icon::Info => {
            let c = pt(r, 0.5, 0.5);
            p.circle_stroke(c, r.width() * 0.40, stroke);
            p.line_segment([pt(r, 0.5, 0.44), pt(r, 0.5, 0.70)], stroke);
            p.circle_filled(pt(r, 0.5, 0.30), w * 0.6, color);
        }
        Icon::Save => {
            p.rect_stroke(
                Rect::from_min_max(pt(r, 0.10, 0.10), pt(r, 0.90, 0.90)),
                2.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            p.rect_filled(Rect::from_min_max(pt(r, 0.28, 0.10), pt(r, 0.72, 0.36)), 1.0, color);
            p.rect_stroke(
                Rect::from_min_max(pt(r, 0.26, 0.54), pt(r, 0.74, 0.90)),
                1.0,
                Stroke::new(w * 0.9, bg),
                egui::StrokeKind::Inside,
            );
        }
        Icon::Edit => {
            p.add(Shape::line(
                vec![pt(r, 0.14, 0.86), pt(r, 0.22, 0.56), pt(r, 0.72, 0.12)],
                stroke,
            ));
            p.add(Shape::line(
                vec![pt(r, 0.56, 0.22), pt(r, 0.84, 0.44)],
                stroke,
            ));
        }
        Icon::Grid => {
            for (x, y) in [(0.10f32, 0.10f32), (0.56, 0.10), (0.10, 0.56), (0.56, 0.56)] {
                let cell = Rect::from_min_max(pt(r, x, y), pt(r, x + 0.34, y + 0.34));
                p.rect_stroke(cell, 2.0, stroke, egui::StrokeKind::Inside);
            }
        }
        Icon::Rows => {
            for y in [0.16f32, 0.44, 0.72] {
                p.rect_filled(
                    Rect::from_min_max(pt(r, 0.10, y), pt(r, 0.90, y + 0.14)),
                    2.0,
                    color,
                );
            }
        }
        Icon::ArrowUp => {
            p.line_segment([pt(r, 0.5, 0.90), pt(r, 0.5, 0.28)], stroke);
            p.add(Shape::convex_polygon(
                vec![pt(r, 0.26, 0.44), pt(r, 0.74, 0.44), pt(r, 0.5, 0.14)],
                color,
                Stroke::NONE,
            ));
        }
        _ => {}
    }
}

/// Convenience: an interactive icon button.
pub fn icon_button(
    ui: &mut Ui,
    icon: Icon,
    size: Vec2,
    fg: Color32,
    bg: Color32,
    hover_bg: Color32,
) -> eframe::egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, eframe::egui::Sense::click());
    let t = super::hover_fill(ui, rect, resp.id.with("hov"), resp.hovered(), 6, hover_bg);
    let pt = super::anim::hover_t_with(ui.ctx(), resp.id.with("press"), resp.is_pointer_button_down_on(), 0.08);
    let edge = (rect.width().min(rect.height()) - 10.0).clamp(10.0, 18.0) - 1.5 * pt;
    let inner = Rect::from_center_size(rect.center(), Vec2::splat(edge));
    paint(ui, inner, icon, super::anim::lerp_color(fg, ui.visuals().override_text_color.unwrap_or(fg), t), bg, 1.4);
    super::focus_ring(ui, &resp, rect);
    resp
}

/// Draw an icon and a label in a row, returning the response.
pub fn labelled(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    fg: Color32,
    bg: Color32,
    text: Color32,
    size: Vec2,
) -> eframe::egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, eframe::egui::Sense::click());
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.min.x + size.y * 0.5, rect.center().y),
        Vec2::splat(size.y * 0.5),
    );
    paint(ui, icon_rect, icon, fg, bg, 1.3);
    ui.painter().text(
        Pos2::new(icon_rect.max.x + 6.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        eframe::egui::FontId::proportional(12.0),
        text,
    );
    resp
}
