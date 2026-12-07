//! Right-to-left text for a left-to-right text engine.
//!
//! egui draws characters left to right, one glyph per character, without
//! shaping. For Arabic, Persian and Hebrew interface text this module:
//!
//! 1. shapes Arabic script: each letter becomes its isolated, initial,
//!    medial or final presentation form (U+FB50–U+FEFF), and lam + alef
//!    become one ligature;
//! 2. reorders each line into visual order with the Unicode Bidirectional
//!    Algorithm (right-to-left paragraph), mirroring brackets in
//!    right-to-left runs.
//!
//! The result is drawn as-is. [`wrap`] breaks a long visual line into lines
//! that still read top to bottom.

use unicode_bidi::{BidiInfo, Level};

/// Characters from right-to-left scripts (Hebrew, Arabic and their
/// presentation forms, Syriac, Thaana, NKo).
pub fn is_rtl_char(c: char) -> bool {
    matches!(c as u32,
        0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
}

/// Whether text contains right-to-left characters.
pub fn has_rtl(s: &str) -> bool {
    s.chars().any(is_rtl_char)
}

/// Shape and reorder one or more lines for drawing.
pub fn visual(s: &str) -> String {
    let lines: Vec<String> = s.split('\n').map(|line| reorder(&shape(line))).collect();
    lines.join("\n")
}

// ---------------------------------------------------------------------------
// Arabic shaping
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Join {
    /// Joins on both sides (beh, seen, …): isolated, final, initial, medial.
    Dual,
    /// Joins only to the letter before it (alef, dal, reh, waw, …).
    Right,
    /// Tatweel: joins both sides, has one form.
    Causing,
}

/// Presentation forms: (letter, joining, [isolated, final, initial, medial]).
/// Right-joining letters only have the first two.
const FORMS: &[(char, Join, [u32; 4])] = &[
    ('\u{0622}', Join::Right, [0xFE81, 0xFE82, 0, 0]),
    ('\u{0623}', Join::Right, [0xFE83, 0xFE84, 0, 0]),
    ('\u{0624}', Join::Right, [0xFE85, 0xFE86, 0, 0]),
    ('\u{0625}', Join::Right, [0xFE87, 0xFE88, 0, 0]),
    ('\u{0626}', Join::Dual, [0xFE89, 0xFE8A, 0xFE8B, 0xFE8C]),
    ('\u{0627}', Join::Right, [0xFE8D, 0xFE8E, 0, 0]),
    ('\u{0628}', Join::Dual, [0xFE8F, 0xFE90, 0xFE91, 0xFE92]),
    ('\u{0629}', Join::Right, [0xFE93, 0xFE94, 0, 0]),
    ('\u{062A}', Join::Dual, [0xFE95, 0xFE96, 0xFE97, 0xFE98]),
    ('\u{062B}', Join::Dual, [0xFE99, 0xFE9A, 0xFE9B, 0xFE9C]),
    ('\u{062C}', Join::Dual, [0xFE9D, 0xFE9E, 0xFE9F, 0xFEA0]),
    ('\u{062D}', Join::Dual, [0xFEA1, 0xFEA2, 0xFEA3, 0xFEA4]),
    ('\u{062E}', Join::Dual, [0xFEA5, 0xFEA6, 0xFEA7, 0xFEA8]),
    ('\u{062F}', Join::Right, [0xFEA9, 0xFEAA, 0, 0]),
    ('\u{0630}', Join::Right, [0xFEAB, 0xFEAC, 0, 0]),
    ('\u{0631}', Join::Right, [0xFEAD, 0xFEAE, 0, 0]),
    ('\u{0632}', Join::Right, [0xFEAF, 0xFEB0, 0, 0]),
    ('\u{0633}', Join::Dual, [0xFEB1, 0xFEB2, 0xFEB3, 0xFEB4]),
    ('\u{0634}', Join::Dual, [0xFEB5, 0xFEB6, 0xFEB7, 0xFEB8]),
    ('\u{0635}', Join::Dual, [0xFEB9, 0xFEBA, 0xFEBB, 0xFEBC]),
    ('\u{0636}', Join::Dual, [0xFEBD, 0xFEBE, 0xFEBF, 0xFEC0]),
    ('\u{0637}', Join::Dual, [0xFEC1, 0xFEC2, 0xFEC3, 0xFEC4]),
    ('\u{0638}', Join::Dual, [0xFEC5, 0xFEC6, 0xFEC7, 0xFEC8]),
    ('\u{0639}', Join::Dual, [0xFEC9, 0xFECA, 0xFECB, 0xFECC]),
    ('\u{063A}', Join::Dual, [0xFECD, 0xFECE, 0xFECF, 0xFED0]),
    ('\u{0640}', Join::Causing, [0x0640, 0x0640, 0x0640, 0x0640]),
    ('\u{0641}', Join::Dual, [0xFED1, 0xFED2, 0xFED3, 0xFED4]),
    ('\u{0642}', Join::Dual, [0xFED5, 0xFED6, 0xFED7, 0xFED8]),
    ('\u{0643}', Join::Dual, [0xFED9, 0xFEDA, 0xFEDB, 0xFEDC]),
    ('\u{0644}', Join::Dual, [0xFEDD, 0xFEDE, 0xFEDF, 0xFEE0]),
    ('\u{0645}', Join::Dual, [0xFEE1, 0xFEE2, 0xFEE3, 0xFEE4]),
    ('\u{0646}', Join::Dual, [0xFEE5, 0xFEE6, 0xFEE7, 0xFEE8]),
    ('\u{0647}', Join::Dual, [0xFEE9, 0xFEEA, 0xFEEB, 0xFEEC]),
    ('\u{0648}', Join::Right, [0xFEED, 0xFEEE, 0, 0]),
    ('\u{0649}', Join::Right, [0xFEEF, 0xFEF0, 0, 0]),
    ('\u{064A}', Join::Dual, [0xFEF1, 0xFEF2, 0xFEF3, 0xFEF4]),
    // Persian and Urdu letters.
    ('\u{0671}', Join::Right, [0xFB50, 0xFB51, 0, 0]),
    ('\u{067E}', Join::Dual, [0xFB56, 0xFB57, 0xFB58, 0xFB59]),
    ('\u{0686}', Join::Dual, [0xFB7A, 0xFB7B, 0xFB7C, 0xFB7D]),
    ('\u{0698}', Join::Right, [0xFB8A, 0xFB8B, 0, 0]),
    ('\u{06A9}', Join::Dual, [0xFB8E, 0xFB8F, 0xFB90, 0xFB91]),
    ('\u{06AF}', Join::Dual, [0xFB92, 0xFB93, 0xFB94, 0xFB95]),
    ('\u{06BE}', Join::Dual, [0xFBAA, 0xFBAB, 0xFBAC, 0xFBAD]),
    ('\u{06C0}', Join::Right, [0xFBA4, 0xFBA5, 0, 0]),
    ('\u{06CC}', Join::Dual, [0xFBFC, 0xFBFD, 0xFBFE, 0xFBFF]),
];

fn forms(c: char) -> Option<(Join, [u32; 4])> {
    FORMS.iter().find(|(l, _, _)| *l == c).map(|(_, j, f)| (*j, *f))
}

/// Combining marks (harakat) don't affect joining.
fn is_transparent(c: char) -> bool {
    matches!(c as u32, 0x0610..=0x061A | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06DC | 0x06DF..=0x06E4 | 0x06E7 | 0x06E8 | 0x06EA..=0x06ED)
}

/// Lam-alef ligatures: (alef, [isolated, final]).
const LAM_ALEF: &[(char, [u32; 2])] = &[
    ('\u{0622}', [0xFEF5, 0xFEF6]),
    ('\u{0623}', [0xFEF7, 0xFEF8]),
    ('\u{0625}', [0xFEF9, 0xFEFA]),
    ('\u{0627}', [0xFEFB, 0xFEFC]),
];

/// Replace Arabic letters with their contextual presentation forms
/// (logical order is kept).
pub fn shape(s: &str) -> String {
    if !s.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c)) {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    // Index of the nearest non-transparent neighbour.
    let prev_of = |i: usize| (0..i).rev().find(|&j| !is_transparent(chars[j]));
    let next_of = |i: usize| (i + 1..chars.len()).find(|&j| !is_transparent(chars[j]));
    // Does the letter at j join towards the following letter?
    let joins_forward = |j: usize| matches!(forms(chars[j]), Some((Join::Dual | Join::Causing, _)));
    // Does the letter at j accept a join from the letter before it?
    let joins_back = |j: usize| forms(chars[j]).is_some();

    let mut out = String::with_capacity(s.len() * 2);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let Some((join, f)) = forms(c) else {
            // Joiners only steer shaping; egui would draw a box for them.
            if !matches!(c, '\u{200C}' | '\u{200D}') {
                out.push(c);
            }
            i += 1;
            continue;
        };
        let from_prev = prev_of(i).is_some_and(joins_forward);
        // Lam followed by alef: one ligature glyph.
        if c == '\u{0644}' {
            if let Some(n) = next_of(i) {
                if let Some((_, lig)) = LAM_ALEF.iter().find(|(a, _)| *a == chars[n]) {
                    let g = if from_prev { lig[1] } else { lig[0] };
                    out.push(char::from_u32(g).unwrap_or(c));
                    // Keep marks that sat between lam and alef.
                    out.extend(chars[i + 1..n].iter());
                    i = n + 1;
                    continue;
                }
            }
        }
        let to_next = join != Join::Right && next_of(i).is_some_and(joins_back);
        let form = match (join, from_prev, to_next) {
            (Join::Causing, ..) => f[0],
            (Join::Right, true, _) => f[1],
            (Join::Right, false, _) => f[0],
            (Join::Dual, false, false) => f[0],
            (Join::Dual, true, false) => f[1],
            (Join::Dual, false, true) => f[2],
            (Join::Dual, true, true) => f[3],
        };
        out.push(char::from_u32(form).unwrap_or(c));
        i += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// Bidi reordering
// ---------------------------------------------------------------------------

fn mirror(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        '‹' => '›',
        '›' => '‹',
        _ => c,
    }
}

