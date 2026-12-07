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
    read_seek, save_stream, ArchiveInfo, CreatePlan, ExtractPlan, InputFile, Job, Method, ReadCtx,
    Result, SaveOutcome, Stats,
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
        [0x04, 0xf7, 0x11, 0x02] => "Brotli".into(),
        [0x04, 0xf7, 0x11, 0x04] => "LZ4".into(),
        [0x04, 0x01, 0x09] => "Deflate64".into(),
        [0x03, 0x03, 0x01, 0x03] => "BCJ".into(),
        [0x03, 0x03, 0x01, 0x1b] => "BCJ2".into(),
        [0x0a] => "ARM64".into(),
        [0x03] => "Delta".into(),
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

/// The coder for `plan.method` at `plan.level` (level 0 always stores).
fn compression_config(plan: &CreatePlan) -> EncoderConfiguration {
    use sevenz_rust2::encoder_options::{
        BrotliOptions, Lz4Options, PpmdOptions, ZstandardOptions,
    };
    let level = plan.level.clamp(0, 9) as u32;
    if level == 0 {
        return EncoderConfiguration::new(EncoderMethod::COPY);
    }
    match plan.method.for_format(crate::format::Format::SevenZ) {
        Method::Ppmd => EncoderConfiguration::new(EncoderMethod::PPMD)
            .with_options(EncoderOptions::Ppmd(PpmdOptions::from_level(level))),
        // Zstandard levels run 1..=22; spread 1..=9 over 1..=19 (20+ needs
        // a huge window and is rarely worth it).
        Method::Zstd => EncoderConfiguration::new(EncoderMethod::ZSTD).with_options(
            EncoderOptions::Zstd(ZstandardOptions::from_level(1 + (level - 1) * 9 / 4)),
        ),
        // Brotli quality runs 0..=11; 9 maps to 11.
        Method::Brotli => EncoderConfiguration::new(EncoderMethod::BROTLI).with_options(
            EncoderOptions::Brotli(BrotliOptions::from_quality_window((level * 11).div_ceil(9), 22)),
        ),
        // LZ4 has no level knob in 7z.
        Method::Lz4 => EncoderConfiguration::new(EncoderMethod::LZ4)
            .with_options(EncoderOptions::Lz4(Lz4Options::default())),
        _ => EncoderConfiguration::new(EncoderMethod::LZMA2)
            .with_options(EncoderOptions::Lzma2(Lzma2Options::from_level(level))),
    }
}

pub fn create(plan: &CreatePlan, inputs: &[InputFile], tmp: &Path, job: &Job) -> Result<Stats> {
    let file = File::create(tmp)?;
    let mut writer = ArchiveWriter::new(BufWriter::new(file))?;

    let mut methods = vec![compression_config(plan)];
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

// ---------------------------------------------------------------------------
// Editing
// ---------------------------------------------------------------------------

/// A 7z entry for a file or folder on disk.
fn input_entry(input: &InputFile) -> SevenEntry {
    let mut e = if input.is_dir {
        SevenEntry::new_directory(&input.name)
    } else {
        let mut e = SevenEntry::new_file(&input.name);
        e.size = input.size;
        e.has_stream = input.size > 0;
        e
    };
    e.last_modified_date = local_to_nt(input.modified.and_then(secs_to_local));
    e.has_last_modified_date = true;
    e
}

/// Opens a file only when first read, so a solid block over thousands of
/// files never holds them all open. Counts bytes for the progress bar.
struct LazyFile<'a> {
    path: std::path::PathBuf,
    file: Option<File>,
    done: bool,
    job: &'a Job,
    count: bool,
}

impl Read for LazyFile<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.done {
            return Ok(0);
        }
        if self.job.is_cancelled() {
            return Err(std::io::Error::other("Cancelled"));
        }
        if self.file.is_none() {
            self.file = Some(File::open(&self.path)?);
        }
        let n = self.file.as_mut().unwrap().read(buf)?;
        if n == 0 {
            self.done = true;
            self.file = None;
        } else if self.count {
            self.job.add_bytes(n as u64);
        }
        Ok(n)
    }
}

