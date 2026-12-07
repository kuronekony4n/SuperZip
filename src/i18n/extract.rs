//! Finds translation keys in Rust source, to build `langs/English.lang`.
//!
//! A key is the first string literal of:
//!
//! * `tr!(…)`, `trf!(…)` and `tk!(…)`;
//! * a call to a menu helper that translates its own label ([`MENU_HELPERS`]);
//!   the shortcut after a tab (`"Open…\tCtrl+O"`) is not part of the key.

/// Helpers that translate their label argument themselves.
pub const MENU_HELPERS: &[&str] = &[
    "mi",
    "mi_enabled",
    "mi_check",
    "mi_radio",
    "submenu",
    "menu_button",
    "menu_row",
];

const MACROS: &[&str] = &["tr!", "trf!", "tk!"];

/// A key and where it was found.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub key: String,
    pub line: usize,
}

/// Every key in one source file, in order of appearance (duplicates kept).
pub fn keys_in(src: &str) -> Vec<Found> {
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        // Skip comments, strings and char literals so their contents never
        // look like calls.
        match bytes[i] {
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                i = src[i..].find('\n').map_or(bytes.len(), |n| i + n);
                continue;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i = src[i + 2..].find("*/").map_or(bytes.len(), |n| i + 2 + n + 2);
                continue;
            }
            b'"' | b'r' if string_at(src, i).is_some() => {
                let (_, end) = string_at(src, i).unwrap();
                i = end;
                continue;
            }
            b'\'' => {
                i = skip_char_literal(src, i);
                continue;
            }
            _ => {}
        }
        if is_ident_start(bytes[i]) && (i == 0 || !is_ident_char(bytes[i - 1])) {
            let start = i;
            while i < bytes.len() && is_ident_char(bytes[i]) {
                i += 1;
            }
            let mut name = &src[start..i];
            let is_macro = bytes.get(i) == Some(&b'!');
            if is_macro {
                name = &src[start..i + 1];
            }
            let after = if is_macro { i + 1 } else { i };
            let wanted_macro = is_macro && MACROS.contains(&name);
            let wanted_fn = !is_macro && MENU_HELPERS.contains(&name);
            if wanted_macro || wanted_fn {
                let open = skip_ws(src, after);
                if bytes.get(open) == Some(&b'(') {
                    if let Some(mut key) = first_literal_arg(src, open) {
                        if wanted_fn {
                            if let Some((label, _)) = key.split_once('\t') {
                                key = label.to_string();
                            }
                        }
                        let line = src[..start].matches('\n').count() + 1;
                        out.push(Found { key, line });
                    }
                }
            }
            continue;
        }
        i += 1;
    }
    out
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn skip_ws(src: &str, mut i: usize) -> usize {
    let b = src.as_bytes();
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn skip_char_literal(src: &str, i: usize) -> usize {
    // 'a', '\n', '\u{..}' — or a lifetime ('a), which has no closing quote.
    let b = src.as_bytes();
    let mut j = i + 1;
    if b.get(j) == Some(&b'\\') {
        j += 2;
        while j < b.len() && b[j] != b'\'' && j - i < 12 {
            j += 1;
        }
        return if b.get(j) == Some(&b'\'') { j + 1 } else { i + 1 };
    }
    // One (possibly multi-byte) char then a quote.
    if let Some(c) = src[j..].chars().next() {
        j += c.len_utf8();
        if b.get(j) == Some(&b'\'') {
            return j + 1;
        }
    }
    i + 1
}

/// A string literal starting at `i`: its decoded value and the index after it.
fn string_at(src: &str, i: usize) -> Option<(String, usize)> {
    let b = src.as_bytes();
    if b[i] == b'"' {
        if i > 0 && (is_ident_char(b[i - 1]) && b[i - 1] != b'r' && b[i - 1] != b'b') {
            return None;
        }
        return Some(cooked(src, i + 1));
    }
    // r"…" / r#"…"#
    if b[i] == b'r' && (i == 0 || !is_ident_char(b[i - 1])) {
        let mut j = i + 1;
        let mut hashes = 0;
        while b.get(j) == Some(&b'#') {
            hashes += 1;
            j += 1;
        }
        if b.get(j) != Some(&b'"') {
            return None;
        }
        let close = format!("\"{}", "#".repeat(hashes));
        let end = src[j + 1..].find(&close)? + j + 1;
        return Some((src[j + 1..end].to_string(), end + close.len()));
    }
    None
}

/// Decode a normal string literal whose body starts at `i`.
fn cooked(src: &str, mut i: usize) -> (String, usize) {
    let b = src.as_bytes();
    let mut out = String::new();
    while i < b.len() {
        match b[i] {
            b'"' => return (out, i + 1),
            b'\\' => {
                let e = b.get(i + 1).copied().unwrap_or(b'\\');
                i += 2;
                match e {
                    b'n' => out.push('\n'),
                    b't' => out.push('\t'),
                    b'r' => out.push('\r'),
                    b'0' => out.push('\0'),
                    b'\\' => out.push('\\'),
                    b'"' => out.push('"'),
                    b'\'' => out.push('\''),
                    b'u' => {
                        // \u{XXXX}
                        if let Some(end) = src[i..].find('}') {
                            let hex = src[i + 1..i + end].trim_matches('{');
                            if let Some(c) = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32) {
                                out.push(c);
                            }
                            i += end + 1;
                        }
                    }
                    b'x' => {
                        if let Ok(v) = u8::from_str_radix(&src[i..i + 2], 16) {
                            out.push(v as char);
                        }
                        i += 2;
                    }
                    b'\n' | b'\r' => {
                        // Line continuation: skip the newline and leading spaces.
                        while i < b.len() && b[i].is_ascii_whitespace() {
                            i += 1;
                        }
                    }
                    _ => {}
                }
            }
            _ => {
                let c = src[i..].chars().next().unwrap();
                out.push(c);
                i += c.len_utf8();
            }
        }
    }
    (out, i)
}

