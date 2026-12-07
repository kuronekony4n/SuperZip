//! EGG (ESTsoft ALZip) reading.
//!
//! Written from the "EGG Format Specification 1.0" and checked against
//! archives made by ALZip. All numbers are little endian.
//!
//! ```text
//! EGG header   "EGGA" version(u16) header id(u32) reserved(u32)
//!              extra fields (split, solid, ...) END
//! file         0x0A8590E3 file id(u32) length(u64)
//!              extra fields (name, comment, Windows/POSIX info, encryption) END
//! block        0x02B50C13 method(u8) hint(u8) unpacked(u32) packed(u32)
//!              crc32(u32) END, then `packed` bytes of data
//! ...          more blocks of the same file, more files
//! footer       extra fields (archive comment) END
//! ```
//!
//! An extra field is `magic(u32) flags(u8) size(u16, or u32 when flags & 1)`
//! followed by `size` bytes; unknown ones are skipped. A solid archive lists
//! all file headers first, then the blocks of one continuous stream that is
//! cut into files by their lengths. Split archives (`x.vol1.egg`,
//! `x.vol2.egg`, ...) continue the stream right after each volume's EGG
//! header.

use std::cell::RefCell;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::alzegg::{
    clean_name, data_error, filetime_to_local, map_err, password_candidates, unix_to_local,
    SharedDecrypt, Span, SpanReader, StreamDecrypt, ZipCrypto,
};
use super::{save_stream, ArchiveInfo, ExtractPlan, Job, ReadCtx, Result, SaveOutcome, Stats};
use crate::model::Entry;
use crate::SzError;

const MAGIC_EGG: u32 = 0x4147_4745;
const MAGIC_FILE: u32 = 0x0A85_90E3;
const MAGIC_BLOCK: u32 = 0x02B5_0C13;
const MAGIC_ENCRYPT: u32 = 0x08D1_470F;
const MAGIC_WINDOWS: u32 = 0x2C86_950B;
const MAGIC_POSIX: u32 = 0x1EE9_22E5;
const MAGIC_FILENAME: u32 = 0x0A85_91AC;
const MAGIC_COMMENT: u32 = 0x04C6_3672;
const MAGIC_SPLIT: u32 = 0x24F5_A262;
const MAGIC_SOLID: u32 = 0x24E5_A060;
const MAGIC_GLOBAL_ENCRYPT: u32 = 0x08D1_44A8;
const MAGIC_END: u32 = 0x08E2_8222;

const METHOD_STORE: u8 = 0;
const METHOD_DEFLATE: u8 = 1;
const METHOD_BZIP2: u8 = 2;
const METHOD_AZO: u8 = 3;
const METHOD_LZMA: u8 = 4;

/// Name and comment flags.
const TEXT_ENCRYPTED: u8 = 0x04;
const TEXT_LOCALE: u8 = 0x08;
const NAME_PARENT_ID: u8 = 0x10;

fn broken(msg: &str) -> SzError {
    SzError::Broken(msg.into())
}

#[derive(Clone)]
struct Block {
    method: u8,
    size: u32,
    packed: u32,
    crc: u32,
    data_pos: u64,
}

#[derive(Clone)]
enum Crypt {
    Zip { header: [u8; 12], crc: u32 },
    Aes { key_len: usize, salt: Vec<u8>, verifier: [u8; 2], mac: [u8; 10] },
    Lea { key_len: usize, salt: Vec<u8>, verifier: [u8; 2], mac: [u8; 10] },
    Other(u8),
}

impl Crypt {
    fn label(&self) -> String {
        match self {
            Crypt::Zip { .. } => "ZipCrypto".into(),
            Crypt::Aes { key_len, .. } => format!("AES-{}", key_len * 8),
            Crypt::Lea { key_len, .. } => format!("LEA-{}", key_len * 8),
            Crypt::Other(m) => format!("Method {m}"),
        }
    }
}

#[derive(Default)]
struct FileItem {
    name: String,
    name_encrypted: bool,
    size: u64,
    win_attr: Option<u8>,
    posix_mode: Option<u32>,
    modified: Option<chrono::DateTime<chrono::Local>>,
    comment: Option<String>,
    crypt: Option<Crypt>,
    blocks: Vec<Block>,
}

impl FileItem {
    fn is_dir(&self) -> bool {
        if let Some(a) = self.win_attr {
            if a & 0x80 != 0 {
                return true;
            }
        }
        if let Some(m) = self.posix_mode {
            if m & 0o170000 == 0o040000 {
                return true;
            }
        }
        false
    }
}

struct Archive {
    spans: Vec<Span>,
    files: Vec<FileItem>,
    solid: bool,
    solid_blocks: Vec<Block>,
    comment: Option<String>,
}

// ---------------------------------------------------------------------------
// Low level reading
// ---------------------------------------------------------------------------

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

fn read_u64<R: Read>(r: &mut R) -> io::Result<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}

fn le32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn le64(b: &[u8], at: usize) -> Option<u64> {
    b.get(at..at + 8).map(|s| {
        let mut a = [0u8; 8];
        a.copy_from_slice(s);
        u64::from_le_bytes(a)
    })
}

/// Flags and size of an extra field (its magic already read).
fn field_head<R: Read>(r: &mut R) -> io::Result<(u8, usize)> {
    let flags = read_u8(r)?;
    let size = if flags & 1 != 0 {
        read_u32(r)? as usize
    } else {
        read_u16(r)? as usize
    };
    Ok((flags, size))
}

fn read_bytes<R: Read>(r: &mut R, n: usize) -> io::Result<Vec<u8>> {
    // Guard against absurd sizes in damaged headers.
    if n > 16 << 20 {
        return Err(data_error("EGG header field is too large"));
    }
    let mut v = vec![0u8; n];
    r.read_exact(&mut v)?;
    Ok(v)
}

fn skip_field<R: Read + Seek>(r: &mut BufReader<R>) -> io::Result<()> {
    let (_, size) = field_head(r)?;
    r.seek_relative(size as i64)
}

