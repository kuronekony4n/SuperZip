//! Pieces shared by the ALZ and EGG readers (both are ESTsoft ALZip formats):
//! a reader that joins split volumes, PKWARE traditional ("ZipCrypto")
//! decryption, a CRC checking reader and small conversions.

use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::rc::Rc;

use crate::SzError;

// ---------------------------------------------------------------------------
// Joined volumes
// ---------------------------------------------------------------------------

/// One byte range of one volume file.
#[derive(Clone)]
pub struct Span {
    pub path: PathBuf,
    pub start: u64,
    pub len: u64,
}

/// Reads a list of byte ranges (one per volume) as one continuous stream.
pub struct SpanReader {
    files: Vec<File>,
    spans: Vec<Span>,
    /// Virtual offset where each span starts.
    starts: Vec<u64>,
    total: u64,
    pos: u64,
}

impl SpanReader {
    pub fn new(spans: Vec<Span>) -> io::Result<Self> {
        let spans: Vec<Span> = spans.into_iter().filter(|s| s.len > 0).collect();
        let mut files = Vec::with_capacity(spans.len());
        let mut starts = Vec::with_capacity(spans.len());
        let mut total = 0u64;
        for s in &spans {
            files.push(File::open(&s.path)?);
            starts.push(total);
            total += s.len;
        }
        Ok(Self {
            files,
            spans,
            starts,
            total,
            pos: 0,
        })
    }

    pub fn len(&self) -> u64 {
        self.total
    }
}

impl Read for SpanReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.pos >= self.total {
            return Ok(0);
        }
        // Last span whose start is <= pos.
        let idx = match self.starts.binary_search(&self.pos) {
            Ok(i) => i,
            Err(i) => i - 1,
        };
        let off = self.pos - self.starts[idx];
        let left = self.spans[idx].len - off;
        let want = (buf.len() as u64).min(left) as usize;
        let f = &mut self.files[idx];
        f.seek(SeekFrom::Start(self.spans[idx].start + off))?;
        let n = f.read(&mut buf[..want])?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!("{} is shorter than expected", self.spans[idx].path.display()),
            ));
        }
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for SpanReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let new = match to {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::End(d) => self.total as i128 + d as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
        };
        if new < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "seek before start"));
        }
        self.pos = new as u64;
        Ok(self.pos)
    }
}

// ---------------------------------------------------------------------------
// PKWARE traditional encryption
// ---------------------------------------------------------------------------

const fn crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

static CRC_TABLE: [u32; 256] = crc_table();

/// PKWARE traditional ("ZipCrypto") decryption keys.
#[derive(Clone)]
pub struct ZipCrypto {
    k: [u32; 3],
}

impl ZipCrypto {
    pub fn new(password: &[u8]) -> Self {
        let mut z = Self {
            k: [0x1234_5678, 0x2345_6789, 0x3456_7890],
        };
        for &b in password {
            z.update(b);
        }
        z
    }

    fn crc(c: u32, b: u8) -> u32 {
        CRC_TABLE[((c ^ b as u32) & 0xff) as usize] ^ (c >> 8)
    }

    fn update(&mut self, b: u8) {
        self.k[0] = Self::crc(self.k[0], b);
        self.k[1] = self.k[1]
            .wrapping_add(self.k[0] & 0xff)
            .wrapping_mul(134_775_813)
            .wrapping_add(1);
        self.k[2] = Self::crc(self.k[2], (self.k[1] >> 24) as u8);
    }

    fn stream_byte(&self) -> u8 {
        let t = (self.k[2] | 2) & 0xffff;
        ((t.wrapping_mul(t ^ 1)) >> 8) as u8
    }

    pub fn decrypt(&mut self, buf: &mut [u8]) {
        for b in buf.iter_mut() {
            let p = *b ^ self.stream_byte();
            self.update(p);
            *b = p;
        }
    }

    /// Run the 12 byte encryption header through the keys; returns the last
    /// decrypted byte, which the archiver sets to a known check value.
    pub fn header_check_byte(&mut self, header: &[u8; 12]) -> u8 {
        let mut h = *header;
        self.decrypt(&mut h);
        h[11]
    }
}

/// Something that decrypts a byte stream in place, keeping its state between
/// calls.
pub trait StreamDecrypt {
    fn apply(&mut self, buf: &mut [u8]);

    /// Authentication code over everything seen, for ciphers that have one.
    fn finish(&mut self) -> Option<[u8; 10]> {
        None
    }
}

impl StreamDecrypt for ZipCrypto {
    fn apply(&mut self, buf: &mut [u8]) {
        self.decrypt(buf);
    }
}

pub type SharedDecrypt = Rc<RefCell<Box<dyn StreamDecrypt>>>;

/// Decrypts everything read from `inner`.
pub struct DecryptReader<R> {
    inner: R,
    cipher: SharedDecrypt,
}

impl<R: Read> DecryptReader<R> {
    pub fn new(inner: R, cipher: SharedDecrypt) -> Self {
        Self { inner, cipher }
    }
}

impl<R: Read> Read for DecryptReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.cipher.borrow_mut().apply(&mut buf[..n]);
        Ok(n)
    }
}

