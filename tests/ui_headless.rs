//! Headless UI tests: drive the real `App` through egui_kittest without
//! opening a window. Settings live in a scratch APPDATA so a developer's
//! own configuration is never read or written.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use eframe::egui::{self, accesskit::Role, Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, Vec2};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use superzip::app::App;
use superzip::settings::ListViewMode;

fn scratch_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("superzip-ui-test-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("SuperZip")).unwrap();
    dir
}

fn sample_zip(dir: &Path) -> PathBuf {
    let path = dir.join("sample.zip");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    let mut names: Vec<String> = ["readme.txt", "report.pdf", "setup.exe", "song.mp3", "data.json", "index.html"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    names.extend((0..30).map(|i| format!("file{i:02}.txt")));
    names.extend(["docs/a.txt".to_string(), "photos/b.png".to_string()]);
    for n in names {
        z.start_file(n, opts).unwrap();
        z.write_all(&[b'x'; 256]).unwrap();
    }
    z.finish().unwrap();
    path
}

fn harness(dir: &Path, settings_json: &str) -> Harness<'static, App> {
    std::fs::write(dir.join("SuperZip").join("settings.json"), settings_json).unwrap();
    // SAFETY: single test thread touches the environment (one #[test]).
    unsafe { std::env::set_var("APPDATA", dir) };
    Harness::builder()
        .with_size(Vec2::new(1280.0, 820.0))
        // Real-time frames, so double-clicks fall inside egui's 0.3 s window.
        .with_step_dt(1.0 / 60.0)
        .build_eframe(|cc| App::new(cc))
}

