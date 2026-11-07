//! 7-Zip: list, extract, test, create.

use std::fs::File;
use std::io::{BufWriter, Read, Seek, Write};
use std::path::Path;

use sevenz_rust2::encoder_options::{EncoderOptions, Lzma2Options};
use sevenz_rust2::{
    ArchiveEntry as SevenEntry, ArchiveReader, ArchiveWriter, EncoderConfiguration, EncoderMethod,
    Password,
};

use super::{
    read_seek, save_stream, ArchiveInfo, CreatePlan, ExtractPlan, InputFile, Job, ReadCtx, Result,
    SaveOutcome, Stats,
};
use crate::model::Entry;
use crate::SzError;

fn nt_to_local(nt: sevenz_rust2::NtTime) -> Option<chrono::DateTime<chrono::Local>> {
    let raw = u64::from(nt);
    if raw == 0 {
        return None;
    }
    // NT epoch 1601-01-01, 100 ns ticks.
    const EPOCH: u64 = 116_444_736_000_000_000;
    if raw < EPOCH {
        return None;
    }
    let secs = (raw - EPOCH) / 10_000_000;
    chrono::DateTime::from_timestamp(secs as i64, 0).map(|d| d.with_timezone(&chrono::Local))
}

fn local_to_nt(dt: Option<chrono::DateTime<chrono::Local>>) -> sevenz_rust2::NtTime {
    const EPOCH: u64 = 116_444_736_000_000_000;
    match dt {
        Some(d) => {
            let secs = d.timestamp().max(0) as u64;
            sevenz_rust2::NtTime::new(EPOCH + secs * 10_000_000)
        }
        None => sevenz_rust2::NtTime::now(),
    }
}

fn method_label(id: &[u8]) -> String {
    match id {
        [0x00] => "Copy".into(),
        [0x21] => "LZMA2".into(),
        [0x03, 0x01, 0x01] => "LZMA".into(),
        [0x04, 0x01, 0x08] => "Deflate".into(),
        [0x04, 0x02, 0x02] => "BZip2".into(),
        [0x03, 0x04, 0x01] => "PPMd".into(),
        [0x04, 0xf7, 0x11, 0x01] => "Zstandard".into(),
        [0x06, 0xf1, 0x07, 0x01] => "AES-256".into(),
        other => format!("{other:02x?}"),
    }
}

pub fn list(
    path: &Path,
    volumes: &[std::path::PathBuf],
    ctx: &ReadCtx,
) -> Result<(Vec<Entry>, Option<String>, bool)> {
    let pwd = match ctx.password.as_deref() {
        Some(p) if !p.is_empty() => Password::new(p),
        _ => Password::empty(),
    };
    // Split volumes must be read as one concatenated stream.
    let archive = if volumes.len() > 1 {
        let mut reader = read_seek(path, volumes)?;
        match sevenz_rust2::Archive::read(&mut reader, &pwd) {
            Ok(a) => a,
            Err(sevenz_rust2::Error::PasswordRequired) => {
                return Err(SzError::Format("Password is needed".into()))
            }
            Err(e) => return Err(e.into()),
        }
    } else {
        match sevenz_rust2::Archive::open_with_password(path, &pwd) {
            Ok(a) => a,
            Err(sevenz_rust2::Error::PasswordRequired) => {
                return Err(SzError::Format("Password is needed".into()))
            }
            Err(e) => return Err(e.into()),
        }
    };

    let mut entries = Vec::with_capacity(archive.files.len());
    for (i, f) in archive.files.iter().enumerate() {
        let mut e = Entry::new(i, f.name.replace('\\', "/"));
        e.is_dir = f.is_directory;
        e.size = f.size;
        e.packed = 0;
        e.modified = nt_to_local(f.last_modified_date).filter(|_| f.has_last_modified_date);
        if f.has_crc {
            e.crc = Some(f.crc as u32);
        }
        e.encrypted = archive.is_file_encrypted(i);
        e.enc_method = if e.encrypted {
            Some("AES-256".into())
        } else {
            None
        };
        // Per-file compression method from the block table, when derivable.
        e.method = block_method(&archive, i).unwrap_or_else(|| {
            if archive.is_solid {
                "LZMA2 (solid)".into()
            } else {
                "LZMA2".into()
            }
        });
        if f.has_windows_attributes {
            e.attributes = Some(f.windows_attributes);
        }
        entries.push(e);
    }
    Ok((entries, None, archive.is_solid))
}

