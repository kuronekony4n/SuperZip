//! Interface translations.
//!
//! Strings are keyed by their English text, so a missing translation simply
//! falls back to English. Translations are plain `KEY = VALUE` `.lang` files:
//! the ones in the repository's `langs` folder are compiled into the program,
//! and files in the `langs` folder inside the configuration folder add new
//! languages or override bundled ones.
//!
//! In code, user-visible text goes through:
//!
//! * [`tr!`](crate::tr) for a fixed string: `ui.label(tr!("Extract"))`
//! * [`trf!`](crate::trf) for a string with `{}` placeholders:
//!   `trf!("{} files selected", n)`. Translations may reorder arguments
//!   with `{0}`, `{1}`, …
//! * [`tk!`](crate::tk) to mark a string that is translated later, for
//!   example a label stored in a table and passed to [`t`] when shown.
//!
//! Menu helpers (`mi`, `submenu`, `menu_button`, …) translate their label
//! themselves, because they pick the menu icon from the English text.
//!
//! The template `langs/English.lang` lists every key; it is generated from
//! these markers by `cargo test` (see [`extract`]).
//!
//! The language can change at any time with [`set_language`]; the next frame
//! draws in the new language. Right-to-left languages are shaped and put in
//! visual order here (see [`rtl`]), because egui lays text out left to right.

pub mod extract;
pub mod rtl;

use std::collections::HashMap;
use std::fmt::Display;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::RwLock;

/// Translate a fixed English string. Returns `&'static str`.
#[macro_export]
macro_rules! tr {
    ($s:literal) => {
        $crate::i18n::t($s)
    };
}

/// Translate an English template with `{}` placeholders and fill it in.
/// Returns `String`.
#[macro_export]
macro_rules! trf {
    ($s:literal $(, $arg:expr)* $(,)?) => {
        $crate::i18n::tf($s, &[$(&$arg as &dyn ::std::fmt::Display),*])
    };
}

/// Mark an English string for the translation template without translating
/// it yet (it is translated where it is shown, with [`t`]).
#[macro_export]
macro_rules! tk {
    ($s:literal) => {
        $s
    };
}

/// Name of the built-in language.
pub const ENGLISH: &str = "English";

#[derive(Clone, Copy)]
struct Entry {
    /// The translation as written, used as a template by [`tf`].
    logical: &'static str,
    /// What is drawn: the same as `logical` for left-to-right languages,
    /// shaped and in visual order for right-to-left ones.
    visual: &'static str,
}

struct Table {
    name: String,
    rtl: bool,
    locale: String,
    exact: HashMap<String, Entry>,
    folded: HashMap<String, Entry>,
}

/// The active table; `None` is English. Tables are leaked on purpose: they
/// are small, change rarely, and leaking lets [`t`] hand out `&'static str`.
static CURRENT: RwLock<Option<&'static Table>> = RwLock::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);

fn current() -> Option<&'static Table> {
    *CURRENT.read().unwrap_or_else(|e| e.into_inner())
}

/// A `.lang` file, parsed.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct LangFile {
    /// `@name`: the language's own name ("Deutsch").
    pub native: Option<String>,
    /// `@locale`: BCP 47 tag ("de", "zh-CN"), used to match the system
    /// language and pick fonts.
    pub locale: Option<String>,
    /// `@direction = rtl`.
    pub rtl: Option<bool>,
    /// Translations in file order: (English key, translation).
    pub entries: Vec<(String, String)>,
}

/// Parse a `.lang` file.
///
/// * `key = value`, split at the first `=`; `[br]` is a line break.
/// * `;` starts a comment line; `[Section]` lines are ignored.
/// * `@name`, `@locale` and `@direction` describe the language.
pub fn parse(text: &str) -> LangFile {
    let mut out = LangFile::default();
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('[') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim().replace("[br]", "\n");
        let val = v.trim().replace("[br]", "\n");
        if key.is_empty() || val.is_empty() {
            continue;
        }
        if let Some(meta) = key.strip_prefix('@') {
            match meta.to_ascii_lowercase().as_str() {
                "name" => out.native = Some(val),
                "locale" => out.locale = Some(val),
                "direction" => out.rtl = Some(val.eq_ignore_ascii_case("rtl")),
                _ => {}
            }
            continue;
        }
        out.entries.push((key, val));
    }
    out
}

/// Escape a key or value for a `.lang` line.
pub fn escape(s: &str) -> String {
    s.replace('\n', "[br]")
}

impl LangFile {
    /// Right-to-left: `@direction`, or guessed from the script of the text.
    pub fn is_rtl(&self) -> bool {
        self.rtl.unwrap_or_else(|| {
            let (mut rtl, mut total) = (0usize, 0usize);
            for (_, v) in &self.entries {
                for c in v.chars().filter(|c| c.is_alphabetic()) {
                    total += 1;
                    if rtl::is_rtl_char(c) {
                        rtl += 1;
                    }
                }
            }
            total > 0 && rtl * 2 > total
        })
    }
}

