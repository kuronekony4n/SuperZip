//! ALZ (ESTsoft ALZip) reading.
//!
//! Layout, from unalz (zlib licence) and archives made by ALZip:
//!
//! * `ALZ\x01` + 4 bytes: archive header (first volume only).
//! * `BLZ\x01`: one local file header per entry, followed by its data:
//!   name length (u16), attributes (u8, Windows bits), MS-DOS time (u32),
//!   flags (u8: 0x01 encrypted, 0x08 "data descriptor", high nibble = width
//!   of the size fields: 0x10/0x20/0x40/0x80 = 1/2/4/8 bytes, 0 = no data),
//!   one unknown byte; when sizes are present: method (u8: 0 store,
//!   1 ALZ bzip2, 2 raw deflate), unknown (u8), CRC-32 (u32), packed and
//!   unpacked size; then the name and, when encrypted, the 12 byte PKWARE
//!   encryption header.
//! * `CLZ\x01` + 12 bytes, then `CLZ\x02` close the archive. `ELZ\x01`
//!   starts the comment block at the very end.
//!
//! Split archives are `name.alz`, `name.a00`, `name.a01`, ...: every volume
//! but the first starts with an 8 byte header and every volume but the last
//! ends with a 16 byte trailer; the rest is one continuous stream.

use std::cell::RefCell;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::alz_bzip2;
use super::alzegg::{
    clean_name, dos_to_local, map_err, password_candidates, CrcReader, DecryptReader, Span,
    SpanReader, ZipCrypto,
};
use super::text::decode_name;
use super::{save_stream, ArchiveInfo, ExtractPlan, Job, ReadCtx, Result, SaveOutcome, Stats};
use crate::model::Entry;
use crate::SzError;

const SIG_ARCHIVE: u32 = 0x015a_4c41; // "ALZ\x01"
const SIG_FILE: u32 = 0x015a_4c42; // "BLZ\x01"
const SIG_CENTRAL: u32 = 0x015a_4c43; // "CLZ\x01"
const SIG_END: u32 = 0x025a_4c43; // "CLZ\x02"
const SIG_SPLIT_MARK: u32 = 0x035a_4c43; // "CLZ\x03"
const SIG_COMMENT: u32 = 0x015a_4c45; // "ELZ\x01"

const FLAG_ENCRYPTED: u8 = 0x01;
const FLAG_DATA_DESCRIPTOR: u8 = 0x08;
const ATTR_DIRECTORY: u8 = 0x10;

const VOLUME_HEAD: u64 = 8;
const VOLUME_TAIL: u64 = 16;

fn broken(msg: &str) -> SzError {
    SzError::Broken(msg.into())
}

struct Item {
    name: String,
    attr: u8,
    dostime: u32,
    flags: u8,
    method: u8,
    crc: u32,
    packed: u64,
    size: u64,
    data_pos: u64,
    enc_header: Option<[u8; 12]>,
}

impl Item {
    fn is_dir(&self) -> bool {
        self.attr & ATTR_DIRECTORY != 0
    }
    fn encrypted(&self) -> bool {
        self.flags & FLAG_ENCRYPTED != 0
    }
    fn mtime(&self) -> Option<i64> {
        dos_to_local(self.dostime).map(|d| d.timestamp())
    }
}

/// `x.alz` plus the `x.a00`, `x.a01`, ... volumes next to it.
pub fn volume_list(path: &Path) -> Vec<PathBuf> {
    let mut out = vec![path.to_path_buf()];
    let is_alz = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("alz"))
        .unwrap_or(false);
    if !is_alz {
        return out;
    }
    for i in 0..26 * 100 {
        let ext = format!("{}{:02}", (b'a' + (i / 100) as u8) as char, i % 100);
        let p = path.with_extension(ext);
        if !p.is_file() {
            break;
        }
        out.push(p);
    }
    out
}

fn open_spans(volumes: &[PathBuf]) -> Result<SpanReader> {
    let mut spans = Vec::with_capacity(volumes.len());
    let last = volumes.len().saturating_sub(1);
    for (i, v) in volumes.iter().enumerate() {
        let size = std::fs::metadata(v)
            .map_err(|_| SzError::Format(format!("Cannot open file ({})", v.display())))?
            .len();
        let head = if i == 0 { 0 } else { VOLUME_HEAD };
        let tail = if i == last { 0 } else { VOLUME_TAIL };
        if size < head + tail {
            return Err(broken("ALZ volume is too small"));
        }
        spans.push(Span {
            path: v.clone(),
            start: head,
            len: size - head - tail,
        });
    }
    SpanReader::new(spans).map_err(SzError::Io)
}