/// The first string literal directly inside the call whose `(` is at `open`
/// (not inside a nested call, closure or block).
fn first_literal_arg(src: &str, open: usize) -> Option<String> {
    let b = src.as_bytes();
    let mut depth = 0i32;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return None;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                i = src[i..].find('\n').map_or(b.len(), |n| i + n);
                continue;
            }
            b'\'' => {
                i = skip_char_literal(src, i);
                continue;
            }
            b'"' | b'r' => {
                if let Some((value, end)) = string_at(src, i) {
                    if depth == 1 {
                        return Some(value);
                    }
                    i = end;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Problems that would make a key unusable in a `.lang` file.
pub fn key_problem(key: &str) -> Option<&'static str> {
    if key.trim() != key {
        Some("starts or ends with whitespace (keys are trimmed when read)")
    } else if key.contains('=') {
        Some("contains '=' (the separator between key and value)")
    } else if key.starts_with(';') || key.starts_with('[') || key.starts_with('@') {
        Some("starts with ';', '[' or '@' (reserved at the start of a line)")
    } else if key.contains('\r') || key.contains('\t') {
        Some("contains a tab or carriage return")
    } else if key.is_empty() {
        Some("is empty")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(src: &str) -> Vec<String> {
        keys_in(src).into_iter().map(|f| f.key).collect()
    }

    #[test]
    fn finds_macros_and_menu_labels() {
        let src = r#"
            ui.label(tr!("Extract"));
            let s = trf!("{} files", n);
            // tr!("commented out")
            let x = "tr!(\"inside a string\")";
            super::mi(ui, "Open Archive…\tCtrl+O");
            super::menu_button(ui, &p, "File", |ui| { ui.label("not a key"); });
            mi_check(ui, &mut v, "Show grid");
            mi_radio(ui, sel, &lang);
            const L: &str = tk!("Later");
            let c = 'x'; let lt: &'static str = tr!("Esc \"q\"\nline");
            tr!(r"raw \n");
            transmit("nope");
        "#;
        assert_eq!(
            keys(src),
            vec![
                "Extract",
                "{} files",
                "Open Archive…",
                "File",
                "Show grid",
                "Later",
                "Esc \"q\"\nline",
                "raw \\n",
            ]
        );
    }

    #[test]
    fn line_numbers() {
        let f = keys_in("a\nb\ntr!(\"x\")");
        assert_eq!(f[0].line, 3);
    }

    #[test]
    fn key_problems() {
        assert!(key_problem("Fine").is_none());
        assert!(key_problem(" lead").is_some());
        assert!(key_problem("a = b").is_some());
        assert!(key_problem("[x]").is_some());
    }
}
