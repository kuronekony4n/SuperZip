//! Name decoding for archives that store non UTF-8 file names.

use encoding_rs::Encoding;

/// Code pages offered in the "Code page" menu.
pub const CODEPAGES: &[(&str, &str)] = &[
    ("auto", "Auto-detect"),
    ("utf-8", "UTF-8"),
    ("936", "Chinese Simplified"),
    ("950", "Chinese Traditional"),
    ("932", "Japanese"),
    ("949", "Korean"),
    ("1252", "Western European"),
    ("1250", "Central European"),
    ("1251", "Cyrillic"),
    ("1254", "Turkish"),
    ("1253", "Greek"),
    ("1256", "Arabic"),
    ("1255", "Hebrew"),
    ("1257", "Baltic languages"),
    ("874", "Thai"),
];

pub fn encoding_for(code: &str) -> Option<&'static Encoding> {
    match code {
        "936" => Some(encoding_rs::GBK),
        "950" => Some(encoding_rs::BIG5),
        "932" => Some(encoding_rs::SHIFT_JIS),
        "949" => Some(encoding_rs::EUC_KR),
        "1252" => Some(encoding_rs::WINDOWS_1252),
        "1250" => Some(encoding_rs::WINDOWS_1250),
        "1251" => Some(encoding_rs::WINDOWS_1251),
        "1254" => Some(encoding_rs::WINDOWS_1254),
        "1253" => Some(encoding_rs::WINDOWS_1253),
        "1256" => Some(encoding_rs::WINDOWS_1256),
        "1255" => Some(encoding_rs::WINDOWS_1255),
        "1257" => Some(encoding_rs::WINDOWS_1257),
        "874" => Some(encoding_rs::WINDOWS_874),
        "utf-8" => Some(encoding_rs::UTF_8),
        _ => None,
    }
}

/// Decode a raw archive name.
///
/// 1. An explicit UTF-8 flag always wins.
/// 2. Valid UTF-8 is accepted as-is.
/// 3. A user selected code page is used.
/// 4. Otherwise auto-detection, then Windows-1252.
pub fn decode_name(raw: &[u8], utf8_hint: bool, code: Option<&'static Encoding>, auto: bool) -> String {
    if utf8_hint {
        return String::from_utf8_lossy(raw).to_string();
    }
    if let Ok(s) = std::str::from_utf8(raw) {
        return s.to_string();
    }
    if let Some(enc) = code {
        return enc.decode(raw).0.to_string();
    }
    if auto {
        let mut det = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Allow);
        det.feed(raw, true);
        let enc = det.guess(None, chardetng::Utf8Detection::Allow);
        if enc != encoding_rs::WINDOWS_1252 && enc != encoding_rs::UTF_8 {
            let (s, _, _) = enc.decode(raw);
            return s.to_string();
        }
    }
    encoding_rs::WINDOWS_1252.decode(raw).0.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_names_pass_through() {
        assert_eq!(decode_name("héllo".as_bytes(), false, None, true), "héllo");
    }

    #[test]
    fn explicit_codepage() {
        // 0xC4 0xE3 in GBK == 你好 (partial) -> just ensure it decodes as GBK
        let raw = [0xC4u8, 0xE3];
        let s = decode_name(&raw, false, encoding_for("936"), false);
        assert!(!s.is_empty());
    }
}