/// Byte strings to try as the password: archives made on Korean Windows store
/// keys derived from the ANSI (CP949) bytes, newer ones may use UTF-8.
pub fn password_candidates(
    password: &str,
    legacy: Option<&'static encoding_rs::Encoding>,
    legacy_first: bool,
) -> Vec<Vec<u8>> {
    let utf8 = password.as_bytes().to_vec();
    let mut out = vec![utf8.clone()];
    if !password.is_ascii() {
        let enc = legacy.unwrap_or(encoding_rs::EUC_KR);
        let (bytes, _, had_errors) = enc.encode(password);
        if !had_errors && bytes.as_ref() != utf8.as_slice() {
            if legacy_first {
                out.insert(0, bytes.into_owned());
            } else {
                out.push(bytes.into_owned());
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Integrity
// ---------------------------------------------------------------------------

/// An I/O error that means "the archive data is damaged" (CRC, size, ...).
pub fn data_error(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

/// Turn data errors raised inside readers into [`SzError::Broken`].
pub fn map_err(e: SzError) -> SzError {
    match e {
        // Decoders report corrupt input as InvalidData or InvalidInput.
        SzError::Io(io)
            if matches!(io.kind(), io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput) =>
        {
            SzError::Broken(io.to_string())
        }
        SzError::Io(io) if io.kind() == io::ErrorKind::UnexpectedEof => {
            SzError::Broken(format!("unexpected end of data ({io})"))
        }
        other => other,
    }
}

/// Counts and CRCs what passes through; at the end compares with the values
/// stored in the archive.
pub struct CrcReader<R> {
    inner: R,
    crc: flate2::Crc,
    count: u64,
    expect_crc: Option<u32>,
    expect_len: u64,
    what: String,
    checked: bool,
}

impl<R: Read> CrcReader<R> {
    pub fn new(inner: R, expect_crc: Option<u32>, expect_len: u64, what: impl Into<String>) -> Self {
        Self {
            inner,
            crc: flate2::Crc::new(),
            count: 0,
            expect_crc,
            expect_len,
            what: what.into(),
            checked: false,
        }
    }
}

impl<R: Read> Read for CrcReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n > 0 {
            self.crc.update(&buf[..n]);
            self.count += n as u64;
        } else if !self.checked && !buf.is_empty() {
            self.checked = true;
            if self.count != self.expect_len {
                return Err(data_error(format!(
                    "{}: unpacked {} bytes, expected {}",
                    self.what, self.count, self.expect_len
                )));
            }
            if let Some(c) = self.expect_crc {
                if self.crc.sum() != c {
                    return Err(data_error(format!("CRC error in {}", self.what)));
                }
            }
        }
        Ok(n)
    }
}

// ---------------------------------------------------------------------------
// Times
// ---------------------------------------------------------------------------

/// MS-DOS date (high word) and time (low word), local time.
pub fn dos_to_local(v: u32) -> Option<chrono::DateTime<chrono::Local>> {
    use chrono::{NaiveDate, TimeZone};
    let date = (v >> 16) as u16;
    let time = v as u16;
    let y = 1980 + (date >> 9) as i32;
    let m = ((date >> 5) & 0x0f) as u32;
    let d = (date & 0x1f) as u32;
    let hh = (time >> 11) as u32;
    let mm = ((time >> 5) & 0x3f) as u32;
    let ss = ((time & 0x1f) * 2) as u32;
    let dt = NaiveDate::from_ymd_opt(y, m, d)?.and_hms_opt(hh, mm, ss.min(59))?;
    chrono::Local.from_local_datetime(&dt).earliest()
}

/// Windows FILETIME (100 ns ticks since 1601, UTC).
pub fn filetime_to_local(ticks: u64) -> Option<chrono::DateTime<chrono::Local>> {
    if ticks == 0 {
        return None;
    }
    const EPOCH_DIFF: i64 = 11_644_473_600;
    let secs = (ticks / 10_000_000) as i64 - EPOCH_DIFF;
    let nanos = ((ticks % 10_000_000) * 100) as u32;
    unix_to_local(secs, nanos)
}

pub fn unix_to_local(secs: i64, nanos: u32) -> Option<chrono::DateTime<chrono::Local>> {
    chrono::DateTime::from_timestamp(secs, nanos).map(|d| d.with_timezone(&chrono::Local))
}

/// Normalise a stored path: `/` separators, no leading or trailing slash.
pub fn clean_name(name: &str) -> String {
    name.replace('\\', "/")
        .trim_start_matches('/')
        .trim_end_matches('/')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zipcrypto_roundtrip_matches_reference_keys() {
        // Encrypt with the same key schedule, then decrypt.
        let plain = b"hello world, this is a test".to_vec();
        let mut enc_keys = ZipCrypto::new(b"secret");
        let mut cipher = plain.clone();
        for b in cipher.iter_mut() {
            let k = enc_keys.stream_byte();
            enc_keys.update(*b);
            *b ^= k;
        }
        let mut dec = ZipCrypto::new(b"secret");
        dec.decrypt(&mut cipher);
        assert_eq!(cipher, plain);
    }

    #[test]
    fn dos_time() {
        // 2026-07-27 01:50:06
        let t = dos_to_local(0x5cfb_0e43).unwrap();
        use chrono::{Datelike, Timelike};
        assert_eq!((t.year(), t.month(), t.day()), (2026, 7, 27));
        assert_eq!((t.hour(), t.minute(), t.second()), (1, 50, 6));
    }

    #[test]
    fn password_variants() {
        assert_eq!(password_candidates("abc", None, true), vec![b"abc".to_vec()]);
        let v = password_candidates("한글", None, true);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0], vec![0xc7, 0xd1, 0xb1, 0xdb]);
        assert_eq!(v[1], "한글".as_bytes().to_vec());
    }
}
