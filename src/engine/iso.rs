//! Minimal ISO 9660 / Joliet reader (PSD at sector 16, recursive directory walk).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use super::{save_stream, ArchiveInfo, ExtractPlan, Job, Result, SaveOutcome, Stats};
use crate::model::Entry;
use crate::SzError;

const SECTOR: u64 = 2048;

struct Iso {
    file: File,
}

#[derive(Clone)]
struct DirRec {
    lba: u64,
    size: u64,
    is_dir: bool,
    name: String,
    mtime: Option<i64>,
}

impl Iso {
    fn open(path: &Path) -> Result<Self> {
        Ok(Self {
            file: File::open(path)?,
        })
    }

    fn sector(&mut self, n: u64) -> Result<Vec<u8>> {
        let mut buf = vec![0u8; SECTOR as usize];
        self.file.seek(SeekFrom::Start(n * SECTOR))?;
        self.file.read_exact(&mut buf).map_err(|e| {
            SzError::Broken(format!("Cannot read sector {n}: {e}"))
        })?;
        Ok(buf)
    }

    fn root(&mut self) -> Result<(u64, u64, bool)> {
        let mut chosen: Option<(Vec<u8>, bool)> = None;
        for i in 16..64 {
            let sec = self.sector(i)?;
            if &sec[1..6] != b"CD001" {
                break;
            }
            match sec[0] {
                1 => {
                    if chosen.is_none() {
                        chosen = Some((sec.clone(), false));
                    }
                }
                2 => {
                    // Joliet escape sequences: %/@, %/C, %/E
                    let esc = &sec[88..91];
                    if (esc == b"%/@" || esc == b"%/C" || esc == b"%/E") && chosen.is_none() {
                        chosen = Some((sec.clone(), true));
                    }
                }
                255 => break,
                _ => {}
            }
        }
        let (sec, joliet) = chosen.ok_or_else(|| SzError::Broken("No ISO volume descriptor".into()))?;
        let rec = parse_dir_rec(&sec[156..190], joliet)
            .ok_or_else(|| SzError::Broken("Broken ISO root directory".into()))?;
        Ok((rec.lba, rec.size, joliet))
    }
}

fn parse_dir_rec(data: &[u8], joliet: bool) -> Option<DirRec> {
    if data.len() < 34 || data[0] < 34 {
        return None;
    }
    let len = data[0] as usize;
    if data.len() < len {
        return None;
    }
    let lba = u32::from_le_bytes([data[2], data[3], data[4], data[5]]) as u64;
    let size = u32::from_le_bytes([data[10], data[11], data[12], data[13]]) as u64;
    let flags = data[25];
    let name_len = data[32] as usize;
    if 33 + name_len > len {
        return None;
    }
    let raw = &data[33..33 + name_len];
    let name = if joliet {
        let mut s = String::new();
        for chunk in raw.chunks(2) {
            if chunk.len() == 2 {
                let c = u16::from_be_bytes([chunk[0], chunk[1]]);
                if c != 0 {
                    s.push(char::from_u32(c as u32).unwrap_or('?'));
                }
            } else if chunk[0] != 0 {
                s.push(chunk[0] as char);
            }
        }
        s
    } else {
        String::from_utf8_lossy(raw)
            .trim_end_matches('.')
            .trim_end_matches(";1")
            .to_string()
    };
    let name = name.trim_end_matches(";1").to_string();
    let mtime = {
        let d = &data[18..25];
        let year = 1900 + d[0] as i32;
        let month = d[1] as u32;
        let day = d[2] as u32;
        let h = d[3] as u32;
        let mi = d[4] as u32;
        let s = d[5] as u32;
        chrono::NaiveDate::from_ymd_opt(year, month.max(1), day.max(1))
            .and_then(|date| date.and_hms_opt(h.min(23), mi.min(59), s.min(59)))
            .map(|dt| dt.and_utc().timestamp())
    };
    Some(DirRec {
        lba,
        size,
        is_dir: flags & 0x02 != 0,
        name,
        mtime,
    })
}

fn walk(
    iso: &mut Iso,
    lba: u64,
    size: u64,
    prefix: &str,
    joliet: bool,
    out: &mut Vec<Entry>,
    depth: usize,
) -> Result<()> {
    if depth > 32 {
        return Ok(());
    }
    let mut data = vec![0u8; size as usize];
    iso.file.seek(SeekFrom::Start(lba * SECTOR))?;
    iso.file.read_exact(&mut data)?;
    let mut pos = 0usize;
    while pos + 34 <= data.len() {
        let len = data[pos] as usize;
        if len == 0 {
            // Move to the next sector boundary.
            let next = ((pos / SECTOR as usize) + 1) * SECTOR as usize;
            if next <= pos {
                break;
            }
            pos = next;
            continue;
        }
        if pos + len > data.len() {
            break;
        }
        if let Some(rec) = parse_dir_rec(&data[pos..pos + len], joliet) {
            if rec.name != "\u{0}" && rec.name != "\u{1}" && !rec.name.is_empty() {
                let full = if prefix.is_empty() {
                    rec.name.clone()
                } else {
                    format!("{prefix}/{}", rec.name)
                };
                let mut e = Entry::new(out.len(), full.clone());
                e.is_dir = rec.is_dir;
                e.size = rec.size;
                e.packed = rec.size;
                e.method = "Store".into();
                e.modified = rec
                    .mtime
                    .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
                    .map(|d| d.with_timezone(&chrono::Local));
                out.push(e);
                if rec.is_dir {
                    walk(iso, rec.lba, rec.size, &full, joliet, out, depth + 1)?;
                }
            }
        }
        pos += len;
    }
    Ok(())
}

