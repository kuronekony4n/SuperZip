//! PKZIP split ("spanned") archives: `name.z01`, `name.z02`, …, `name.zip`.
//!
//! In a real split archive (APPNOTE 8.5, as written by WinZip, WinRAR and
//! Info-ZIP `zip -s`) the first volume starts with the split signature
//! `PK\x07\x08`, and every central directory record says on which volume
//! its local header starts and at what offset *within that volume*.
//!
//! * Reading joins the volumes into one stream and appends a rewritten
//!   central directory whose offsets count from the start of that stream,
//!   so the `zip` crate sees an ordinary single-volume archive. Old
//!   SuperZip sets, which were a plain byte split of a normal ZIP, are read
//!   as a straight concatenation.
//! * Writing turns a finished single-file ZIP into real split volumes. A
//!   local header or central directory record never straddles two
//!   volumes; file data may.

use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use super::volreader::{ReadSeek, VolumeReader};

const SPLIT_SIG: &[u8; 4] = b"PK\x07\x08";
/// Written by some tools when a "split" archive ended up in one volume.
const SINGLE_SIG: &[u8; 4] = b"PK00";
const EOCD_SIG: &[u8; 4] = b"PK\x05\x06";
const LOC64_SIG: &[u8; 4] = b"PK\x06\x07";
const EOCD64_SIG: &[u8; 4] = b"PK\x06\x06";
const CDH_SIG: &[u8; 4] = b"PK\x01\x02";
const LFH_SIG: &[u8; 4] = b"PK\x03\x04";

/// Smallest volume we write: room for the largest possible header.
pub const MIN_VOLUME: u64 = 64 * 1024;

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("split ZIP: {msg}"))
}

fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn le64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

/// True for a `.z01 … .zip` volume set (as opposed to `name.zip.001`).
pub fn is_zip_set(volumes: &[PathBuf]) -> bool {
    volumes.len() > 1
        && volumes.last().and_then(|p| p.extension()).is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

/// The end-of-central-directory facts, zip64 values merged in.
#[derive(Debug, Clone)]
struct End {
    /// Volume holding the end record (0-based).
    disk: u32,
    cd_disk: u32,
    entries: u64,
    cd_size: u64,
    cd_offset: u64,
    comment: Vec<u8>,
}

/// Find the end records in the last `len` bytes of a stream. `volume_start`
/// maps a (disk, offset) pair to a position in the stream, for the zip64
/// record that may sit elsewhere.
fn read_end<R: Read + Seek>(r: &mut R, end_of: u64, volume_start: &dyn Fn(u32) -> Option<u64>) -> io::Result<End> {
    let tail_len = end_of.min(66 * 1024 + 22);
    let mut tail = vec![0u8; tail_len as usize];
    r.seek(SeekFrom::Start(end_of - tail_len))?;
    r.read_exact(&mut tail)?;
    // The last record whose comment length reaches exactly to the end.
    let pos = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|&p| &tail[p..p + 4] == EOCD_SIG && p + 22 + le16(&tail, p + 20) as usize == tail.len())
        .or_else(|| (0..tail.len().saturating_sub(21)).rev().find(|&p| &tail[p..p + 4] == EOCD_SIG))
        .ok_or_else(|| bad("no end of central directory record"))?;
    let e = &tail[pos..];
    let comment_len = le16(e, 20) as usize;
    let mut end = End {
        disk: le16(e, 4) as u32,
        cd_disk: le16(e, 6) as u32,
        entries: le16(e, 10) as u64,
        cd_size: le32(e, 12) as u64,
        cd_offset: le32(e, 16) as u64,
        comment: e.get(22..22 + comment_len).unwrap_or(&e[22..]).to_vec(),
    };
    // Zip64 locator right before the end record.
    if pos >= 20 && &tail[pos - 20..pos - 16] == LOC64_SIG {
        let l = &tail[pos - 20..pos];
        let z_disk = le32(l, 4);
        let z_off = le64(l, 8);
        let start = volume_start(z_disk).ok_or_else(|| bad("zip64 record on a missing volume"))?;
        let mut z = [0u8; 56];
        r.seek(SeekFrom::Start(start + z_off))?;
        r.read_exact(&mut z)?;
        if &z[..4] != EOCD64_SIG {
            return Err(bad("broken zip64 end record"));
        }
        end.disk = le32(&z, 16);
        end.cd_disk = le32(&z, 20);
        end.entries = le64(&z, 32);
        end.cd_size = le64(&z, 40);
        end.cd_offset = le64(&z, 48);
    }
    Ok(end)
}

