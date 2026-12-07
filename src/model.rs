//! Archive entry model, folder tree, sorting and formatting helpers.

use std::collections::HashMap;

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

use crate::{tk, tr, trf};

/// One file or folder inside an archive.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Index inside the backend (stable for the lifetime of an open archive).
    pub index: usize,
    /// Full path inside the archive, always `/` separated, no leading slash.
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub packed: u64,
    pub modified: Option<DateTime<Local>>,
    pub crc: Option<u32>,
    /// Compression method as shown in the "Method" column.
    pub method: String,
    pub encrypted: bool,
    /// "AES-256", "ZipCrypto", ... when known.
    pub enc_method: Option<String>,
    /// Windows attribute bits when the format carries them.
    pub attributes: Option<u32>,
    pub comment: Option<String>,
    /// Extra facts: symlink target, unix mode, solid block, ...
    pub extra: Vec<String>,
    pub host_os: Option<String>,
}

impl Entry {
    pub fn new(index: usize, name: impl Into<String>) -> Self {
        Self {
            index,
            name: name.into(),
            is_dir: false,
            size: 0,
            packed: 0,
            modified: None,
            crc: None,
            method: String::new(),
            encrypted: false,
            enc_method: None,
            attributes: None,
            comment: None,
            extra: Vec::new(),
            host_os: None,
        }
    }

    /// Last path component.
    pub fn base_name(&self) -> &str {
        match self.name.rfind('/') {
            Some(p) => &self.name[p + 1..],
            None => &self.name,
        }
    }

    /// Parent folder path ("" for root).
    pub fn parent(&self) -> &str {
        match self.name.rfind('/') {
            Some(p) => &self.name[..p],
            None => "",
        }
    }

    /// Lower case extension without the dot.
    pub fn ext(&self) -> String {
        let base = self.base_name();
        match base.rfind('.') {
            Some(p) if p + 1 < base.len() && !self.is_dir => base[p + 1..].to_lowercase(),
            _ => String::new(),
        }
    }

    /// "invoice.pdf" -> "PDF", "folder" -> "Folder"
    pub fn kind_label(&self) -> String {
        if self.is_dir {
            return tr!("Folder").to_string();
        }
        let e = self.ext();
        if e.is_empty() {
            tr!("File").to_string()
        } else {
            e.to_uppercase()
        }
    }

    pub fn attributes_text(&self) -> String {
        let Some(a) = self.attributes else {
            return String::new();
        };
        if self.host_os.as_deref() == Some("Unix") {
            return unix_mode_text(a, self.is_dir);
        }
        let mut s = String::new();
        // Windows attribute bits.
        let map = [
            (0x0001, 'R'),
            (0x0002, 'H'),
            (0x0004, 'S'),
            (0x0010, 'D'),
            (0x0020, 'A'),
            (0x0800, 'C'),
            (0x4000, 'E'),
        ];
        for (bit, ch) in map {
            if a & bit != 0 {
                s.push(ch);
            }
        }
        s
    }
}

/// POSIX mode bits as `ls -l` shows them ("drwxr-xr-x").
pub fn unix_mode_text(mode: u32, is_dir: bool) -> String {
    let kind = match mode & 0o170000 {
        0o040000 => 'd',
        0o120000 => 'l',
        0o020000 => 'c',
        0o060000 => 'b',
        0o010000 => 'p',
        0o140000 => 's',
        0 if is_dir => 'd',
        _ => '-',
    };
    let mut s = String::with_capacity(10);
    s.push(kind);
    for (i, ch) in "rwxrwxrwx".chars().enumerate() {
        let bit = 0o400 >> i;
        let special = match i {
            2 if mode & 0o4000 != 0 => Some('s'),
            5 if mode & 0o2000 != 0 => Some('s'),
            8 if mode & 0o1000 != 0 => Some('t'),
            _ => None,
        };
        s.push(match (special, mode & bit != 0) {
            (Some(c), true) => c,
            (Some(c), false) => c.to_ascii_uppercase(),
            (None, true) => ch,
            (None, false) => '-',
        });
    }
    s
}

