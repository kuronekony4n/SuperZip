//! Draws a parsed [`crate::markdown::Doc`] and link-aware text.
//!
//! Text is laid out as one galley per block and shown through a selectable
//! `Label`, so it can still be selected and copied. Links are found by
//! mapping the pointer to a character in that galley.

use std::ops::Range;

use eframe::egui::{
    self, text::LayoutJob, Align2, Color32, CornerRadius, FontId, Galley, Pos2, Rect, Response,
    Sense, Stroke, TextFormat, Ui, Vec2,
};

use crate::markdown::{Align, Block, Body, Doc, Marker, Span, CODE, EM, IMAGE, STRIKE, STRONG};
use crate::theme::{bold_font, Palette};

/// Link target for a range of characters (not bytes) in a galley.
pub type Links = Vec<(Range<usize>, String)>;

const BODY: f32 = 13.0;
const MONO: f32 = 12.0;
const INDENT: f32 = 20.0;
const QUOTE: f32 = 14.0;

/// The link under the pointer, if any: shows a pointing hand and the target
/// as a tooltip. Returns the target when it was clicked.
pub fn link_hit(ui: &Ui, resp: &Response, galley: &Galley, origin: Pos2, links: &Links) -> Option<String> {
    if links.is_empty() {
        return None;
    }
    let pos = resp.hover_pos()?;
    let local = pos - origin;
    // Only over actual text, not the empty end of a row.
    galley.rows.iter().find(|r| r.rect().contains(local.to_pos2()))?;
    let cursor = galley.cursor_from_pos(local);
    // The cursor sits between characters; step back if it is right of the pointer.
    let mut idx = cursor.index;
    if idx > 0 && galley.pos_from_cursor(cursor).min.x > local.x {
        idx -= 1;
    }
    let (_, url) = links.iter().find(|(r, _)| r.contains(&idx))?;
    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    resp.clone().on_hover_text_at_pointer(url);
    resp.clicked().then(|| url.clone())
}

/// Show a laid-out job as a selectable label; returns a clicked link.
pub fn linked_label(ui: &mut Ui, mut job: LayoutJob, links: &Links, wrap: bool) -> Option<String> {
    job.wrap.max_width = if wrap { ui.available_width().max(20.0) } else { f32::INFINITY };
    job.halign = egui::Align::LEFT;
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let resp = ui.add(egui::Label::new(egui::WidgetText::Galley(galley.clone())).sense(Sense::click()));
    link_hit(ui, &resp, &galley, resp.rect.min, links)
}

/// Format for a run of plain text with links, as used by the text preview.
pub fn link_format(font: &FontId, p: &Palette) -> TextFormat {
    TextFormat {
        font_id: font.clone(),
        color: p.accent,
        underline: Stroke::new(1.0_f32, crate::ui::anim::with_alpha(p.accent, 0.55)),
        ..Default::default()
    }
}

/// Build a job for `text` with the byte ranges in `links` styled as links.
/// `links` must be sorted and lie within `text`.
pub fn text_job(text: &str, offset: usize, links: &[Range<usize>], font: &FontId, color: Color32, p: &Palette) -> (LayoutJob, Links) {
    let mut job = LayoutJob::default();
    let plain = TextFormat::simple(font.clone(), color);
    let link = link_format(font, p);
    let mut out = Links::new();
    let mut at = 0;
    let mut chars = 0;
    for r in links {
        let (s, e) = (r.start.saturating_sub(offset), r.end.saturating_sub(offset).min(text.len()));
        if s < at || s >= e {
            continue;
        }
        let before = &text[at..s];
        job.append(before, 0.0, plain.clone());
        chars += before.chars().count();
        let url = &text[s..e];
        let n = url.chars().count();
        job.append(url, 0.0, link.clone());
        out.push((chars..chars + n, url.to_string()));
        chars += n;
        at = e;
    }
    job.append(&text[at..], 0.0, plain);
    (job, out)
}