fn locale_encoding(locale: u16, ctx: &ReadCtx) -> &'static encoding_rs::Encoding {
    // A code page picked by the user wins over what the archive claims.
    if let Some(e) = ctx.encoding {
        return e;
    }
    super::text::encoding_for(&locale.to_string()).unwrap_or(encoding_rs::EUC_KR)
}

/// Filename and comment fields share a layout: optional locale (u16), for
/// names an optional parent id (u32), then the text. The size counts the
/// text only.
fn read_text_field<R: Read>(r: &mut R, is_name: bool, ctx: &ReadCtx) -> io::Result<(Option<String>, bool)> {
    let (flags, size) = field_head(r)?;
    let locale = if flags & TEXT_LOCALE != 0 {
        Some(read_u16(r)?)
    } else {
        None
    };
    if is_name && flags & NAME_PARENT_ID != 0 {
        let _parent = read_u32(r)?;
    }
    let raw = read_bytes(r, size)?;
    if flags & TEXT_ENCRYPTED != 0 {
        return Ok((None, true));
    }
    let text = match locale {
        None => String::from_utf8_lossy(&raw).into_owned(),
        Some(l) => match std::str::from_utf8(&raw) {
            Ok(s) if raw.is_ascii() => s.to_string(),
            _ => locale_encoding(l, ctx).decode(&raw).0.into_owned(),
        },
    };
    Ok((Some(text.trim_end_matches('\0').to_string()), false))
}

struct Header {
    id: u32,
    split: Option<(u32, u32)>,
    solid: bool,
    end: u64,
}

fn read_header<R: Read + Seek>(r: &mut BufReader<R>) -> Result<Header> {
    let magic = read_u32(r).map_err(|_| SzError::Format("Not an EGG archive".into()))?;
    if magic != MAGIC_EGG {
        return Err(SzError::Format("Not an EGG archive".into()));
    }
    let version = read_u16(r)?;
    if version > 0x0100 {
        return Err(SzError::Unsupported(format!(
            "EGG version {}.{} is not supported",
            version >> 8,
            version & 0xff
        )));
    }
    let id = read_u32(r)?;
    let _reserved = read_u32(r)?;
    let mut h = Header {
        id,
        split: None,
        solid: false,
        end: 0,
    };
    loop {
        let magic = read_u32(r).map_err(|_| broken("the EGG header is truncated"))?;
        match magic {
            MAGIC_END => break,
            MAGIC_SPLIT => {
                let (_, size) = field_head(r)?;
                let d = read_bytes(r, size)?;
                h.split = Some((le32(&d, 0).unwrap_or(0), le32(&d, 4).unwrap_or(0)));
            }
            MAGIC_SOLID => {
                h.solid = true;
                skip_field(r)?;
            }
            MAGIC_GLOBAL_ENCRYPT => {
                return Err(SzError::Unsupported(
                    "EGG archives with encrypted headers are not supported".into(),
                ))
            }
            _ => skip_field(r)?,
        }
    }
    h.end = r.stream_position()?;
    Ok(h)
}

fn header_of(path: &Path) -> Result<Header> {
    let f = File::open(path)
        .map_err(|_| SzError::Format(format!("Cannot open file ({})", path.display())))?;
    read_header(&mut BufReader::new(f))
}

/// `x.vol3.egg` -> (`x`, 3).
fn split_name(path: &Path) -> Option<(String, u32)> {
    let name = path.file_name()?.to_str()?;
    let lower = name.to_ascii_lowercase();
    let stem = lower.strip_suffix(".egg")?;
    let dot = stem.rfind(".vol")?;
    let n: u32 = stem[dot + 4..].parse().ok()?;
    Some((name[..dot].to_string(), n))
}

/// The volumes of a split archive, in order, starting from the first one.
/// Archives that are not split give just `path`.
pub fn volume_list(path: &Path) -> Vec<PathBuf> {
    volume_chain(path).unwrap_or_else(|_| vec![path.to_path_buf()])
}

fn volume_chain(path: &Path) -> Result<Vec<PathBuf>> {
    let head = header_of(path)?;
    if head.split.is_none() {
        return Ok(vec![path.to_path_buf()]);
    }
    let Some((base, _)) = split_name(path) else {
        return Ok(vec![path.to_path_buf()]);
    };
    let dir = path.parent().unwrap_or(Path::new(""));
    let vol = |n: u32| dir.join(format!("{base}.vol{n}.egg"));
    let first = vol(1);
    let mut head = header_of(&first)?;
    let mut out = vec![first];
    let mut n = 1;
    while let Some((_, next)) = head.split {
        if next == 0 {
            break;
        }
        n += 1;
        let p = vol(n);
        if !p.is_file() {
            return Err(SzError::Format(format!(
                "Volume {} is missing ({})",
                n,
                p.display()
            )));
        }
        head = header_of(&p)?;
        if head.id != next {
            return Err(broken("EGG volumes do not belong together"));
        }
        out.push(p);
        if n > 100_000 {
            break;
        }
    }
    Ok(out)
}

fn open_spans(volumes: &[PathBuf]) -> Result<Vec<Span>> {
    let mut spans = Vec::with_capacity(volumes.len());
    for (i, v) in volumes.iter().enumerate() {
        let size = std::fs::metadata(v)
            .map_err(|_| SzError::Format(format!("Cannot open file ({})", v.display())))?
            .len();
        let start = if i == 0 { 0 } else { header_of(v)?.end };
        spans.push(Span {
            path: v.clone(),
            start,
            len: size.saturating_sub(start),
        });
    }
    Ok(spans)
}

