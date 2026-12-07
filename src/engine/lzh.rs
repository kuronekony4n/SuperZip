//! LZH / LHA reading. Writing lives in `lzh_write`.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use delharc::header::LhaHeader;
use delharc::LhaDecodeReader;

use super::text::{decode_name, encoding_for};
use super::{save_stream, ArchiveInfo, ExtractPlan, Job, ReadCtx, Result, SaveOutcome, Stats};
use crate::model::Entry;
use crate::SzError;

fn broken() -> SzError {
    SzError::Broken("Cannot read the LZH structure".into())
}

/// The entry path, '/'-separated, decoded from the raw header bytes.
///
/// delharc escapes every non-ASCII byte as `%xx`, so the name is rebuilt
/// here: the 0x46 code page header picks the charset (65001 = UTF-8, as
/// SuperZip writes it); without one, valid UTF-8 is taken as is and legacy
/// names (usually Shift-JIS) go through the code page / auto-detect logic.
fn entry_name(header: &LhaHeader, ctx: &ReadCtx) -> String {
    let mut file: Option<&[u8]> = None;
    let mut dir: Option<&[u8]> = None;
    let mut codepage: Option<u32> = None;
    for ext in header.iter_extra() {
        match ext {
            [0x01, data @ ..] => file = Some(data),
            [0x02, data @ ..] => dir = Some(data),
            [0x46, a, b, c, d, ..] => codepage = Some(u32::from_le_bytes([*a, *b, *c, *d])),
            _ => {}
        }
    }
    let file = file.unwrap_or(&header.filename);
    let file = file.split(|&b| b == 0).next().unwrap_or_default();
    let mut raw: Vec<u8> = Vec::with_capacity(file.len() + dir.map_or(0, |d| d.len()) + 1);
    if let Some(d) = dir {
        raw.extend_from_slice(d.split(|&b| b == 0).next().unwrap_or_default());
        raw.push(0xFF);
    }
    raw.extend_from_slice(file);
    // 0xFF is the LHa path separator; it never occurs in UTF-8 or Shift-JIS.
    for b in raw.iter_mut() {
        if *b == 0xFF {
            *b = b'/';
        }
    }
    let text = match codepage {
        Some(65001) => String::from_utf8_lossy(&raw).into_owned(),
        Some(cp) => match encoding_for(&cp.to_string()) {
            Some(enc) => enc.decode(&raw).0.into_owned(),
            None => decode_name(&raw, false, ctx.encoding, ctx.auto_detect),
        },
        None => decode_name(&raw, false, ctx.encoding, ctx.auto_detect),
    };
    text.split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != "." && *p != "..")
        .collect::<Vec<_>>()
        .join("/")
}

/// Read the current entry's data into `out` and verify its CRC-16.
///
/// Folders carry no data (delharc refuses to "decode" `-lhd-`), so they are
/// skipped; `next_file` discards whatever was not read.
fn read_checked<W: std::io::Write>(
    rd: &mut LhaDecodeReader<BufReader<File>>,
    out: &mut W,
    name: &str,
) -> Result<u64> {
    if rd.header().is_directory() {
        return Ok(0);
    }
    if !rd.is_decoder_supported() {
        let method = rd
            .header()
            .compression_method()
            .map(|m| m.to_string())
            .unwrap_or_else(|e| String::from_utf8_lossy(&e.0).into_owned());
        return Err(SzError::Unsupported(format!("{name}: LZH method {method}")));
    }
    let n = std::io::copy(rd, out).map_err(|e| match e.kind() {
        std::io::ErrorKind::InvalidData => SzError::Broken(format!("{name}: {e}")),
        _ => SzError::Io(e),
    })?;
    rd.crc_check()
        .map_err(|_| SzError::Broken(format!("{name}: CRC mismatch")))?;
    Ok(n)
}

fn mtime_of(header: &LhaHeader) -> Option<chrono::DateTime<chrono::Local>> {
    match header.parse_last_modified() {
        delharc::header::TimestampResult::Naive(ndt) => {
            chrono::TimeZone::from_local_datetime(&chrono::Local, &ndt).single()
        }
        delharc::header::TimestampResult::Utc(dt) => Some(dt.with_timezone(&chrono::Local)),
        delharc::header::TimestampResult::None => None,
    }
}