fn span_job(spans: &[Span], size: f32, bold: bool, color: Color32, p: &Palette) -> (LayoutJob, Links) {
    let mut job = LayoutJob::default();
    let mut links = Links::new();
    let mut chars = 0;
    for s in spans {
        let mut fmt = TextFormat {
            font_id: if s.style & CODE != 0 {
                FontId::monospace(size - 1.0)
            } else if bold || s.style & STRONG != 0 {
                bold_font(size)
            } else {
                FontId::proportional(size)
            },
            color: if bold || s.style & STRONG != 0 { p.text } else { color },
            italics: s.style & (EM | IMAGE) != 0,
            ..Default::default()
        };
        if s.style & CODE != 0 {
            fmt.background = if p.dark { p.hover } else { p.surface_sunken };
            fmt.expand_bg = 1.0;
        }
        if s.style & STRIKE != 0 {
            fmt.strikethrough = Stroke::new(1.0_f32, color);
        }
        if s.style & IMAGE != 0 {
            fmt.color = p.text_muted;
        }
        let n = s.text.chars().count();
        if let Some(url) = &s.link {
            fmt.color = p.accent;
            fmt.underline = Stroke::new(1.0_f32, crate::ui::anim::with_alpha(p.accent, 0.55));
            links.push((chars..chars + n, url.clone()));
        }
        job.append(&s.text, 0.0, fmt);
        chars += n;
    }
    (job, links)
}

fn heading_size(level: u8) -> f32 {
    match level {
        1 => 21.0,
        2 => 18.0,
        3 => 15.5,
        4 => 14.0,
        _ => 13.0,
    }
}

/// Space above a block, given the one before it.
fn gap_before(b: &Block, prev: Option<&Block>) -> f32 {
    let Some(prev) = prev else { return 0.0 };
    match &b.body {
        Body::Heading(level, _) => {
            if *level <= 2 {
                18.0
            } else {
                14.0
            }
        }
        _ if matches!(prev.body, Body::Heading(..)) => 6.0,
        // Items in one list sit close together.
        _ if b.depth > 0 && prev.depth > 0 => 4.0,
        _ => 10.0,
    }
}

