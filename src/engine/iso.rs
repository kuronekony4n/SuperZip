//! ISO 9660 reader with Joliet and Rock Ridge (RRIP 1.09 / 1.12) names.
//!
//! Rock Ridge is preferred when present: it carries long, case-preserving
//! names, POSIX permissions, symlinks and timestamps. Joliet is the
//! fallback, then plain ISO 9660 names. Files bigger than 4 GiB span several
//! directory records ("multi-extent") and are joined back together.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use super::{save_stream, ArchiveInfo, ExtractPlan, Job, Result, SaveOutcome, Stats};
use crate::model::Entry;
use crate::SzError;

const SECTOR: u64 = 2048;
/// A directory larger than this is treated as damage, not data.
const MAX_DIR_BYTES: u64 = 64 * 1024 * 1024;
const MAX_DEPTH: usize = 64;

fn broken(what: &str) -> SzError {
    SzError::Broken(format!("Cannot read the ISO structure ({what})"))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Names {
    Plain,
    Joliet,
    /// `skip` is the SUSP `LEN_SKP` from the root's SP entry.
    RockRidge { skip: usize },
}

#[derive(Clone, Copy)]
struct Volume {
    root_lba: u64,
    root_size: u64,
    names: Names,
}

/// One listed file or folder plus where its bytes live.
struct Node {
    entry: Entry,
    extents: Vec<(u64, u64)>,
    symlink: bool,
}

struct Iso {
    file: File,
    len: u64,
}

impl Iso {
    fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Ok(Self { file, len })
    }

    fn read_at(&mut self, offset: u64, len: u64) -> Result<Vec<u8>> {
        if offset.checked_add(len).is_none_or(|end| end > self.len) {
            return Err(broken("data past the end of the image"));
        }
        let mut buf = vec![0u8; len as usize];
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read_exact(&mut buf)?;
        Ok(buf)
    }

    /// Pick the richest naming scheme the image offers.
    fn volumes(&mut self) -> Result<(Volume, Option<Volume>)> {
        let mut primary: Option<Volume> = None;
        let mut joliet: Option<Volume> = None;
        for i in 16..512 {
            if (i + 1) * SECTOR > self.len {
                break;
            }
            let sec = self.read_at(i * SECTOR, SECTOR)?;
            if &sec[1..6] != b"CD001" {
                break;
            }
            let root = || parse_record(&sec[156..190]);
            match sec[0] {
                1 if primary.is_none() => {
                    if let Some(r) = root() {
                        primary = Some(Volume {
                            root_lba: r.lba,
                            root_size: r.size,
                            names: Names::Plain,
                        });
                    }
                }
                2 if joliet.is_none() => {
                    // UCS-2 escape sequences for levels 1..3.
                    let esc = &sec[88..91];
                    if esc == b"%/@" || esc == b"%/C" || esc == b"%/E" {
                        if let Some(r) = root() {
                            joliet = Some(Volume {
                                root_lba: r.lba,
                                root_size: r.size,
                                names: Names::Joliet,
                            });
                        }
                    }
                }
                255 => break,
                _ => {}
            }
        }
        if let Some(mut p) = primary {
            if let Some(skip) = self.rock_ridge_skip(p.root_lba)? {
                p.names = Names::RockRidge { skip };
                return Ok((p, joliet));
            }
        }
        match (joliet, primary) {
            (Some(j), _) => Ok((j, None)),
            (None, Some(p)) => Ok((p, None)),
            (None, None) => Err(broken("no volume descriptor")),
        }
    }

    /// The root's "." record starts with a SUSP `SP` entry when System Use
    /// fields are in play; Rock Ridge is on when an `ER` names RRIP, or when
    /// RRIP entries show up in that same record.
    fn rock_ridge_skip(&mut self, root_lba: u64) -> Result<Option<usize>> {
        let sec = self.read_at(root_lba * SECTOR, SECTOR)?;
        let Some(rec) = parse_record(&sec) else {
            return Ok(None);
        };
        let su = system_use(&sec[..rec.len], rec.name_len, 0);
        if su.len() < 7 || &su[..2] != b"SP" || su[4] != 0xBE || su[5] != 0xEF {
            return Ok(None);
        }
        let skip = su[6] as usize;
        let mut found = false;
        let mut area = su.to_vec();
        for _ in 0..8 {
            let mut next = None;
            for (sig, data) in susp_entries(&area) {
                match sig {
                    b"ER" if data.len() >= 4 => {
                        let id_len = data[0] as usize;
                        let id = data.get(4..4 + id_len).unwrap_or(&[]);
                        let id = String::from_utf8_lossy(id);
                        if id.contains("RRIP") || id.contains("IEEE_P1282") || id.contains("IEEE_1282") {
                            found = true;
                        }
                    }
                    b"RR" | b"PX" | b"NM" | b"TF" => found = true,
                    b"CE" => next = continuation(data),
                    _ => {}
                }
            }
            match next {
                Some((off, len)) if !found => area = self.read_at(off, len)?,
                _ => break,
            }
        }
        Ok(found.then_some(skip))
    }

    /// Every file and folder under the root, in directory order.
    fn walk(&mut self, vol: Volume) -> Result<(Vec<Node>, bool)> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut bad_names = false;
        self.walk_dir(vol, vol.root_lba, vol.root_size, "", 0, &mut seen, &mut out, &mut bad_names)?;
        for (i, n) in out.iter_mut().enumerate() {
            n.entry.index = i;
        }
        Ok((out, bad_names))
    }

    #[allow(clippy::too_many_arguments)]
    fn walk_dir(
        &mut self,
        vol: Volume,
        lba: u64,
        size: u64,
        prefix: &str,
        depth: usize,
        seen: &mut HashSet<u64>,
        out: &mut Vec<Node>,
        bad_names: &mut bool,
    ) -> Result<()> {
        if depth > MAX_DEPTH || !seen.insert(lba) || size > MAX_DIR_BYTES {
            return Ok(());
        }
        let data = self.read_at(lba * SECTOR, size)?;
        // A file > 4 GiB is a run of records with the same name; all but the
        // last carry the multi-extent flag.
        let mut pending: Option<Node> = None;
        let mut pos = 0usize;
        while pos < data.len() {
            let len = data[pos] as usize;
            if len == 0 {
                // Records never cross a sector; zero means "go to the next one".
                pos = (pos / SECTOR as usize + 1) * SECTOR as usize;
                continue;
            }
            if pos + len > data.len() {
                break;
            }
            let raw = &data[pos..pos + len];
            pos += len;
            let Some(rec) = parse_record(raw) else { continue };
            let name_bytes = &raw[33..33 + rec.name_len];
            if rec.name_len == 1 && name_bytes[0] <= 1 {
                continue; // "." and ".."
            }

            let mut rr = RockRidge::default();
            if let Names::RockRidge { skip } = vol.names {
                let su = system_use(raw, rec.name_len, skip).to_vec();
                self.parse_rock_ridge(su, &mut rr)?;
                if rr.relocated {
                    // The real spot is the CL entry in the original parent.
                    continue;
                }
            }

            let name = match (&rr.name, vol.names) {
                (Some(n), _) => match std::str::from_utf8(n) {
                    Ok(s) => s.to_string(),
                    Err(_) => {
                        *bad_names = true;
                        String::from_utf8_lossy(n).into_owned()
                    }
                },
                (None, Names::Joliet) => joliet_name(name_bytes),
                (None, _) => plain_name(name_bytes),
            };
            if name.is_empty() || name == "." || name == ".." || name.contains('/') {
                continue;
            }
            let full = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };

            // Deep folders moved to rr_moved: the CL record stands in for them.
            let (mut d_lba, mut d_size, mut is_dir) = (rec.lba, rec.size, rec.flags & 0x02 != 0);
            if let Some(child) = rr.child {
                let sec = self.read_at(child * SECTOR, SECTOR)?;
                if let Some(dot) = parse_record(&sec) {
                    d_lba = child;
                    d_size = dot.size;
                    is_dir = true;
                }
            }

            if let Some(p) = pending.as_mut() {
                if p.entry.name == full && !is_dir {
                    p.extents.push((d_lba, d_size));
                    p.entry.size += d_size;
                    p.entry.packed = p.entry.size;
                    if rec.flags & 0x80 == 0 {
                        out.push(pending.take().unwrap());
                    }
                    continue;
                }
                // A broken chain: keep what we have.
                out.push(pending.take().unwrap());
            }

            let mut e = Entry::new(0, full.clone());
            e.is_dir = is_dir;
            e.method = "Store".into();
            e.modified = rr
                .mtime
                .or(rec.mtime)
                .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
                .map(|d| d.with_timezone(&chrono::Local));
            if let Some(mode) = rr.mode {
                e.attributes = Some(mode);
                e.host_os = Some("Unix".into());
            } else if rec.flags & 0x01 != 0 {
                e.attributes = Some(0x02); // hidden
            }
            let symlink = rr.link.is_some();
            if let Some(target) = &rr.link {
                e.extra.push(format!("-> {target}"));
                e.is_dir = false;
            }
            let node = Node {
                extents: if e.is_dir || symlink { Vec::new() } else { vec![(d_lba, d_size)] },
                symlink,
                entry: {
                    if !is_dir && !symlink {
                        e.size = d_size;
                        e.packed = d_size;
                    }
                    e
                },
            };
            if !is_dir && rec.flags & 0x80 != 0 {
                pending = Some(node);
                continue;
            }
            out.push(node);
            if is_dir && !symlink {
                self.walk_dir(vol, d_lba, d_size, &full, depth + 1, seen, out, bad_names)?;
            }
        }
        if let Some(p) = pending {
            out.push(p);
        }
        Ok(())
    }

    /// Read the System Use entries of one record, following `CE`
    /// continuation areas.
    fn parse_rock_ridge(&mut self, mut area: Vec<u8>, rr: &mut RockRidge) -> Result<()> {
        let mut link = LinkBuilder::default();
        for _ in 0..16 {
            let mut next = None;
            for (sig, data) in susp_entries(&area) {
                match sig {
                    b"NM" if !data.is_empty() => {
                        let flags = data[0];
                        // CURRENT / PARENT never name a real entry.
                        if flags & 0x06 == 0 {
                            rr.name.get_or_insert_with(Vec::new).extend_from_slice(&data[1..]);
                        }
                    }
                    b"PX" if data.len() >= 4 => {
                        rr.mode = Some(u32::from_le_bytes([data[0], data[1], data[2], data[3]]));
                    }
                    b"SL" if !data.is_empty() => link.push(&data[1..]),
                    b"TF" if !data.is_empty() => rr.mtime = rr.mtime.or(tf_modified(data)),
                    b"CL" if data.len() >= 4 => {
                        rr.child = Some(u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as u64);
                    }
                    b"RE" => rr.relocated = true,
                    b"CE" => next = continuation(data),
                    b"ST" => break,
                    _ => {}
                }
            }
            match next {
                Some((off, len)) if len <= 64 * 1024 => area = self.read_at(off, len)?,
                _ => break,
            }
        }
        rr.link = link.finish();
        Ok(())
    }
}

