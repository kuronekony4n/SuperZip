//! Archive formats, detection and capability matrix.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Format {
    Zip,
    ZipX,
    SevenZ,
    Rar4,
    Rar5,
    Tar,
    Tgz,
    Tbz2,
    Txz,
    Tzst,
    Gz,
    Bz2,
    Xz,
    Zst,
    Lzh,
    Cab,
    Iso,
    Alz,
    Egg,
    Zpaq,
    Unsupported,
}

/// What we can do with a format.
#[derive(Clone, Copy, Debug)]
pub struct Capability {
    pub read: bool,
    pub write: bool,
    /// Add / delete / rename single entries in place.
    pub modify: bool,
    /// Archive level comment.
    pub comment: bool,
    pub password: PasswordKind,
    pub split: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PasswordKind {
    None,
    /// AES-256 / AES-128 + legacy ZipCrypto on read.
    ZipAes,
    /// 7z AES-256 with optional header encryption.
    SevenZAes,
}

impl Format {
    pub fn display_name(&self) -> &'static str {
        match self {
            Format::Zip => "ZIP",
            Format::ZipX => "ZIPX",
            Format::SevenZ => "7Z",
            Format::Rar4 => "RAR",
            Format::Rar5 => "RAR5",
            Format::Tar => "TAR",
            Format::Tgz => "TGZ",
            Format::Tbz2 => "TBZ",
            Format::Txz => "TXZ",
            Format::Tzst => "TZST",
            Format::Gz => "GZ",
            Format::Bz2 => "BZ2",
            Format::Xz => "XZ",
            Format::Zst => "ZST",
            Format::Lzh => "LZH",
            Format::Cab => "CAB",
            Format::Iso => "ISO",
            Format::Alz => "ALZ",
            Format::Egg => "EGG",
            Format::Zpaq => "ZPAQ",
            Format::Unsupported => "Unknown",
        }
    }

