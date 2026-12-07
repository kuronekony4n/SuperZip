//! TAR and the tar family (tgz, tbz, txz, tzst).

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

use super::text::decode_name;
use super::{
    save_stream, ArchiveInfo, CreatePlan, ExtractPlan, InputFile, Job, ReadCtx, Result, SaveOutcome,
    Stats,
};
use crate::format::Format;
use crate::model::Entry;
use crate::SzError;

fn reader_for(path: &Path, format: Format) -> Result<Box<dyn Read>> {
    let f = File::open(path)?;
    let buf = BufReader::with_capacity(256 * 1024, f);
    Ok(match format {
        Format::Tgz => Box::new(flate2::read::MultiGzDecoder::new(buf)),
        Format::Tbz2 => Box::new(bzip2::read::MultiBzDecoder::new(buf)),
        Format::Txz => Box::new(xz2::read::XzDecoder::new(buf)),
        Format::Tzst => {
            let dec = zstd::stream::read::Decoder::new(buf)
                .map_err(|e| SzError::Format(e.to_string()))?;
            Box::new(dec)
        }
        _ => Box::new(buf),
    })
}

/// Decode a tar path, tolerating legacy non UTF-8 bytes.
fn entry_name(path: &std::path::Path, ctx: &ReadCtx) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    if std::str::from_utf8(raw.as_bytes()).is_ok() {
        raw
    } else {
        decode_name(raw.as_bytes(), false, ctx.encoding, ctx.auto_detect)
    }
}

pub fn list(path: &Path, format: Format, ctx: &ReadCtx) -> Result<(Vec<Entry>, Option<String>, bool)> {
    let reader = reader_for(path, format)?;
    let mut archive = tar::Archive::new(reader);
    let mut entries = Vec::new();
    let iter = archive
        .entries()
        .map_err(|e| SzError::Broken(format!("Cannot read the TAR directory: {e}")))?;
    for (i, e) in iter.enumerate() {
        let e = match e {
            Ok(e) => e,
            Err(err) => {
                return Err(SzError::Broken(format!("TAR entry {i}: {err}")));
            }
        };
        let header = e.header();
        let name = entry_name(&e.path().unwrap_or_default(), ctx);
        if name.is_empty() {
            continue;
        }
        let mut entry = Entry::new(i, name);
        let ft = header.entry_type();
        entry.is_dir = ft.is_dir();
        entry.size = header.size().unwrap_or(0);
        entry.packed = entry.size;
        entry.method = "Store".into();
        if let Ok(m) = header.mtime() {
            entry.modified = chrono::DateTime::from_timestamp(m as i64, 0)
                .map(|d| d.with_timezone(&chrono::Local));
        }
        entry.attributes = Some(header.mode().unwrap_or(0o644));
        if ft.is_symlink() {
            if let Some(target) = e.link_name().ok().flatten() {
                entry.extra.push(format!("-> {}", target.to_string_lossy()));
            }
        }
        entry.host_os = Some("Unix".into());
        entries.push(entry);
    }
    Ok((entries, None, false))
}

pub fn extract(info: &ArchiveInfo, plan: &ExtractPlan, job: &Job) -> Result<Stats> {
    let reader = reader_for(&info.path, info.format)?;
    let mut archive = tar::Archive::new(reader);
    let mut stats = Stats::default();
    let iter = archive
        .entries()
        .map_err(|e| SzError::Broken(format!("Cannot read the TAR directory: {e}")))?;
    for e in iter {
        let mut e = match e {
            Ok(e) => e,
            Err(err) => {
                stats.warnings.push(format!("{err}"));
                break;
            }
        };
        job.check()?;
        let name = entry_name(&e.path().unwrap_or_default(), &info.ctx);
        if name.is_empty() || !plan.selects(&name) {
            continue;
        }
        let header = e.header();
        let is_dir = header.entry_type().is_dir();
        let size = header.size().unwrap_or(0);
        let mtime = header.mtime().ok().map(|m| m as i64);
        job.file_started(&name, size);
        if header.entry_type().is_symlink() {
            // Creating symlinks requires privileges on Windows; store a note instead.
            stats.skipped += 1;
            continue;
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
            &mut e,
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
    let reader = reader_for(&info.path, info.format)?;
    let mut archive = tar::Archive::new(reader);
    let mut stats = Stats::default();
    let iter = archive.entries().map_err(|e| SzError::Broken(e.to_string()))?;
    for e in iter {
        job.check()?;
        let mut e = e.map_err(|err| SzError::Broken(err.to_string()))?;
        let name = e.path().unwrap_or_default().to_string_lossy().to_string();
        job.file_started(&name, 0);
        let mut buf = vec![0u8; 128 * 1024];
        loop {
            job.check()?;
            match e.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    stats.bytes += n as u64;
                    job.add_bytes(n as u64);
                }
                Err(err) => return Err(SzError::Broken(format!("{name}: {err}"))),
            }
        }
        stats.files += 1;
        job.file_done();
    }
    Ok(stats)
}