/// The compression the archive uses now (`None` = stored).
fn current_method(archive: &sevenz_rust2::Archive) -> Option<Method> {
    let mut stored = false;
    for coder in archive.blocks.iter().flat_map(|b| b.coders.iter()) {
        let id = coder.encoder_method_id();
        let m = if id == EncoderMethod::ID_PPMD {
            Method::Ppmd
        } else if id == EncoderMethod::ID_ZSTD {
            Method::Zstd
        } else if id == EncoderMethod::ID_BROTLI {
            Method::Brotli
        } else if id == EncoderMethod::ID_LZ4 {
            Method::Lz4
        } else if id == EncoderMethod::ID_COPY {
            stored = true;
            continue;
        } else if id == EncoderMethod::ID_LZMA2
            || id == EncoderMethod::ID_LZMA
            || id == EncoderMethod::ID_BZIP2
            || id == EncoderMethod::ID_DEFLATE
            || id == EncoderMethod::ID_DEFLATE64
        {
            Method::Lzma2
        } else {
            continue; // AES, BCJ and other filters
        };
        return Some(m);
    }
    if stored {
        None
    } else {
        Some(Method::Lzma2)
    }
}

/// True when the file list itself is encrypted ("Encrypt file names").
fn headers_encrypted(info: &ArchiveInfo) -> bool {
    if info.ctx.password.as_deref().is_none_or(str::is_empty) {
        return false;
    }
    let Ok(mut r) = read_seek(&info.path, &info.volumes) else {
        return false;
    };
    matches!(
        sevenz_rust2::Archive::read(&mut r, &Password::empty()),
        Err(sevenz_rust2::Error::PasswordRequired)
    )
}

/// Removes the scratch folder however the rebuild ends.
struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type Kept = Vec<(SevenEntry, Option<std::path::PathBuf>)>;

/// Decode every kept entry into `dir`, in archive order.
fn unpack_kept<R: Read + Seek>(
    ar: &mut ArchiveReader<R>,
    job: &Job,
    keep: super::Renamer,
    dir: &Path,
) -> Result<Kept> {
    let mut kept = Vec::new();
    let mut cancelled = false;
    let mut n = 0usize;
    ar.for_each_entries(|entry, rd| {
        if job.is_cancelled() {
            cancelled = true;
            return Ok(false);
        }
        if entry.is_anti_item {
            return Ok(true);
        }
        let name = entry.name.replace('\\', "/");
        let Some(new_name) = keep(&name) else {
            return Ok(true);
        };
        let mut e = entry.clone();
        e.name = new_name;
        if entry.is_directory || !entry.has_stream {
            kept.push((e, None));
            return Ok(true);
        }
        job.file_started(&name, entry.size);
        let path = dir.join(format!("{n:08}"));
        n += 1;
        let mut f = BufWriter::new(File::create(&path)?);
        std::io::copy(rd, &mut f)?;
        f.flush()?;
        kept.push((e, Some(path)));
        Ok(true)
    })
    .map_err(|e| match e {
        sevenz_rust2::Error::PasswordRequired => SzError::Password,
        other => SzError::from(other),
    })?;
    if cancelled {
        return Err(SzError::Cancelled);
    }
    Ok(kept)
}