    /// Primary extension used when creating.
    pub fn extension(&self) -> &'static str {
        match self {
            Format::Zip | Format::ZipX => "zip",
            Format::SevenZ => "7z",
            Format::Rar4 | Format::Rar5 => "rar",
            Format::Tar => "tar",
            Format::Tgz => "tgz",
            Format::Tbz2 => "tbz",
            Format::Txz => "txz",
            Format::Tzst => "tzst",
            Format::Gz => "gz",
            Format::Bz2 => "bz2",
            Format::Xz => "xz",
            Format::Zst => "zst",
            Format::Lzh => "lzh",
            Format::Cab => "cab",
            Format::Iso => "iso",
            Format::Alz => "alz",
            Format::Egg => "egg",
            Format::Zpaq => "zpaq",
            Format::Unsupported => "bin",
        }
    }

    pub fn capability(&self) -> Capability {
        use PasswordKind::*;
        match self {
            Format::Zip => Capability {
                read: true,
                write: true,
                modify: true,
                comment: true,
                password: ZipAes,
                split: true,
            },
            Format::ZipX => Capability {
                read: true,
                write: true,
                modify: true,
                comment: true,
                password: ZipAes,
                split: false,
            },
            Format::SevenZ => Capability {
                read: true,
                write: true,
                // Edits recompress the whole archive.
                modify: true,
                comment: false,
                password: SevenZAes,
                split: true,
            },
            Format::Tar
            | Format::Tgz
            | Format::Tbz2
            | Format::Txz
            | Format::Tzst
            | Format::Gz
            | Format::Bz2
            | Format::Xz
            | Format::Zst => Capability {
                read: true,
                write: true,
                // A .gz / .bz2 / .xz / .zst holds one file: nothing to edit.
                modify: !self.is_single_stream(),
                comment: false,
                password: None,
                split: false,
            },
            Format::Rar4 | Format::Rar5 => Capability {
                read: true,
                write: false,
                modify: false,
                comment: false,
                password: None,
                split: true,
            },
            Format::Lzh => Capability {
                read: true,
                write: true,
                modify: false,
                comment: false,
                password: None,
                split: false,
            },
            Format::Cab | Format::Iso | Format::Alz | Format::Egg | Format::Zpaq => {
                Capability {
                    read: true,
                    write: false,
                    modify: false,
                    comment: false,
                    password: None,
                    split: false,
                }
            }
            Format::Unsupported => Capability {
                read: false,
                write: false,
                modify: false,
                comment: false,
                password: None,
                split: false,
            },
        }
    }

    /// Formats offered by the "New Archive" dialog.
    pub const CREATABLE: &'static [Format] = &[
        Format::Zip,
        Format::ZipX,
        Format::SevenZ,
        Format::Tar,
        Format::Tgz,
        Format::Tbz2,
        Format::Txz,
        Format::Tzst,
        Format::Gz,
        Format::Bz2,
        Format::Xz,
        Format::Zst,
        Format::Lzh,
    ];

    /// A gz/bz2/xz/zst archive holds exactly one file.
    pub fn is_single_stream(&self) -> bool {
        matches!(
            self,
            Format::Gz | Format::Bz2 | Format::Xz | Format::Zst
        )
    }

    /// True when the format is a tar wrapped in a compressor.
    pub fn is_tar_wrapped(&self) -> bool {
        matches!(
            self,
            Format::Tgz | Format::Tbz2 | Format::Txz | Format::Tzst
        )
    }

    pub fn from_extension(ext: &str) -> Format {
        let e = ext.trim_start_matches('.').to_ascii_lowercase();
        match e.as_str() {
            "zip" | "zipx" => {
                if e == "zipx" {
                    Format::ZipX
                } else {
                    Format::Zip
                }
            }
            "7z" => Format::SevenZ,
            "rar" => Format::Rar5,
            "tar" => Format::Tar,
            "tgz" | "gz" => {
                if e == "tgz" {
                    Format::Tgz
                } else {
                    Format::Gz
                }
            }
            "tbz" | "tbz2" => Format::Tbz2,
            "bz2" | "bzip2" => Format::Bz2,
            "txz" => Format::Txz,
            "xz" => Format::Xz,
            "tzst" => Format::Tzst,
            "zst" | "zstd" => Format::Zst,
            "lzh" | "lha" => Format::Lzh,
            "cab" => Format::Cab,
            "iso" => Format::Iso,
            "alz" => Format::Alz,
            "egg" => Format::Egg,
            "zpaq" => Format::Zpaq,
            "exe" => Format::Zip, // SFX; refined by sniffing
            _ => Format::Unsupported,
        }
    }

    /// Guess from the first bytes of a file.
    pub fn from_magic(head: &[u8]) -> Option<Format> {
        if head.len() >= 4 && &head[..4] == b"PK\x03\x04" {
            return Some(Format::Zip);
        }
        if head.len() >= 4 && (&head[..4] == b"PK\x05\x06" || &head[..4] == b"PK\x07\x08") {
            return Some(Format::Zip);
        }
        if head.len() >= 6 && &head[..6] == b"7z\xbc\xaf\x27\x1c" {
            return Some(Format::SevenZ);
        }
        if head.len() >= 7 && &head[..7] == b"Rar!\x1a\x07\x00" {
            return Some(Format::Rar4);
        }
        if head.len() >= 8 && &head[..8] == b"Rar!\x1a\x07\x01\x00" {
            return Some(Format::Rar5);
        }
        if head.len() >= 4 && &head[..4] == b"MSCF" {
            return Some(Format::Cab);
        }
        if head.len() >= 3 && &head[..3] == b"\x1f\x8b\x08" {
            return Some(Format::Gz);
        }
        if head.len() >= 3 && &head[..3] == b"BZh" {
            return Some(Format::Bz2);
        }
        if head.len() >= 6 && &head[..6] == b"\xfd7zXZ\x00" {
            return Some(Format::Xz);
        }
        if head.len() >= 4 && &head[..4] == b"\x28\xb5\x2f\xfd" {
            return Some(Format::Zst);
        }
        if head.len() >= 8 && &head[..8] == b"!<arch>\n" {
            return Some(Format::Unsupported);
        }
        if head.len() >= 32 && head[1..6] == *b"CD001" {
            return Some(Format::Iso);
        }
        if head.len() >= 4 && (&head[..4] == b"ALZ\x01" || &head[..4] == b"ALZ\x00") {
            return Some(Format::Alz);
        }
        // "EGGA", then the format version.
        if head.len() >= 4 && &head[..4] == b"EGGA" {
            return Some(Format::Egg);
        }
        if crate::engine::zpaq::has_signature(head) {
            return Some(Format::Zpaq);
        }
        None
    }

    /// Pick a format from the path, falling back to content sniffing.
    pub fn detect(path: &Path) -> Format {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        // Double extensions carry the real format ("x.tar.gz", "x.tar.zst").
        if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
            let lower = name.to_ascii_lowercase();
            if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
                return Format::Tgz;
            }
            if lower.ends_with(".tar.bz2") || lower.ends_with(".tbz2") || lower.ends_with(".tbz") {
                return Format::Tbz2;
            }
            if lower.ends_with(".tar.xz") || lower.ends_with(".txz") {
                return Format::Txz;
            }
            if lower.ends_with(".tar.zst") || lower.ends_with(".tzst") {
                return Format::Tzst;
            }
        }

        // Split volumes report their first volume extension.
        if let Some(base) = strip_volume_suffix(path) {
            return Format::detect(&base);
        }

        let by_ext = Format::from_extension(&ext);
        if let Ok(mut f) = std::fs::File::open(path) {
            use std::io::Read;
            let mut head = [0u8; 64];
            let n = f.read(&mut head).unwrap_or(0);
            let head = &head[..n];
            // .tar.gz and friends: extension already tells us, keep it.
            if by_ext == Format::Gz && n >= 265 {
                if let Some(inner) = tar_offset(path) {
                    if inner == 0 {
                        return Format::Tgz;
                    }
                }
            }
            if by_ext != Format::Unsupported && by_ext != Format::Gz && !(ext == "exe") {
                return by_ext;
            }
            if let Some(m) = Format::from_magic(head) {
                if ext == "exe" {
                    // Self extracting: report the payload format.
                    return m;
                }
                if by_ext == Format::Unsupported {
                    return m;
                }
                return m;
            }
        }
        by_ext
    }
}