#[derive(Default)]
struct RockRidge {
    name: Option<Vec<u8>>,
    mode: Option<u32>,
    mtime: Option<i64>,
    link: Option<String>,
    child: Option<u64>,
    relocated: bool,
}

/// Joins `SL` component records, which may continue across entries.
#[derive(Default)]
struct LinkBuilder {
    root: bool,
    parts: Vec<String>,
    glue: bool,
    any: bool,
}

impl LinkBuilder {
    fn push(&mut self, mut comps: &[u8]) {
        self.any = true;
        while comps.len() >= 2 {
            let flags = comps[0];
            let len = comps[1] as usize;
            let Some(body) = comps.get(2..2 + len) else { break };
            comps = &comps[2 + len..];
            let text = if flags & 0x08 != 0 {
                self.root = true;
                self.parts.clear();
                self.glue = false;
                continue;
            } else if flags & 0x02 != 0 {
                ".".to_string()
            } else if flags & 0x04 != 0 {
                "..".to_string()
            } else {
                String::from_utf8_lossy(body).into_owned()
            };
            match self.parts.last_mut() {
                Some(last) if self.glue => last.push_str(&text),
                _ => self.parts.push(text),
            }
            self.glue = flags & 0x01 != 0;
        }
    }

    fn finish(self) -> Option<String> {
        if !self.any {
            return None;
        }
        let body = self.parts.join("/");
        Some(if self.root { format!("/{body}") } else { body })
    }
}