/// Directory aggregation: children and totals.
#[derive(Default, Clone)]
pub struct DirNode {
    pub subdirs: Vec<String>,
    pub files: Vec<usize>,
    pub total_size: u64,
    pub total_packed: u64,
}

/// Index over all entries, keyed by folder path.
#[derive(Clone)]
pub struct Tree {
    pub dirs: HashMap<String, DirNode>,
    pub entry_count: usize,
    pub total_size: u64,
    pub total_packed: u64,
    pub folder_count: usize,
    pub file_count: usize,
    pub encrypted_count: usize,
    pub solid: bool,
    /// True when at least one entry has a per-file comment.
    pub has_comments: bool,
    /// Oldest / newest modification, for the summary bar.
    pub newest: Option<DateTime<Local>>,
}

impl Tree {
    pub fn build(entries: &[Entry], solid: bool) -> Self {
        let mut dirs: HashMap<String, DirNode> = HashMap::new();
        dirs.entry(String::new()).or_default();

        // Normalise every entry name and make sure all parent folders exist.
        for e in entries {
            let mut acc = String::new();
            let parts: Vec<&str> = e.name.split('/').filter(|p| !p.is_empty()).collect();
            if parts.is_empty() {
                continue;
            }
            for (i, part) in parts.iter().enumerate() {
                let is_last = i + 1 == parts.len();
                if is_last && !e.is_dir {
                    let parent = acc.clone();
                    dirs.entry(parent).or_default().files.push(e.index);
                } else {
                    let child = if acc.is_empty() {
                        (*part).to_string()
                    } else {
                        format!("{acc}/{part}")
                    };
                    let parent = acc.clone();
                    let node = dirs.entry(parent).or_default();
                    if !node.subdirs.iter().any(|d| d == &child) {
                        node.subdirs.push(child.clone());
                    }
                    dirs.entry(child.clone()).or_default();
                    acc = child;
                }
            }
        }

        // Post-order aggregation of sizes (deepest first).
        let mut keys: Vec<(usize, String)> = dirs
            .keys()
            // The root has depth 0 and "a" depth 1, so children always come first.
            .map(|k| (if k.is_empty() { 0 } else { k.matches('/').count() + 1 }, k.clone()))
            .collect();
        keys.sort_by(|a, b| b.0.cmp(&a.0));
        let mut by_index: HashMap<usize, (u64, u64)> = HashMap::new();
        for e in entries {
            if !e.is_dir {
                by_index.insert(e.index, (e.size, e.packed));
            }
        }
        for (_, key) in keys {
            let node = dirs.get(&key).cloned().unwrap_or_default();
            let mut size = 0u64;
            let mut packed = 0u64;
            for fi in &node.files {
                if let Some((s, p)) = by_index.get(fi) {
                    size += *s;
                    packed += *p;
                }
            }
            for sub in &node.subdirs {
                if let Some(sn) = dirs.get(sub) {
                    size += sn.total_size;
                    packed += sn.total_packed;
                }
            }
            if let Some(n) = dirs.get_mut(&key) {
                n.total_size = size;
                n.total_packed = packed;
            }
        }

        let file_count = entries.iter().filter(|e| !e.is_dir).count();
        let folder_count = dirs.len().saturating_sub(1);
        let total_size = entries.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
        let total_packed = entries.iter().filter(|e| !e.is_dir).map(|e| e.packed).sum();
        let encrypted_count = entries.iter().filter(|e| e.encrypted).count();
        let has_comments = entries.iter().any(|e| e.comment.is_some());
        let newest = entries.iter().filter_map(|e| e.modified).max();

        Self {
            dirs,
            entry_count: entries.len(),
            total_size,
            total_packed,
            folder_count,
            file_count,
            encrypted_count,
            solid,
            has_comments,
            newest,
        }
    }