// ---------------------------------------------------------------------------
// Lookup
// ---------------------------------------------------------------------------

fn lookup(s: &str) -> Option<Entry> {
    let table = current()?;
    if let Some(e) = table.exact.get(s) {
        return Some(*e);
    }
    table.folded.get(&s.to_lowercase()).copied()
}

/// Translate an English string; returns it unchanged when no translation
/// exists.
pub fn t(s: &str) -> &str {
    match lookup(s) {
        Some(e) => e.visual,
        None => s,
    }
}

/// Translate for text that Windows draws itself (window titles, Explorer
/// menus, native dialogs): right-to-left text stays in logical order there,
/// because Windows shapes and orders it.
pub fn t_plain(s: &str) -> &str {
    match lookup(s) {
        Some(e) => e.logical,
        None => s,
    }
}

/// [`tf`] for text that Windows draws itself; see [`t_plain`].
pub fn tf_plain(template: &str, args: &[&dyn Display]) -> String {
    match lookup(template) {
        Some(e) => fill(e.logical, args),
        None => fill(template, args),
    }
}

/// Translate a template and fill in `{}` / `{0}` placeholders.
///
/// `{{` and `}}` are literal braces. In a translation, `{}` takes the next
/// argument and `{N}` takes argument N (counting from 0), so word order can
/// change.
pub fn tf(template: &str, args: &[&dyn Display]) -> String {
    match lookup(template) {
        Some(e) => {
            if current().is_some_and(|t| t.rtl) {
                // Each value is a unit of its own ("146.8 KB", a file
                // name): isolate it so the bidi algorithm doesn't reorder
                // its parts against the surrounding right-to-left text.
                let isolated: Vec<String> = args.iter().map(|a| format!("\u{2068}{a}\u{2069}")).collect();
                let refs: Vec<&dyn Display> = isolated.iter().map(|s| s as &dyn Display).collect();
                rtl::visual(&fill(e.logical, &refs))
            } else {
                fill(e.logical, args)
            }
        }
        None => fill(template, args),
    }
}

/// Fill placeholders; see [`tf`].
pub fn fill(template: &str, args: &[&dyn Display]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(template.len() + 16 * args.len());
    let mut next = 0usize;
    let mut chars = template.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '{' if chars.peek().map(|p| p.1) == Some('{') => {
                chars.next();
                out.push('{');
            }
            '}' if chars.peek().map(|p| p.1) == Some('}') => {
                chars.next();
                out.push('}');
            }
            '{' => {
                let rest = &template[i + 1..];
                match rest.find('}') {
                    Some(end) if rest[..end].chars().all(|d| d.is_ascii_digit()) => {
                        let idx = if end == 0 {
                            next += 1;
                            next - 1
                        } else {
                            rest[..end].parse().unwrap_or(usize::MAX)
                        };
                        if let Some(a) = args.get(idx) {
                            let _ = write!(out, "{a}");
                        }
                        for _ in 0..=end {
                            chars.next();
                        }
                    }
                    _ => out.push('{'),
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// Placeholders a template uses, as argument indexes (sorted, unique).
pub fn placeholders(template: &str) -> Vec<usize> {
    let mut v = Vec::new();
    let mut next = 0usize;
    let mut rest = template;
    while let Some(i) = rest.find(['{', '}']) {
        let c = rest.as_bytes()[i];
        let after = &rest[i + 1..];
        if after.as_bytes().first() == Some(&c) {
            rest = &after[1..];
            continue;
        }
        if c == b'{' {
            if let Some(end) = after.find('}') {
                let inner = &after[..end];
                if inner.is_empty() {
                    v.push(next);
                    next += 1;
                } else if let Ok(n) = inner.parse::<usize>() {
                    v.push(n);
                }
                rest = &after[end + 1..];
                continue;
            }
        }
        rest = after;
    }
    v.sort_unstable();
    v.dedup();
    v
}

// ---------------------------------------------------------------------------
// Languages
// ---------------------------------------------------------------------------

mod bundled {
    include!(concat!(env!("OUT_DIR"), "/bundled_langs.rs"));
}

/// A language the user can pick.
#[derive(Debug, Clone, PartialEq)]
pub struct Language {
    /// File name without `.lang`; what settings store ("German").
    pub name: String,
    /// The language's own name ("Deutsch"); equals `name` when unknown.
    pub native: String,
    pub locale: String,
    pub rtl: bool,
    /// Compiled into the program (otherwise a file in the langs folder).
    pub bundled: bool,
}

impl Language {
    /// "Deutsch (German)", or just the name when both are the same. Ready to
    /// draw: a right-to-left native name is put in visual order.
    pub fn label(&self) -> String {
        if self.native.is_empty() || self.native == self.name {
            self.name.clone()
        } else if rtl::has_rtl(&self.native) {
            format!("{} ({})", rtl::visual(&self.native), self.name)
        } else {
            format!("{} ({})", self.native, self.name)
        }
    }
}

/// The user's `langs` folder.
pub fn user_dir() -> PathBuf {
    crate::settings::Settings::config_dir().join("langs")
}

fn bundled_text(name: &str) -> Option<&'static str> {
    bundled::LANGS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, text)| *text)
}

