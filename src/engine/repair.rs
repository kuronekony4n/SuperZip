//! ZIP repair: rebuild the central directory from local file headers.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use super::{Job, Result, Stats};
use crate::SzError;

#[derive(Debug)]
struct Local {
    offset: u64,
    flags: u16,
    method: u16,
    time: u16,
    date: u16,
    crc: u32,
    csize: u64,
    usize: u64,
    name: Vec<u8>,
    data_start: u64,
    data_len: u64,
}

fn u16at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// Parse ZIP64 extended information from the extra field.
fn zip64_sizes(extra: &[u8]) -> Option<(u64, u64)> {
    let mut i = 0;
    while i + 4 <= extra.len() {
        let id = u16at(extra, i) as usize;
        let sz = u16at(extra, i + 2) as usize;
        if i + 4 + sz > extra.len() {
            return None;
        }
        if id == 1 && sz >= 16 {
            let usize_ = u64::from_le_bytes(extra[i + 4..i + 12].try_into().ok()?);
            let csize = u64::from_le_bytes(extra[i + 12..i + 20].try_into().ok()?);
            return Some((csize, usize_));
        }
        i += 4 + sz;
    }
    None
}

/// Scan the file for local headers and copy the recoverable ones into a new ZIP.
pub fn repair_zip(src: &Path, dest: &Path, job: &Job) -> Result<Stats> {
    let mut reader = BufReader::with_capacity(512 * 1024, File::open(src)?);
    let total = std::fs::metadata(src)?.len();
    let mut found: Vec<Local> = Vec::new();
    let mut pos = 0u64;
    let mut buf = vec![0u8; 30];

    while pos + 30 <= total {
        job.check()?;
        reader.seek(SeekFrom::Start(pos))?;
        if reader.read_exact(&mut buf).is_err() {
            break;
        }
        if &buf[0..4] != b"PK\x03\x04" {
            pos += 1;
            continue;
        }
        let flags = u16at(&buf, 6);
        let method = u16at(&buf, 8);
        let time = u16at(&buf, 10);
        let date = u16at(&buf, 12);
        let crc = u32at(&buf, 14);
        let mut csize = u32at(&buf, 18) as u64;
        let mut usize_ = u32at(&buf, 22) as u64;
        let nlen = u16at(&buf, 26) as usize;
        let elen = u16at(&buf, 28) as usize;
        if nlen == 0 || nlen > 4096 {
            pos += 4;
            continue;
        }
        let mut name = vec![0u8; nlen];
        if reader.read_exact(&mut name).is_err() {
            break;
        }
        let mut extra = vec![0u8; elen];
        if elen > 0 && reader.read_exact(&mut extra).is_err() {
            break;
        }
        if let Some((c, u)) = zip64_sizes(&extra) {
            if csize == 0xFFFF_FFFF {
                csize = c;
            }
            if usize_ == 0xFFFF_FFFF {
                usize_ = u;
            }
        }
        let name_str = String::from_utf8_lossy(&name).to_string();
        if name_str.contains("..") {
            pos += 4;
            continue;
        }
        let data_start = pos + 30 + nlen as u64 + elen as u64;

        // Sizes unknown (streamed with a data descriptor): locate the next header.
        if flags & 0x0008 != 0 || csize == 0 {
            let mut scan = data_start;
            let mut window = vec![0u8; 64 * 1024];
            let mut found_end = None;
            'outer: while scan < total {
                job.check()?;
                reader.seek(SeekFrom::Start(scan))?;
                let n = reader.read(&mut window).unwrap_or(0);
                if n < 4 {
                    break;
                }
                for i in 0..n.saturating_sub(4) {
                    if &window[i..i + 4] == b"PK\x03\x04" || &window[i..i + 4] == b"PK\x01\x02" {
                        found_end = Some(scan + i as u64);
                        break 'outer;
                    }
                }
                scan += n as u64 - 3;
            }
            let end = found_end.unwrap_or(total);
            csize = end.saturating_sub(data_start);
            usize_ = csize;
        }

        if data_start + csize > total {
            csize = total.saturating_sub(data_start);
            usize_ = csize;
        }

        found.push(Local {
            offset: pos,
            flags: flags & !0x0008,
            method,
            time,
            date,
            crc,
            csize,
            usize: usize_,
            name,
            data_start,
            data_len: csize,
        });
        pos = data_start + csize;
    }

    if found.is_empty() {
        return Err(SzError::Format(
            "The selected file has no data to repair".into(),
        ));
    }

    // Write the rebuilt archive.
    let out = BufWriter::with_capacity(512 * 1024, File::create(dest)?);
    let mut w = out;
    let mut central: Vec<(Local, u64)> = Vec::new();
    let mut written = 0u64;
    let mut stats = Stats::default();
    let mut copy = vec![0u8; 256 * 1024];

    for mut e in found {
        job.check()?;
        job.file_started(&String::from_utf8_lossy(&e.name).to_string(), e.usize);
        let offset = written;
        // Local header (30 bytes + name, no extra field).
        let mut h = Vec::with_capacity(30 + e.name.len());
        h.extend_from_slice(b"PK\x03\x04");
        h.extend_from_slice(&20u16.to_le_bytes()); // version needed
        h.extend_from_slice(&e.flags.to_le_bytes());
        h.extend_from_slice(&e.method.to_le_bytes());
        h.extend_from_slice(&e.time.to_le_bytes());
        h.extend_from_slice(&e.date.to_le_bytes());
        h.extend_from_slice(&e.crc.to_le_bytes());
        h.extend_from_slice(&(e.csize as u32).to_le_bytes());
        h.extend_from_slice(&(e.usize as u32).to_le_bytes());
        h.extend_from_slice(&(e.name.len() as u16).to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes());
        h.extend_from_slice(&e.name);
        w.write_all(&h)?;

        reader.seek(SeekFrom::Start(e.data_start))?;
        let mut left = e.data_len;
        while left > 0 {
            job.check()?;
            let want = copy.len().min(left as usize);
            let n = reader.read(&mut copy[..want])?;
            if n == 0 {
                break;
            }
            w.write_all(&copy[..n])?;
            left -= n as u64;
        }
        stats.files += 1;
        stats.bytes += e.usize;
        written = offset + h.len() as u64 + e.data_len;
        e.offset = offset;
        central.push((e, offset));
        job.file_done();
    }

    // Central directory.
    let cd_start = written;
    let mut cd_size = 0u64;
    for (e, offset) in &central {
        let mut c = Vec::with_capacity(46 + e.name.len());
        c.extend_from_slice(b"PK\x01\x02");
        c.extend_from_slice(&20u16.to_le_bytes()); // version made by
        c.extend_from_slice(&20u16.to_le_bytes()); // version needed
        c.extend_from_slice(&e.flags.to_le_bytes());
        c.extend_from_slice(&e.method.to_le_bytes());
        c.extend_from_slice(&e.time.to_le_bytes());
        c.extend_from_slice(&e.date.to_le_bytes());
        c.extend_from_slice(&e.crc.to_le_bytes());
        c.extend_from_slice(&(e.csize as u32).to_le_bytes());
        c.extend_from_slice(&(e.usize as u32).to_le_bytes());
        c.extend_from_slice(&(e.name.len() as u16).to_le_bytes());
        c.extend_from_slice(&0u16.to_le_bytes()); // extra
        c.extend_from_slice(&0u16.to_le_bytes()); // comment
        c.extend_from_slice(&0u16.to_le_bytes()); // disk
        c.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        c.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        c.extend_from_slice(&(*offset as u32).to_le_bytes());
        c.extend_from_slice(&e.name);
        cd_size += c.len() as u64;
        w.write_all(&c)?;
    }
    let count = central.len() as u16;
    let mut eocd = Vec::new();
    eocd.extend_from_slice(b"PK\x05\x06");
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&count.to_le_bytes());
    eocd.extend_from_slice(&count.to_le_bytes());
    eocd.extend_from_slice(&(cd_size as u32).to_le_bytes());
    eocd.extend_from_slice(&(cd_start as u32).to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    w.write_all(&eocd)?;
    w.flush()?;
    Ok(stats)
}

/// Default destination for a repair: `<name>_repaired.zip`.
pub fn default_dest(src: &Path) -> PathBuf {
    let stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "archive".into());
    src.with_file_name(format!("{stem}_repaired.zip"))
}
