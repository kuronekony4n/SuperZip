//! Switching the interface language at run time, headless. A separate test
//! binary (its own process), because the language is global state and the
//! other UI tests look widgets up by their English labels.

use std::path::PathBuf;

use eframe::egui::Vec2;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use superzip::app::App;
use superzip::i18n;

fn scratch_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("superzip-i18n-test-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("SuperZip")).unwrap();
    dir
}

fn switch(h: &mut Harness<'static, App>, lang: &str) {
    let ctx = h.ctx.clone();
    h.state_mut().settings.language = lang.to_string();
    h.state_mut().apply_settings(&ctx);
    for _ in 0..4 {
        h.step();
    }
}

#[test]
fn language_switches_without_restart() {
    let dir = scratch_dir();
    std::fs::write(
        dir.join("SuperZip").join("settings.json"),
        r#"{"language":"English","show_start_screen":false,"motion":"Off"}"#,
    )
    .unwrap();
    // SAFETY: the only test in this binary, so nothing else reads the environment.
    unsafe {
        std::env::set_var("APPDATA", &dir);
        std::env::set_var("XDG_CONFIG_HOME", &dir);
    }
    let mut h = Harness::builder()
        .with_size(Vec2::new(1280.0, 820.0))
        .build_eframe(|cc| App::new(cc));
    for _ in 0..4 {
        h.step();
    }

    // English: the menu bar and toolbar use the built-in text.
    h.get_by_label("File");
    h.get_by_label("Extract");

    // German: the very next frames draw in German.
    switch(&mut h, "German");
    assert_eq!(i18n::language(), "German");
    assert!(!i18n::is_rtl());
    h.get_by_label("Datei");
    h.get_by_label("Entpacken");
    assert!(h.query_by_label("Extract").is_none());

    // Arabic: right-to-left, labels shaped and in visual order.
    switch(&mut h, "Arabic");
    assert!(i18n::is_rtl());
    let extract = i18n::t("Extract").to_string();
    assert_ne!(extract, "Extract");
    h.get_by_label(&extract);

    // Back to English.
    switch(&mut h, "English");
    assert!(!i18n::is_rtl());
    h.get_by_label("Extract");

    // The choice was saved.
    let saved = std::fs::read_to_string(dir.join("SuperZip").join("settings.json")).unwrap();
    assert!(saved.contains("\"language\": \"English\""), "{saved}");
    let _ = std::fs::remove_dir_all(&dir);

    every_bundled_language_loads();
}

/// Part of the test above: the language is global, so the two must not run
/// at the same time.
fn every_bundled_language_loads() {
    for lang in i18n::available() {
        assert!(i18n::set_language(&lang.name), "{} did not load", lang.name);
        if lang.name != i18n::ENGLISH {
            assert_ne!(i18n::t("Extract"), "Extract", "{}: \"Extract\" is not translated", lang.name);
            // Placeholders survive translation.
            let s = superzip::trf!("{} file(s)", 42);
            assert!(s.contains("42"), "{}: {s}", lang.name);
        }
    }
    i18n::set_language(i18n::ENGLISH);
}