fn read_file_header<R: Read + Seek>(r: &mut BufReader<R>, ctx: &ReadCtx) -> Result<FileItem> {
    let _id = read_u32(r)?;
    let mut f = FileItem {
        size: read_u64(r)?,
        ..Default::default()
    };
    loop {
        let magic = read_u32(r)?;
        match magic {
            MAGIC_END => break,
            MAGIC_FILENAME => {
                let (text, encrypted) = read_text_field(r, true, ctx)?;
                f.name = clean_name(&text.unwrap_or_default());
                f.name_encrypted = encrypted;
            }
            MAGIC_COMMENT => {
                f.comment = read_text_field(r, false, ctx)?.0.filter(|c| !c.is_empty());
            }
            MAGIC_WINDOWS => {
                let (_, size) = field_head(r)?;
                let d = read_bytes(r, size)?;
                if let Some(t) = le64(&d, 0) {
                    f.modified = filetime_to_local(t);
                }
                f.win_attr = d.get(8).copied();
            }
            MAGIC_POSIX => {
                let (_, size) = field_head(r)?;
                let d = read_bytes(r, size)?;
                f.posix_mode = le32(&d, 0);
                if let Some(t) = le64(&d, 12) {
                    if f.modified.is_none() {
                        f.modified = unix_to_local(t as i64, 0);
                    }
                }
            }
            MAGIC_ENCRYPT => {
                let (_, size) = field_head(r)?;
                let d = read_bytes(r, size)?;
                f.crypt = Some(parse_crypt(&d)?);
            }
            _ => skip_field(r)?,
        }
    }
    Ok(f)
}

fn parse_crypt(d: &[u8]) -> Result<Crypt> {
    let bad = || broken("bad EGG encryption header");
    let method = *d.first().ok_or_else(bad)?;
    let aes_like = |key_len: usize| -> Result<(usize, Vec<u8>, [u8; 2], [u8; 10])> {
        let salt_len = key_len / 2;
        let need = 1 + salt_len + 2 + 10;
        if d.len() < need {
            return Err(bad());
        }
        let salt = d[1..1 + salt_len].to_vec();
        let verifier = [d[1 + salt_len], d[2 + salt_len]];
        let mut mac = [0u8; 10];
        mac.copy_from_slice(&d[3 + salt_len..13 + salt_len]);
        Ok((key_len, salt, verifier, mac))
    };
    Ok(match method {
        0 => {
            if d.len() < 17 {
                return Err(bad());
            }
            let mut header = [0u8; 12];
            header.copy_from_slice(&d[1..13]);
            Crypt::Zip {
                header,
                crc: le32(d, 13).unwrap_or(0),
            }
        }
        1 | 2 => {
            let (key_len, salt, verifier, mac) = aes_like(if method == 1 { 16 } else { 32 })?;
            Crypt::Aes {
                key_len,
                salt,
                verifier,
                mac,
            }
        }
        5 | 6 => {
            let (key_len, salt, verifier, mac) = aes_like(if method == 5 { 16 } else { 32 })?;
            Crypt::Lea {
                key_len,
                salt,
                verifier,
                mac,
            }
        }
        m => Crypt::Other(m),
    })
}

fn read_block<R: Read + Seek>(r: &mut BufReader<R>) -> Result<Block> {
    let method = read_u8(r)?;
    let _hint = read_u8(r)?;
    let size = read_u32(r)?;
    let packed = read_u32(r)?;
    let crc = read_u32(r)?;
    if read_u32(r)? != MAGIC_END {
        return Err(broken("bad EGG block header"));
    }
    let data_pos = r.stream_position()?;
    r.seek_relative(packed as i64)?;
    Ok(Block {
        method,
        size,
        packed,
        crc,
        data_pos,
    })
}

fn parse(volumes: &[PathBuf], ctx: &ReadCtx) -> Result<Archive> {
    let spans = open_spans(volumes)?;
    let rd = SpanReader::new(spans.clone()).map_err(SzError::Io)?;
    let total = rd.len();
    let mut r = BufReader::with_capacity(64 * 1024, rd);
    let head = read_header(&mut r)?;
    let mut a = Archive {
        spans,
        files: Vec::new(),
        solid: head.solid,
        solid_blocks: Vec::new(),
        comment: None,
    };
    loop {
        let magic = match read_u32(&mut r) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                if a.files.is_empty() {
                    return Err(broken("the EGG archive is truncated"));
                }
                // Missing end marker: keep what was read.
                break;
            }
            Err(e) => return Err(e.into()),
        };
        match magic {
            MAGIC_FILE => {
                let f = read_file_header(&mut r, ctx).map_err(map_err)?;
                a.files.push(f);
            }
            MAGIC_BLOCK => {
                let b = read_block(&mut r).map_err(map_err)?;
                if b.data_pos + b.packed as u64 > total {
                    return Err(broken("the EGG archive is truncated"));
                }
                if a.solid {
                    a.solid_blocks.push(b);
                } else {
                    match a.files.last_mut() {
                        Some(f) => f.blocks.push(b),
                        None => return Err(broken("EGG data block without a file")),
                    }
                }
            }
            MAGIC_COMMENT => {
                a.comment = read_text_field(&mut r, false, ctx)?
                    .0
                    .filter(|c| !c.is_empty());
            }
            MAGIC_END => break,
            _ => skip_field(&mut r).map_err(|e| map_err(e.into()))?,
        }
    }
    Ok(a)
}

fn method_name(m: u8) -> String {
    match m {
        METHOD_STORE => "Store".into(),
        METHOD_DEFLATE => "Deflate".into(),
        METHOD_BZIP2 => "BZip2".into(),
        METHOD_AZO => "AZO".into(),
        METHOD_LZMA => "LZMA".into(),
        n => format!("Method {n}"),
    }
}

fn host_of(f: &FileItem) -> Option<String> {
    if f.win_attr.is_some() {
        Some("Windows".into())
    } else if f.posix_mode.is_some() {
        Some("Unix".into())
    } else {
        None
    }
}