fn block_method(archive: &sevenz_rust2::Archive, _file: usize) -> Option<String> {
    archive
        .blocks
        .first()
        .and_then(|b| b.coders.first())
        .map(|c| method_label(c.encoder_method_id()))
}

pub fn extract(info: &ArchiveInfo, plan: &ExtractPlan, job: &Job) -> Result<Stats> {
    let pwd = match plan.password.clone().or_else(|| info.ctx.password.clone()) {
        Some(p) if !p.is_empty() => Password::new(&p),
        _ => Password::empty(),
    };
    if info.volumes.len() > 1 {
        let reader = read_seek(&info.path, &info.volumes)?;
        let mut ar = ArchiveReader::new(reader, pwd)?;
        return extract_with(&mut ar, info, plan, job);
    }
    let mut ar = match ArchiveReader::open(&info.path, pwd) {
        Ok(r) => r,
        Err(sevenz_rust2::Error::PasswordRequired) => return Err(SzError::Password),
        Err(e) => return Err(e.into()),
    };
    extract_with(&mut ar, info, plan, job)
}

fn extract_with<R: Read + Seek>(
    ar: &mut ArchiveReader<R>,
    info: &ArchiveInfo,
    plan: &ExtractPlan,
    job: &Job,
) -> Result<Stats> {
    let mut stats = Stats::default();
    let mut err: Option<SzError> = None;
    ar.for_each_entries(|entry, reader| {
        if job.check().is_err() {
            err = Some(SzError::Cancelled);
            return Ok(false);
        }
        let name = entry.name.replace('\\', "/");
        if !plan.selects(&name) {
            return Ok(true);
        }
        job.file_started(&name, entry.size);
        let mtime = if entry.has_last_modified_date {
            nt_to_local(entry.last_modified_date).map(|d| d.timestamp())
        } else {
            None
        };
        let res = save_stream(
            job,
            &plan.dest,
            &name,
            entry.is_directory,
            entry.size,
            mtime,
            plan.flat,
            plan.overwrite,
            reader,
        );
        match res {
            Ok(SaveOutcome::Written(n)) => {
                stats.files += 1;
                stats.bytes += n;
            }
            Ok(SaveOutcome::Skipped) => stats.skipped += 1,
            Err(e) => {
                err = Some(e);
                return Ok(false);
            }
        }
        Ok(true)
    })?;
    if let Some(e) = err {
        return Err(e);
    }
    let _ = info;
    Ok(stats)
}

pub fn test(info: &ArchiveInfo, job: &Job) -> Result<Stats> {
    let pwd = match info.ctx.password.as_deref() {
        Some(p) if !p.is_empty() => Password::new(p),
        _ => Password::empty(),
    };
    if info.volumes.len() > 1 {
        let reader = read_seek(&info.path, &info.volumes)?;
        let mut ar = ArchiveReader::new(reader, pwd)?;
        return test_with(&mut ar, job);
    }
    let mut ar = match ArchiveReader::open(&info.path, pwd) {
        Ok(r) => r,
        Err(sevenz_rust2::Error::PasswordRequired) => return Err(SzError::Password),
        Err(e) => return Err(e.into()),
    };
    test_with(&mut ar, job)
}

fn test_with<R: Read + Seek>(ar: &mut ArchiveReader<R>, job: &Job) -> Result<Stats> {
    let mut stats = Stats::default();
    ar.for_each_entries(|entry, reader| {
        if job.check().is_err() {
            return Ok(false);
        }
        job.file_started(&entry.name, entry.size);
        let mut buf = vec![0u8; 128 * 1024];
        let mut total = 0u64;
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    total += n as u64;
                    job.add_bytes(n as u64);
                }
                Err(e) => return Err(sevenz_rust2::Error::Io(e, std::borrow::Cow::Borrowed(""))),
            }
        }
        stats.files += 1;
        stats.bytes += total;
        job.file_done();
        Ok(true)
    })?;
    Ok(stats)
}