/// The fixed part of a directory record.
struct Record {
    len: usize,
    lba: u64,
    size: u64,
    flags: u8,
    name_len: usize,
    mtime: Option<i64>,
}

fn parse_record(data: &[u8]) -> Option<Record> {
    let len = *data.first()? as usize;
    if len < 34 || data.len() < len {
        return None;
    }
    let name_len = data[32] as usize;
    if 33 + name_len > len {
        return None;
    }
    Some(Record {
        len,
        lba: u32::from_le_bytes([data[2], data[3], data[4], data[5]]) as u64,
        size: u32::from_le_bytes([data[10], data[11], data[12], data[13]]) as u64,
        flags: data[25],
        name_len,
        mtime: short_date(&data[18..25]),
    })
}

/// The System Use area after the name (and its pad byte).
fn system_use(rec: &[u8], name_len: usize, skip: usize) -> &[u8] {
    let start = 33 + name_len + (name_len + 1) % 2 + skip;
    rec.get(start..).unwrap_or(&[])
}

/// `(signature, payload)` pairs of a SUSP area.
fn susp_entries(area: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos + 4 <= area.len() {
        let len = area[pos + 2] as usize;
        if len < 4 || pos + len > area.len() {
            break;
        }
        out.push((&area[pos..pos + 2], &area[pos + 4..pos + len]));
        pos += len;
    }
    out
}