/// EGG attribute bits to Windows FILE_ATTRIBUTE_* bits.
fn windows_attributes(a: u8) -> u32 {
    let mut out = 0;
    if a & 0x01 != 0 {
        out |= 0x01; // read only
    }
    if a & 0x02 != 0 {
        out |= 0x02; // hidden
    }
    if a & 0x04 != 0 {
        out |= 0x04; // system
    }
    if a & 0x08 != 0 {
        out |= 0x400; // link / junction
    }
    if a & 0x80 != 0 {
        out |= 0x10; // directory
    }
    out
}

fn volumes_of(info: &ArchiveInfo) -> Vec<PathBuf> {
    if info.volumes.is_empty() {
        volume_list(&info.path)
    } else {
        info.volumes.clone()
    }
}

fn open_archive(volumes: &[PathBuf], ctx: &ReadCtx) -> Result<Archive> {
    let a = parse(volumes, ctx)?;
    if a.files.iter().any(|f| f.name_encrypted) {
        return Err(SzError::Unsupported(
            "EGG archives with encrypted file names are not supported".into(),
        ));
    }
    Ok(a)
}

pub fn list(path: &Path, ctx: &ReadCtx) -> Result<(Vec<Entry>, Option<String>, bool)> {
    let volumes = volume_chain(path)?;
    let a = open_archive(&volumes, ctx)?;
    let solid_packed: u64 = a.solid_blocks.iter().map(|b| b.packed as u64).sum();
    let solid_method = a.solid_blocks.first().map(|b| method_name(b.method));
    let mut entries = Vec::with_capacity(a.files.len());
    for (i, f) in a.files.iter().enumerate() {
        let mut e = Entry::new(i, f.name.clone());
        e.is_dir = f.is_dir();
        e.size = f.size;
        e.modified = f.modified;
        e.comment = f.comment.clone();
        if a.solid {
            if i == 0 {
                e.packed = solid_packed;
            }
            if !e.is_dir {
                e.method = solid_method.clone().unwrap_or_default();
            }
            e.extra.push("solid".into());
        } else {
            e.packed = f.blocks.iter().map(|b| b.packed as u64).sum();
            if let Some(b) = f.blocks.first() {
                e.method = method_name(b.method);
                if f.blocks.len() == 1 {
                    e.crc = Some(b.crc);
                }
            } else if !e.is_dir {
                e.method = "Store".into();
                e.crc = Some(0);
            }
        }
        if let Some(c) = &f.crypt {
            e.encrypted = true;
            e.enc_method = Some(c.label());
        }
        if let Some(a) = f.win_attr {
            e.attributes = Some(windows_attributes(a));
        }
        if let Some(m) = f.posix_mode {
            e.extra.push(format!("mode {:o}", m));
        }
        e.host_os = host_of(f);
        entries.push(e);
    }
    Ok((entries, a.comment, a.solid))
}

// ---------------------------------------------------------------------------
// Decryption
// ---------------------------------------------------------------------------

type HmacSha1 = hmac::SimpleHmac<sha1::Sha1>;

/// WinZip AE style key material: PBKDF2-HMAC-SHA1, 1000 rounds, giving the
/// cipher key, the HMAC key and a 2 byte password verifier.
fn derive_keys(password: &[u8], salt: &[u8], key_len: usize) -> Vec<u8> {
    let mut out = vec![0u8; key_len * 2 + 2];
    let _ = pbkdf2::pbkdf2::<HmacSha1>(password, salt, 1000, &mut out);
    out
}

/// Block cipher in counter mode plus HMAC-SHA1 over the cipher text.
struct CtrMac {
    cipher: BlockCipher,
    counter: [u8; 16],
    keystream: [u8; 16],
    used: usize,
    /// AES (WinZip AE) counts little endian from 1; LEA big endian from 0.
    big_endian: bool,
    mac: HmacSha1,
}

enum BlockCipher {
    Aes128(aes::Aes128),
    Aes256(aes::Aes256),
    Lea(lea::Lea),
}

impl BlockCipher {
    fn encrypt(&self, block: &mut [u8; 16]) {
        use aes::cipher::BlockCipherEncrypt;
        match self {
            BlockCipher::Aes128(c) => c.encrypt_block(block.into()),
            BlockCipher::Aes256(c) => c.encrypt_block(block.into()),
            BlockCipher::Lea(c) => c.encrypt_block(block),
        }
    }
}

impl CtrMac {
    fn new(cipher: BlockCipher, mac_key: &[u8], big_endian: bool) -> Self {
        use hmac::KeyInit;
        Self {
            cipher,
            counter: [0u8; 16],
            keystream: [0u8; 16],
            used: 16,
            big_endian,
            mac: <HmacSha1 as KeyInit>::new_from_slice(mac_key).expect("HMAC takes any key length"),
        }
    }

    fn next_keystream(&mut self) {
        if self.big_endian {
            self.keystream = self.counter;
            for b in self.counter.iter_mut().rev() {
                *b = b.wrapping_add(1);
                if *b != 0 {
                    break;
                }
            }
        } else {
            for b in self.counter.iter_mut().take(8) {
                *b = b.wrapping_add(1);
                if *b != 0 {
                    break;
                }
            }
            self.keystream = self.counter;
        }
        let mut ks = self.keystream;
        self.cipher.encrypt(&mut ks);
        self.keystream = ks;
        self.used = 0;
    }
}

impl StreamDecrypt for CtrMac {
    fn apply(&mut self, buf: &mut [u8]) {
        use hmac::Mac;
        self.mac.update(buf);
        for b in buf.iter_mut() {
            if self.used == 16 {
                self.next_keystream();
            }
            *b ^= self.keystream[self.used];
            self.used += 1;
        }
    }

    fn finish(&mut self) -> Option<[u8; 10]> {
        use hmac::Mac;
        let full = self.mac.clone().finalize().into_bytes();
        let mut out = [0u8; 10];
        out.copy_from_slice(&full[..10]);
        Some(out)
    }
}

enum Key {
    None,
    Ready(Box<dyn StreamDecrypt>, Option<[u8; 10]>),
    NeedPassword,
    WrongPassword,
}

