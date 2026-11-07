//! LZH / LHA reading.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use delharc::LhaDecodeReader;

use super::{save_stream, ArchiveInfo, ExtractPlan, Job, ReadCtx, Result, SaveOutcome, Stats};
use crate::model::Entry;
use crate::SzError;

fn broken() -> SzError {
    SzError::Broken("Cannot read the LZH structure".into())
}

pub fn list(path: &Path, _ctx: &ReadCtx) -> Result<(Vec<Entry>, Option<String>, bool)> {
    let f = BufReader::with_capacity(128 * 1024, File::open(path)?);
    let mut rd = LhaDecodeReader::new(f).map_err(|_| broken())?;
    let mut entries = Vec::new();
    let mut i = 0usize;
    loop {
        let header = rd.header();
        let name = header.parse_pathname_to_str().replace('\\', "/");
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
        match header.parse_last_modified() {
            delharc::header::TimestampResult::Naive(ndt) => {
                e.modified = chrono::TimeZone::from_local_datetime(&chrono::Local, &ndt).single();
            }
            delharc::header::TimestampResult::Utc(dt) => {
                e.modified = Some(dt.with_timezone(&chrono::Local));
            }
            delharc::header::TimestampResult::None => {}
        }
        if let Some(perm) = header.parse_unix_permissions() {
            e.attributes = Some(perm.bits() as u32);
        }
        entries.push(e);
        i += 1;
        std::io::copy(&mut rd, &mut std::io::sink()).map_err(|_| broken())?;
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
        let name = rd.header().parse_pathname_to_str().replace('\\', "/");
        if name.is_empty() {
            break;
        }
        let is_dir = rd.header().is_directory();
        let size = rd.header().original_size;
        let mtime = match rd.header().parse_last_modified() {
            delharc::header::TimestampResult::Naive(ndt) => {
                chrono::TimeZone::from_local_datetime(&chrono::Local, &ndt)
                    .single()
                    .map(|d| d.timestamp())
            }
            delharc::header::TimestampResult::Utc(dt) => Some(dt.timestamp()),
            delharc::header::TimestampResult::None => None,
        };
        if plan.selects(&name) {
            job.file_started(&name, size);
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
                    stats.files += 1;
                    stats.bytes += n;
                }
                SaveOutcome::Skipped => stats.skipped += 1,
            }
        } else {
            std::io::copy(&mut rd, &mut std::io::sink()).map_err(|_| broken())?;
        }
        if !rd.next_file().map_err(|_| broken())? {
            break;
        }
    }
    Ok(stats)
}

pub fn test(info: &ArchiveInfo, job: &Job) -> Result<Stats> {
    let f = BufReader::with_capacity(128 * 1024, File::open(&info.path)?);
    let mut rd = LhaDecodeReader::new(f).map_err(|_| broken())?;
    let mut stats = Stats::default();
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        job.check()?;
        let name = rd.header().parse_pathname_to_str();
        job.file_started(&name, rd.header().original_size);
        loop {
            job.check()?;
            match rd.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    stats.bytes += n as u64;
                    job.add_bytes(n as u64);
                }
                Err(_) => return Err(broken()),
            }
        }
        stats.files += 1;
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
        let current = rd.header().parse_pathname_to_str().replace('\\', "/");
        if current == name {
            let mut out = Vec::new();
            rd.read_to_end(&mut out)?;
            return Ok(out);
        }
        std::io::copy(&mut rd, &mut std::io::sink()).map_err(|_| broken())?;
        if !rd.next_file().map_err(|_| broken())? {
            break;
        }
    }
    Err(SzError::Format("Entry not found".into()))
}
