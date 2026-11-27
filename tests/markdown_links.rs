//! Headless check that links in the Markdown preview are clickable.

use eframe::egui::{self, Pos2};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use superzip::settings::{Accent, Settings};

fn click_at(h: &mut Harness<'_, Option<String>>, pos: Pos2) {
    h.input_mut().events.push(egui::Event::PointerMoved(pos));
    h.run();
    for pressed in [true, false] {
        h.input_mut().events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.run();
    }
}

#[test]
fn markdown_links_click_through() {
    let doc = superzip::markdown::parse("Plain words then [the license](LICENSE.txt)\n\nhttps://example.com/page\n");
    let p = superzip::theme::palette(true, Accent::Blue);
    let mut fonts_ready = false;
    let mut h = Harness::new_ui_state(
        move |ui, clicked: &mut Option<String>| {
            if !fonts_ready {
                superzip::theme::install_fonts(ui.ctx(), &Settings::default());
                fonts_ready = true;
                ui.ctx().request_repaint();
                return;
            }
            if let Some(u) = superzip::ui::markdown::show(ui, &p, &doc) {
                *clicked = Some(u);
            }
        },
        None,
    );
    h.run();

    // Clicking the plain words is not a link.
    let first = h.get_by_label_contains("Plain words").rect();
    click_at(&mut h, Pos2::new(first.min.x as f32 + 6.0, first.center().y as f32));
    assert_eq!(h.state(), &None);

    // The end of the first paragraph is the link text.
    click_at(&mut h, Pos2::new(first.max.x as f32 - 6.0, first.center().y as f32));
    assert_eq!(h.state().as_deref(), Some("LICENSE.txt"));

    // A bare URL paragraph.
    let url = h.get_by_label_contains("example.com").rect();
    click_at(&mut h, Pos2::new(url.min.x as f32 + 20.0, url.center().y as f32));
    assert_eq!(h.state().as_deref(), Some("https://example.com/page"));
}