pub fn list(path: &Path, ctx: &ReadCtx) -> Result<(Vec<Entry>, Option<String>, bool)> {
    let f = BufReader::with_capacity(128 * 1024, File::open(path)?);
    let mut rd = LhaDecodeReader::new(f).map_err(|_| broken())?;
    let mut entries = Vec::new();
    let mut i = 0usize;
    loop {
        let header = rd.header();
        let name = entry_name(header, ctx);
        if name.is_empty() {
            break;
        }
        let mut e = Entry::new(i, name);
        e.is_dir = header.is_directory();
        e.size = header.original_size;
        e.packed = header.compressed_size;
        e.method = header
            .compression_method()
            .map(|m| format!("{m}"))
            .unwrap_or_else(|_| "Unknown".into());
        e.modified = mtime_of(header);
        if let Some(perm) = header.parse_unix_permissions() {
            e.attributes = Some(perm.bits() as u32);
        }
        entries.push(e);
        i += 1;
        // next_file skips the packed data without decoding it.
        if !rd.next_file().map_err(|_| broken())? {
            break;
        }
    }
    Ok((entries, None, false))
}

pub fn extract(info: &ArchiveInfo, plan: &ExtractPlan, job: &Job) -> Result<Stats> {
    let f = BufReader::with_capacity(128 * 1024, File::open(&info.path)?);
    let mut rd = LhaDecodeReader::new(f).map_err(|_| broken())?;
    let mut stats = Stats::default();
    loop {
        job.check()?;
        let name = entry_name(rd.header(), &info.ctx);
        if name.is_empty() {
            break;
        }
        let is_dir = rd.header().is_directory();
        let size = rd.header().original_size;
        let mtime = mtime_of(rd.header()).map(|d| d.timestamp());
        if plan.selects(&name) {
            job.file_started(&name, size);
            if !is_dir && !rd.is_decoder_supported() {
                // Report the method instead of a generic "broken" error.
                read_checked(&mut rd, &mut std::io::sink(), &name)?;
            }
            let out = save_stream(
                job,
                &plan.dest,
                &name,
                is_dir,
                size,
                mtime,
                plan.flat,
                plan.overwrite,
                &mut rd,
            )?;
            match out {
                SaveOutcome::Written(n) => {
                    if !is_dir && rd.crc_check().is_err() {
                        let msg = format!("{name}: CRC mismatch");
                        if !info.ctx.ignore_crc {
                            return Err(SzError::Broken(msg));
                        }
                        stats.warnings.push(msg);
                    }
                    stats.files += 1;
                    stats.bytes += n;
                }
                SaveOutcome::Skipped => stats.skipped += 1,
            }
        }
        if !rd.next_file().map_err(|_| broken())? {
            break;
        }
    }
    Ok(stats)
}

/// Counts bytes for the progress display while testing.
struct ProgressSink<'a> {
    job: &'a Job,
}

impl std::io::Write for ProgressSink<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.job.is_cancelled() {
            return Err(std::io::Error::other("cancelled"));
        }
        self.job.add_bytes(buf.len() as u64);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub fn test(info: &ArchiveInfo, job: &Job) -> Result<Stats> {
    let f = BufReader::with_capacity(128 * 1024, File::open(&info.path)?);
    let mut rd = LhaDecodeReader::new(f).map_err(|_| broken())?;
    let mut stats = Stats::default();
    loop {
        job.check()?;
        let name = entry_name(rd.header(), &info.ctx);
        job.file_started(&name, rd.header().original_size);
        let n = read_checked(&mut rd, &mut ProgressSink { job }, &name);
        job.check()?;
        stats.bytes += n?;
        stats.files += 1;
        job.file_done();
        if !rd.next_file().map_err(|_| broken())? {
            break;
        }
    }
    Ok(stats)
}

pub fn read_entry(info: &ArchiveInfo, name: &str) -> Result<Vec<u8>> {
    let f = BufReader::with_capacity(128 * 1024, File::open(&info.path)?);
    let mut rd = LhaDecodeReader::new(f).map_err(|_| broken())?;
    loop {
        let current = entry_name(rd.header(), &info.ctx);
        if current == name {
            let mut out = Vec::new();
            read_checked(&mut rd, &mut out, name)?;
            return Ok(out);
        }
        if !rd.next_file().map_err(|_| broken())? {
            break;
        }
    }
    Err(SzError::Format("Entry not found".into()))
}