    pub fn node(&self, path: &str) -> Option<&DirNode> {
        self.dirs.get(path)
    }
}

// ---------------------------------------------------------------------------
// Sorting
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
pub enum SortKey {
    Name,
    Kind,
    Size,
    Packed,
    Modified,
    Method,
    Encryption,
    Crc,
    Attributes,
}

impl SortKey {
    /// English label; translate it where it is shown (the menu helpers do).
    pub fn label(&self) -> &'static str {
        match self {
            SortKey::Name => tk!("Name"),
            SortKey::Kind => tk!("Type"),
            SortKey::Size => tk!("Original"),
            SortKey::Packed => tk!("Compressed"),
            SortKey::Modified => tk!("Modified"),
            SortKey::Method => tk!("Compression Method"),
            SortKey::Encryption => tk!("Encryption"),
            SortKey::Crc => "CRC",
            SortKey::Attributes => tk!("Attributes"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SortSpec {
    pub key: SortKey,
    pub ascending: bool,
    pub folders_first: bool,
}

impl Default for SortSpec {
    fn default() -> Self {
        Self {
            key: SortKey::Name,
            ascending: true,
            folders_first: true,
        }
    }
}

// ---------------------------------------------------------------------------
// Formatting helpers
// ---------------------------------------------------------------------------

pub fn format_size(bytes: u64) -> String {
    const K: f64 = 1024.0;
    let b = bytes as f64;
    if bytes == 0 {
        return "0 B".to_string();
    }
    if b < K {
        return format!("{bytes} B");
    }
    if b < K * K {
        return trim_float(b / K, 1) + " KB";
    }
    if b < K * K * K {
        return trim_float(b / (K * K), 2) + " MB";
    }
    trim_float(b / (K * K * K), 2) + " GB"
}

fn trim_float(v: f64, digits: usize) -> String {
    let s = format!("{v:.digits$}");
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    if s.is_empty() {
        "0".into()
    } else {
        s
    }
}

pub fn format_size_precise(bytes: u64) -> String {
    trf!("{} ({} bytes)", format_size(bytes), bytes)
}

pub fn format_datetime(dt: &Option<DateTime<Local>>) -> String {
    match dt {
        Some(d) => d.format("%Y-%m-%d %H:%M").to_string(),
        None => tr!("Unknown").to_string(),
    }
}

pub fn format_ratio(packed: u64, size: u64) -> String {
    if size == 0 {
        "-".to_string()
    } else {
        format!("{:.0}%", (packed as f64 / size as f64) * 100.0)
    }
}

pub fn format_crc(crc: Option<u32>) -> String {
    match crc {
        Some(c) => format!("{c:08X}"),
        None => "-".to_string(),
    }
}

/// Sort entries for display, returning indices into `entries`.
pub fn sort_entries(entries: &[Entry], indices: &[usize], spec: SortSpec) -> Vec<usize> {
    let mut v: Vec<usize> = indices.to_vec();
    v.sort_by(|&a, &b| {
        let ea = &entries[a];
        let eb = &entries[b];
        if spec.folders_first {
            match (ea.is_dir, eb.is_dir) {
                (true, false) => return std::cmp::Ordering::Less,
                (false, true) => return std::cmp::Ordering::Greater,
                _ => {}
            }
        }
        let ord = match spec.key {
            SortKey::Name => natural_cmp(ea.base_name(), eb.base_name()),
            SortKey::Kind => natural_cmp(&ea.kind_label(), &eb.kind_label()),
            SortKey::Size => ea.size.cmp(&eb.size),
            SortKey::Packed => ea.packed.cmp(&eb.packed),
            SortKey::Modified => ea.modified.cmp(&eb.modified),
            SortKey::Method => natural_cmp(&ea.method, &eb.method),
            SortKey::Encryption => natural_cmp(
                ea.enc_method.as_deref().unwrap_or(""),
                eb.enc_method.as_deref().unwrap_or(""),
            ),
            SortKey::Crc => ea.crc.unwrap_or(0).cmp(&eb.crc.unwrap_or(0)),
            SortKey::Attributes => natural_cmp(&ea.attributes_text(), &eb.attributes_text()),
        };
        if spec.ascending {
            ord
        } else {
            ord.reverse()
        }
    });
    v
}

/// Compare strings treating digit runs numerically ("file2" < "file10").
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (mut ai, mut bi) = (a.char_indices().peekable(), b.char_indices().peekable());
    let mut last = Ordering::Equal;
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return last,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some((pa, ca)), Some((pb, cb))) => {
                if ca.is_ascii_digit() && cb.is_ascii_digit() {
                    let na: String = a[pa..]
                        .chars()
                        .take_while(|c| c.is_ascii_digit())
                        .collect();
                    let nb: String = b[pb..]
                        .chars()
                        .take_while(|c| c.is_ascii_digit())
                        .collect();
                    let ta = na.trim_start_matches('0');
                    let tb = nb.trim_start_matches('0');
                    let cmp = ta
                        .len()
                        .cmp(&tb.len())
                        .then_with(|| ta.cmp(tb))
                        .then_with(|| na.len().cmp(&nb.len()));
                    if cmp != Ordering::Equal {
                        return cmp;
                    }
                    // Skip the digit runs.
                    for _ in 0..na.chars().count() {
                        ai.next();
                    }
                    for _ in 0..nb.chars().count() {
                        bi.next();
                    }
                } else {
                    let la = ca.to_lowercase().next().unwrap_or(ca);
                    let lb = cb.to_lowercase().next().unwrap_or(cb);
                    let cmp = la.cmp(&lb);
                    if cmp != Ordering::Equal {
                        return cmp;
                    }
                    last = ca.cmp(&cb);
                    ai.next();
                    bi.next();
                }
            }
        }
    }
}