/// One central directory record, split into its parts.
struct CdRecord {
    fixed: [u8; 46],
    name: Vec<u8>,
    extra: Vec<u8>,
    comment: Vec<u8>,
}

impl CdRecord {
    fn parse_all(cd: &[u8], count: u64) -> io::Result<Vec<CdRecord>> {
        let mut out = Vec::with_capacity(count.min(1 << 20) as usize);
        let mut p = 0usize;
        while p + 46 <= cd.len() && &cd[p..p + 4] == CDH_SIG {
            let n = le16(cd, p + 28) as usize;
            let m = le16(cd, p + 30) as usize;
            let k = le16(cd, p + 32) as usize;
            let end = p + 46 + n + m + k;
            if end > cd.len() {
                return Err(bad("truncated central directory"));
            }
            out.push(CdRecord {
                fixed: cd[p..p + 46].try_into().unwrap(),
                name: cd[p + 46..p + 46 + n].to_vec(),
                extra: cd[p + 46 + n..p + 46 + n + m].to_vec(),
                comment: cd[p + 46 + n + m..end].to_vec(),
            });
            p = end;
        }
        if out.len() as u64 != count && count != 0xFFFF {
            return Err(bad("central directory entry count does not match"));
        }
        Ok(out)
    }

    /// Zip64 extra values, in field order, for the 32-bit fields set to
    /// their escape value.
    fn zip64(&self) -> (Option<u64>, Option<u64>, Option<u64>, Option<u32>) {
        let f = &self.fixed;
        let (want_u, want_c) = (le32(f, 24) == u32::MAX, le32(f, 20) == u32::MAX);
        let (want_o, want_d) = (le32(f, 42) == u32::MAX, le16(f, 34) == u16::MAX);
        let mut p = 0;
        while p + 4 <= self.extra.len() {
            let id = le16(&self.extra, p);
            let len = le16(&self.extra, p + 2) as usize;
            let body = &self.extra[p + 4..(p + 4 + len).min(self.extra.len())];
            if id == 0x0001 {
                let mut q = 0;
                let mut take8 = |want: bool| {
                    (want && q + 8 <= body.len()).then(|| {
                        q += 8;
                        le64(body, q - 8)
                    })
                };
                let u = take8(want_u);
                let c = take8(want_c);
                let o = take8(want_o);
                let d = (want_d && q + 4 <= body.len()).then(|| le32(body, q));
                return (u, c, o, d);
            }
            p += 4 + len;
        }
        (None, None, None, None)
    }

    /// Volume and offset of the local header.
    fn location(&self) -> (u32, u64) {
        let (_, _, o, d) = self.zip64();
        let disk = d.unwrap_or(le16(&self.fixed, 34) as u32);
        let off = o.unwrap_or(le32(&self.fixed, 42) as u64);
        (disk, off)
    }