fn open(h: &mut Harness<'static, App>, path: PathBuf) {
    h.state_mut().open_archive(path);
    for _ in 0..400 {
        h.step();
        if h.state().has_archive() && h.state().pending_open.is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(h.state().has_archive(), "archive did not open");
    for _ in 0..5 {
        h.step();
    }
}

fn steps(h: &mut Harness<'static, App>, n: usize) {
    for _ in 0..n {
        h.step();
    }
}

fn ctrl_wheel(h: &mut Harness<'static, App>, at: Pos2, notches: f32) {
    h.event(Event::PointerMoved(at));
    h.step();
    h.event_modifiers(
        Event::MouseWheel { unit: MouseWheelUnit::Line, delta: Vec2::new(0.0, notches), modifiers: Modifiers::CTRL | Modifiers::COMMAND },
        Modifiers::CTRL | Modifiers::COMMAND,
    );
    steps(h, 3);
}

#[test]
fn file_list_views_zoom_menus_and_marquee() {
    let dir = scratch_dir();
    let zip = sample_zip(&dir);
    // Motion off keeps every transition to a single frame.
    let mut h = harness(
        &dir,
        r#"{"list_view":"Details","icon_size":16,"show_start_screen":false,"motion":"Off"}"#,
    );
    open(&mut h, zip);

    // Every view renders without panicking and reports a sane layout.
    for v in ListViewMode::ALL {
        h.state_mut().settings.set_view(v);
        steps(&mut h, 3);
        let lay = h.state().list_layout;
        assert!(lay.total > 0, "{v:?}: no rows laid out");
        assert!(lay.pitch > 0.0, "{v:?}: zero pitch");
        if v == ListViewMode::Details {
            assert_eq!(lay.per_row, 1);
        } else {
            assert!(lay.per_row >= 1);
        }
    }

    // Ctrl+wheel in Details walks up through the icon views...
    h.state_mut().settings.set_view(ListViewMode::Details);
    steps(&mut h, 3);
    let center = h.state().list_layout.rect.center();
    let mut seen = vec![h.state().settings.list_view];
    for _ in 0..14 {
        ctrl_wheel(&mut h, center, 1.0);
        let v = h.state().settings.list_view;
        if seen.last() != Some(&v) {
            seen.push(v);
        }
    }
    assert_eq!(
        seen,
        vec![
            ListViewMode::Details,
            ListViewMode::SmallIcons,
            ListViewMode::MediumIcons,
            ListViewMode::LargeIcons,
            ListViewMode::ExtraLargeIcons,
        ],
        "zooming in should step through every view in order"
    );
    assert!(h.state().settings.icon_size <= superzip::settings::ICON_SIZE_MAX);
    // ...and back down to Details.
    for _ in 0..20 {
        ctrl_wheel(&mut h, center, -1.0);
    }
    assert_eq!(h.state().settings.list_view, ListViewMode::Details);
    assert_eq!(h.state().settings.icon_size, superzip::settings::ICON_SIZE_MIN);

    // Plain wheel scrolls, it must not zoom.
    h.event(Event::MouseWheel { unit: MouseWheelUnit::Line, delta: Vec2::new(0.0, -3.0), modifiers: Modifiers::NONE });
    steps(&mut h, 3);
    assert_eq!(h.state().settings.list_view, ListViewMode::Details);

    // Toolbar View dropdown switches views.
    h.get_by_role_and_label(Role::ComboBox, "View").click();
    steps(&mut h, 3);
    h.get_by_role_and_label(Role::RadioButton, "Large icons").click();
    steps(&mut h, 3);
    assert_eq!(h.state().settings.list_view, ListViewMode::LargeIcons);

    // Status-bar toggle goes back to Details.
    h.get_by_label("Details").click();
    steps(&mut h, 3);
    assert_eq!(h.state().settings.list_view, ListViewMode::Details);

    // Keyboard shortcut Ctrl+Shift+3 = Medium icons.
    h.event(Event::Key {
        key: egui::Key::Num3,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND | Modifiers::SHIFT,
    });
    steps(&mut h, 2);
    assert_eq!(h.state().settings.list_view, ListViewMode::MediumIcons);

    // Marquee: drag from empty space below the tiles up over them.
    steps(&mut h, 3);
    let lay = h.state().list_layout;
    let last = lay.item_rect(lay.total - 1);
    let start = Pos2::new(lay.rect.max.x - 10.0, (last.max.y + 30.0).min(lay.rect.max.y - 5.0));
    assert!(start.y > last.max.y, "need empty space below the last tile");
    h.state_mut().selection.clear();
    h.event(Event::PointerMoved(start));
    h.step();
    h.event(Event::PointerButton { pos: start, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    let target = Pos2::new(lay.rect.min.x + 20.0, last.min.y - 5.0);
    for k in 1..=10 {
        let t = k as f32 / 10.0;
        h.event(Event::PointerMoved(start + (target - start) * t));
        h.step();
    }
    let picked = h.state().selection.len();
    h.event(Event::PointerButton { pos: target, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    steps(&mut h, 2);
    assert!(picked >= 2, "marquee should select the tiles it crosses (got {picked})");

    // Clicking empty space clears the selection.
    h.event(Event::PointerMoved(start));
    h.step();
    h.event(Event::PointerButton { pos: start, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    h.event(Event::PointerButton { pos: start, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    steps(&mut h, 2);
    assert!(h.state().selection.is_empty(), "click on empty space should clear the selection");

    column_dividers(&mut h);

    let _ = std::fs::remove_dir_all(&dir);
}

fn press(h: &mut Harness<'static, App>, at: Pos2, down: bool) {
    h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: down, modifiers: Modifiers::NONE });
    h.step();
}

fn drag(h: &mut Harness<'static, App>, from: Pos2, dx: f32) {
    h.event(Event::PointerMoved(from));
    h.step();
    press(h, from, true);
    for k in 1..=8 {
        h.event(Event::PointerMoved(from + Vec2::new(dx * k as f32 / 8.0, 0.0)));
        h.step();
    }
    press(h, from + Vec2::new(dx, 0.0), false);
    steps(h, 2);
}

/// (label, x, width) of the Details columns as the header lays them out.
fn header_columns(h: &Harness<'static, App>) -> (egui::Rect, Vec<(&'static str, f32, f32)>) {
    let rect: egui::Rect = h
        .ctx
        .data(|d| d.get_temp(egui::Id::new("details_header_rect")))
        .expect("Details header was not drawn");
    (rect, h.state().details_column_layout(rect.width()))
}

fn divider(rect: egui::Rect, cols: &[(&'static str, f32, f32)], label: &str) -> Pos2 {
    let (_, x, w) = *cols.iter().find(|c| c.0 == label).unwrap();
    Pos2::new(rect.min.x + x + w, rect.center().y)
}

/// Explorer behaviour: the divider on a column's right edge resizes that
/// column (following the pointer) and shifts the columns after it.
fn column_dividers(h: &mut Harness<'static, App>) {
    h.state_mut().settings.set_view(ListViewMode::Details);
    h.state_mut().settings.columns.widths.clear();
    steps(h, 3);
    let (rect, before) = header_columns(h);
    let name_w = before[0].2;
    let orig_x = before.iter().find(|c| c.0 == "Original").unwrap().1;

    // Name | Original divider dragged left by 120.
    drag(h, divider(rect, &before, "Name"), -120.0);
    let (_, after) = header_columns(h);
    let name_after = after[0].2;
    assert!((name_after - (name_w - 120.0)).abs() < 1.5, "Name should follow the pointer: {name_w} -> {name_after}");
    let orig_after = after.iter().find(|c| c.0 == "Original").unwrap();
    assert!((orig_after.1 - (orig_x - 120.0)).abs() < 1.5, "Original should shift with the divider");
    assert!((orig_after.2 - 82.0).abs() < 0.5, "Original keeps its own width");

    // Original's right divider dragged left by 30 narrows Original only.
    drag(h, divider(rect, &after, "Original"), -30.0);
    let (_, after2) = header_columns(h);
    let o = after2.iter().find(|c| c.0 == "Original").unwrap();
    assert!((o.2 - 52.0).abs() < 1.5, "Original should be 52 wide, got {}", o.2);
    assert!((after2[0].2 - name_after).abs() < 0.5, "Name must not change");

    // Double-click a divider auto-fits that column to its content. Let a
    // second pass first so earlier clicks don't make this a triple-click.
    steps(h, 60);
    let d = divider(rect, &after2, "Original");
    h.event(Event::PointerMoved(d));
    h.step();
    for _ in 0..2 {
        press(h, d, true);
        press(h, d, false);
    }
    steps(h, 2);
    let (_, fitted) = header_columns(h);
    let o = fitted.iter().find(|c| c.0 == "Original").unwrap();
    assert!(o.2 > 52.0 && o.2 < 200.0, "auto-fit width looks wrong: {}", o.2);
}
