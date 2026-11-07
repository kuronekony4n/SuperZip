//! Single stream compressors: gz, bz2, xz, zst.

use std::fs::File;
use std::io::{BufReader, BufWriter, Cursor, Read, Write};
use std::path::Path;

use super::{
    save_stream, ArchiveInfo, CreatePlan, ExtractPlan, InputFile, Job, Result, SaveOutcome,
    Stats,
};
use crate::format::Format;
use crate::model::Entry;
use crate::SzError;

/// Best-effort inner file name: gzip FNAME, otherwise the archive stem.
fn inner_name(path: &Path, format: Format) -> String {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "data".into());
    if format == Format::Gz {
        if let Some(name) = gzip_fname(path) {
            if !name.is_empty() {
                return name;
            }
        }
    }
    stem
}

/// Parse the optional FNAME field of a gzip header.
fn gzip_fname(path: &Path) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let mut head = [0u8; 4096];
    let n = f.read(&mut head).ok()?;
    let head = &head[..n];
    if head.len() < 10 || head[0] != 0x1f || head[1] != 0x8b {
        return None;
    }
    let flg = head[3];
    let mut i = 10;
    if flg & 0x04 != 0 {
        if i + 2 > head.len() {
            return None;
        }
        let xlen = u16::from_le_bytes([head[i], head[i + 1]]) as usize;
        i += 2 + xlen;
    }
    if flg & 0x08 != 0 && i < head.len() {
        let end = head[i..].iter().position(|&b| b == 0)? + i;
        let raw = &head[i..end];
        let name = String::from_utf8_lossy(raw).to_string();
        return Some(name.replace('\\', "/"));
    }
    None
}

/// gzip ISIZE: uncompressed size modulo 2^32, stored in the trailer.
fn gzip_isize(path: &Path) -> Option<u64> {
    use std::io::Seek;
    let mut f = File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    if size < 18 {
        return None;
    }
    f.seek(std::io::SeekFrom::End(-4)).ok()?;
    let mut buf = [0u8; 4];
    f.read_exact(&mut buf).ok()?;
    Some(u32::from_le_bytes(buf) as u64)
}

fn stream_reader(path: &Path, format: Format) -> Result<Box<dyn Read>> {
    let f = BufReader::with_capacity(256 * 1024, File::open(path)?);
    Ok(match format {
        Format::Gz => Box::new(flate2::read::MultiGzDecoder::new(f)),
        Format::Bz2 => Box::new(bzip2::read::MultiBzDecoder::new(f)),
        Format::Xz => Box::new(xz2::read::XzDecoder::new(f)),
        Format::Zst => Box::new(
            zstd::stream::read::Decoder::new(f).map_err(|e| SzError::Format(e.to_string()))?,
        ),
        _ => return Err(SzError::Unsupported("Not a single stream format".into())),
    })
}

pub fn list(path: &Path, format: Format) -> Result<(Vec<Entry>, Option<String>, bool)> {
    let name = inner_name(path, format);
    let mut e = Entry::new(0, name);
    // gzip stores the uncompressed size in the last four bytes (ISIZE).
    e.size = if format == Format::Gz {
        gzip_isize(path).unwrap_or(0)
    } else {
        0
    };
    e.packed = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    e.method = match format {
        Format::Gz => "Deflate (gzip)",
        Format::Bz2 => "BZip2",
        Format::Xz => "LZMA2 (xz)",
        Format::Zst => "Zstandard",
        _ => "",
    }
    .to_string();
    if let Ok(m) = std::fs::metadata(path) {
        if let Ok(t) = m.modified() {
            e.modified = Some(chrono::DateTime::<chrono::Local>::from(t));
        }
    }
    Ok((vec![e], None, false))
}