fn read_u8<R: Read>(r: &mut R) -> io::Result<u8> {
    let mut b = [0u8; 1];
    r.read_exact(&mut b)?;
    Ok(b[0])
}

fn read_u16<R: Read>(r: &mut R) -> io::Result<u16> {
    let mut b = [0u8; 2];
    r.read_exact(&mut b)?;
    Ok(u16::from_le_bytes(b))
}

fn read_u32<R: Read>(r: &mut R) -> io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn read_uint<R: Read>(r: &mut R, width: usize) -> io::Result<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b[..width])?;
    Ok(u64::from_le_bytes(b))
}

fn is_eof(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::UnexpectedEof
}

/// Read one local file header (after its signature).
fn read_item<R: Read + Seek>(r: &mut BufReader<R>, ctx: &ReadCtx) -> io::Result<Option<Item>> {
    let name_len = read_u16(r)? as usize;
    let attr = read_u8(r)?;
    let dostime = read_u32(r)?;
    let flags = read_u8(r)?;
    let _unknown = read_u8(r)?;
    let width = match flags & 0xf0 {
        0x00 => 0,
        0x10 => 1,
        0x20 => 2,
        0x40 => 4,
        0x80 => 8,
        _ => return Ok(None),
    };
    let (mut method, mut crc, mut packed, mut size) = (0u8, 0u32, 0u64, 0u64);
    if width > 0 {
        method = read_u8(r)?;
        let _unknown = read_u8(r)?;
        crc = read_u32(r)?;
        packed = read_uint(r, width)?;
        size = read_uint(r, width)?;
    }
    if name_len == 0 {
        return Ok(None);
    }
    let mut raw = vec![0u8; name_len];
    r.read_exact(&mut raw)?;
    // ALZip writes names in the ANSI code page of Korean Windows.
    let legacy = Some(ctx.encoding.unwrap_or(encoding_rs::EUC_KR));
    let name = clean_name(&decode_name(&raw, false, legacy, false));
    let enc_header = if flags & FLAG_ENCRYPTED != 0 {
        let mut h = [0u8; 12];
        r.read_exact(&mut h)?;
        Some(h)
    } else {
        None
    };
    let data_pos = r.stream_position()?;
    let skip = i64::try_from(packed).map_err(|_| super::alzegg::data_error("bad size"))?;
    r.seek_relative(skip)?;
    Ok(Some(Item {
        name,
        attr,
        dostime,
        flags,
        method,
        crc,
        packed,
        size,
        data_pos,
        enc_header,
    }))
}

fn parse(rd: SpanReader, ctx: &ReadCtx) -> Result<(SpanReader, Vec<Item>)> {
    let total = rd.len();
    let mut r = BufReader::with_capacity(64 * 1024, rd);
    let mut items: Vec<Item> = Vec::new();
    let mut first = true;
    loop {
        let sig = match read_u32(&mut r) {
            Ok(s) => s,
            Err(e) if is_eof(&e) && !first => break,
            Err(e) if is_eof(&e) => return Err(SzError::Format("Not an ALZ archive".into())),
            Err(e) => return Err(e.into()),
        };
        if first && sig != SIG_ARCHIVE {
            return Err(SzError::Format("Not an ALZ archive".into()));
        }
        first = false;
        match sig {
            SIG_ARCHIVE => {
                r.seek_relative(4)?;
            }
            SIG_FILE => match read_item(&mut r, ctx) {
                Ok(Some(item)) => {
                    if item.data_pos + item.packed > total {
                        // Cut off (missing volume, interrupted download):
                        // keep what is complete.
                        if items.is_empty() {
                            return Err(broken("the ALZ archive is truncated"));
                        }
                        break;
                    }
                    items.push(item);
                }
                Ok(None) => return Err(broken("bad ALZ file header")),
                Err(e) if is_eof(&e) && !items.is_empty() => break,
                Err(e) if is_eof(&e) => return Err(broken("the ALZ archive is truncated")),
                Err(e) => return Err(e.into()),
            },
            SIG_CENTRAL => {
                r.seek_relative(12)?;
            }
            SIG_SPLIT_MARK => {}
            SIG_END | SIG_COMMENT => break,
            _ => return Err(broken("unknown ALZ block")),
        }
    }
    Ok((r.into_inner(), items))
}

