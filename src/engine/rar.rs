//! RAR (4 and 5) reading through the unrar library.

use std::fs::File;
use std::io::Cursor;
use std::path::Path;

use unrar::Archive;

use super::{
    save_stream, ArchiveInfo, ExtractPlan, InputFile, Job, ReadCtx, Result, SaveOutcome, Stats,
};
use crate::model::Entry;
use crate::SzError;

fn open<'a>(path: &'a Path, password: Option<&'a str>) -> Archive<'a> {
    match password.filter(|p| !p.is_empty()) {
        Some(p) => Archive::with_password(path, p),
        None => Archive::new(path),
    }
}

fn map_err(e: unrar::error::UnrarError) -> SzError {
    use unrar::error::Code;
    match e.code {
        Code::BadPassword => SzError::Password,
        _ => {
            let text = format!("{e:?}");
            if text.to_lowercase().contains("password") {
                SzError::Password
            } else if text.to_lowercase().contains("crc") {
                SzError::Broken("CRC error".into())
            } else {
                SzError::Format(text)
            }
        }
    }
}

pub fn list(path: &Path, ctx: &ReadCtx) -> Result<(Vec<Entry>, Option<String>, bool)> {
    let archive = open(path, ctx.password.as_deref());
    let mut open = archive.open_for_listing().map_err(map_err)?;
    let solid = open.is_solid();
    let mut entries = Vec::new();
    let mut i = 0usize;
    while let Some(header) = open.read_header().map_err(map_err)? {
        {
            let e = header.entry();
            let mut entry = Entry::new(i, e.filename.to_string_lossy().replace('\\', "/"));
            entry.is_dir = e.is_directory();
            entry.size = e.unpacked_size;
            entry.packed = 0;
            entry.encrypted = e.is_encrypted();
            if entry.encrypted {
                entry.enc_method = Some("AES-256".into());
            }
            entry.method = "RAR".to_string();
            entry.crc = Some(e.file_crc);
            let t = e.file_time;
            if t > 0 {
                entry.modified = chrono::DateTime::from_timestamp(t as i64, 0)
                    .map(|d| d.with_timezone(&chrono::Local));
            }
            entries.push(entry);
        }
        i += 1;
        open = header.skip().map_err(map_err)?;
    }
    Ok((entries, None, solid))
}

pub fn extract(info: &ArchiveInfo, plan: &ExtractPlan, job: &Job) -> Result<Stats> {
    let password = plan.password.clone().or_else(|| info.ctx.password.clone());
    let archive = open(&info.path, password.as_deref());
    let mut open = archive.open_for_processing().map_err(map_err)?;
    let mut stats = Stats::default();
    while let Some(header) = open.read_header().map_err(map_err)? {
        let name = header.entry().filename.to_string_lossy().replace('\\', "/");
        let is_dir = header.entry().is_directory();
        let size = header.entry().unpacked_size;
        let mtime = {
            let t = header.entry().file_time;
            if t > 0 {
                Some(t as i64)
            } else {
                None
            }
        };
        if !plan.selects(&name) {
            open = header.skip().map_err(map_err)?;
            continue;
        }
        job.check()?;
        job.file_started(&name, size);
        if is_dir {
            open = header.skip().map_err(map_err)?;
            let _ = save_stream(
                job,
                &plan.dest,
                &name,
                true,
                0,
                None,
                plan.flat,
                plan.overwrite,
                std::io::empty(),
            );
            continue;
        }
        let (data, next) = header.read().map_err(map_err)?;
        let out = save_stream(
            job,
            &plan.dest,
            &name,
            false,
            data.len() as u64,
            mtime,
            plan.flat,
            plan.overwrite,
            Cursor::new(data),
        )?;
        match out {
            SaveOutcome::Written(n) => {
                stats.files += 1;
                stats.bytes += n;
            }
            SaveOutcome::Skipped => stats.skipped += 1,
        }
        open = next;
    }
    Ok(stats)
}

pub fn test(info: &ArchiveInfo, job: &Job) -> Result<Stats> {
    let archive = open(&info.path, info.ctx.password.as_deref());
    let mut open = archive.open_for_processing().map_err(map_err)?;
    let mut stats = Stats::default();
    while let Some(header) = open.read_header().map_err(map_err)? {
        job.check()?;
        let name = header.entry().filename.to_string_lossy().to_string();
        job.file_started(&name, header.entry().unpacked_size);
        let (data, next) = header.read().map_err(map_err)?;
        stats.files += 1;
        stats.bytes += data.len() as u64;
        job.add_bytes(data.len() as u64);
        job.file_done();
        open = next;
    }
    Ok(stats)
}

pub fn read_entry(info: &ArchiveInfo, name: &str) -> Result<Vec<u8>> {
    let archive = open(&info.path, info.ctx.password.as_deref());
    let mut open = archive.open_for_processing().map_err(map_err)?;
    while let Some(header) = open.read_header().map_err(map_err)? {
        let current = header.entry().filename.to_string_lossy().replace('\\', "/");
        if current == name {
            let (data, _next) = header.read().map_err(map_err)?;
            return Ok(data);
        }
        open = header.skip().map_err(map_err)?;
    }
    Err(SzError::Format("Entry not found".into()))
}

/// RAR cannot be created here; kept for signature symmetry.
pub fn create(_plan: &super::CreatePlan, _inputs: &[InputFile], _tmp: &Path, _job: &Job) -> Result<Stats> {
    Err(SzError::Unsupported(
        "RAR archives cannot be created; the format is proprietary".into(),
    ))
}

#[allow(dead_code)]
fn unused(_f: Option<File>) {}