/// Draw the document. Returns a clicked link target.
pub fn show(ui: &mut Ui, p: &Palette, doc: &Doc) -> Option<String> {
    let mut clicked = None;
    ui.spacing_mut().item_spacing = Vec2::new(0.0, 0.0);
    let mut prev: Option<&Block> = None;
    for (i, b) in doc.blocks.iter().enumerate() {
        let gap = gap_before(b, prev);
        ui.add_space(gap);
        let quote_w = b.quote as f32 * QUOTE;
        let left = quote_w + b.depth as f32 * INDENT;
        let color = if b.quote > 0 { p.text_muted } else { p.text };
        let mut first_row: Option<f32> = None;
        let resp = egui::Frame::new()
            .inner_margin(egui::Margin {
                left: left.min(120.0) as i8,
                ..Default::default()
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                match &b.body {
                    Body::Heading(level, spans) => {
                        let size = heading_size(*level);
                        let (job, links) = span_job(spans, size, true, p.text, p);
                        let top = ui.cursor().min.y;
                        if let Some(u) = linked_label(ui, job, &links, true) {
                            clicked = Some(u);
                        }
                        first_row = Some(top + size * 0.65);
                        if *level <= 2 {
                            ui.add_space(5.0);
                            let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
                            ui.painter().rect_filled(r, CornerRadius::ZERO, p.border);
                        }
                    }
                    Body::Para(spans) => {
                        let (job, links) = span_job(spans, BODY, false, color, p);
                        let top = ui.cursor().min.y;
                        if spans.is_empty() {
                            ui.add_space(BODY * 1.3);
                        } else if let Some(u) = linked_label(ui, job, &links, true) {
                            clicked = Some(u);
                        }
                        first_row = Some(top + BODY * 0.68);
                    }
                    Body::Code { text, .. } => {
                        egui::Frame::new()
                            .fill(if p.dark { p.surface_alt } else { p.surface_sunken })
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                egui::ScrollArea::horizontal()
                                    .id_salt(("md_code", i))
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        let mut job = LayoutJob::single_section(
                                            text.clone(),
                                            TextFormat::simple(FontId::monospace(MONO), p.text),
                                        );
                                        job.wrap.max_width = f32::INFINITY;
                                        ui.add(egui::Label::new(job).extend());
                                    });
                            });
                    }
                    Body::Rule => {
                        ui.add_space(4.0);
                        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
                        ui.painter().rect_filled(r, CornerRadius::ZERO, p.border_strong);
                        ui.add_space(4.0);
                    }
                    Body::Table { align, head, rows } => {
                        if let Some(u) = table(ui, p, i, align, head, rows) {
                            clicked = Some(u);
                        }
                    }
                }
            })
            .response;
        let rect = resp.rect;

        // Quote bars, joined to the previous quoted block.
        for q in 0..b.quote {
            let joined = prev.map(|pb| pb.quote > q).unwrap_or(false);
            let x = rect.min.x + q as f32 * QUOTE + 3.0;
            let top = if joined { rect.min.y - gap } else { rect.min.y };
            ui.painter().rect_filled(
                Rect::from_min_max(Pos2::new(x, top), Pos2::new(x + 3.0, rect.max.y)),
                CornerRadius::same(1),
                crate::ui::anim::with_alpha(p.accent, 0.45),
            );
        }
        // List marker in the gutter left of the first line.
        if let (Some(marker), Some(y)) = (b.marker, first_row) {
            let x = rect.min.x + left - 10.0;
            match marker {
                Marker::Bullet => {
                    let filled = b.depth % 2 == 1;
                    let c = Pos2::new(x, y);
                    if filled {
                        ui.painter().circle_filled(c, 2.6, p.text_muted);
                    } else {
                        ui.painter().circle_stroke(c, 2.4, Stroke::new(1.2_f32, p.text_muted));
                    }
                }
                Marker::Number(n) => {
                    ui.painter().text(
                        Pos2::new(x + 4.0, y),
                        Align2::RIGHT_CENTER,
                        format!("{n}."),
                        FontId::proportional(BODY),
                        p.text_muted,
                    );
                }
                Marker::Task(done) => {
                    let r = Rect::from_center_size(Pos2::new(x - 1.0, y), Vec2::splat(12.0));
                    if done {
                        ui.painter().rect_filled(r, CornerRadius::same(3), p.accent);
                        crate::ui::icons::paint(ui, r.shrink(1.5), crate::ui::icons::Icon::Check, p.accent_text, p.accent, 1.6);
                    } else {
                        ui.painter().rect_stroke(r, CornerRadius::same(3), Stroke::new(1.2_f32, p.border_strong), egui::StrokeKind::Inside);
                    }
                }
            }
        }
        prev = Some(b);
    }
    ui.add_space(8.0);
    clicked
}

fn table(ui: &mut Ui, p: &Palette, i: usize, align: &[Align], head: &[Vec<Span>], rows: &[Vec<Vec<Span>>]) -> Option<String> {
    let mut clicked = None;
    egui::Frame::new()
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            egui::ScrollArea::horizontal()
                .id_salt(("md_table", i))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    egui::Grid::new(("md_grid", i))
                        .spacing(Vec2::new(18.0, 7.0))
                        .striped(true)
                        .show(ui, |ui| {
                            let mut cell = |ui: &mut Ui, spans: &[Span], col: usize, bold: bool| {
                                let (job, links) = span_job(spans, BODY - 0.5, bold, p.text, p);
                                // All cells top-aligned so a row shares one baseline.
                                let layout = egui::Layout::top_down(match align.get(col) {
                                    Some(Align::Right) => egui::Align::Max,
                                    Some(Align::Center) => egui::Align::Center,
                                    _ => egui::Align::Min,
                                });
                                ui.with_layout(layout, |ui| {
                                    if let Some(u) = linked_label(ui, job, &links, false) {
                                        clicked = Some(u);
                                    }
                                });
                            };
                            for (c, h) in head.iter().enumerate() {
                                cell(ui, h, c, true);
                            }
                            ui.end_row();
                            for row in rows {
                                for (c, spans) in row.iter().enumerate() {
                                    cell(ui, spans, c, false);
                                }
                                ui.end_row();
                            }
                        });
                });
        });
    clicked
}