pub fn read_entry(info: &ArchiveInfo, name: &str) -> Result<Vec<u8>> {
    let pwd = match info.ctx.password.as_deref() {
        Some(p) if !p.is_empty() => Password::new(p),
        _ => Password::empty(),
    };
    if info.volumes.len() > 1 {
        let reader = read_seek(&info.path, &info.volumes)?;
        let mut ar = ArchiveReader::new(reader, pwd)?;
        return Ok(ar.read_file(name)?);
    }
    let mut ar = ArchiveReader::open(&info.path, pwd)?;
    Ok(ar.read_file(name)?)
}

pub fn create(plan: &CreatePlan, inputs: &[InputFile], tmp: &Path, job: &Job) -> Result<Stats> {
    let file = File::create(tmp)?;
    let mut writer = ArchiveWriter::new(BufWriter::new(file))?;

    let level = plan.level.clamp(0, 9) as u32;
    let compression = if plan.level == 0 {
        EncoderConfiguration::new(EncoderMethod::COPY)
    } else {
        EncoderConfiguration::new(EncoderMethod::LZMA2)
            .with_options(EncoderOptions::Lzma2(Lzma2Options::from_level(level)))
    };
    let mut methods = vec![compression];
    if let Some(pwd) = plan.password.as_deref().filter(|p| !p.is_empty()) {
        use sevenz_rust2::encoder_options::AesEncoderOptions;
        methods.push(
            EncoderConfiguration::new(EncoderMethod::AES256_SHA256)
                .with_options(EncoderOptions::Aes(AesEncoderOptions::new(Password::new(pwd)))),
        );
    }
    writer.set_content_methods(methods);
    writer.set_encrypt_header(plan.encrypt_names);

    let mut stats = Stats::default();
    for input in inputs {
        job.check()?;
        job.file_started(&input.name, input.size);
        if input.is_dir {
            let mut e = SevenEntry::new_directory(&input.name);
            e.last_modified_date = local_to_nt(input.modified.and_then(secs_to_local));
            e.has_last_modified_date = true;
            let _ = writer.push_archive_entry::<File>(e, None)?;
            stats.files += 1;
            job.file_done();
            continue;
        }
        let mut e = SevenEntry::new_file(&input.name);
        e.size = input.size;
        e.has_stream = true;
        e.last_modified_date = local_to_nt(input.modified.and_then(secs_to_local));
        e.has_last_modified_date = true;
        let mut src = File::open(&input.source)
            .map_err(|err| SzError::Format(format!("Cannot read {}: {err}", input.source.display())))?;
        let mut buf = vec![0u8; 256 * 1024];
        // Push one file at a time; the writer compresses on push.
        let mut collector = Vec::new();
        loop {
            job.check()?;
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            collector.extend_from_slice(&buf[..n]);
            job.add_bytes(n as u64);
        }
        let cursor = std::io::Cursor::new(collector);
        let _ = writer.push_archive_entry(e, Some(cursor))?;
        stats.files += 1;
        stats.bytes += input.size;
        job.file_done();
    }
    let mut bw = writer.finish()?;
    let _ = bw.flush();
    Ok(stats)
}

fn secs_to_local(secs: i64) -> Option<chrono::DateTime<chrono::Local>> {
    chrono::DateTime::from_timestamp(secs, 0).map(|d| d.with_timezone(&chrono::Local))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{build_inputs, open as open_archive};
    use crate::format::Format;

    #[test]
    fn create_and_read() {
        let dir = std::env::temp_dir().join("sz_7z_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("a.txt");
        std::fs::write(&src, b"seven zip test").unwrap();
        let inputs = build_inputs(&[src.clone()], &[]).unwrap();
        let mut plan = CreatePlan::default();
        plan.format = Format::SevenZ;
        plan.target = dir.join("t.7z");
        let job = Job::new(std::sync::Arc::new(super::super::Progress::default()));
        create(&plan, &inputs, &plan.target, &job).unwrap();
        let info = open_archive(&plan.target, &ReadCtx::default()).unwrap();
        assert_eq!(info.entries.len(), 1);
        let data = read_entry(&info, "a.txt").unwrap();
        assert_eq!(data, b"seven zip test");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
