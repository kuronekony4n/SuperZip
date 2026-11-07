//! Vector icons drawn with egui primitives.
//!
//! Emoji glyphs are not available in the default font stack, so every icon in
//! the interface is painted from lines and shapes. This keeps the rendering
//! identical on every Windows install and lets the icons inherit the accent
//! colour.

use eframe::egui::{Color32, Pos2, Rect, Shape, Stroke, Ui, Vec2};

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
}

fn pt(r: Rect, x: f32, y: f32) -> Pos2 {
    Pos2::new(r.min.x + r.width() * x, r.min.y + r.height() * y)
}

/// Paint `icon` inside `rect`.
pub fn paint(ui: &Ui, rect: Rect, icon: Icon, color: Color32, bg: Color32, w: f32) {
    let p = ui.painter();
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
            let c = pt(r, 0.5, 0.5);
            p.circle_stroke(c, r.width() * 0.26, stroke);
            for i in 0..8 {
                let a = std::f32::consts::TAU * (i as f32 / 8.0);
                let inner = Pos2::new(
                    c.x + r.width() * 0.32 * a.cos(),
                    c.y + r.width() * 0.32 * a.sin(),
                );
                let outer = Pos2::new(
                    c.x + r.width() * 0.46 * a.cos(),
                    c.y + r.width() * 0.46 * a.sin(),
                );
                p.line_segment([inner, outer], stroke);
            }
        }
        Icon::Sun => {
            let c = pt(r, 0.5, 0.5);
            p.circle_stroke(c, r.width() * 0.22, stroke);
            for i in 0..8 {
                let a = std::f32::consts::TAU * (i as f32 / 8.0);
                let inner = Pos2::new(
                    c.x + r.width() * 0.32 * a.cos(),
                    c.y + r.width() * 0.32 * a.sin(),
                );
                let outer = Pos2::new(
                    c.x + r.width() * 0.46 * a.cos(),
                    c.y + r.width() * 0.46 * a.sin(),
                );
                p.line_segment([inner, outer], stroke);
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
    }
    let _ = Vec2::ZERO;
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
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, eframe::egui::CornerRadius::same(6), hover_bg);
    }
    paint(ui, rect.shrink(4.0), icon, fg, bg, 1.4);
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