/// `CE`: block, offset and length of the next System Use area.
fn continuation(data: &[u8]) -> Option<(u64, u64)> {
    if data.len() < 24 {
        return None;
    }
    let le = |o: usize| u32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]) as u64;
    Some((le(0) * SECTOR + le(8), le(16)))
}

/// `TF`: the modification time when recorded.
fn tf_modified(data: &[u8]) -> Option<i64> {
    let flags = data[0];
    let width = if flags & 0x80 != 0 { 17 } else { 7 };
    let mut pos = 1;
    for bit in 0..7 {
        if flags & (1 << bit) == 0 {
            continue;
        }
        let stamp = data.get(pos..pos + width)?;
        if bit == 1 {
            return if width == 7 { short_date(stamp) } else { long_date(stamp) };
        }
        pos += width;
    }
    None
}

/// 7-byte directory record date; the last byte is the UTC offset in
/// 15-minute steps.
fn short_date(d: &[u8]) -> Option<i64> {
    if d.len() < 7 || d[1] == 0 || d[2] == 0 {
        return None;
    }
    let date = chrono::NaiveDate::from_ymd_opt(1900 + d[0] as i32, d[1] as u32, d[2] as u32)?;
    let t = date.and_hms_opt(d[3] as u32, d[4] as u32, d[5] as u32)?;
    Some(t.and_utc().timestamp() - (d[6] as i8) as i64 * 15 * 60)
}

/// 17-byte "YYYYMMDDHHMMSScc" + offset date used by volume descriptors and
/// long-form `TF`.
fn long_date(d: &[u8]) -> Option<i64> {
    let digits = std::str::from_utf8(d.get(..14)?).ok()?;
    let num = |r: std::ops::Range<usize>| digits.get(r)?.parse::<u32>().ok();
    let year = num(0..4)?;
    if year == 0 {
        return None;
    }
    let date = chrono::NaiveDate::from_ymd_opt(year as i32, num(4..6)?, num(6..8)?)?;
    let t = date.and_hms_opt(num(8..10)?, num(10..12)?, num(12..14)?)?;
    Some(t.and_utc().timestamp() - (d[16] as i8) as i64 * 15 * 60)
}

fn plain_name(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw);
    let s = match s.rfind(';') {
        Some(p) => &s[..p],
        None => &s[..],
    };
    s.trim_end_matches('.').to_string()
}

fn joliet_name(raw: &[u8]) -> String {
    let units = raw
        .chunks_exact(2)
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .take_while(|&c| c != 0);
    let s: String = char::decode_utf16(units)
        .map(|c| c.unwrap_or('\u{FFFD}'))
        .collect();
    match s.rfind(';') {
        Some(p) if s[p + 1..].chars().all(|c| c.is_ascii_digit()) => s[..p].to_string(),
        _ => s,
    }
}

/// Walk the image with the best naming scheme. Rock Ridge names are bytes
/// in whatever locale made the disc; when they are not UTF-8 and the disc
/// also has Joliet, use Joliet's Unicode names instead.
fn load(path: &Path) -> Result<(Iso, Vec<Node>)> {
    let mut iso = Iso::open(path)?;
    let (vol, joliet) = iso.volumes()?;
    let (nodes, bad_names) = iso.walk(vol)?;
    if bad_names {
        if let Some(j) = joliet {
            let (nodes, _) = iso.walk(j)?;
            return Ok((iso, nodes));
        }
    }
    Ok((iso, nodes))
}

pub fn list(path: &Path) -> Result<(Vec<Entry>, Option<String>, bool)> {
    let (_, nodes) = load(path)?;
    Ok((nodes.into_iter().map(|n| n.entry).collect(), None, false))
}

/// Reads a file's extents back to back.
struct ExtentReader<'a> {
    file: &'a mut File,
    extents: std::slice::Iter<'a, (u64, u64)>,
    left: u64,
}

impl<'a> ExtentReader<'a> {
    fn new(file: &'a mut File, extents: &'a [(u64, u64)]) -> Self {
        Self {
            file,
            extents: extents.iter(),
            left: 0,
        }
    }
}

impl Read for ExtentReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while self.left == 0 {
            let Some(&(lba, len)) = self.extents.next() else {
                return Ok(0);
            };
            self.file.seek(SeekFrom::Start(lba * SECTOR))?;
            self.left = len;
        }
        let want = buf.len().min(self.left as usize);
        let n = self.file.read(&mut buf[..want])?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "the image is truncated",
            ));
        }
        self.left -= n as u64;
        Ok(n)
    }
}