    /// Serialise with a new local header location, adding or dropping zip64
    /// fields as the new values need.
    fn bytes_at(&self, disk: u32, offset: u64) -> Vec<u8> {
        let (u, c, _, _) = self.zip64();
        let mut f = self.fixed;
        let need_o = offset >= u32::MAX as u64;
        let need_d = disk >= u16::MAX as u32;
        let mut z64 = Vec::new();
        if let Some(u) = u {
            z64.extend_from_slice(&u.to_le_bytes());
        }
        if let Some(c) = c {
            z64.extend_from_slice(&c.to_le_bytes());
        }
        if need_o {
            z64.extend_from_slice(&offset.to_le_bytes());
        }
        if need_d {
            z64.extend_from_slice(&disk.to_le_bytes());
        }
        f[42..46].copy_from_slice(&(if need_o { u32::MAX } else { offset as u32 }).to_le_bytes());
        f[34..36].copy_from_slice(&(if need_d { u16::MAX } else { disk as u16 }).to_le_bytes());

        // Every extra block except the old zip64 one, then the new one.
        let mut extra = Vec::with_capacity(self.extra.len() + 32);
        let mut p = 0;
        while p + 4 <= self.extra.len() {
            let id = le16(&self.extra, p);
            let len = le16(&self.extra, p + 2) as usize;
            let end = (p + 4 + len).min(self.extra.len());
            if id != 0x0001 {
                extra.extend_from_slice(&self.extra[p..end]);
            }
            p = end;
        }
        if !z64.is_empty() {
            extra.extend_from_slice(&1u16.to_le_bytes());
            extra.extend_from_slice(&(z64.len() as u16).to_le_bytes());
            extra.extend_from_slice(&z64);
        }
        f[30..32].copy_from_slice(&(extra.len() as u16).to_le_bytes());

        let mut out = Vec::with_capacity(46 + self.name.len() + extra.len() + self.comment.len());
        out.extend_from_slice(&f);
        out.extend_from_slice(&self.name);
        out.extend_from_slice(&extra);
        out.extend_from_slice(&self.comment);
        out
    }
}

/// End records (zip64 when needed) for a central directory.
#[allow(clippy::too_many_arguments)]
fn end_records(
    disk: u32,
    cd_disk: u32,
    on_this_disk: u64,
    total: u64,
    cd_size: u64,
    cd_offset: u64,
    end_offset: u64,
    comment: &[u8],
) -> Vec<u8> {
    let zip64 = total >= u16::MAX as u64
        || cd_size >= u32::MAX as u64
        || cd_offset >= u32::MAX as u64
        || disk >= u16::MAX as u32;
    let mut out = Vec::with_capacity(98 + comment.len());
    if zip64 {
        out.extend_from_slice(EOCD64_SIG);
        out.extend_from_slice(&44u64.to_le_bytes());
        out.extend_from_slice(&45u16.to_le_bytes());
        out.extend_from_slice(&45u16.to_le_bytes());
        out.extend_from_slice(&disk.to_le_bytes());
        out.extend_from_slice(&cd_disk.to_le_bytes());
        out.extend_from_slice(&on_this_disk.to_le_bytes());
        out.extend_from_slice(&total.to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(LOC64_SIG);
        out.extend_from_slice(&disk.to_le_bytes());
        out.extend_from_slice(&end_offset.to_le_bytes());
        out.extend_from_slice(&(disk + 1).to_le_bytes());
    }
    let c16 = |v: u64| if zip64 { u16::MAX } else { v as u16 };
    let c32 = |v: u64| if zip64 { u32::MAX } else { v as u32 };
    out.extend_from_slice(EOCD_SIG);
    out.extend_from_slice(&(if zip64 { u16::MAX } else { disk as u16 }).to_le_bytes());
    out.extend_from_slice(&(if zip64 { u16::MAX } else { cd_disk as u16 }).to_le_bytes());
    out.extend_from_slice(&c16(on_this_disk).to_le_bytes());
    out.extend_from_slice(&c16(total).to_le_bytes());
    out.extend_from_slice(&c32(cd_size).to_le_bytes());
    out.extend_from_slice(&c32(cd_offset).to_le_bytes());
    let comment = &comment[..comment.len().min(u16::MAX as usize)];
    out.extend_from_slice(&(comment.len() as u16).to_le_bytes());
    out.extend_from_slice(comment);
    out
}

// ---------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------

/// The joined volumes followed by an in-memory central directory.
struct Joined {
    volumes: VolumeReader,
    tail: Vec<u8>,
    base: u64,
    pos: u64,
}

impl Read for Joined {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos < self.base {
            self.volumes.seek(SeekFrom::Start(self.pos))?;
            let want = buf.len().min((self.base - self.pos) as usize);
            let n = self.volumes.read(&mut buf[..want])?;
            self.pos += n as u64;
            return Ok(n);
        }
        let at = (self.pos - self.base) as usize;
        let n = buf.len().min(self.tail.len().saturating_sub(at));
        buf[..n].copy_from_slice(&self.tail[at..at + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Joined {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let len = self.base + self.tail.len() as u64;
        let next = match to {
            SeekFrom::Start(p) => p as i128,
            SeekFrom::End(d) => len as i128 + d as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
        };
        if next < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "seek before start"));
        }
        self.pos = next as u64;
        Ok(self.pos)
    }
}