impl std::str::FromStr for Format {
    type Err = ();
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        Ok(Format::from_extension(s))
    }
}

/// For a `.tar.gz`, the tar member starts at offset 0 of the compressed
/// stream; this helper only distinguishes a plain gz from a tar.gz by name.
fn tar_offset(path: &Path) -> Option<u64> {
    let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
    if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        Some(0)
    } else {
        None
    }
}

/// `archive.z01`, `x.7z.001`, `x.part1.rar` -> the base archive path.
pub fn strip_volume_suffix(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_string_lossy().to_string();
    let lower = name.to_ascii_lowercase();

    // name.001 / name.7z.001
    if let Some(dot) = lower.rfind('.') {
        let tail = &lower[dot + 1..];
        if tail.len() == 3 && tail.chars().all(|c| c.is_ascii_digit()) {
            let n: u32 = tail.parse().ok()?;
            if n >= 1 {
                let mut base = path.to_path_buf();
                let keep = &name[..dot];
                if let Some(dot2) = keep.rfind('.') {
                    let inner = keep[dot2 + 1..].to_ascii_lowercase();
                    if matches!(
                        inner.as_str(),
                        "7z" | "zip" | "rar" | "tar" | "cab" | "iso" | "alz" | "egg"
                    ) {
                        base.set_file_name(keep);
                        return Some(base);
                    }
                }
                // Bare .001: the real archive is "<stem>.7z" style; we simply
                // try to find a sibling with a known archive extension.
                for ext in ["7z", "zip", "rar", "tar", "cab", "iso"] {
                    let cand = path.with_extension(ext);
                    if cand.exists() {
                        return Some(cand);
                    }
                }
                base.set_file_name(keep);
                return Some(base);
            }
        }
    }

    // name.z01 .. name.z99 -> name.zip
    if let Some(dot) = lower.rfind('.') {
        let tail = &lower[dot + 1..];
        if tail.len() == 3 && tail.starts_with('z') && tail[1..].chars().all(|c| c.is_ascii_digit())
        {
            let mut p = path.to_path_buf();
            p.set_extension("zip");
            return Some(p);
        }
    }

    // name.r00 -> name.rar
    if let Some(dot) = lower.rfind('.') {
        let tail = &lower[dot + 1..];
        if tail.len() == 3 && tail.starts_with('r') && tail[1..].chars().all(|c| c.is_ascii_digit())
        {
            let mut p = path.to_path_buf();
            p.set_extension("rar");
            return Some(p);
        }
    }
    None
}