/// The text of a language file: the user's file wins over the bundled one.
fn language_text(name: &str) -> Option<String> {
    let file = user_dir().join(format!("{name}.lang"));
    if let Ok(text) = std::fs::read_to_string(&file) {
        return Some(text);
    }
    if let Some(text) = bundled_text(name) {
        return Some(text.to_string());
    }
    // A full path to a .lang file also works.
    let p = PathBuf::from(name);
    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lang")) {
        return std::fs::read_to_string(p).ok();
    }
    None
}

fn describe(name: &str, file: &LangFile, bundled: bool) -> Language {
    Language {
        name: name.to_string(),
        native: file.native.clone().unwrap_or_else(|| name.to_string()),
        locale: file.locale.clone().unwrap_or_default(),
        rtl: file.is_rtl(),
        bundled,
    }
}

/// Languages to choose from: English, the bundled languages and any files in
/// the user's langs folder, sorted by name.
pub fn available() -> Vec<Language> {
    let mut v = vec![Language {
        name: ENGLISH.into(),
        native: ENGLISH.into(),
        locale: "en".into(),
        rtl: false,
        bundled: true,
    }];
    for (name, text) in bundled::LANGS {
        v.push(describe(name, &parse(text), true));
    }
    if let Ok(rd) = std::fs::read_dir(user_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lang")) {
                continue;
            }
            let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if stem.eq_ignore_ascii_case(ENGLISH) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else {
                continue;
            };
            let lang = describe(stem, &parse(&text), false);
            match v.iter_mut().find(|l| l.name.eq_ignore_ascii_case(stem)) {
                Some(existing) => *existing = lang, // the user's copy overrides
                None => v.push(lang),
            }
        }
    }
    v[1..].sort_by_key(|l| l.name.to_lowercase());
    v
}

/// Switch the interface language. Returns `false` (and switches to English)
/// when the language cannot be found.
pub fn set_language(name: &str) -> bool {
    let (table, found) = if name.is_empty() || name.eq_ignore_ascii_case(ENGLISH) {
        (None, true)
    } else {
        match language_text(name) {
            Some(text) => (Some(build_table(name, &parse(&text))), true),
            None => (None, false),
        }
    };
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = table;
    GENERATION.fetch_add(1, Ordering::Relaxed);
    found
}

fn build_table(name: &str, file: &LangFile) -> &'static Table {
    let rtl = file.is_rtl();
    let mut exact = HashMap::with_capacity(file.entries.len());
    let mut folded = HashMap::with_capacity(file.entries.len());
    for (k, v) in &file.entries {
        let logical: &'static str = Box::leak(v.clone().into_boxed_str());
        let visual: &'static str = if rtl {
            Box::leak(rtl::visual(v).into_boxed_str())
        } else {
            logical
        };
        let e = Entry { logical, visual };
        exact.insert(k.clone(), e);
        folded.insert(k.to_lowercase(), e);
    }
    Box::leak(Box::new(Table {
        name: name.to_string(),
        rtl,
        locale: file.locale.clone().unwrap_or_default(),
        exact,
        folded,
    }))
}

/// The active language's name ("English" when none is loaded).
pub fn language() -> String {
    current().map_or_else(|| ENGLISH.to_string(), |t| t.name.clone())
}

/// The active language's locale tag ("en" for English).
pub fn locale() -> String {
    current().map_or_else(|| "en".to_string(), |t| t.locale.clone())
}

/// Whether the active language is written right to left.
pub fn is_rtl() -> bool {
    current().is_some_and(|t| t.rtl)
}

/// Changes every time the language is switched; lets caches of translated
/// text notice.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// Locale tags of the bundled languages, for matching the system language.
fn bundled_locales() -> Vec<(String, String)> {
    available()
        .into_iter()
        .filter(|l| !l.locale.is_empty())
        .map(|l| (l.name, l.locale))
        .collect()
}

