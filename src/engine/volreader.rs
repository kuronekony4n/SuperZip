//! Read/Seek over a set of split volume files as if they were one stream.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub struct VolumeReader {
    files: Vec<File>,
    starts: Vec<u64>,
    sizes: Vec<u64>,
    total: u64,
    pos: u64,
    cached: usize,
}

impl VolumeReader {
    pub fn open(paths: &[PathBuf]) -> io::Result<Self> {
        let mut files = Vec::new();
        let mut starts = Vec::new();
        let mut sizes = Vec::new();
        let mut off = 0u64;
        for p in paths {
            let f = File::open(p)?;
            let len = f.metadata()?.len();
            files.push(f);
            starts.push(off);
            sizes.push(len);
            off += len;
        }
        Ok(Self {
            files,
            starts,
            sizes,
            total: off,
            pos: 0,
            cached: usize::MAX,
        })
    }

    /// Open the plain file when there is only one volume.
    pub fn open_any(paths: &[PathBuf]) -> io::Result<Box<dyn ReadSeek>> {
        if paths.len() == 1 {
            Ok(Box::new(File::open(&paths[0])?))
        } else {
            Ok(Box::new(Self::open(paths)?))
        }
    }

    fn locate(&self, pos: u64) -> Option<usize> {
        // Linear scan is fine: volume counts are small.
        for i in 0..self.files.len() {
            let end = self.starts[i] + self.sizes[i];
            if pos < end {
                return Some(i);
            }
        }
        None
    }
}

impl Read for VolumeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.pos >= self.total {
            return Ok(0);
        }
        let idx = match self.locate(self.pos) {
            Some(i) => i,
            None => return Ok(0),
        };
        if idx != self.cached {
            let local = self.pos - self.starts[idx];
            self.files[idx].seek(SeekFrom::Start(local))?;
            self.cached = idx;
        }
        let room_in_volume = (self.starts[idx] + self.sizes[idx] - self.pos) as usize;
        let n = room_in_volume.min(buf.len());
        let read = self.files[idx].read(&mut buf[..n])?;
        if read > 0 {
            self.pos += read as u64;
        }
        Ok(read)
    }
}

impl Seek for VolumeReader {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let target: i128 = match from {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::End(n) => self.total as i128 + n as i128,
            SeekFrom::Current(n) => self.pos as i128 + n as i128,
        };
        if target < 0 || target > self.total as i128 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "seek out of range"));
        }
        self.pos = target as u64;
        self.cached = usize::MAX;
        Ok(self.pos)
    }
}

pub trait ReadSeek: Read + Seek {}
impl<T: Read + Seek> ReadSeek for T {}

/// Ordered volume list for an archive path, following the naming rules used by
/// common archivers such as 7-Zip and WinRAR.
pub fn volume_list(path: &Path) -> Vec<PathBuf> {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return vec![path.to_path_buf()];
    };
    let lower = name.to_ascii_lowercase();
    let dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();

    // x.7z.001 / x.zip.001 / x.001
    if let Some((_head, tail)) = lower.rsplit_once('.') {
        if tail.len() == 3 && tail.chars().all(|c| c.is_ascii_digit()) {
            let base: String = name[..name.len() - tail.len() - 1].to_string();
            let mut out = Vec::new();
            for i in 1..1000 {
                let cand = dir.join(format!("{base}.{i:03}"));
                if cand.exists() {
                    out.push(cand);
                } else if i == 1 {
                    return vec![path.to_path_buf()];
                } else {
                    break;
                }
            }
            if !out.is_empty() {
                return out;
            }
            return vec![path.to_path_buf()];
        }
    }

    // x.z01, x.z02, ... x.zip
    if let Some((head, tail)) = lower.rsplit_once('.') {
        let is_zip_part = tail == "zip" || (tail.len() == 3 && tail.starts_with('z') && tail[1..].chars().all(|c| c.is_ascii_digit()));
        if is_zip_part {
            let stem: String = name[..name.len() - tail.len() - 1].to_string();
            let mut out = Vec::new();
            for i in 1..1000 {
                let cand = dir.join(format!("{stem}.z{i:02}"));
                if cand.exists() {
                    out.push(cand);
                } else {
                    break;
                }
            }
            let last = dir.join(format!("{stem}.zip"));
            if last.exists() {
                out.push(last);
            }
            if out.len() > 1 {
                return out;
            }
            let _ = head;
        }
    }

    vec![path.to_path_buf()]
}

/// Split `src` into volumes and remove the source file.
///
/// * ZIP style: `name.z01`, `name.z02`, ..., `name.zip` (the last part).
/// * 7-Zip style: `name.7z.001`, `name.7z.002`, ...
pub fn split_file(
    src: &Path,
    target: &Path,
    volume_size: u64,
    zip_style: bool,
) -> std::io::Result<Vec<PathBuf>> {
    use std::io::Write;
    let total = std::fs::metadata(src)?.len();
    let parts = total.div_ceil(volume_size.max(1)).max(1) as usize;
    if parts <= 1 {
        // Nothing to split: keep a normal single file archive.
        if target.exists() {
            let _ = std::fs::remove_file(target);
        }
        std::fs::rename(src, target)?;
        return Ok(vec![target.to_path_buf()]);
    }

    let mut input = File::open(src)?;
    let mut out_paths = Vec::new();
    let dir = target.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let full_name = target
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "archive".into());
    let zip_stem = target
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "archive".into());

    let mut buf = vec![0u8; 1024 * 1024];
    for i in 0..parts {
        let name = if zip_style {
            if i + 1 == parts {
                format!("{zip_stem}.zip")
            } else {
                format!("{zip_stem}.z{:02}", i + 1)
            }
        } else {
            format!("{full_name}.{:03}", i + 1)
        };
        let path = dir.join(name);
        let mut f = std::io::BufWriter::new(File::create(&path)?);
        let mut remaining = if i + 1 == parts {
            total - volume_size * (parts as u64 - 1)
        } else {
            volume_size
        };
        while remaining > 0 {
            let want = buf.len().min(remaining as usize);
            let n = input.read(&mut buf[..want])?;
            if n == 0 {
                break;
            }
            f.write_all(&buf[..n])?;
            remaining -= n as u64;
        }
        f.flush()?;
        out_paths.push(path);
    }
    let _ = std::fs::remove_file(src);
    Ok(out_paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn concatenates_volumes() {
        let dir = std::env::temp_dir().join("sz_vol_test");
        let _ = std::fs::create_dir_all(&dir);
        let a = dir.join("x.7z.001");
        let b = dir.join("x.7z.002");
        std::fs::File::create(&a).unwrap().write_all(b"hello ").unwrap();
        std::fs::File::create(&b).unwrap().write_all(b"world").unwrap();
        let mut r = VolumeReader::open(&[a.clone(), b.clone()]).unwrap();
        let mut s = String::new();
        r.read_to_string(&mut s).unwrap();
        assert_eq!(s, "hello world");
        r.seek(SeekFrom::Start(6)).unwrap();
        let mut s2 = String::new();
        r.read_to_string(&mut s2).unwrap();
        assert_eq!(s2, "world");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