pub fn list(path: &Path) -> Result<(Vec<Entry>, Option<String>, bool)> {
    let mut iso = Iso::open(path)?;
    let (lba, size, joliet) = iso.root()?;
    let mut entries = Vec::new();
    walk(&mut iso, lba, size, "", joliet, &mut entries, 0)?;
    Ok((entries, None, false))
}

pub fn extract(info: &ArchiveInfo, plan: &ExtractPlan, job: &Job) -> Result<Stats> {
    let mut iso = Iso::open(&info.path)?;
    let (_, _, joliet) = iso.root()?;
    // Re-walk to recover extents (the Entry model keeps names only).
    let (lba, size, _) = iso.root()?;
    let mut flat = Vec::new();
    walk(&mut iso, lba, size, "", joliet, &mut flat, 0)?;
    let mut extents: std::collections::HashMap<String, (u64, u64, bool)> = Default::default();
    collect_extents(&mut iso, lba, size, "", joliet, &mut extents, 0)?;

    let mut stats = Stats::default();
    for entry in &info.entries {
        job.check()?;
        if !plan.selects(&entry.name) {
            continue;
        }
        let Some((elba, elen, _)) = extents.get(&entry.name).copied() else {
            continue;
        };
        job.file_started(&entry.name, elen);
        if entry.is_dir {
            let mut sink = std::io::empty();
            let _ = save_stream(
                job,
                &plan.dest,
                &entry.name,
                true,
                0,
                None,
                plan.flat,
                plan.overwrite,
                &mut sink,
            );
            continue;
        }
        let mut f = File::open(&info.path)?;
        f.seek(SeekFrom::Start(elba * SECTOR))?;
        let reader = f.take(elen);
        let out = save_stream(
            job,
            &plan.dest,
            &entry.name,
            false,
            elen,
            entry.modified.map(|d| d.timestamp()),
            plan.flat,
            plan.overwrite,
            reader,
        )?;
        match out {
            SaveOutcome::Written(n) => {
                stats.files += 1;
                stats.bytes += n;
            }
            SaveOutcome::Skipped => stats.skipped += 1,
        }
    }
    Ok(stats)
}

fn collect_extents(
    iso: &mut Iso,
    lba: u64,
    size: u64,
    prefix: &str,
    joliet: bool,
    out: &mut std::collections::HashMap<String, (u64, u64, bool)>,
    depth: usize,
) -> Result<()> {
    if depth > 32 {
        return Ok(());
    }
    let mut data = vec![0u8; size as usize];
    iso.file.seek(SeekFrom::Start(lba * SECTOR))?;
    iso.file.read_exact(&mut data)?;
    let mut pos = 0usize;
    while pos + 34 <= data.len() {
        let len = data[pos] as usize;
        if len == 0 {
            let next = ((pos / SECTOR as usize) + 1) * SECTOR as usize;
            if next <= pos {
                break;
            }
            pos = next;
            continue;
        }
        if pos + len > data.len() {
            break;
        }
        if let Some(rec) = parse_dir_rec(&data[pos..pos + len], joliet) {
            if rec.name != "\u{0}" && rec.name != "\u{1}" && !rec.name.is_empty() {
                let full = if prefix.is_empty() {
                    rec.name.clone()
                } else {
                    format!("{prefix}/{}", rec.name)
                };
                out.insert(full.clone(), (rec.lba, rec.size, rec.is_dir));
                if rec.is_dir {
                    collect_extents(iso, rec.lba, rec.size, &full, joliet, out, depth + 1)?;
                }
            }
        }
        pos += len;
    }
    Ok(())
}

pub fn test(info: &ArchiveInfo, job: &Job) -> Result<Stats> {
    let plan = ExtractPlan::all_to(std::env::temp_dir().join("superzip-iso-test"));
    let mut p = plan;
    p.overwrite = crate::settings::OverwritePolicy::Skip;
    let mut stats = extract(info, &p, job)?;
    let _ = std::fs::remove_dir_all(&p.dest);
    stats.files += 0;
    Ok(stats)
}

pub fn read_entry(info: &ArchiveInfo, name: &str) -> Result<Vec<u8>> {
    let mut iso = Iso::open(&info.path)?;
    let (_, _, joliet) = iso.root()?;
    let (lba, size, _) = iso.root()?;
    let mut extents = Default::default();
    collect_extents(&mut iso, lba, size, "", joliet, &mut extents, 0)?;
    let (elba, elen, _) = extents
        .get(name)
        .copied()
        .ok_or_else(|| SzError::Format("Entry not found".into()))?;
    let mut f = File::open(&info.path)?;
    f.seek(SeekFrom::Start(elba * SECTOR))?;
    let mut out = vec![0u8; elen as usize];
    f.read_exact(&mut out)?;
    Ok(out)
}