/// One line (no `\n`) in visual order, as a right-to-left paragraph.
pub fn reorder(line: &str) -> String {
    if line.is_empty() {
        return String::new();
    }
    let info = BidiInfo::new(line, Some(Level::rtl()));
    let mut out = String::with_capacity(line.len());
    for para in &info.paragraphs {
        let range = para.range.clone();
        let (levels, runs) = info.visual_runs(para, range);
        for run in runs {
            let text = &line[run.clone()];
            if levels[run.start].is_rtl() {
                out.extend(text.chars().rev().map(mirror));
            } else {
                out.push_str(text);
            }
        }
    }
    // Bidi control marks have done their job.
    out.retain(|c| !matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'));
    out
}

/// Break visual-order right-to-left text into lines no wider than `max`,
/// measured by `width`. The logical start of a line is at its right end, so
/// words are taken from the right; each resulting line is a slice of the
/// visual text and reads correctly when right-aligned.
pub fn wrap(text: &str, max: f32, width: impl Fn(&str) -> f32) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in text.split('\n') {
        if width(line) <= max {
            out.push(line.to_string());
            continue;
        }
        let mut current: Vec<&str> = Vec::new();
        for word in line.split(' ').filter(|w| !w.is_empty()).rev() {
            current.insert(0, word);
            if current.len() > 1 && width(&current.join(" ")) > max {
                current.remove(0);
                out.push(current.join(" "));
                current = vec![word];
            }
        }
        if !current.is_empty() {
            out.push(current.join(" "));
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_arabic_letters() {
        // "سلام": seen (initial), lam-alef (final ligature), meem (isolated).
        let s = shape("سلام");
        let cps: Vec<u32> = s.chars().map(|c| c as u32).collect();
        assert_eq!(cps, vec![0xFEB3, 0xFEFC, 0xFEE1]);
        // "باب": beh initial, alef final, beh isolated (alef does not join forward).
        let cps: Vec<u32> = shape("باب").chars().map(|c| c as u32).collect();
        assert_eq!(cps, vec![0xFE91, 0xFE8E, 0xFE8F]);
        // Latin text is untouched.
        assert_eq!(shape("Open file"), "Open file");
    }

    #[test]
    fn persian_zwnj_breaks_joining() {
        // "می‌شود": meem initial, yeh final, (zwnj), sheen initial, waw final, dal isolated.
        let cps: Vec<u32> = shape("می\u{200C}شود").chars().map(|c| c as u32).collect();
        assert_eq!(cps, vec![0xFEE3, 0xFBFD, 0xFEB7, 0xFEEE, 0xFEA9]);
    }

    #[test]
    fn hebrew_is_reversed_numbers_are_not() {
        assert_eq!(reorder("שלום"), "םולש");
        // Numbers and Latin keep their order inside a right-to-left line.
        assert_eq!(reorder("קובץ 123"), "123 ץבוק");
        assert_eq!(reorder("פתח ZIP"), "ZIP חתפ");
        // Brackets mirror in right-to-left runs.
        assert_eq!(reorder("א (ב)"), "(ב) א");
        // An isolated value keeps its own order ("146.8 KB", not "KB 146.8").
        assert_eq!(reorder("גודל \u{2068}146.8 KB\u{2069}"), "146.8 KB לדוג");
    }

    #[test]
    fn wraps_from_the_right() {
        // Visual text "d c b a": the logical order is a b c d.
        let w = |s: &str| s.chars().count() as f32;
        assert_eq!(wrap("d c b a", 3.0, w), "b a\nd c");
        assert_eq!(wrap("short", 10.0, w), "short");
        // A single word wider than the limit gets a line of its own.
        assert_eq!(wrap("xx verylongword", 5.0, w), "verylongword\nxx");
    }
}