fn make_key(crypt: &Option<Crypt>, password: Option<&str>, ctx: &ReadCtx) -> Result<Key> {
    let Some(crypt) = crypt else {
        return Ok(Key::None);
    };
    if let Crypt::Other(m) = crypt {
        return Err(SzError::Unsupported(format!(
            "EGG encryption method {m} is not supported"
        )));
    }
    let Some(pwd) = password.filter(|p| !p.is_empty()) else {
        return Ok(Key::NeedPassword);
    };
    for cand in password_candidates(pwd, ctx.encoding, false) {
        match crypt {
            Crypt::Zip { header, crc } => {
                let mut z = ZipCrypto::new(&cand);
                if z.header_check_byte(header) == (crc >> 24) as u8 {
                    return Ok(Key::Ready(Box::new(z), None));
                }
            }
            Crypt::Aes {
                key_len,
                salt,
                verifier,
                mac,
            }
            | Crypt::Lea {
                key_len,
                salt,
                verifier,
                mac,
            } => {
                let k = derive_keys(&cand, salt, *key_len);
                if k[key_len * 2..] != verifier[..] {
                    continue;
                }
                let key = &k[..*key_len];
                let mac_key = &k[*key_len..key_len * 2];
                use aes::cipher::KeyInit;
                let (cipher, big_endian) = match (crypt, key_len) {
                    (Crypt::Aes { .. }, 16) => (
                        BlockCipher::Aes128(aes::Aes128::new_from_slice(key).expect("key length")),
                        false,
                    ),
                    (Crypt::Aes { .. }, _) => (
                        BlockCipher::Aes256(aes::Aes256::new_from_slice(key).expect("key length")),
                        false,
                    ),
                    _ => (BlockCipher::Lea(lea::Lea::new(key)), true),
                };
                return Ok(Key::Ready(
                    Box::new(CtrMac::new(cipher, mac_key, big_endian)),
                    Some(*mac),
                ));
            }
            Crypt::Other(_) => unreachable!(),
        }
    }
    Ok(Key::WrongPassword)
}

// ---------------------------------------------------------------------------
// Block decoding
// ---------------------------------------------------------------------------

/// Raw (possibly decrypted) bytes of one block.
struct RawBlock<'a> {
    take: io::Take<&'a mut SpanReader>,
    cipher: Option<SharedDecrypt>,
}

impl Read for RawBlock<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.take.read(buf)?;
        if let Some(c) = &self.cipher {
            c.borrow_mut().apply(&mut buf[..n]);
        }
        Ok(n)
    }
}

enum Dec<'a> {
    Store(RawBlock<'a>),
    Deflate(flate2::read::DeflateDecoder<RawBlock<'a>>),
    Bzip2(bzip2::read::BzDecoder<RawBlock<'a>>),
    Lzma(xz2::read::XzDecoder<io::Chain<io::Cursor<[u8; 13]>, RawBlock<'a>>>),
}

impl<'a> Dec<'a> {
    fn into_raw(self) -> RawBlock<'a> {
        match self {
            Dec::Store(r) => r,
            Dec::Deflate(d) => d.into_inner(),
            Dec::Bzip2(d) => d.into_inner(),
            Dec::Lzma(d) => d.into_inner().into_inner().1,
        }
    }
}

impl Read for Dec<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Dec::Store(r) => r.read(buf),
            Dec::Deflate(d) => d.read(buf),
            Dec::Bzip2(d) => d.read(buf),
            Dec::Lzma(d) => d.read(buf),
        }
    }
}

fn check_methods(blocks: &[Block]) -> Result<()> {
    for b in blocks {
        match b.method {
            METHOD_STORE | METHOD_DEFLATE | METHOD_BZIP2 | METHOD_LZMA => {}
            METHOD_AZO => {
                return Err(SzError::Unsupported(
                    "AZO compression is not supported".into(),
                ))
            }
            m => {
                return Err(SzError::Unsupported(format!(
                    "EGG compression method {m} is not supported"
                )))
            }
        }
    }
    Ok(())
}

/// The unpacked bytes of a list of blocks, one after another. Each block is
/// its own compressed stream with its own CRC; the cipher (if any) runs on
/// across blocks.
struct BlocksReader<'a> {
    rd: Option<&'a mut SpanReader>,
    blocks: Vec<Block>,
    idx: usize,
    cur: Option<Dec<'a>>,
    crc: flate2::Crc,
    count: u64,
    cipher: Option<SharedDecrypt>,
    mac: Option<[u8; 10]>,
    what: String,
    ignore_crc: bool,
    done: bool,
}

impl<'a> BlocksReader<'a> {
    fn new(
        rd: &'a mut SpanReader,
        blocks: Vec<Block>,
        cipher: Option<Box<dyn StreamDecrypt>>,
        mac: Option<[u8; 10]>,
        what: String,
        ignore_crc: bool,
    ) -> Self {
        Self {
            rd: Some(rd),
            blocks,
            idx: 0,
            cur: None,
            crc: flate2::Crc::new(),
            count: 0,
            cipher: cipher.map(|c| Rc::new(RefCell::new(c))),
            mac,
            what,
            ignore_crc,
            done: false,
        }
    }