/// A reader over a `.z01 … .zip` set that the `zip` crate can open.
pub fn reader(volumes: &[PathBuf]) -> io::Result<Box<dyn ReadSeek>> {
    let mut sizes = Vec::with_capacity(volumes.len());
    for v in volumes {
        sizes.push(std::fs::metadata(v)?.len());
    }
    let starts: Vec<u64> = sizes
        .iter()
        .scan(0u64, |acc, s| {
            let start = *acc;
            *acc += s;
            Some(start)
        })
        .collect();
    let total: u64 = sizes.iter().sum();
    let mut joined = VolumeReader::open(volumes)?;

    let mut head = [0u8; 4];
    joined.seek(SeekFrom::Start(0))?;
    let _ = joined.read(&mut head)?;
    let volume_start = |d: u32| starts.get(d as usize).copied();
    // The end record closes the last volume, so it closes the joined
    // stream too; offsets inside it are relative to the volume they name.
    let end = read_end(&mut joined, total, &volume_start)?;
    let spanned = &head == SPLIT_SIG || &head == SINGLE_SIG || end.disk > 0;
    if !spanned {
        // An old SuperZip set: a normal ZIP cut into pieces.
        return Ok(Box::new(VolumeReader::open(volumes)?));
    }

    let cd_start = volume_start(end.cd_disk).ok_or_else(|| bad("central directory on a missing volume"))? + end.cd_offset;
    let mut cd = vec![0u8; end.cd_size as usize];
    joined.seek(SeekFrom::Start(cd_start))?;
    joined.read_exact(&mut cd)?;
    let records = CdRecord::parse_all(&cd, end.entries)?;

    let mut tail = Vec::with_capacity(cd.len() + 256);
    for rec in &records {
        let (disk, off) = rec.location();
        let start = volume_start(disk).ok_or_else(|| bad("entry on a missing volume"))?;
        tail.extend_from_slice(&rec.bytes_at(0, start + off));
    }
    let cd_size = tail.len() as u64;
    let n = records.len() as u64;
    let end_offset = total + cd_size;
    tail.extend_from_slice(&end_records(0, 0, n, n, cd_size, total, end_offset, &end.comment));
    Ok(Box::new(Joined {
        volumes: joined,
        tail,
        base: total,
        pos: 0,
    }))
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------

/// Writes volumes of a fixed size, moving to the next one when full.
struct VolumeWriter {
    dir: PathBuf,
    stem: String,
    size: u64,
    cur: Option<BufWriter<File>>,
    written: u64,
    paths: Vec<PathBuf>,
}

impl VolumeWriter {
    fn path(&self, index: usize) -> PathBuf {
        self.dir.join(format!("{}.z{:02}", self.stem, index + 1))
    }

    fn disk(&self) -> u32 {
        self.paths.len().saturating_sub(1) as u32
    }

    fn next(&mut self) -> io::Result<()> {
        if let Some(mut f) = self.cur.take() {
            f.flush()?;
        }
        let p = self.path(self.paths.len());
        self.cur = Some(BufWriter::with_capacity(1 << 20, File::create(&p)?));
        self.paths.push(p);
        self.written = 0;
        Ok(())
    }

    /// Start a new volume unless `need` bytes still fit in this one.
    fn reserve(&mut self, need: u64) -> io::Result<()> {
        if self.cur.is_none() || (self.written > 0 && self.written + need > self.size) {
            self.next()?;
        }
        Ok(())
    }

    /// Write, spilling into new volumes as they fill.
    fn write_all(&mut self, mut data: &[u8]) -> io::Result<()> {
        while !data.is_empty() {
            if self.cur.is_none() || self.written >= self.size {
                self.next()?;
            }
            let room = (self.size - self.written) as usize;
            let n = data.len().min(room);
            self.cur.as_mut().unwrap().write_all(&data[..n])?;
            self.written += n as u64;
            data = &data[n..];
        }
        Ok(())
    }

    fn finish(mut self) -> io::Result<Vec<PathBuf>> {
        if let Some(mut f) = self.cur.take() {
            f.flush()?;
            f.get_ref().sync_all()?;
        }
        // The last volume is the one named .zip.
        let last = self.paths.pop().expect("at least one volume");
        let zip = self.dir.join(format!("{}.zip", self.stem));
        std::fs::rename(&last, &zip)?;
        self.paths.push(zip);
        Ok(self.paths)
    }
}

/// Split the single-file ZIP `src` into `target`'s volume set
/// (`stem.z01`, …, `stem.zip`) of `volume_size` bytes, then delete `src`.
/// An archive that fits in one volume becomes a plain `target`.
pub fn write(src: &Path, target: &Path, volume_size: u64) -> io::Result<Vec<PathBuf>> {
    let volume_size = volume_size.max(MIN_VOLUME);
    let len = std::fs::metadata(src)?.len();
    if len <= volume_size {
        std::fs::rename(src, target)?;
        return Ok(vec![target.to_path_buf()]);
    }
    let mut input = File::open(src)?;
    let end = read_end(&mut input, len, &|d| (d == 0).then_some(0))?;
    if end.disk != 0 || end.cd_disk != 0 {
        return Err(bad("the source is already split"));
    }
    let mut cd = vec![0u8; end.cd_size as usize];
    input.seek(SeekFrom::Start(end.cd_offset))?;
    input.read_exact(&mut cd)?;
    let records = CdRecord::parse_all(&cd, end.entries)?;

    // Local headers in file order, with their full lengths.
    let mut headers: Vec<(u64, u64)> = Vec::with_capacity(records.len());
    for rec in &records {
        let (_, off) = rec.location();
        let mut h = [0u8; 30];
        input.seek(SeekFrom::Start(off))?;
        input.read_exact(&mut h)?;
        if &h[..4] != LFH_SIG {
            return Err(bad("central directory points at no local header"));
        }
        headers.push((off, 30 + le16(&h, 26) as u64 + le16(&h, 28) as u64));
    }
    let mut order: Vec<usize> = (0..headers.len()).collect();
    order.sort_by_key(|&i| headers[i].0);

    let dir = target.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = target
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "archive".into());
    let mut out = VolumeWriter {
        dir,
        stem,
        size: volume_size,
        cur: None,
        written: 0,
        paths: Vec::new(),
    };
    out.reserve(0)?;
    out.write_all(SPLIT_SIG)?;

    let mut new_loc = vec![(0u32, 0u64); records.len()];
    let mut buf = vec![0u8; 1 << 20];
    let mut copy = |input: &mut File, out: &mut VolumeWriter, from: u64, to: u64| -> io::Result<()> {
        input.seek(SeekFrom::Start(from))?;
        let mut left = to - from;
        while left > 0 {
            let n = (left as usize).min(buf.len());
            input.read_exact(&mut buf[..n])?;
            out.write_all(&buf[..n])?;
            left -= n as u64;
        }
        Ok(())
    };
    let mut at = 0u64;
    for (k, &i) in order.iter().enumerate() {
        let (off, hlen) = headers[i];
        if off < at {
            return Err(bad("overlapping entries"));
        }
        copy(&mut input, &mut out, at, off)?;
        out.reserve(hlen)?;
        new_loc[i] = (out.disk(), out.written);
        let data_end = order.get(k + 1).map(|&j| headers[j].0).unwrap_or(end.cd_offset);
        copy(&mut input, &mut out, off, data_end)?;
        at = data_end;
    }
    copy(&mut input, &mut out, at, end.cd_offset)?;

    let mut cd_disk = None;
    let mut cd_offset = 0;
    let mut cd_size = 0u64;
    let mut on_disk = 0u64;
    for (i, rec) in records.iter().enumerate() {
        let bytes = rec.bytes_at(new_loc[i].0, new_loc[i].1);
        let before = out.disk();
        out.reserve(bytes.len() as u64)?;
        if out.disk() != before || cd_disk.is_none() {
            on_disk = 0;
        }
        if cd_disk.is_none() {
            cd_disk = Some(out.disk());
            cd_offset = out.written;
        }
        out.write_all(&bytes)?;
        cd_size += bytes.len() as u64;
        on_disk += 1;
    }
    let cd_disk = cd_disk.unwrap_or_else(|| out.disk());
    // The end records stay together on the last volume.
    let probe = end_records(0, 0, 0, records.len() as u64, cd_size, cd_offset, 0, &end.comment);
    let before = out.disk();
    out.reserve(probe.len() as u64 + 20 + 56)?;
    if out.disk() != before {
        on_disk = 0;
    }
    let tail = end_records(
        out.disk(),
        cd_disk,
        on_disk,
        records.len() as u64,
        cd_size,
        cd_offset,
        out.written,
        &end.comment,
    );
    out.write_all(&tail)?;
    let paths = out.finish()?;
    drop(input);
    let _ = std::fs::remove_file(src);
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_zip(path: &Path, files: &[(String, Vec<u8>)]) {
        let mut w = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, data) in files {
            let o = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            w.start_file(name.as_str(), o).unwrap();
            w.write_all(data).unwrap();
        }
        w.set_comment("split comment").unwrap();
        w.finish().unwrap();
    }

    #[test]
    fn split_and_read_back() {
        let dir = std::env::temp_dir().join(format!("sz_zipspan_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Many small files plus big ones, so headers land near volume ends
        // and data crosses volumes.
        let mut files = Vec::new();
        for i in 0..300u32 {
            let len = (i as usize * 37) % 2000;
            files.push((format!("dir/f{i:03}.bin"), (0..len).map(|b| (b as u32 * 31 + i) as u8).collect()));
        }
        files.push(("big.bin".into(), (0..300_000u32).map(|b| (b * 7) as u8).collect()));
        let src = dir.join("src.zip");
        sample_zip(&src, &files);

        let target = dir.join("set.zip");
        let vols = write(&src, &target, MIN_VOLUME).unwrap();
        assert!(vols.len() > 5);
        assert_eq!(vols.last().unwrap(), &target);
        assert!(!src.exists());
        for v in &vols[..vols.len() - 1] {
            assert_eq!(std::fs::metadata(v).unwrap().len() <= MIN_VOLUME, true);
        }
        let mut head = [0u8; 4];
        File::open(&vols[0]).unwrap().read_exact(&mut head).unwrap();
        assert_eq!(&head, SPLIT_SIG);

        let mut z = zip::ZipArchive::new(reader(&vols).unwrap()).unwrap();
        assert_eq!(z.len(), files.len());
        assert_eq!(z.comment(), b"split comment");
        for (name, data) in &files {
            let mut f = z.by_name(name).unwrap();
            let mut got = Vec::new();
            f.read_to_end(&mut got).unwrap();
            assert_eq!(&got, data, "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn small_archive_stays_single() {
        let dir = std::env::temp_dir().join(format!("sz_zipspan_small_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("src.zip");
        sample_zip(&src, &[("a.txt".into(), b"hello".to_vec())]);
        let target = dir.join("one.zip");
        assert_eq!(write(&src, &target, MIN_VOLUME).unwrap(), vec![target.clone()]);
        assert!(zip::ZipArchive::new(File::open(&target).unwrap()).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn zip64_location_round_trips() {
        let mut fixed = [0u8; 46];
        fixed[..4].copy_from_slice(CDH_SIG);
        fixed[28] = 1; // name length
        let rec = CdRecord { fixed, name: b"x".to_vec(), extra: vec![], comment: vec![] };
        let big = rec.bytes_at(70_000, 5_000_000_000);
        let parsed = CdRecord::parse_all(&big, 1).unwrap();
        assert_eq!(parsed[0].location(), (70_000, 5_000_000_000));
        let small = parsed[0].bytes_at(2, 100);
        let parsed = CdRecord::parse_all(&small, 1).unwrap();
        assert_eq!(parsed[0].location(), (2, 100));
        assert!(parsed[0].extra.is_empty(), "zip64 block dropped when not needed");
    }
}