fn open_archive(volumes: &[PathBuf], ctx: &ReadCtx) -> Result<(SpanReader, Vec<Item>)> {
    parse(open_spans(volumes)?, ctx)
}

fn method_name(m: u8) -> String {
    match m {
        0 => "Store".into(),
        1 => "BZip2".into(),
        2 => "Deflate".into(),
        3 => "Deflate (obfuscated)".into(),
        n => format!("Method {n}"),
    }
}

pub fn list(path: &Path, ctx: &ReadCtx) -> Result<(Vec<Entry>, Option<String>, bool)> {
    let volumes = volume_list(path);
    let (_, items) = open_archive(&volumes, ctx)?;
    let entries = items
        .iter()
        .enumerate()
        .map(|(i, it)| {
            let mut e = Entry::new(i, it.name.clone());
            e.is_dir = it.is_dir();
            e.size = it.size;
            e.packed = it.packed;
            e.modified = dos_to_local(it.dostime);
            if !e.is_dir {
                e.crc = Some(it.crc);
                e.method = method_name(it.method);
            }
            e.encrypted = it.encrypted();
            if e.encrypted {
                e.enc_method = Some("ZipCrypto".into());
            }
            e.attributes = Some(it.attr as u32);
            e
        })
        .collect();
    Ok((entries, None, false))
}

enum Opened<'a> {
    Data(Box<dyn Read + 'a>),
    NeedPassword,
    WrongPassword,
}

/// A reader yielding the entry's checked, unpacked bytes.
fn open_item<'a>(
    rd: &'a mut SpanReader,
    item: &Item,
    password: Option<&str>,
    ctx: &ReadCtx,
) -> Result<Opened<'a>> {
    let decrypt = match &item.enc_header {
        None => None,
        Some(header) => {
            let Some(pwd) = password.filter(|p| !p.is_empty()) else {
                return Ok(Opened::NeedPassword);
            };
            let check = if item.flags & FLAG_DATA_DESCRIPTOR != 0 {
                (item.dostime >> 8) as u8
            } else {
                (item.crc >> 24) as u8
            };
            let found = password_candidates(pwd, ctx.encoding, true)
                .into_iter()
                .map(|c| {
                    let mut z = ZipCrypto::new(&c);
                    let b = z.header_check_byte(header);
                    (z, b)
                })
                .find(|(_, b)| *b == check);
            match found {
                Some((keys, _)) => Some(keys),
                None => return Ok(Opened::WrongPassword),
            }
        }
    };
    match item.method {
        0..=2 => {}
        3 => {
            return Err(SzError::Unsupported(
                "ALZ obfuscated deflate (method 3) is not supported".into(),
            ))
        }
        n => {
            return Err(SzError::Unsupported(format!(
                "ALZ compression method {n} is not supported"
            )))
        }
    }
    rd.seek(SeekFrom::Start(item.data_pos))?;
    let raw = rd.take(item.packed);
    let raw: Box<dyn Read + 'a> = match decrypt {
        Some(keys) => Box::new(DecryptReader::new(
            raw,
            Rc::new(RefCell::new(Box::new(keys))),
        )),
        None => Box::new(raw),
    };
    let unpacked: Box<dyn Read + 'a> = match item.method {
        0 => raw,
        1 => Box::new(alz_bzip2::Decoder::new(raw, alz_bzip2::Variant::Alz)),
        _ => Box::new(flate2::read::DeflateDecoder::new(raw)),
    };
    let limited = unpacked.take(item.size);
    if ctx.ignore_crc {
        Ok(Opened::Data(Box::new(limited)))
    } else {
        Ok(Opened::Data(Box::new(CrcReader::new(
            limited,
            Some(item.crc),
            item.size,
            item.name.clone(),
        ))))
    }
}

fn volumes_of(info: &ArchiveInfo) -> Vec<PathBuf> {
    if info.volumes.is_empty() {
        volume_list(&info.path)
    } else {
        info.volumes.clone()
    }
}

