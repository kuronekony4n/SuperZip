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
    unsafe {
        std::env::set_var("APPDATA", dir);
        std::env::set_var("XDG_CONFIG_HOME", dir);
    }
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
    menus_hug_content(&mut h);
    shortcuts_in_app(&mut h);
    comment_pane(&mut h, &dir);
    create_dialog_methods(&mut h, &dir);
    drop(h);
    context_menu_extract(&dir);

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

/// Menus and submenus size to their widest row instead of growing to the
/// popup's maximum width.
fn menus_hug_content(h: &mut Harness<'static, App>) {
    steps(h, 60);
    h.get_by_label("Options").click();
    steps(h, 4);
    let settings_row = h.get_by_label("Settings…").rect();
    let longest = h.get_by_label("Check malware before extraction (AMSI)").rect();
    assert!(
        (settings_row.width() - longest.width()).abs() < 1.0,
        "rows in one menu share a width ({} vs {})",
        settings_row.width(),
        longest.width()
    );
    assert!(settings_row.width() < 420.0, "Options menu is too wide: {}", settings_row.width());

    // Hover the Accent Colour submenu and measure it.
    h.get_by_label("Accent Colour").hover();
    steps(h, 6);
    let blue = h.get_by_label("Blue").rect();
    assert!(blue.width() < 240.0, "Accent submenu is too wide: {}", blue.width());
    // Width must be stable across frames (no growth feedback).
    steps(h, 20);
    let blue2 = h.get_by_label("Blue").rect();
    assert!((blue2.width() - blue.width()).abs() < 0.5, "submenu width drifted: {} -> {}", blue.width(), blue2.width());
    h.event(Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
    steps(h, 3);
}

/// The archive comment shows at the bottom of the navigation pane and can
/// be hidden from View › Archive Comment.
/// The New Archive dialog offers a method only for ZIP and 7z, warns about
/// 7z methods stock 7-Zip can't open, and passes the pick to the plan.
fn create_dialog_methods(h: &mut Harness<'static, App>, dir: &Path) {
    use superzip::engine::Method;
    use superzip::format::Format;
    let src = dir.join("method-src.txt");
    std::fs::write(&src, b"method picker").unwrap();
    h.state_mut().open_create_dialog(vec![src]);
    let set_format = |h: &mut Harness<'static, App>, f: Format| {
        h.state_mut().dialogs.create.as_mut().unwrap().format = f;
        steps(h, 3);
    };

    set_format(h, Format::Tar);
    assert!(h.query_by_label("Compression method").is_none(), "TAR has no method choice");

    set_format(h, Format::Zip);
    assert!(h.query_by_label("Compression method").is_some());
    h.get_by_value("Deflate").click();
    steps(h, 3);
    h.get_by_label("Deflate (Zopfli, slow)").click();
    steps(h, 3);
    assert_eq!(h.state().dialogs.create.as_ref().unwrap().method, Method::Zopfli);
    assert!(h.query_by_label_contains("many times longer").is_some());

    // Zopfli is ZIP only: 7z falls back to its default.
    set_format(h, Format::SevenZ);
    assert_eq!(h.state().dialogs.create.as_ref().unwrap().method, Method::Lzma2);
    assert!(h.query_by_label_contains("Standard 7-Zip cannot open").is_none());
    h.state_mut().dialogs.create.as_mut().unwrap().method = Method::Brotli;
    steps(h, 3);
    assert!(h.query_by_label_contains("Standard 7-Zip cannot open").is_some());

    h.state_mut().dialogs.create = None;
    steps(h, 3);
}

fn comment_pane(h: &mut Harness<'static, App>, dir: &Path) {
    let path = dir.join("commented.zip");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    z.start_file("a.txt", zip::write::SimpleFileOptions::default()).unwrap();
    z.write_all(b"a").unwrap();
    z.set_comment("Dataset notes: kangmuu style, 50 images").unwrap();
    z.finish().unwrap();
    open(h, path);
    steps(h, 6);
    assert!(h.query_by_label("COMMENT").is_some(), "comment header missing");
    assert!(
        h.query_by_label_contains("Dataset notes: kangmuu style").is_some(),
        "comment text missing from the navigation pane"
    );
    h.state_mut().settings.show_comment_pane = false;
    steps(h, 6);
    assert!(h.query_by_label("COMMENT").is_none(), "comment pane should hide");
    h.state_mut().settings.show_comment_pane = true;
}

