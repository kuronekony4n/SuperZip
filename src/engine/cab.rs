//! Microsoft Cabinet (CAB) reading.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use super::{save_stream, ArchiveInfo, ExtractPlan, Job, Result, SaveOutcome, Stats};
use crate::model::Entry;
use crate::SzError;

fn open(path: &Path) -> Result<cab::Cabinet<BufReader<File>>> {
    let f = File::open(path)?;
    cab::Cabinet::new(BufReader::with_capacity(256 * 1024, f))
        .map_err(|e| SzError::Broken(format!("Cannot read the cabinet: {e}")))
}

pub fn list(path: &Path) -> Result<(Vec<Entry>, Option<String>, bool)> {
    let cabinet = open(path)?;
    let mut entries = Vec::new();
    let mut i = 0usize;
    for folder in cabinet.folder_entries() {
        for file in folder.file_entries() {
            let mut e = Entry::new(i, file.name().replace('\\', "/"));
            e.size = file.uncompressed_size() as u64;
            e.packed = 0;
            e.method = match folder.compression_type() {
                cab::CompressionType::None => "Store".to_string(),
                cab::CompressionType::MsZip => "Deflate".to_string(),
                cab::CompressionType::Quantum(_, _) => "Quantum".to_string(),
                cab::CompressionType::Lzx(_) => "LZX".to_string(),
            };
            if let Some(dt) = file.datetime() {
                let d = dt.date();
                let t = dt.time();
                if let Some(date) = chrono::NaiveDate::from_ymd_opt(
                    d.year(),
                    u8::from(d.month()) as u32,
                    d.day() as u32,
                ) {
                    if let Some(time) = chrono::NaiveTime::from_hms_opt(
                        t.hour() as u32,
                        t.minute() as u32,
                        t.second() as u32,
                    ) {
                        e.modified = Some(
                            chrono::TimeZone::from_local_datetime(
                                &chrono::Local,
                                &chrono::NaiveDateTime::new(date, time),
                            )
                            .single()
                            .unwrap_or_else(chrono::Local::now),
                        );
                    }
                }
            }
            let mut attr = 0u32;
            if file.is_read_only() {
                attr |= 0x01;
            }
            if file.is_hidden() {
                attr |= 0x02;
            }
            if file.is_system() {
                attr |= 0x04;
            }
            if file.is_archive() {
                attr |= 0x20;
            }
            if attr != 0 {
                e.attributes = Some(attr);
            }
            entries.push(e);
            i += 1;
        }
    }
    Ok((entries, None, false))
}

pub fn extract(info: &ArchiveInfo, plan: &ExtractPlan, job: &Job) -> Result<Stats> {
    let mut cabinet = open(&info.path)?;
    let mut stats = Stats::default();
    for entry in info.entries.clone() {
        job.check()?;
        if entry.is_dir || !plan.selects(&entry.name) {
            continue;
        }
        job.file_started(&entry.name, entry.size);
        let key = cab_key(&cabinet, &entry.name);
        let reader = cabinet
            .read_file(&key)
            .map_err(|e| SzError::Broken(format!("{}: {e}", entry.name)))?;
        let out = save_stream(
            job,
            &plan.dest,
            &entry.name,
            false,
            entry.size,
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

pub fn test(info: &ArchiveInfo, job: &Job) -> Result<Stats> {
    let mut cabinet = open(&info.path)?;
    let mut stats = Stats::default();
    let mut buf = vec![0u8; 128 * 1024];
    for entry in &info.entries {
        job.check()?;
        job.file_started(&entry.name, entry.size);
        let key = cab_key(&cabinet, &entry.name);
        let mut reader = cabinet
            .read_file(&key)
            .map_err(|e| SzError::Broken(format!("{}: {e}", entry.name)))?;
        loop {
            job.check()?;
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    stats.bytes += n as u64;
                    job.add_bytes(n as u64);
                }
                Err(e) => return Err(SzError::Broken(format!("{}: {e}", entry.name))),
            }
        }
        stats.files += 1;
        job.file_done();
    }
    Ok(stats)
}

pub fn read_entry(info: &ArchiveInfo, name: &str) -> Result<Vec<u8>> {
    let mut cabinet = open(&info.path)?;
    let key = cab_key(&cabinet, name);
    let mut reader = cabinet
        .read_file(&key)
        .map_err(|e| SzError::Broken(format!("{name}: {e}")))?;
    let mut out = Vec::new();
    reader.read_to_end(&mut out)?;
    Ok(out)
}

/// CAB stores names with backslashes; accept both spellings.
fn cab_key<R: std::io::Read + std::io::Seek>(cabinet: &cab::Cabinet<R>, name: &str) -> String {
    if cabinet.get_file_entry(name).is_some() {
        return name.to_string();
    }
    name.replace('/', "\\")
}