pub fn extract(info: &ArchiveInfo, plan: &ExtractPlan, job: &Job) -> Result<Stats> {
    let (mut rd, items) = open_archive(&volumes_of(info), &info.ctx)?;
    let pwd = plan.password.clone().or_else(|| info.ctx.password.clone());
    let mut stats = Stats::default();
    let mut written_files = 0usize;
    let mut need_password = false;
    let mut wrong_password = false;
    let mut unsupported: Option<SzError> = None;
    for item in &items {
        job.check()?;
        if !plan.selects(&item.name) {
            continue;
        }
        if item.is_dir() {
            let out = save_stream(
                job,
                &plan.dest,
                &item.name,
                true,
                0,
                item.mtime(),
                plan.flat,
                plan.overwrite,
                io::empty(),
            )?;
            if let SaveOutcome::Written(_) = out {
                stats.files += 1;
            }
            continue;
        }
        job.file_started(&item.name, item.size);
        let reader = match open_item(&mut rd, item, pwd.as_deref(), &info.ctx) {
            Ok(Opened::Data(r)) => r,
            Ok(Opened::NeedPassword) => {
                need_password = true;
                continue;
            }
            Ok(Opened::WrongPassword) => {
                wrong_password = true;
                continue;
            }
            Err(SzError::Unsupported(m)) => {
                // Extract the rest; report the entry.
                let note = format!("{}: {m}", item.name);
                job.warn(note.clone());
                stats.warnings.push(note);
                unsupported = Some(SzError::Unsupported(m));
                continue;
            }
            Err(e) => return Err(e),
        };
        let out = save_stream(
            job,
            &plan.dest,
            &item.name,
            false,
            item.size,
            item.mtime(),
            plan.flat,
            plan.overwrite,
            reader,
        )
        .map_err(map_err)?;
        match out {
            SaveOutcome::Written(n) => {
                stats.files += 1;
                stats.bytes += n;
                written_files += 1;
            }
            SaveOutcome::Skipped => stats.skipped += 1,
        }
    }
    if wrong_password {
        return Err(SzError::Password);
    }
    if need_password && written_files == 0 {
        return Err(SzError::Format("Password is needed".into()));
    }
    if let Some(e) = unsupported {
        if written_files == 0 && stats.skipped == 0 {
            return Err(e);
        }
    }
    Ok(stats)
}

pub fn test(info: &ArchiveInfo, job: &Job) -> Result<Stats> {
    let (mut rd, items) = open_archive(&volumes_of(info), &info.ctx)?;
    let pwd = info.ctx.password.clone();
    let mut stats = Stats::default();
    let mut buf = vec![0u8; 128 * 1024];
    for item in &items {
        job.check()?;
        job.file_started(&item.name, item.size);
        if !item.is_dir() {
            let mut reader = match open_item(&mut rd, item, pwd.as_deref(), &info.ctx)? {
                Opened::Data(r) => r,
                Opened::NeedPassword => return Err(SzError::Format("Password is needed".into())),
                Opened::WrongPassword => return Err(SzError::Password),
            };
            loop {
                job.check()?;
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        stats.bytes += n as u64;
                        job.add_bytes(n as u64);
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(map_err(SzError::Io(e))),
                }
            }
        }
        stats.files += 1;
        job.file_done();
    }
    Ok(stats)
}

pub fn read_entry(info: &ArchiveInfo, name: &str) -> Result<Vec<u8>> {
    let (mut rd, items) = open_archive(&volumes_of(info), &info.ctx)?;
    let item = items
        .iter()
        .find(|i| i.name == name)
        .ok_or_else(|| SzError::Format("Entry not found".into()))?;
    if item.is_dir() {
        return Ok(Vec::new());
    }
    let mut reader = match open_item(&mut rd, item, info.ctx.password.as_deref(), &info.ctx)? {
        Opened::Data(r) => r,
        Opened::NeedPassword | Opened::WrongPassword => return Err(SzError::Password),
    };
    let mut out = Vec::with_capacity(item.size.min(64 << 20) as usize);
    reader
        .read_to_end(&mut out)
        .map_err(|e| map_err(SzError::Io(e)))?;
    Ok(out)
}