/// `superzip.exe --extract-to-folder <archive>` (Explorer context menu)
/// opens the archive, extracts it into "<name>\" and marks itself done.
fn context_menu_extract(dir: &Path) {
    let src = dir.join("ctx-src");
    std::fs::create_dir_all(&src).unwrap();
    let zip = src.join("photos.zip");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
    for n in ["a.txt", "sub/b.txt"] {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"hello").unwrap();
    }
    z.finish().unwrap();
    superzip::cli_actions::set_args(vec!["--extract-to-folder".into(), zip.to_string_lossy().into_owned()]);
    let mut h = harness(dir, r#"{"show_start_screen":false,"motion":"Off","open_folder_after_extract":false}"#);
    let out = src.join("photos");
    for _ in 0..600 {
        h.step();
        if out.join("sub").join("b.txt").exists() && h.state().job.is_none() && h.state().cli_action.is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(std::fs::read_to_string(out.join("a.txt")).unwrap(), "hello");
    assert_eq!(std::fs::read_to_string(out.join("sub").join("b.txt")).unwrap(), "hello");
    assert!(h.state().cli_action.is_none(), "action should have run");
}

const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };

fn key(h: &mut Harness<'static, App>, key: egui::Key, modifiers: Modifiers) {
    for pressed in [true, false] {
        h.event(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
        h.step();
    }
    steps(h, 2);
}

fn toast_texts(h: &Harness<'static, App>) -> String {
    h.state().toasts.iter().map(|t| t.text.clone()).collect::<Vec<_>>().join(" | ")
}

/// Every shortcut that doesn't open a native Windows dialog or start a
/// process (those are covered by the mapping test in src/shortcuts.rs).
fn shortcuts_in_app(h: &mut Harness<'static, App>) {
    use egui::Key;
    steps(h, 30);
    let none = Modifiers::NONE;

    key(h, Key::F1, none);
    assert!(h.state().dialogs.about, "F1 opens About");
    // Shortcuts are ignored while a dialog is open.
    key(h, Key::F5, none);
    assert!(!h.state().dialogs.settings, "F5 must not fire over a dialog");
    key(h, Key::Escape, none);
    assert!(!h.state().dialogs.about, "Esc closes the dialog");

    key(h, Key::F5, none);
    assert!(h.state().dialogs.settings, "F5 opens Settings");
    key(h, Key::Escape, none);
    assert!(!h.state().dialogs.settings);

    let tree = h.state().settings.show_tree;
    key(h, Key::F7, none);
    assert_eq!(h.state().settings.show_tree, !tree, "F7 toggles the navigation pane");
    key(h, Key::F7, none);
    assert_eq!(h.state().settings.show_tree, tree);

    key(h, Key::F, CTRL);
    assert!(h.state().dialogs.find, "Ctrl+F opens Find");
    key(h, Key::Escape, none);
    assert!(!h.state().dialogs.find);

    key(h, Key::E, CTRL);
    assert!(h.state().dialogs.extract.is_some(), "Ctrl+E opens Extract");
    key(h, Key::Escape, none);
    assert!(h.state().dialogs.extract.is_none());

    h.state_mut().selection = ["readme.txt".to_string()].into_iter().collect();
    steps(h, 2);
    key(h, Key::F2, none);
    assert!(h.state().dialogs.rename.is_some(), "F2 renames the selected file");
    key(h, Key::Escape, none);
    assert!(h.state().dialogs.rename.is_none());

    key(h, Key::Delete, none);
    assert!(h.state().confirm.is_some(), "Del asks before deleting");
    h.state_mut().confirm = None;
    steps(h, 2);

    h.state_mut().toasts.clear();
    key(h, Key::T, CTRL);
    for _ in 0..300 {
        h.step();
        if h.state().job.is_none() && !h.state().toasts.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(toast_texts(h).contains("No errors found"), "Ctrl+T tests the archive: {}", toast_texts(h));

    h.state_mut().toasts.clear();
    key(h, Key::I, CTRL);
    let t = toast_texts(h);
    assert!(
        ["No malware detected", "Malware detected", "unavailable", "scan failed"].iter().any(|v| t.contains(v)),
        "Ctrl+I runs the antimalware scan: {t}"
    );

    key(h, Key::R, CTRL);
    assert!(h.state().has_archive(), "Ctrl+R refreshes and keeps the archive open");

    // Typing in the search box: shortcuts stay out of the way.
    h.get_by_role(egui::accesskit::Role::TextInput).click();
    steps(h, 2);
    key(h, Key::F5, none);
    assert!(!h.state().dialogs.settings, "F5 must not fire while typing");
    key(h, Key::Escape, none); // leaves the text box
    steps(h, 2);

    key(h, Key::F6, none);
    assert!(!h.state().has_archive(), "F6 goes back to the start screen");
}