/// Extensions registered in the Open dialog and association list.
pub const KNOWN_EXTENSIONS: &[(&str, &str)] = &[
    ("zip", crate::tk!("ZIP archive")),
    ("zipx", crate::tk!("ZIPX archive")),
    ("7z", crate::tk!("7-Zip archive")),
    ("rar", crate::tk!("RAR archive")),
    ("tar", crate::tk!("TAR archive")),
    ("tgz", crate::tk!("Compressed TAR")),
    ("gz", crate::tk!("GZip compressed file")),
    ("tbz", crate::tk!("Compressed TAR")),
    ("bz2", crate::tk!("BZip2 compressed file")),
    ("xz", crate::tk!("XZ compressed file")),
    ("txz", crate::tk!("Compressed TAR")),
    ("zst", crate::tk!("Zstandard compressed file")),
    ("tzst", crate::tk!("Compressed TAR")),
    ("lzh", crate::tk!("LZH archive")),
    ("lha", crate::tk!("LHA archive")),
    ("cab", crate::tk!("Cabinet file")),
    ("iso", crate::tk!("Disc image")),
    ("alz", crate::tk!("ALZip archive")),
    ("egg", crate::tk!("ALZip archive")),
    ("zpaq", crate::tk!("ZPAQ archive")),
    ("001", crate::tk!("Split archive")),
    ("exe", crate::tk!("Self-extracting archive")),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magic_detect() {
        assert_eq!(Format::from_magic(b"PK\x03\x04xxxx"), Some(Format::Zip));
        assert_eq!(
            Format::from_magic(b"7z\xbc\xaf\x27\x1cxxxx"),
            Some(Format::SevenZ)
        );
        assert_eq!(Format::from_magic(b"\x1f\x8b\x08xxx"), Some(Format::Gz));
        assert_eq!(Format::from_magic(b"nope"), None);
        let mut zpaq = b"7kSt\xa0\x31\x83\xd3\x8c\xb2\x28\xb0\xd3zPQ\x02\x01".to_vec();
        assert_eq!(Format::from_magic(&zpaq), Some(Format::Zpaq));
        zpaq[4] = 0;
        assert_eq!(Format::from_magic(&zpaq), None);
        assert_eq!(Format::from_magic(b"zPQxxxx"), Some(Format::Zpaq));
        assert_eq!(Format::from_magic(b"zPQxxxx"), None);
    }

    #[test]
    fn volume_suffix() {
        let p = Path::new("/tmp/a.7z.001");
        assert_eq!(
            strip_volume_suffix(p).unwrap(),
            PathBuf::from("/tmp/a.7z")
        );
        let p = Path::new("/tmp/a.z03");
        assert_eq!(strip_volume_suffix(p).unwrap(), PathBuf::from("/tmp/a.zip"));
        assert!(strip_volume_suffix(Path::new("/tmp/a.zip")).is_none());
    }
}
