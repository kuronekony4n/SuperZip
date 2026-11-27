//! Minimal translation layer.
//!
//! Strings are keyed by their English text, so a missing translation simply
//! falls back to English. Translation files use the same `KEY = VALUE` format
//! as old superzip `.lang` files (`[SECTION]` headers and `[br]` line breaks are
//! understood), which means an existing old superzip language file can be dropped
//! into `langs/` and used as-is for the strings it shares with SuperZip.

use std::collections::HashMap;
use std::sync::OnceLock;

static TABLE: OnceLock<HashMap<String, String>> = OnceLock::new();

fn table() -> &'static HashMap<String, String> {
    TABLE.get_or_init(|| {
        let mut map = HashMap::new();
        let dir = crate::settings::Settings::config_dir().join("langs");
        let lang = crate::settings::Settings::load().language;
        if lang == "English" {
            return map;
        }
        for candidate in [
            dir.join(format!("{lang}.lang")),
            std::path::PathBuf::from(&lang),
        ] {
            if let Ok(text) = std::fs::read_to_string(&candidate) {
                parse_into(&text, &mut map);
                break;
            }
        }
        map
    })
}

fn parse_into(text: &str, map: &mut HashMap<String, String>) {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('[') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim().replace("[br]", "\n");
        if key.is_empty() || val.is_empty() {
            continue;
        }
        map.insert(key.to_ascii_lowercase(), val);
    }
}

/// Translate an English string; returns it unchanged when no translation exists.
pub fn t(s: &str) -> String {
    if let Some(v) = table().get(&s.to_ascii_lowercase()) {
        v.clone()
    } else {
        s.to_string()
    }
}

/// Available languages: built-in English plus files found in `langs/`.
pub fn available() -> Vec<String> {
    let mut v = vec!["English".to_string()];
    let dir = crate::settings::Settings::config_dir().join("langs");
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) == Some("lang") {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    if stem != "English" {
                        v.push(stem.to_string());
                    }
                }
            }
        }
    }
    v.sort();
    v.dedup();
    v
}

/// Reset the cache (used after changing the language).
pub fn reload() {
    // OnceLock cannot be reset; a process restart applies the new language.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lang_file() {
        let mut m = HashMap::new();
        parse_into(
            "[MENU]\nExtract = Entpacken\nOpen = [br]Oeffnen\n; comment\nbad line\n",
            &mut m,
        );
        assert_eq!(m.get("extract").unwrap(), "Entpacken");
        assert_eq!(m.get("open").unwrap(), "\nOeffnen");
        assert!(!m.contains_key("bad line"));
    }
}