/// Pick the language whose locale best matches `tag` ("pt-BR", "zh-HK", …):
/// an exact match, then the same language (Chinese by script), else English.
pub fn match_locale(tag: &str, langs: &[(String, String)]) -> String {
    let tag = tag.replace('_', "-").to_ascii_lowercase();
    let primary = tag.split('-').next().unwrap_or("");
    if let Some((n, _)) = langs.iter().find(|(_, l)| l.to_ascii_lowercase() == tag) {
        return n.clone();
    }
    if primary == "zh" {
        // Taiwan, Hong Kong, Macau and the Hant script use Traditional.
        let traditional = ["tw", "hk", "mo", "hant"].iter().any(|r| tag.split('-').any(|p| p == *r));
        let want = if traditional { "zh-tw" } else { "zh-cn" };
        if let Some((n, _)) = langs.iter().find(|(_, l)| l.to_ascii_lowercase() == want) {
            return n.clone();
        }
    }
    if let Some((n, _)) = langs
        .iter()
        .find(|(_, l)| l.to_ascii_lowercase().split('-').next() == Some(primary))
    {
        return n.clone();
    }
    ENGLISH.to_string()
}

/// The Windows display language as a locale tag ("de-DE"), if known.
pub fn system_locale() -> Option<String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
        let mut buf = [0u16; 85];
        // SAFETY: plain Win32 calls with a correctly sized buffer.
        let n = unsafe {
            let lcid = GetUserDefaultUILanguage() as u32;
            LCIDToLocaleName(lcid, buf.as_mut_ptr(), buf.len() as i32, 0)
        };
        if n > 1 {
            return Some(String::from_utf16_lossy(&buf[..(n - 1) as usize]));
        }
    }
    #[cfg(not(windows))]
    {
        // "de_DE.UTF-8@euro" -> "de-DE"; the first variable that is set wins.
        let value = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()))?;
        let tag = value.split(['.', '@']).next().unwrap_or("").replace('_', "-");
        if !matches!(tag.as_str(), "" | "C" | "POSIX") {
            return Some(tag);
        }
    }
    None
}

/// The bundled language matching the Windows display language, or English.
pub fn system_language() -> String {
    match system_locale() {
        Some(tag) => match_locale(&tag, &bundled_locales()),
        None => ENGLISH.to_string(),
    }
}

/// Every translation key in a parsed template file.
pub fn keys(file: &LangFile) -> Vec<&str> {
    file.entries.iter().map(|(k, _)| k.as_str()).collect()
}

/// The template file `langs/English.lang`, as compiled in.
pub fn template() -> &'static str {
    bundled::TEMPLATE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lang_file() {
        let f = parse(
            "\u{feff}[MENU]\n@name = Deutsch\n@direction = ltr\nExtract = Entpacken\nOpen = [br]Oeffnen\n; comment\nbad line\nA[br]B = C\n",
        );
        assert_eq!(f.native.as_deref(), Some("Deutsch"));
        assert_eq!(f.rtl, Some(false));
        assert_eq!(
            f.entries,
            vec![
                ("Extract".to_string(), "Entpacken".to_string()),
                ("Open".to_string(), "\nOeffnen".to_string()),
                ("A\nB".to_string(), "C".to_string()),
            ]
        );
    }

    #[test]
    fn fill_placeholders() {
        assert_eq!(fill("{} of {}", &[&1, &2]), "1 of 2");
        assert_eq!(fill("{1} von {0}", &[&1, &2]), "2 von 1");
        assert_eq!(fill("{{x}} {}", &[&"a"]), "{x} a");
        assert_eq!(fill("{name} {}", &[&5]), "{name} 5");
        assert_eq!(fill("{} {} {}", &[&1]), "1  ");
        assert_eq!(placeholders("{} and {}"), vec![0, 1]);
        assert_eq!(placeholders("{1} {0} {{}}"), vec![0, 1]);
        assert_eq!(placeholders("none"), Vec::<usize>::new());
    }

    #[test]
    fn locale_matching() {
        let langs = vec![
            ("German".to_string(), "de".to_string()),
            ("Portuguese".to_string(), "pt-BR".to_string()),
            ("Chinese (Simplified)".to_string(), "zh-CN".to_string()),
            ("Chinese (Traditional)".to_string(), "zh-TW".to_string()),
        ];
        assert_eq!(match_locale("de-AT", &langs), "German");
        assert_eq!(match_locale("pt-PT", &langs), "Portuguese");
        assert_eq!(match_locale("zh-HK", &langs), "Chinese (Traditional)");
        assert_eq!(match_locale("zh-Hans-SG", &langs), "Chinese (Simplified)");
        assert_eq!(match_locale("zh-CN", &langs), "Chinese (Simplified)");
        assert_eq!(match_locale("fi-FI", &langs), "English");
    }

    #[test]
    fn rtl_guess() {
        let f = parse("Open = فتح\nExtract = استخراج\n");
        assert!(f.is_rtl());
        assert!(!parse("Open = Öffnen\n").is_rtl());
    }
}
