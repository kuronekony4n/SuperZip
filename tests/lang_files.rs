//! Translation files: keeps the `langs/English.lang` template in step with
//! the source, and checks every bundled translation against it.
//!
//! The template is regenerated when it is out of date. On CI (`CI` is set)
//! an out-of-date template fails the test instead, so a pull request that
//! changes interface text also updates the template.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use superzip::i18n::{self, extract};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") && p.file_name().is_some_and(|n| n != "tests.rs") {
            out.push(p);
        }
    }
}

/// Every key in the source, grouped by file in a stable order, each key
/// listed once (where it first appears).
fn source_keys() -> Vec<(String, Vec<(String, usize)>)> {
    let mut files = Vec::new();
    rust_files(&root().join("src"), &mut files);
    // Interface files first, so the template reads roughly top-down.
    files.sort_by_key(|p| {
        let rel = p.strip_prefix(root()).unwrap().to_string_lossy().replace('\\', "/");
        let rank = if rel.starts_with("src/ui/") {
            0
        } else if rel.starts_with("src/installer/") || rel.starts_with("src/bin/") {
            2
        } else {
            1
        };
        (rank, rel)
    });
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for f in files {
        let rel = f.strip_prefix(root()).unwrap().to_string_lossy().replace('\\', "/");
        let src = std::fs::read_to_string(&f).unwrap();
        let mut keys = Vec::new();
        for found in extract::keys_in(&src) {
            if seen.insert(found.key.clone()) {
                keys.push((found.key, found.line));
            }
        }
        if !keys.is_empty() {
            out.push((rel, keys));
        }
    }
    out
}

fn render_template(groups: &[(String, Vec<(String, usize)>)]) -> String {
    let mut s = String::new();
    s.push_str("; SuperZip interface text: the template for translations.\n");
    s.push_str(";\n");
    s.push_str("; Generated from the source code by `cargo test --test lang_files`.\n");
    s.push_str("; Do not edit by hand. To start a translation, copy this file to\n");
    s.push_str("; <Language>.lang, fill in @name and @locale, and replace the text after\n");
    s.push_str("; each `=`. See langs/README.md.\n");
    s.push_str("\n");
    s.push_str("@name = English\n");
    s.push_str("@locale = en\n");
    s.push_str("@direction = ltr\n");
    for (file, keys) in groups {
        s.push_str(&format!("\n; ---- {file} ----\n"));
        for (k, _) in keys {
            let k = i18n::escape(k);
            s.push_str(&format!("{k} = {k}\n"));
        }
    }
    s
}

#[test]
fn keys_are_valid() {
    let mut problems = Vec::new();
    for (file, keys) in source_keys() {
        for (k, line) in keys {
            if let Some(why) = extract::key_problem(&k) {
                problems.push(format!("{file}:{line}: {k:?} {why}"));
            }
        }
    }
    assert!(problems.is_empty(), "translation keys that cannot be written to a .lang file:\n{}", problems.join("\n"));
}

#[test]
fn template_is_up_to_date() {
    let path = root().join("langs").join("English.lang");
    let want = render_template(&source_keys());
    let have = std::fs::read_to_string(&path).unwrap_or_default();
    // Compare ignoring line endings (git may check files out with CRLF).
    let want = want.replace("\r\n", "\n");
    if have.replace("\r\n", "\n") == want {
        return;
    }
    if std::env::var_os("CI").is_some() {
        let have = have.replace("\r\n", "\n");
        let first = have
            .lines()
            .zip(want.lines())
            .enumerate()
            .find(|(_, (a, b))| a != b)
            .map(|(i, (a, b))| format!("line {}:\n  file:   {a:?}\n  source: {b:?}", i + 1))
            .unwrap_or_else(|| format!("{} lines in the file, {} from the source", have.lines().count(), want.lines().count()));
        panic!(
            "langs/English.lang is out of date. Run `cargo test --test lang_files` locally and commit the result.\nFirst difference, {first}"
        );
    }
    std::fs::write(&path, &want).unwrap();
    eprintln!("updated {}", path.display());
}

#[test]
fn template_round_trips() {
    // Every key survives being written to and read back from a .lang file.
    let groups = source_keys();
    let parsed = i18n::parse(&render_template(&groups));
    let read: HashSet<&str> = parsed.entries.iter().map(|(k, _)| k.as_str()).collect();
    for (_, keys) in &groups {
        for (k, _) in keys {
            if extract::key_problem(k).is_none() {
                assert!(read.contains(k.as_str()), "key lost in the template: {k:?}");
            }
        }
    }
}

#[test]
fn bundled_translations_match_the_template() {
    let groups = source_keys();
    // Keys match exactly first ("COMMENT" and "Comment" are different keys),
    // then case-insensitively, as at run time.
    let exact: HashSet<&str> = groups.iter().flat_map(|(_, ks)| ks.iter().map(|(k, _)| k.as_str())).collect();
    let folded: HashMap<String, &str> = groups
        .iter()
        .flat_map(|(_, ks)| ks.iter().map(|(k, _)| (k.to_lowercase(), k.as_str())))
        .collect();
    let total = exact.len();
    let mut errors = Vec::new();
    let mut report = BTreeMap::new();
    for e in std::fs::read_dir(root().join("langs")).unwrap().flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "lang") {
            continue;
        }
        let name = p.file_stem().unwrap().to_string_lossy().into_owned();
        if name == "English" {
            continue;
        }
        let text = std::fs::read_to_string(&p).unwrap();
        let file = i18n::parse(&text);
        if file.native.is_none() {
            errors.push(format!("{name}.lang: missing `@name = <the language's own name>`"));
        }
        if file.locale.is_none() {
            errors.push(format!("{name}.lang: missing `@locale = <tag>` (for example de, pt-BR, zh-CN)"));
        }
        let mut seen = HashSet::new();
        let mut translated = 0;
        let mut unknown = 0;
        for (k, v) in &file.entries {
            let english = match exact.get(k.as_str()) {
                Some(e) => *e,
                None => match folded.get(&k.to_lowercase()) {
                    Some(e) => *e,
                    None => {
                        unknown += 1;
                        continue;
                    }
                },
            };
            if !seen.insert(english) {
                errors.push(format!("{name}.lang: duplicate key {k:?}"));
            }
            translated += 1;
            let want = i18n::placeholders(english);
            let got = i18n::placeholders(v);
            if want != got {
                errors.push(format!(
                    "{name}.lang: {k:?}: placeholders {got:?} in the translation, {want:?} in the English text"
                ));
            }
        }
        report.insert(name, (translated, total, unknown));
    }
    for (name, (done, total, unknown)) in &report {
        eprintln!("{name}: {done}/{total} translated, {unknown} unknown keys");
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn rtl_languages_are_marked() {
    for lang in i18n::available() {
        let locale = lang.locale.split('-').next().unwrap_or("").to_ascii_lowercase();
        let expect_rtl = matches!(locale.as_str(), "ar" | "he" | "fa" | "ur");
        assert_eq!(lang.rtl, expect_rtl, "{}: right-to-left should be {expect_rtl}", lang.name);
    }
}