fn by_name(nodes: &[Node]) -> HashMap<&str, &Node> {
    nodes.iter().map(|n| (n.entry.name.as_str(), n)).collect()
}

pub fn extract(info: &ArchiveInfo, plan: &ExtractPlan, job: &Job) -> Result<Stats> {
    let (mut iso, nodes) = load(&info.path)?;
    let index = by_name(&nodes);
    let mut stats = Stats::default();
    for entry in &info.entries {
        job.check()?;
        if !plan.selects(&entry.name) {
            continue;
        }
        let Some(node) = index.get(entry.name.as_str()) else {
            continue;
        };
        job.file_started(&entry.name, node.entry.size);
        if node.symlink {
            // Creating symlinks needs extra rights on Windows.
            stats.skipped += 1;
            continue;
        }
        let reader = ExtentReader::new(&mut iso.file, &node.extents);
        let out = save_stream(
            job,
            &plan.dest,
            &entry.name,
            node.entry.is_dir,
            node.entry.size,
            node.entry.modified.map(|d| d.timestamp()),
            plan.flat,
            plan.overwrite,
            reader,
        )?;
        match out {
            SaveOutcome::Written(n) => {
                if !node.entry.is_dir {
                    stats.files += 1;
                    stats.bytes += n;
                }
            }
            SaveOutcome::Skipped => stats.skipped += 1,
        }
    }
    Ok(stats)
}

/// ISO has no checksums: a test reads every file and checks it is all there.
pub fn test(info: &ArchiveInfo, job: &Job) -> Result<Stats> {
    let (mut iso, nodes) = load(&info.path)?;
    let mut stats = Stats::default();
    let mut buf = vec![0u8; 256 * 1024];
    for node in nodes.iter().filter(|n| !n.entry.is_dir && !n.symlink) {
        job.check()?;
        job.file_started(&node.entry.name, node.entry.size);
        let mut rd = ExtentReader::new(&mut iso.file, &node.extents);
        let mut total = 0u64;
        loop {
            job.check()?;
            let n = rd
                .read(&mut buf)
                .map_err(|e| SzError::Broken(format!("{}: {e}", node.entry.name)))?;
            if n == 0 {
                break;
            }
            total += n as u64;
            job.add_bytes(n as u64);
        }
        if total != node.entry.size {
            return Err(SzError::Broken(format!("{}: the image is truncated", node.entry.name)));
        }
        stats.files += 1;
        stats.bytes += total;
        job.file_done();
    }
    Ok(stats)
}

pub fn read_entry(info: &ArchiveInfo, name: &str) -> Result<Vec<u8>> {
    let (mut iso, nodes) = load(&info.path)?;
    let node = by_name(&nodes)
        .get(name)
        .copied()
        .filter(|n| !n.entry.is_dir && !n.symlink)
        .ok_or_else(|| SzError::Format("Entry not found".into()))?;
    let mut out = Vec::with_capacity(node.entry.size.min(1 << 30) as usize);
    ExtentReader::new(&mut iso.file, &node.extents).read_to_end(&mut out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_dates() {
        assert_eq!(plain_name(b"README.TXT;1"), "README.TXT");
        assert_eq!(plain_name(b"DIR."), "DIR");
        let j: Vec<u8> = "長い名前.txt;1"
            .encode_utf16()
            .flat_map(|u| u.to_be_bytes())
            .collect();
        assert_eq!(joliet_name(&j), "長い名前.txt");
        // 2024-03-05 10:20:30 at UTC+2 (8 quarter hours).
        let t = short_date(&[124, 3, 5, 10, 20, 30, 8]).unwrap();
        assert_eq!(t, 1709634030 - 2 * 3600);
        assert_eq!(long_date(b"2024030510203000\x08").unwrap(), t);
        assert_eq!(long_date(b"0000000000000000\x00"), None);
    }

    #[test]
    fn symlink_components() {
        let mut b = LinkBuilder::default();
        // ROOT, "usr", "lib" split over two entries with CONTINUE on "li".
        b.push(&[0x08, 0, 0, 3, b'u', b's', b'r', 0x01, 2, b'l', b'i']);
        b.push(&[0, 1, b'b', 0x04, 0]);
        assert_eq!(b.finish().unwrap(), "/usr/lib/..");
        let mut b = LinkBuilder::default();
        b.push(&[0x02, 0, 0, 4, b'f', b'i', b'l', b'e']);
        assert_eq!(b.finish().unwrap(), "./file");
    }
}