/// Make a file name that does not exist yet: "name (2).txt".
pub fn unique_path(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(p) if p > 0 => (&name[..p], &name[p..]),
        _ => (name, ""),
    };
    for n in 2..10_000 {
        let c = dir.join(format!("{stem} ({n}){ext}"));
        if !c.exists() {
            return c;
        }
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_sort() {
        assert_eq!(natural_cmp("a2", "a10"), std::cmp::Ordering::Less);
        assert_eq!(natural_cmp("a10", "a10"), std::cmp::Ordering::Equal);
        assert_eq!(natural_cmp("b", "a"), std::cmp::Ordering::Greater);
    }

    #[test]
    fn sizes() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(1024 * 1024), "1 MB");
    }

    #[test]
    fn tree_totals() {
        let mut a = Entry::new(0, "docs/a.txt");
        a.size = 100;
        a.packed = 40;
        let mut b = Entry::new(1, "docs/b.txt");
        b.size = 50;
        b.packed = 10;
        let mut d = Entry::new(2, "docs/");
        d.is_dir = true;
        let tree = Tree::build(&[a, b, d], false);
        let node = tree.node("docs").unwrap();
        assert_eq!(node.total_size, 150);
        assert_eq!(node.total_packed, 50);
        assert_eq!(tree.node("").unwrap().subdirs, vec!["docs".to_string()]);
    }

    /// The root used to share depth 0 with top-level folders, so its total
    /// depended on HashMap order. Build repeatedly to catch any ordering luck.
    #[test]
    fn root_total_includes_top_level_folders() {
        for _ in 0..64 {
            let mut entries = Vec::new();
            for (i, name) in ["code/a.rs", "misc/b.bin", "music/c.wav", "photos/d.png", "readme.md"]
                .iter()
                .enumerate()
            {
                let mut e = Entry::new(i, *name);
                e.size = 10;
                entries.push(e);
            }
            let tree = Tree::build(&entries, false);
            assert_eq!(tree.node("").unwrap().total_size, 50);
        }
    }
}