    fn start_block(&mut self) -> io::Result<()> {
        let b = &self.blocks[self.idx];
        let rd = self.rd.take().expect("reader is free between blocks");
        rd.seek(SeekFrom::Start(b.data_pos))?;
        let mut take = rd.take(b.packed as u64);
        let dec = match b.method {
            METHOD_LZMA => {
                // 4 bytes (version, properties size) and the 5 LZMA
                // properties, stored in the clear even when encrypted.
                let mut head = [0u8; 9];
                take.read_exact(&mut head)
                    .map_err(|_| data_error(format!("{}: bad LZMA header", self.what)))?;
                // Wrap it as an .lzma ("alone") stream of unknown size: ALZip
                // writes no end marker, other encoders may. Reading stops at
                // the block's unpacked size either way.
                let mut alone = [0xffu8; 13];
                alone[..5].copy_from_slice(&head[4..9]);
                let raw = RawBlock {
                    take,
                    cipher: self.cipher.clone(),
                };
                let stream = xz2::stream::Stream::new_lzma_decoder(u64::MAX)
                    .map_err(|e| data_error(format!("{}: {e}", self.what)))?;
                Dec::Lzma(xz2::read::XzDecoder::new_stream(
                    io::Cursor::new(alone).chain(raw),
                    stream,
                ))
            }
            m => {
                let raw = RawBlock {
                    take,
                    cipher: self.cipher.clone(),
                };
                match m {
                    METHOD_DEFLATE => Dec::Deflate(flate2::read::DeflateDecoder::new(raw)),
                    METHOD_BZIP2 => Dec::Bzip2(bzip2::read::BzDecoder::new(raw)),
                    _ => Dec::Store(raw),
                }
            }
        };
        self.cur = Some(dec);
        self.crc = flate2::Crc::new();
        self.count = 0;
        Ok(())
    }

    fn end_block(&mut self) -> io::Result<()> {
        let b = &self.blocks[self.idx];
        let dec = self.cur.take().expect("a block is open");
        let mut raw = dec.into_raw();
        // Run the rest of the packed bytes through the cipher so its state
        // and the MAC cover the whole block.
        io::copy(&mut raw, &mut io::sink())?;
        self.rd = Some(raw.take.into_inner());
        if !self.ignore_crc {
            if self.count != b.size as u64 {
                return Err(data_error(format!(
                    "{}: unpacked {} bytes, expected {}",
                    self.what, self.count, b.size
                )));
            }
            if self.crc.sum() != b.crc {
                return Err(data_error(format!("CRC error in {}", self.what)));
            }
        }
        self.idx += 1;
        Ok(())
    }

    fn finish(&mut self) -> io::Result<()> {
        if let (Some(c), Some(expected)) = (&self.cipher, self.mac) {
            let got = c.borrow_mut().finish();
            if got != Some(expected) && !self.ignore_crc {
                return Err(data_error(format!(
                    "{}: authentication failed (damaged data)",
                    self.what
                )));
            }
        }
        Ok(())
    }
}

impl Read for BlocksReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if self.done {
                return Ok(0);
            }
            if self.cur.is_none() {
                if self.idx >= self.blocks.len() {
                    self.done = true;
                    self.finish()?;
                    return Ok(0);
                }
                self.start_block()?;
            }
            let left = self.blocks[self.idx].size as u64 - self.count.min(self.blocks[self.idx].size as u64);
            let want = (buf.len() as u64).min(left) as usize;
            let n = if want == 0 {
                0
            } else {
                self.cur.as_mut().expect("a block is open").read(&mut buf[..want])?
            };
            if n > 0 {
                self.crc.update(&buf[..n]);
                self.count += n as u64;
                return Ok(n);
            }
            self.end_block()?;
        }
    }
}

// ---------------------------------------------------------------------------
// Extraction
// ---------------------------------------------------------------------------

enum Opened<'a> {
    Data(Box<dyn Read + 'a>),
    NeedPassword,
    WrongPassword,
}

fn open_file<'a>(
    rd: &'a mut SpanReader,
    f: &FileItem,
    password: Option<&str>,
    ctx: &ReadCtx,
) -> Result<Opened<'a>> {
    check_methods(&f.blocks)?;
    let (cipher, mac) = match make_key(&f.crypt, password, ctx)? {
        Key::None => (None, None),
        Key::Ready(c, m) => (Some(c), m),
        Key::NeedPassword => return Ok(Opened::NeedPassword),
        Key::WrongPassword => return Ok(Opened::WrongPassword),
    };
    let r = BlocksReader::new(rd, f.blocks.clone(), cipher, mac, f.name.clone(), ctx.ignore_crc);
    Ok(Opened::Data(Box::new(SizeCheck {
        inner: r,
        count: 0,
        expect: f.size,
        what: f.name.clone(),
        ignore: ctx.ignore_crc,
    })))
}

/// Checks that a file's blocks add up to its stored length.
struct SizeCheck<R> {
    inner: R,
    count: u64,
    expect: u64,
    what: String,
    ignore: bool,
}

impl<R: Read> Read for SizeCheck<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.count += n as u64;
        if n == 0 && !buf.is_empty() && !self.ignore && self.count != self.expect {
            return Err(data_error(format!(
                "{}: unpacked {} bytes, expected {}",
                self.what, self.count, self.expect
            )));
        }
        Ok(n)
    }
}

fn solid_reader<'a>(rd: &'a mut SpanReader, a: &Archive, ctx: &ReadCtx) -> Result<BlocksReader<'a>> {
    if a.files.iter().any(|f| f.crypt.is_some()) {
        return Err(SzError::Unsupported(
            "encrypted solid EGG archives are not supported".into(),
        ));
    }
    check_methods(&a.solid_blocks)?;
    Ok(BlocksReader::new(
        rd,
        a.solid_blocks.clone(),
        None,
        None,
        "solid block".into(),
        ctx.ignore_crc,
    ))
}

/// Read exactly `n` bytes of the solid stream into `out`.
fn solid_part<R: Read, W: io::Write>(r: &mut R, n: u64, out: &mut W, name: &str) -> Result<u64> {
    let got = io::copy(&mut r.take(n), out).map_err(|e| map_err(SzError::Io(e)))?;
    if got != n {
        return Err(SzError::Broken(format!("{name}: the solid stream ends early")));
    }
    Ok(got)
}