pub fn read_entry(info: &ArchiveInfo, name: &str) -> Result<Vec<u8>> {
    let reader = reader_for(&info.path, info.format)?;
    let mut archive = tar::Archive::new(reader);
    let iter = archive.entries().map_err(|e| SzError::Broken(e.to_string()))?;
    for e in iter {
        let mut e = e.map_err(|err| SzError::Broken(err.to_string()))?;
        let n = entry_name(&e.path().unwrap_or_default(), &info.ctx);
        if n == name {
            let mut out = Vec::new();
            e.read_to_end(&mut out)?;
            return Ok(out);
        }
    }
    Err(SzError::Format("Entry not found".into()))
}

fn gz_level(level: u8) -> u32 {
    match level {
        0 | 1 => 1,
        2 => 3,
        3 => 5,
        4 | 5 => 6,
        6 => 7,
        7 => 8,
        _ => 9,
    }
}

pub fn create(plan: &CreatePlan, inputs: &[InputFile], tmp: &Path, job: &Job) -> Result<Stats> {
    let mut enc = Encoder::new(tmp, plan.format, plan.level)?;
    let stats = write_tar(&mut enc, plan, inputs, job)?;
    enc.finish()
        .map_err(|e| SzError::Format(format!("Cannot finish the TAR: {e}")))?;
    Ok(stats)
}

fn write_tar<W: Write>(writer: W, plan: &CreatePlan, inputs: &[InputFile], job: &Job) -> Result<Stats> {
    let mut builder = tar::Builder::new(writer);
    builder.mode(tar::HeaderMode::Complete);
    let mut stats = Stats::default();
    for input in inputs {
        job.check()?;
        append_input(&mut builder, input, job)?;
        if !input.is_dir && input.link_target.is_none() {
            stats.bytes += input.size;
        }
        stats.files += 1;
        job.file_done();
    }
    let w = builder
        .into_inner()
        .map_err(|e| SzError::Format(format!("Cannot finish the TAR: {e}")))?;
    drop(w);
    let _ = plan;
    Ok(stats)
}

/// Add one file, folder or symlink from disk.
fn append_input<W: Write>(builder: &mut tar::Builder<W>, input: &InputFile, job: &Job) -> Result<()> {
    job.file_started(&input.name, input.size);
    let mut header = tar::Header::new_gnu();
    if input.is_dir {
        header.set_entry_type(tar::EntryType::Directory);
        header.set_size(0);
        header.set_mode(0o755);
    } else if input.link_target.is_some() {
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        header.set_mode(0o777);
    } else {
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(input.size);
        header.set_mode(0o644);
    }
    header.set_mtime(input.modified.unwrap_or(0).max(0) as u64);
    if let Some(target) = &input.link_target {
        builder
            .append_link(&mut header, &input.name, target)
            .map_err(|e| SzError::Format(format!("Cannot add {}: {e}", input.name)))?;
    } else if input.is_dir {
        let mut name = input.name.clone();
        if !name.ends_with('/') {
            name.push('/');
        }
        builder
            .append_data(&mut header, &name, std::io::empty())
            .map_err(|e| SzError::Format(format!("Cannot add {name}: {e}")))?;
    } else {
        let f = File::open(&input.source).map_err(|e| {
            SzError::Format(format!("Cannot read {}: {e}", input.source.display()))
        })?;
        let mut counted = CountingReader {
            inner: f,
            job,
            buf: Vec::new(),
        };
        builder
            .append_data(&mut header, &input.name, &mut counted)
            .map_err(|e| SzError::Format(format!("Cannot add {}: {e}", input.name)))?;
    }
    Ok(())
}

struct CountingReader<'a, R: Read> {
    inner: R,
    job: &'a Job,
    buf: Vec<u8>,
}

impl<R: Read> Read for CountingReader<'_, R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(out)?;
        if n > 0 {
            self.job.add_bytes(n as u64);
        }
        let _ = &self.buf;
        Ok(n)
    }
}

// ---------------------------------------------------------------------------
// Editing
// ---------------------------------------------------------------------------

/// The output stream for a tar of `format`, finished explicitly so a write
/// error at the end is reported instead of lost in a destructor.
enum Encoder {
    Plain(BufWriter<File>),
    Gz(flate2::write::GzEncoder<BufWriter<File>>),
    Bz(bzip2::write::BzEncoder<BufWriter<File>>),
    Xz(xz2::write::XzEncoder<BufWriter<File>>),
    Zst(zstd::stream::write::Encoder<'static, BufWriter<File>>),
}

impl Encoder {
    fn new(path: &Path, format: Format, level: u8) -> Result<Self> {
        let file = BufWriter::with_capacity(256 * 1024, File::create(path)?);
        let level = level.clamp(0, 9);
        Ok(match format {
            Format::Tgz => Encoder::Gz(flate2::write::GzEncoder::new(
                file,
                flate2::Compression::new(gz_level(level)),
            )),
            Format::Tbz2 => Encoder::Bz(bzip2::write::BzEncoder::new(
                file,
                bzip2::Compression::new(level.max(1) as u32),
            )),
            Format::Txz => Encoder::Xz(xz2::write::XzEncoder::new(file, level.max(1) as u32)),
            Format::Tzst => Encoder::Zst(
                zstd::stream::write::Encoder::new(file, level as i32)
                    .map_err(|e| SzError::Format(e.to_string()))?,
            ),
            _ => Encoder::Plain(file),
        })
    }