/// Write the archive to `out` with each entry kept, renamed or dropped by
/// `keep`, then `extra` appended. 7z blocks cannot be copied piecemeal, so
/// everything is decoded and compressed again with the archive's own
/// method, solid mode, password and file-name encryption.
pub fn rebuild(
    info: &ArchiveInfo,
    job: &Job,
    keep: super::Renamer,
    extra: &[InputFile],
    plan: &CreatePlan,
    out: &Path,
) -> Result<Stats> {
    let password = info.ctx.password.clone().filter(|p| !p.is_empty());
    let pwd = password.as_deref().map(Password::new).unwrap_or_else(Password::empty);
    let header_enc = headers_encrypted(info);
    let scratch = Scratch(out.with_extension("parts"));
    let _ = std::fs::remove_dir_all(&scratch.0);
    std::fs::create_dir_all(&scratch.0)?;

    let (archive, kept) = if info.volumes.len() > 1 {
        let mut ar = ArchiveReader::new(read_seek(&info.path, &info.volumes)?, pwd)?;
        let kept = unpack_kept(&mut ar, job, keep, &scratch.0)?;
        (ar.archive().clone(), kept)
    } else {
        let mut ar = match ArchiveReader::open(&info.path, pwd) {
            Ok(r) => r,
            Err(sevenz_rust2::Error::PasswordRequired) => return Err(SzError::Password),
            Err(e) => return Err(e.into()),
        };
        let kept = unpack_kept(&mut ar, job, keep, &scratch.0)?;
        (ar.archive().clone(), kept)
    };
    let encrypted = header_enc || (0..archive.files.len()).any(|i| archive.is_file_encrypted(i));
    if encrypted && password.is_none() {
        return Err(SzError::Format("Password is needed".into()));
    }

    let mut p = plan.clone();
    match current_method(&archive) {
        Some(m) => p.method = m,
        None => p.level = 0,
    }
    let mut methods = vec![compression_config(&p)];
    if encrypted {
        use sevenz_rust2::encoder_options::AesEncoderOptions;
        methods.push(
            EncoderConfiguration::new(EncoderMethod::AES256_SHA256).with_options(EncoderOptions::Aes(
                AesEncoderOptions::new(Password::new(password.as_deref().unwrap_or_default())),
            )),
        );
    }
    let mut writer = ArchiveWriter::new(BufWriter::new(File::create(out)?))?;
    writer.set_content_methods(methods);
    writer.set_encrypt_header(header_enc);

    let mut stats = Stats::default();
    // Entries without data, then data: kept entries first, in archive
    // order, then the new files.
    let mut streams: Vec<(SevenEntry, std::path::PathBuf, bool)> = Vec::new();
    for (e, path) in kept {
        match path {
            Some(p) => streams.push((e, p, false)),
            None => {
                writer.push_archive_entry::<File>(e, None)?;
                stats.files += 1;
            }
        }
    }
    for input in extra {
        let e = input_entry(input);
        if e.has_stream && !input.is_dir {
            streams.push((e, input.source.clone(), true));
        } else {
            writer.push_archive_entry::<File>(e, None)?;
            stats.files += 1;
        }
    }
    let lazy = |path: std::path::PathBuf, count: bool| LazyFile {
        path,
        file: None,
        done: false,
        job,
        count,
    };
    if archive.is_solid && streams.len() > 1 {
        let mut entries = Vec::with_capacity(streams.len());
        let mut readers = Vec::with_capacity(streams.len());
        for (e, path, count) in streams {
            stats.bytes += e.size;
            entries.push(e);
            readers.push(sevenz_rust2::SourceReader::new(lazy(path, count)));
        }
        stats.files += entries.len();
        job.set_title("Compressing");
        writer.push_archive_entries(entries, readers).map_err(cancel_aware)?;
    } else {
        for (e, path, count) in streams {
            job.check()?;
            job.file_started(&e.name.clone(), e.size);
            stats.bytes += e.size;
            writer.push_archive_entry(e, Some(lazy(path, count))).map_err(cancel_aware)?;
            stats.files += 1;
            job.file_done();
        }
    }
    let mut bw = writer.finish()?;
    bw.flush()?;
    bw.get_ref().sync_all()?;
    Ok(stats)
}

/// A cancel from inside the encoder arrives as an I/O error.
fn cancel_aware(e: sevenz_rust2::Error) -> SzError {
    if e.to_string().contains("Cancelled") {
        SzError::Cancelled
    } else {
        e.into()
    }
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

    #[test]
    fn every_method_roundtrips() {
        let dir = std::env::temp_dir().join("sz_7z_methods");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("text.txt");
        let body: Vec<u8> = (0..20_000u32)
            .flat_map(|i| format!("line {} of the method test {}
", i, i % 17).into_bytes())
            .collect();
        std::fs::write(&src, &body).unwrap();
        let inputs = build_inputs(&[src.clone()], &[]).unwrap();
        let expect = [
            (Method::Lzma2, "LZMA2"),
            (Method::Ppmd, "PPMd"),
            (Method::Zstd, "Zstandard"),
            (Method::Brotli, "Brotli"),
            (Method::Lz4, "LZ4"),
        ];
        assert_eq!(Method::choices(Format::SevenZ).len(), expect.len());
        for (method, label) in expect {
            for level in [1u8, 9] {
                let mut plan = CreatePlan::default();
                plan.format = Format::SevenZ;
                plan.method = method;
                plan.level = level;
                plan.target = dir.join(format!("{}-{level}.7z", method.id()));
                let job = Job::new(std::sync::Arc::new(super::super::Progress::default()));
                create(&plan, &inputs, &plan.target, &job).unwrap();
                let info = open_archive(&plan.target, &ReadCtx::default()).unwrap();
                assert!(
                    info.entries[0].method.contains(label),
                    "{method:?}: method shown as {}",
                    info.entries[0].method
                );
                assert!(info.entries[0].packed < body.len() as u64 / 2, "{method:?} did not compress");
                assert_eq!(read_entry(&info, "text.txt").unwrap(), body, "{method:?} level {level}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