pub fn extract(info: &ArchiveInfo, plan: &ExtractPlan, job: &Job) -> Result<Stats> {
    let a = open_archive(&volumes_of(info), &info.ctx)?;
    let mut rd = SpanReader::new(a.spans.clone())?;
    let mut stats = Stats::default();
    if a.solid {
        let last_wanted = a.files.iter().rposition(|f| plan.selects(&f.name));
        let Some(last_wanted) = last_wanted else {
            return Ok(stats);
        };
        let need_stream = a.files[..=last_wanted].iter().any(|f| !f.is_dir() && f.size > 0);
        let mut stream = if need_stream {
            Some(solid_reader(&mut rd, &a, &info.ctx)?)
        } else {
            None
        };
        for f in &a.files[..=last_wanted] {
            job.check()?;
            let selected = plan.selects(&f.name);
            if f.is_dir() {
                if selected {
                    let out = save_stream(job, &plan.dest, &f.name, true, 0, None, plan.flat, plan.overwrite, io::empty())?;
                    if let SaveOutcome::Written(_) = out {
                        stats.files += 1;
                    }
                }
                continue;
            }
            let mtime = f.modified.map(|d| d.timestamp());
            if !selected {
                if let Some(s) = stream.as_mut() {
                    solid_part(s, f.size, &mut io::sink(), &f.name)?;
                }
                continue;
            }
            job.file_started(&f.name, f.size);
            let out = match stream.as_mut() {
                Some(s) => save_stream(job, &plan.dest, &f.name, false, f.size, mtime, plan.flat, plan.overwrite, s.by_ref().take(f.size))
                    .map_err(map_err)?,
                None => save_stream(job, &plan.dest, &f.name, false, 0, mtime, plan.flat, plan.overwrite, io::empty())?,
            };
            match out {
                SaveOutcome::Written(n) => {
                    if n != f.size {
                        return Err(SzError::Broken(format!("{}: the solid stream ends early", f.name)));
                    }
                    stats.files += 1;
                    stats.bytes += n;
                }
                SaveOutcome::Skipped => {
                    // Not written, but the stream still has to move on.
                    if let Some(s) = stream.as_mut() {
                        solid_part(s, f.size, &mut io::sink(), &f.name)?;
                    }
                    stats.skipped += 1;
                }
            }
        }
        return Ok(stats);
    }

    let pwd = plan.password.clone().or_else(|| info.ctx.password.clone());
    let mut written_files = 0usize;
    let mut need_password = false;
    let mut wrong_password = false;
    let mut unsupported: Option<SzError> = None;
    for f in &a.files {
        job.check()?;
        if !plan.selects(&f.name) {
            continue;
        }
        let mtime = f.modified.map(|d| d.timestamp());
        if f.is_dir() {
            let out = save_stream(job, &plan.dest, &f.name, true, 0, mtime, plan.flat, plan.overwrite, io::empty())?;
            if let SaveOutcome::Written(_) = out {
                stats.files += 1;
            }
            continue;
        }
        job.file_started(&f.name, f.size);
        let reader = match open_file(&mut rd, f, pwd.as_deref(), &info.ctx) {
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
                let note = format!("{}: {m}", f.name);
                job.warn(note.clone());
                stats.warnings.push(note);
                unsupported = Some(SzError::Unsupported(m));
                continue;
            }
            Err(e) => return Err(e),
        };
        let out = save_stream(job, &plan.dest, &f.name, false, f.size, mtime, plan.flat, plan.overwrite, reader)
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

fn drain<R: Read>(mut r: R, job: &Job, stats: &mut Stats) -> Result<()> {
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        job.check()?;
        match r.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                stats.bytes += n as u64;
                job.add_bytes(n as u64);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(map_err(SzError::Io(e))),
        }
    }
}

pub fn test(info: &ArchiveInfo, job: &Job) -> Result<Stats> {
    let a = open_archive(&volumes_of(info), &info.ctx)?;
    let mut rd = SpanReader::new(a.spans.clone())?;
    let mut stats = Stats::default();
    if a.solid {
        let mut stream = solid_reader(&mut rd, &a, &info.ctx)?;
        for f in &a.files {
            job.check()?;
            job.file_started(&f.name, f.size);
            if !f.is_dir() {
                let before = stats.bytes;
                drain(stream.by_ref().take(f.size), job, &mut stats)?;
                if stats.bytes - before != f.size {
                    return Err(SzError::Broken(format!("{}: the solid stream ends early", f.name)));
                }
            }
            stats.files += 1;
            job.file_done();
        }
        // Whatever is left must still decode and pass its CRC.
        drain(stream, job, &mut stats)?;
        return Ok(stats);
    }
    let pwd = info.ctx.password.clone();
    for f in &a.files {
        job.check()?;
        job.file_started(&f.name, f.size);
        if !f.is_dir() {
            match open_file(&mut rd, f, pwd.as_deref(), &info.ctx)? {
                Opened::Data(r) => drain(r, job, &mut stats)?,
                Opened::NeedPassword => return Err(SzError::Format("Password is needed".into())),
                Opened::WrongPassword => return Err(SzError::Password),
            }
        }
        stats.files += 1;
        job.file_done();
    }
    Ok(stats)
}

pub fn read_entry(info: &ArchiveInfo, name: &str) -> Result<Vec<u8>> {
    let a = open_archive(&volumes_of(info), &info.ctx)?;
    let idx = a
        .files
        .iter()
        .position(|f| f.name == name)
        .ok_or_else(|| SzError::Format("Entry not found".into()))?;
    let f = &a.files[idx];
    let mut out = Vec::with_capacity(f.size.min(64 << 20) as usize);
    if f.is_dir() {
        return Ok(out);
    }
    let mut rd = SpanReader::new(a.spans.clone())?;
    if a.solid {
        if f.size == 0 {
            return Ok(out);
        }
        let mut stream = solid_reader(&mut rd, &a, &info.ctx)?;
        for before in &a.files[..idx] {
            if !before.is_dir() {
                solid_part(&mut stream, before.size, &mut io::sink(), &before.name)?;
            }
        }
        solid_part(&mut stream, f.size, &mut out, &f.name)?;
        return Ok(out);
    }
    let mut reader = match open_file(&mut rd, f, info.ctx.password.as_deref(), &info.ctx)? {
        Opened::Data(r) => r,
        Opened::NeedPassword | Opened::WrongPassword => return Err(SzError::Password),
    };
    reader
        .read_to_end(&mut out)
        .map_err(|e| map_err(SzError::Io(e)))?;
    Ok(out)
}