    fn finish(self) -> std::io::Result<()> {
        let mut file = match self {
            Encoder::Plain(f) => f,
            Encoder::Gz(e) => e.finish()?,
            Encoder::Bz(e) => e.finish()?,
            Encoder::Xz(e) => e.finish()?,
            Encoder::Zst(e) => e.finish()?,
        };
        file.flush()?;
        file.get_ref().sync_all()
    }
}

impl Write for Encoder {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Encoder::Plain(w) => w.write(buf),
            Encoder::Gz(w) => w.write(buf),
            Encoder::Bz(w) => w.write(buf),
            Encoder::Xz(w) => w.write(buf),
            Encoder::Zst(w) => w.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Encoder::Plain(w) => w.flush(),
            Encoder::Gz(w) => w.flush(),
            Encoder::Bz(w) => w.flush(),
            Encoder::Xz(w) => w.flush(),
            Encoder::Zst(w) => w.flush(),
        }
    }
}

/// Write the archive to `out` with each entry kept, renamed or dropped by
/// `keep`, then `extra` appended. Headers (type, mode, owner, times, link
/// targets) are copied; data is copied unchanged. A compressed tar is
/// compressed again at `plan.level`.
pub fn rebuild(
    info: &ArchiveInfo,
    job: &Job,
    keep: super::Renamer,
    extra: &[InputFile],
    plan: &CreatePlan,
    out: &Path,
) -> Result<Stats> {
    let reader = reader_for(&info.path, info.format)?;
    let mut archive = tar::Archive::new(reader);
    let mut enc = Encoder::new(out, info.format, plan.level)?;
    let mut stats = Stats::default();
    {
        let mut builder = tar::Builder::new(&mut enc);
        builder.mode(tar::HeaderMode::Complete);
        builder.follow_symlinks(false);
        let iter = archive
            .entries()
            .map_err(|e| SzError::Broken(format!("Cannot read the TAR directory: {e}")))?;
        for (i, e) in iter.enumerate() {
            job.check()?;
            let mut e = e.map_err(|err| SzError::Broken(format!("TAR entry {i}: {err}")))?;
            let name = entry_name(&e.path().unwrap_or_default(), &info.ctx);
            if name.is_empty() {
                continue;
            }
            let Some(new_name) = keep(&name) else {
                continue;
            };
            job.file_started(&name, e.size());
            let mut header = e.header().clone();
            // Sizes and long names may live in PAX / GNU records; the
            // builder writes fresh ones as needed.
            header.set_size(e.size());
            let kind = header.entry_type();
            let fail = |err: std::io::Error| SzError::Format(format!("Cannot write {new_name}: {err}"));
            if kind.is_symlink() || kind.is_hard_link() {
                let target = e
                    .link_name()
                    .ok()
                    .flatten()
                    .map(|t| t.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                // A hard link names another entry: follow that entry's rename.
                let target = if kind.is_hard_link() {
                    keep(&target).unwrap_or(target)
                } else {
                    target
                };
                builder.append_link(&mut header, &new_name, &target).map_err(fail)?;
            } else {
                let mut path = new_name.clone();
                if kind.is_dir() && !path.ends_with('/') {
                    path.push('/');
                }
                builder.append_data(&mut header, &path, &mut e).map_err(fail)?;
                stats.bytes += e.size();
            }
            stats.files += 1;
        }
        for input in extra {
            job.check()?;
            append_input(&mut builder, input, job)?;
            if !input.is_dir {
                stats.bytes += input.size;
            }
            stats.files += 1;
            job.file_done();
        }
        builder
            .finish()
            .map_err(|e| SzError::Format(format!("Cannot finish the TAR: {e}")))?;
    }
    enc.finish()
        .map_err(|e| SzError::Format(format!("Cannot finish the TAR: {e}")))?;
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{build_inputs, open as open_archive};

    #[test]
    fn tgz_roundtrip() {
        let dir = std::env::temp_dir().join("sz_tar_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("hello.txt");
        std::fs::write(&f, b"tar test").unwrap();
        let inputs = build_inputs(&[f.clone()], &[]).unwrap();
        let mut plan = CreatePlan::default();
        plan.format = Format::Tgz;
        plan.target = dir.join("a.tgz");
        let job = Job::new(std::sync::Arc::new(super::super::Progress::default()));
        create(&plan, &inputs, &plan.target, &job).unwrap();
        let info = open_archive(&plan.target, &ReadCtx::default()).unwrap();
        assert_eq!(info.format, Format::Tgz);
        assert!(info.entries.iter().any(|e| e.name == "hello.txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