pub fn extract(info: &ArchiveInfo, plan: &ExtractPlan, job: &Job) -> Result<Stats> {
    let name = info
        .entries
        .first()
        .map(|e| e.name.clone())
        .unwrap_or_else(|| "data".into());
    if !plan.selects(&name) {
        return Ok(Stats::default());
    }
    job.file_started(&name, 0);
    let reader = stream_reader(&info.path, info.format)?;
    let mut stats = Stats::default();
    match save_stream(
        job,
        &plan.dest,
        &name,
        false,
        0,
        None,
        plan.flat,
        plan.overwrite,
        reader,
    )? {
        SaveOutcome::Written(n) => {
            stats.files = 1;
            stats.bytes = n;
        }
        SaveOutcome::Skipped => stats.skipped = 1,
    }
    Ok(stats)
}

pub fn test(info: &ArchiveInfo, job: &Job) -> Result<Stats> {
    let mut reader = stream_reader(&info.path, info.format)?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut stats = Stats::default();
    loop {
        job.check()?;
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                stats.bytes += n as u64;
                job.add_bytes(n as u64);
            }
            Err(e) => return Err(SzError::Broken(e.to_string())),
        }
    }
    stats.files = 1;
    Ok(stats)
}

pub fn read_entry(info: &ArchiveInfo, name: &str) -> Result<Vec<u8>> {
    if !info.entries.iter().any(|e| e.name == name) {
        return Err(SzError::Format("Entry not found".into()));
    }
    let mut reader = stream_reader(&info.path, info.format)?;
    let mut out = Vec::new();
    reader.read_to_end(&mut out)?;
    Ok(out)
}

pub fn create(plan: &CreatePlan, inputs: &[InputFile], tmp: &Path, job: &Job) -> Result<Stats> {
    let files: Vec<&InputFile> = inputs.iter().filter(|i| !i.is_dir).collect();
    if files.len() != 1 {
        return Err(SzError::Format(
            "A .gz/.bz2/.xz/.zst archive can only hold one file".into(),
        ));
    }
    let input = files[0];
    job.file_started(&input.name, input.size);
    let src = File::open(&input.source)?;
    let out = BufWriter::with_capacity(256 * 1024, File::create(tmp)?);
    let level = plan.level.clamp(0, 9);

    let mut writer: Box<dyn Write> = match plan.format {
        Format::Gz => Box::new(flate2::write::GzEncoder::new(
            out,
            flate2::Compression::new(match level {
                0 => 0,
                1 => 1,
                2 => 3,
                3 => 5,
                4 | 5 => 6,
                6 => 7,
                7 => 8,
                _ => 9,
            }),
        )),
        Format::Bz2 => Box::new(bzip2::write::BzEncoder::new(
            out,
            bzip2::Compression::new(level.max(1) as u32),
        )),
        Format::Xz => Box::new(xz2::write::XzEncoder::new(out, level.max(1) as u32)),
        Format::Zst => Box::new(
            zstd::stream::write::Encoder::new(out, level as i32)
                .map_err(|e| SzError::Format(e.to_string()))?
                .auto_finish(),
        ),
        _ => return Err(SzError::Unsupported("Not a single stream format".into())),
    };

    let mut reader = BufReader::with_capacity(256 * 1024, src);
    let mut buf = vec![0u8; 256 * 1024];
    let mut written = 0u64;
    loop {
        job.check()?;
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        written += n as u64;
        job.add_bytes(n as u64);
    }
    drop(writer);
    job.file_done();
    let mut stats = Stats::default();
    stats.files = 1;
    stats.bytes = written;
    let _ = Cursor::new(&input.name);
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{build_inputs, open as open_archive, ReadCtx};

    #[test]
    fn gz_roundtrip_keeps_name() {
        let dir = std::env::temp_dir().join("sz_gz_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("note.txt");
        std::fs::write(&f, b"hello gzip").unwrap();
        let inputs = build_inputs(&[f.clone()], &[]).unwrap();
        let mut plan = CreatePlan::default();
        plan.format = Format::Gz;
        plan.target = dir.join("note.txt.gz");
        let job = Job::new(std::sync::Arc::new(super::super::Progress::default()));
        create(&plan, &inputs, &plan.target, &job).unwrap();
        let info = open_archive(&plan.target, &ReadCtx::default()).unwrap();
        assert_eq!(info.entries[0].name, "note.txt");
        let data = read_entry(&info, "note.txt").unwrap();
        assert_eq!(data, b"hello gzip");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