// ---------------------------------------------------------------------------
// LEA block cipher (KISA, 128-bit block), encryption direction only, as
// needed for counter mode.
// ---------------------------------------------------------------------------

mod lea {
    const DELTA: [u32; 8] = [
        0xc3ef_e9db, 0x4462_6b02, 0x79e2_7c8a, 0x78df_30ec, 0x715e_a49e, 0xc785_da0a, 0xe04e_f22a,
        0xe5c4_0957,
    ];

    pub struct Lea {
        rk: Vec<[u32; 6]>,
    }

    impl Lea {
        /// `key` is 16, 24 or 32 bytes.
        pub fn new(key: &[u8]) -> Self {
            let mut t = [0u32; 8];
            for (i, w) in t.iter_mut().enumerate().take(key.len() / 4) {
                *w = u32::from_le_bytes([key[4 * i], key[4 * i + 1], key[4 * i + 2], key[4 * i + 3]]);
            }
            let mut rk = Vec::new();
            match key.len() {
                16 => {
                    for i in 0..24 {
                        let d = DELTA[i % 4].rotate_left(i as u32);
                        t[0] = t[0].wrapping_add(d).rotate_left(1);
                        t[1] = t[1].wrapping_add(d.rotate_left(1)).rotate_left(3);
                        t[2] = t[2].wrapping_add(d.rotate_left(2)).rotate_left(6);
                        t[3] = t[3].wrapping_add(d.rotate_left(3)).rotate_left(11);
                        rk.push([t[0], t[1], t[2], t[1], t[3], t[1]]);
                    }
                }
                24 => {
                    for i in 0..28 {
                        let d = DELTA[i % 6].rotate_left(i as u32);
                        t[0] = t[0].wrapping_add(d).rotate_left(1);
                        t[1] = t[1].wrapping_add(d.rotate_left(1)).rotate_left(3);
                        t[2] = t[2].wrapping_add(d.rotate_left(2)).rotate_left(6);
                        t[3] = t[3].wrapping_add(d.rotate_left(3)).rotate_left(11);
                        t[4] = t[4].wrapping_add(d.rotate_left(4)).rotate_left(13);
                        t[5] = t[5].wrapping_add(d.rotate_left(5)).rotate_left(17);
                        rk.push([t[0], t[1], t[2], t[3], t[4], t[5]]);
                    }
                }
                _ => {
                    for i in 0..32 {
                        let d = DELTA[i % 8].rotate_left(i as u32);
                        let j = 6 * i;
                        t[j % 8] = t[j % 8].wrapping_add(d).rotate_left(1);
                        t[(j + 1) % 8] = t[(j + 1) % 8].wrapping_add(d.rotate_left(1)).rotate_left(3);
                        t[(j + 2) % 8] = t[(j + 2) % 8].wrapping_add(d.rotate_left(2)).rotate_left(6);
                        t[(j + 3) % 8] = t[(j + 3) % 8].wrapping_add(d.rotate_left(3)).rotate_left(11);
                        t[(j + 4) % 8] = t[(j + 4) % 8].wrapping_add(d.rotate_left(4)).rotate_left(13);
                        t[(j + 5) % 8] = t[(j + 5) % 8].wrapping_add(d.rotate_left(5)).rotate_left(17);
                        rk.push([
                            t[j % 8],
                            t[(j + 1) % 8],
                            t[(j + 2) % 8],
                            t[(j + 3) % 8],
                            t[(j + 4) % 8],
                            t[(j + 5) % 8],
                        ]);
                    }
                }
            }
            Self { rk }
        }

        pub fn encrypt_block(&self, block: &mut [u8; 16]) {
            let mut x = [0u32; 4];
            for (i, w) in x.iter_mut().enumerate() {
                *w = u32::from_le_bytes([block[4 * i], block[4 * i + 1], block[4 * i + 2], block[4 * i + 3]]);
            }
            for k in &self.rk {
                let n0 = (x[0] ^ k[0]).wrapping_add(x[1] ^ k[1]).rotate_left(9);
                let n1 = (x[1] ^ k[2]).wrapping_add(x[2] ^ k[3]).rotate_right(5);
                let n2 = (x[2] ^ k[4]).wrapping_add(x[3] ^ k[5]).rotate_right(3);
                x = [n0, n1, n2, x[0]];
            }
            for (i, w) in x.iter().enumerate() {
                block[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::Lea;

        fn hex(s: &str) -> Vec<u8> {
            (0..s.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
                .collect()
        }

        fn check(key: &str, pt: &str, ct: &str) {
            let lea = Lea::new(&hex(key));
            let mut b = [0u8; 16];
            b.copy_from_slice(&hex(pt));
            lea.encrypt_block(&mut b);
            assert_eq!(b.to_vec(), hex(ct));
        }

        /// Test vectors from the LEA specification (KISA).
        #[test]
        fn known_answers() {
            check(
                "0f1e2d3c4b5a69788796a5b4c3d2e1f0",
                "101112131415161718191a1b1c1d1e1f",
                "9fc84e3528c6c6185532c7a704648bfd",
            );
            check(
                "0f1e2d3c4b5a69788796a5b4c3d2e1f0f0e1d2c3b4a59687",
                "202122232425262728292a2b2c2d2e2f",
                "6fb95e325aad1b878cdcf5357674c6f2",
            );
            check(
                "0f1e2d3c4b5a69788796a5b4c3d2e1f0f0e1d2c3b4a5968778695a4b3c2d1e0f",
                "303132333435363738393a3b3c3d3e3f",
                "d651aff647b189c13a8900ca27f9e197",
            );
        }
    }
}
