//! LZH / LHA writing.
//!
//! Archives use level-2 headers (the format written by LHa for UNIX, lhasa
//! and UNLHA32) with the `-lh5-` (8 KB window) or `-lh7-` (64 KB window)
//! methods, or `-lh0-` (stored) when compression does not pay off.
//!
//! The compressor follows the public-domain ar002 / LHa design by Haruhiko
//! Okumura: an LZSS parse (hash chains with optional lazy matching) feeding
//! static-Huffman blocks. Each block carries its own code-length tables for
//! the char/length alphabet (NC = 510), the position alphabet (NP) and the
//! pre-tree (NT) that codes the char/length lengths.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

use super::{CreatePlan, InputFile, Job, Result, Stats};
use crate::SzError;

// ---------------------------------------------------------------------------
// Constants of the -lh5- / -lh7- bit stream
// ---------------------------------------------------------------------------

/// Longest match.
const MAXMATCH: usize = 256;
/// Shortest match.
const THRESHOLD: usize = 3;
/// Char/length alphabet: 256 literals plus the match lengths 3..=256.
const NC: usize = 255 + MAXMATCH + 2 - THRESHOLD;
/// Bits for the number of char/length code lengths.
const CBIT: u32 = 9;
/// Pre-tree alphabet: three zero-run codes plus the lengths 1..=16.
const NT: usize = 19;
/// Bits for the number of pre-tree code lengths.
const TBIT: u32 = 5;
/// Longest Huffman code the decoders accept.
const MAX_CODE_LEN: usize = 16;
/// Codes per block (the block header stores the count in 16 bits).
const BLOCK_CODES: usize = 0x8000;
/// A 3-byte match further away than this costs more than three literals.
const TOO_FAR: usize = 4096;

/// Bytes read from the source at a time.
const CHUNK: usize = 128 * 1024;
/// Data kept in front of the current position (a match plus hash bytes).
const LOOKAHEAD: usize = MAXMATCH + 4;

/// LZH compression methods this writer produces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Method {
    Lh0,
    Lh5,
    Lh7,
}

impl Method {
    fn id(self) -> &'static [u8; 5] {
        match self {
            Method::Lh0 => b"-lh0-",
            Method::Lh5 => b"-lh5-",
            Method::Lh7 => b"-lh7-",
        }
    }

    /// log2 of the sliding window.
    fn dict_bits(self) -> u32 {
        match self {
            Method::Lh0 => 0,
            Method::Lh5 => 13,
            Method::Lh7 => 16,
        }
    }
}

/// Match finder effort for one compression level.
#[derive(Clone, Copy, Debug)]
struct Effort {
    max_chain: usize,
    nice: usize,
    lazy: bool,
}

/// Map the 0..=9 level to a method and a match finder effort.
fn level_params(level: u8) -> (Method, Effort) {
    let e = |max_chain, nice, lazy| Effort { max_chain, nice, lazy };
    match level {
        0 => (Method::Lh0, e(0, 0, false)),
        1 => (Method::Lh5, e(4, 16, false)),
        2 => (Method::Lh5, e(8, 32, false)),
        3 => (Method::Lh5, e(16, 64, false)),
        4 => (Method::Lh5, e(32, 64, true)),
        5 => (Method::Lh5, e(64, 128, true)),
        6 => (Method::Lh5, e(256, 256, true)),
        7 => (Method::Lh7, e(256, 256, true)),
        8 => (Method::Lh7, e(1024, 256, true)),
        _ => (Method::Lh7, e(4096, 256, true)),
    }
}

// ---------------------------------------------------------------------------
// CRC-16 (the "ARC" polynomial, as used by LHa for file and header checks)
// ---------------------------------------------------------------------------

const fn crc16_table() -> [u16; 256] {
    let mut t = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u16;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xA001 } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

static CRC16: [u16; 256] = crc16_table();

pub fn crc16_update(mut crc: u16, data: &[u8]) -> u16 {
    for &b in data {
        crc = CRC16[((crc ^ b as u16) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc
}

// ---------------------------------------------------------------------------
// Bit output (MSB first)
// ---------------------------------------------------------------------------

struct BitWriter<W: Write> {
    out: W,
    acc: u64,
    nbits: u32,
    buf: Vec<u8>,
    written: u64,
}

impl<W: Write> BitWriter<W> {
    fn new(out: W) -> Self {
        Self { out, acc: 0, nbits: 0, buf: Vec::with_capacity(64 * 1024), written: 0 }
    }

    /// Append the low `n` bits of `v` (n <= 32).
    #[inline]
    fn put(&mut self, n: u32, v: u32) {
        if n == 0 {
            return;
        }
        self.acc = (self.acc << n) | (v as u64 & ((1u64 << n) - 1));
        self.nbits += n;
        while self.nbits >= 8 {
            self.nbits -= 8;
            self.buf.push((self.acc >> self.nbits) as u8);
        }
    }

    fn drain(&mut self) -> io::Result<()> {
        if !self.buf.is_empty() {
            self.out.write_all(&self.buf)?;
            self.written += self.buf.len() as u64;
            self.buf.clear();
        }
        Ok(())
    }

    /// Bytes produced so far, including the ones still buffered.
    fn len(&self) -> u64 {
        self.written + self.buf.len() as u64
    }

    fn finish(mut self) -> io::Result<u64> {
        if self.nbits > 0 {
            let pad = 8 - self.nbits;
            self.put(pad, 0);
        }
        self.drain()?;
        Ok(self.written)
    }
}

// ---------------------------------------------------------------------------
// Huffman tables
// ---------------------------------------------------------------------------

/// The shape of a code table for one alphabet.
enum Tree {
    /// Two or more symbols, with their code lengths.
    Codes(Vec<u8>),
    /// Zero or one symbol: it is coded with zero bits.
    Single(usize),
}

/// Length-limited Huffman code lengths for `freq`.
fn build_tree(freq: &[u32], limit: usize) -> Tree {
    let syms: Vec<usize> = (0..freq.len()).filter(|&i| freq[i] > 0).collect();
    match syms.len() {
        0 => return Tree::Single(0),
        1 => return Tree::Single(syms[0]),
        _ => {}
    }
    let m = syms.len();
    // Plain Huffman: nodes 0..m are leaves; internal nodes follow.
    let mut parent = vec![0usize; 2 * m - 1];
    let mut heap: BinaryHeap<Reverse<(u64, usize)>> =
        syms.iter().enumerate().map(|(k, &s)| Reverse((freq[s] as u64, k))).collect();
    let mut next = m;
    while heap.len() > 1 {
        let Reverse((fa, a)) = heap.pop().unwrap();
        let Reverse((fb, b)) = heap.pop().unwrap();
        parent[a] = next;
        parent[b] = next;
        heap.push(Reverse((fa + fb, next)));
        next += 1;
    }
    let root = next - 1;
    // Children always have smaller indices than their parent.
    let mut depth = vec![0usize; next];
    for node in (0..root).rev() {
        depth[node] = depth[parent[node]] + 1;
    }

    // Count leaves per length, clamping to the limit, then restore the Kraft
    // equality (the classic ar002 / zlib adjustment).
    let mut count = vec![0u32; limit + 1];
    for &d in &depth[..m] {
        count[d.min(limit)] += 1;
    }
    let mut kraft: u64 = (1..=limit).map(|i| (count[i] as u64) << (limit - i)).sum();
    while kraft > 1u64 << limit {
        count[limit] -= 1;
        let mut i = limit - 1;
        while count[i] == 0 {
            i -= 1;
        }
        count[i] -= 1;
        count[i + 1] += 2;
        kraft -= 1;
    }

    // Longest codes go to the rarest symbols.
    let mut order = syms;
    order.sort_by_key(|&s| (freq[s], Reverse(s)));
    let mut lens = vec![0u8; freq.len()];
    let mut it = order.into_iter();
    for len in (1..=limit).rev() {
        for _ in 0..count[len] {
            lens[it.next().unwrap()] = len as u8;
        }
    }
    Tree::Codes(lens)
}

/// Canonical codes, shortest first and in symbol order within a length.
fn make_codes(lens: &[u8]) -> Vec<u16> {
    let mut count = [0u32; MAX_CODE_LEN + 1];
    for &l in lens {
        if l > 0 {
            count[l as usize] += 1;
        }
    }
    let mut start = [0u32; MAX_CODE_LEN + 2];
    for i in 1..=MAX_CODE_LEN {
        start[i + 1] = (start[i] + count[i]) << 1;
    }
    lens.iter()
        .map(|&l| {
            if l == 0 {
                0
            } else {
                let c = start[l as usize];
                start[l as usize] += 1;
                c as u16
            }
        })
        .collect()
}

/// Number of significant bits in `p` (0 for 0).
#[inline]
fn bit_len(p: u32) -> usize {
    (32 - p.leading_zeros()) as usize
}

// ---------------------------------------------------------------------------
// Static-Huffman block encoder
// ---------------------------------------------------------------------------

struct BlockEncoder<W: Write> {
    bw: BitWriter<W>,
    np: usize,
    pbit: u32,
    /// Buffered codes: char/length code in the low 9 bits, position above.
    items: Vec<u32>,
    c_freq: Vec<u32>,
    p_freq: Vec<u32>,
}

impl<W: Write> BlockEncoder<W> {
    fn new(out: W, dict_bits: u32) -> Self {
        let np = dict_bits as usize + 1;
        Self {
            bw: BitWriter::new(out),
            np,
            pbit: if np > 16 { 5 } else { 4 },
            items: Vec::with_capacity(BLOCK_CODES),
            c_freq: vec![0; NC],
            p_freq: vec![0; np],
        }
    }

    #[inline]
    fn literal(&mut self, b: u8) -> io::Result<()> {
        self.c_freq[b as usize] += 1;
        self.items.push(b as u32);
        self.maybe_flush()
    }

    /// A match of `len` bytes starting `dist` bytes back.
    #[inline]
    fn matched(&mut self, len: usize, dist: usize) -> io::Result<()> {
        let c = 256 + len - THRESHOLD;
        let p = (dist - 1) as u32;
        self.c_freq[c] += 1;
        self.p_freq[bit_len(p)] += 1;
        self.items.push(c as u32 | (p << 9));
        self.maybe_flush()
    }

    #[inline]
    fn maybe_flush(&mut self) -> io::Result<()> {
        if self.items.len() >= BLOCK_CODES {
            self.send_block()?;
        }
        Ok(())
    }

    /// Write a code-length table of the pre-tree or the position tree.
    fn write_pt_len(&mut self, lens: &[u8], nbit: u32, special: Option<usize>) {
        let mut n = lens.len();
        while n > 0 && lens[n - 1] == 0 {
            n -= 1;
        }
        self.bw.put(nbit, n as u32);
        let mut i = 0;
        while i < n {
            let k = lens[i] as u32;
            i += 1;
            if k <= 6 {
                self.bw.put(3, k);
            } else {
                // 7 is "111", every further step adds a 1, then a 0 ends it.
                self.bw.put(k - 3, (1 << (k - 3)) - 2);
            }
            if Some(i) == special {
                while i < 6 && lens[i] == 0 {
                    i += 1;
                }
                self.bw.put(2, (i - 3) as u32);
            }
        }
    }

    /// Pre-tree frequencies for coding the char/length code lengths.
    fn count_t_freq(c_len: &[u8]) -> Vec<u32> {
        let mut t_freq = vec![0u32; NT];
        let mut n = NC;
        while n > 0 && c_len[n - 1] == 0 {
            n -= 1;
        }
        let mut i = 0;
        while i < n {
            let k = c_len[i] as usize;
            i += 1;
            if k == 0 {
                let mut count = 1;
                while i < n && c_len[i] == 0 {
                    i += 1;
                    count += 1;
                }
                if count <= 2 {
                    t_freq[0] += count;
                } else if count <= 18 {
                    t_freq[1] += 1;
                } else if count == 19 {
                    t_freq[0] += 1;
                    t_freq[1] += 1;
                } else {
                    t_freq[2] += 1;
                }
            } else {
                t_freq[k + 2] += 1;
            }
        }
        t_freq
    }

    fn write_c_len(&mut self, c_len: &[u8], t_len: &[u8], t_code: &[u16]) {
        let mut n = NC;
        while n > 0 && c_len[n - 1] == 0 {
            n -= 1;
        }
        self.bw.put(CBIT, n as u32);
        let t = |s: usize| (t_len[s] as u32, t_code[s] as u32);
        let mut i = 0;
        while i < n {
            let k = c_len[i] as usize;
            i += 1;
            if k == 0 {
                let mut count = 1u32;
                while i < n && c_len[i] == 0 {
                    i += 1;
                    count += 1;
                }
                if count <= 2 {
                    for _ in 0..count {
                        let (l, c) = t(0);
                        self.bw.put(l, c);
                    }
                } else if count <= 18 {
                    let (l, c) = t(1);
                    self.bw.put(l, c);
                    self.bw.put(4, count - 3);
                } else if count == 19 {
                    let (l, c) = t(0);
                    self.bw.put(l, c);
                    let (l, c) = t(1);
                    self.bw.put(l, c);
                    self.bw.put(4, 15);
                } else {
                    let (l, c) = t(2);
                    self.bw.put(l, c);
                    self.bw.put(CBIT, count - 20);
                }
            } else {
                let (l, c) = t(k + 2);
                self.bw.put(l, c);
            }
        }
    }

    fn send_block(&mut self) -> io::Result<()> {
        if self.items.is_empty() {
            return Ok(());
        }
        self.bw.put(16, self.items.len() as u32);

        let c_len = match build_tree(&self.c_freq, MAX_CODE_LEN) {
            Tree::Codes(c_len) => {
                let t_freq = Self::count_t_freq(&c_len);
                let t_len = match build_tree(&t_freq, MAX_CODE_LEN) {
                    Tree::Codes(t_len) => {
                        self.write_pt_len(&t_len, TBIT, Some(3));
                        t_len
                    }
                    Tree::Single(root) => {
                        self.bw.put(TBIT, 0);
                        self.bw.put(TBIT, root as u32);
                        vec![0u8; NT]
                    }
                };
                let t_code = make_codes(&t_len);
                self.write_c_len(&c_len, &t_len, &t_code);
                c_len
            }
            Tree::Single(root) => {
                self.bw.put(TBIT, 0);
                self.bw.put(TBIT, 0);
                self.bw.put(CBIT, 0);
                self.bw.put(CBIT, root as u32);
                vec![0u8; NC]
            }
        };
        let c_code = make_codes(&c_len);

        let p_len = match build_tree(&self.p_freq, MAX_CODE_LEN) {
            Tree::Codes(p_len) => {
                let pbit = self.pbit;
                self.write_pt_len(&p_len, pbit, None);
                p_len
            }
            Tree::Single(root) => {
                self.bw.put(self.pbit, 0);
                self.bw.put(self.pbit, root as u32);
                vec![0u8; self.np]
            }
        };
        let p_code = make_codes(&p_len);

        for k in 0..self.items.len() {
            let item = self.items[k];
            let c = (item & 0x1FF) as usize;
            self.bw.put(c_len[c] as u32, c_code[c] as u32);
            if c >= 256 {
                let p = item >> 9;
                let pc = bit_len(p);
                self.bw.put(p_len[pc] as u32, p_code[pc] as u32);
                if pc > 1 {
                    self.bw.put(pc as u32 - 1, p);
                }
            }
        }
        self.items.clear();
        self.c_freq.iter_mut().for_each(|f| *f = 0);
        self.p_freq.iter_mut().for_each(|f| *f = 0);
        self.bw.drain()
    }

    fn finish(mut self) -> io::Result<u64> {
        self.send_block()?;
        self.bw.finish()
    }
}

// ---------------------------------------------------------------------------
// LZSS parse
// ---------------------------------------------------------------------------

struct Lz<'a, R: Read> {
    src: R,
    on_read: &'a mut dyn FnMut(&[u8]) -> Result<()>,
    eof: bool,
    /// Window bytes; `buf[0]` sits at absolute position `base`.
    buf: Vec<u8>,
    base: u64,
    wsize: usize,
    max_dist: usize,
    hash_bits: u32,
    /// Most recent position + 1 for every hash (0 = none).
    head: Vec<u64>,
    /// Previous position + 1 with the same hash, indexed by position mod window.
    prev: Vec<u64>,
    effort: Effort,
}

impl<R: Read> Lz<'_, R> {
    /// Keep at least LOOKAHEAD bytes ahead of `pos`, unless the input ended.
    fn fill(&mut self, pos: u64) -> Result<()> {
        while !self.eof && self.base + (self.buf.len() as u64) < pos + LOOKAHEAD as u64 {
            let rel = (pos - self.base) as usize;
            let keep = self.wsize + 16;
            if rel > keep + CHUNK {
                let drop = rel - keep;
                self.buf.drain(..drop);
                self.base += drop as u64;
            }
            let old = self.buf.len();
            self.buf.resize(old + CHUNK, 0);
            let n = loop {
                match self.src.read(&mut self.buf[old..]) {
                    Ok(n) => break n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        self.buf.truncate(old);
                        return Err(e.into());
                    }
                }
            };
            self.buf.truncate(old + n);
            if n == 0 {
                self.eof = true;
            } else {
                (self.on_read)(&self.buf[old..])?;
            }
        }
        Ok(())
    }

    #[inline]
    fn hash(&self, i: usize) -> usize {
        let b = &self.buf[i..i + 3];
        let v = b[0] as u32 | (b[1] as u32) << 8 | (b[2] as u32) << 16;
        (v.wrapping_mul(0x9E37_79B1) >> (32 - self.hash_bits)) as usize
    }

    #[inline]
    fn insert(&mut self, p: u64) {
        let i = (p - self.base) as usize;
        if i + 3 > self.buf.len() {
            return;
        }
        let h = self.hash(i);
        self.prev[p as usize & (self.wsize - 1)] = self.head[h];
        self.head[h] = p + 1;
    }

    /// Insert `p` and return its longest earlier match as (length, distance).
    fn insert_and_find(&mut self, p: u64) -> (usize, usize) {
        let i = (p - self.base) as usize;
        let avail = (self.buf.len() - i).min(MAXMATCH);
        if avail < THRESHOLD {
            return (0, 0);
        }
        let h = self.hash(i);
        let mut cand = self.head[h];
        self.prev[p as usize & (self.wsize - 1)] = cand;
        self.head[h] = p + 1;

        let nice = self.effort.nice.min(avail);
        let mut best_len = THRESHOLD - 1;
        let mut best_dist = 0;
        let mut chain = self.effort.max_chain;
        let cur = &self.buf[i..i + avail];
        while cand != 0 && chain > 0 {
            let c = cand - 1;
            let dist = (p - c) as usize;
            if dist > self.max_dist {
                break;
            }
            let ci = (c - self.base) as usize;
            let old = &self.buf[ci..ci + avail];
            if old[best_len] == cur[best_len] && old[0] == cur[0] {
                let len = common_prefix(old, cur);
                if len > best_len {
                    best_len = len;
                    best_dist = dist;
                    if len >= nice {
                        break;
                    }
                }
            }
            let next = self.prev[c as usize & (self.wsize - 1)];
            if next >= cand {
                break;
            }
            cand = next;
            chain -= 1;
        }
        if best_len < THRESHOLD || (best_len == THRESHOLD && best_dist > TOO_FAR) {
            (0, 0)
        } else {
            (best_len, best_dist)
        }
    }

    #[inline]
    fn byte(&self, p: u64) -> u8 {
        self.buf[(p - self.base) as usize]
    }

    fn end(&self) -> u64 {
        self.base + self.buf.len() as u64
    }
}

#[inline]
fn common_prefix(a: &[u8], b: &[u8]) -> usize {
    let n = a.len().min(b.len());
    let mut i = 0;
    while i + 8 <= n {
        let x = u64::from_le_bytes(a[i..i + 8].try_into().unwrap())
            ^ u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
        if x != 0 {
            return i + (x.trailing_zeros() / 8) as usize;
        }
        i += 8;
    }
    while i < n && a[i] == b[i] {
        i += 1;
    }
    i
}

/// Compress `src` into `out` with `method` (-lh5- or -lh7-).
///
/// `on_read` sees every chunk read from `src` (for CRC and progress) and
/// may abort the run. Returns the packed size, or `None` as soon as the
/// output grows beyond `limit` bytes (the caller then stores the file).
fn compress<R: Read, W: Write>(
    src: R,
    out: W,
    method: Method,
    effort: Effort,
    limit: u64,
    on_read: &mut dyn FnMut(&[u8]) -> Result<()>,
) -> Result<Option<u64>> {
    let dict_bits = method.dict_bits();
    let wsize = 1usize << dict_bits;
    let hash_bits = if dict_bits >= 16 { 16 } else { 15 };
    let mut lz = Lz {
        src,
        on_read,
        eof: false,
        buf: Vec::with_capacity(wsize + 2 * CHUNK + LOOKAHEAD),
        base: 0,
        wsize,
        max_dist: wsize - 1,
        hash_bits,
        head: vec![0; 1 << hash_bits],
        prev: vec![0; wsize],
        effort,
    };
    let mut enc = BlockEncoder::new(out, dict_bits);
    let mut pos: u64 = 0;
    // Lazy evaluation state: a match found at `pos - 1`, not yet emitted.
    let mut pending = false;
    let (mut prev_len, mut prev_dist) = (0usize, 0usize);

    loop {
        if enc.bw.len() > limit {
            return Ok(None);
        }
        lz.fill(pos)?;
        if pos >= lz.end() {
            break;
        }
        let (len, dist) = lz.insert_and_find(pos);
        if !effort.lazy {
            if len >= THRESHOLD {
                enc.matched(len, dist)?;
                for q in pos + 1..pos + len as u64 {
                    lz.insert(q);
                }
                pos += len as u64;
            } else {
                enc.literal(lz.byte(pos))?;
                pos += 1;
            }
            continue;
        }
        if pending && prev_len >= THRESHOLD && len <= prev_len {
            enc.matched(prev_len, prev_dist)?;
            let stop = pos - 1 + prev_len as u64;
            for q in pos + 1..stop {
                lz.insert(q);
            }
            pos = stop;
            pending = false;
        } else if pending {
            enc.literal(lz.byte(pos - 1))?;
            (prev_len, prev_dist) = (len, dist);
            pos += 1;
        } else if len >= effort.nice {
            // Long enough: take it without looking one byte further.
            enc.matched(len, dist)?;
            for q in pos + 1..pos + len as u64 {
                lz.insert(q);
            }
            pos += len as u64;
        } else {
            pending = true;
            (prev_len, prev_dist) = (len, dist);
            pos += 1;
        }
    }
    if pending {
        enc.literal(lz.byte(pos - 1))?;
    }
    let packed = enc.finish()?;
    Ok(if packed > limit { None } else { Some(packed) })
}

// ---------------------------------------------------------------------------
// Level-2 headers
// ---------------------------------------------------------------------------

const EXT_COMMON: u8 = 0x00;
const EXT_FILENAME: u8 = 0x01;
const EXT_PATH: u8 = 0x02;
const EXT_WINDOWS_TIME: u8 = 0x41;
const EXT_FILE_SIZES: u8 = 0x42;
const EXT_CODEPAGE: u8 = 0x46;
const EXT_UNIX_PERM: u8 = 0x50;
/// OS id of LHa for UNIX: '/'-style paths, Unix permissions.
const OS_UNIX: u8 = b'U';
/// Windows code page id for UTF-8, as written in the 0x46 header.
const CP_UTF8: u32 = 65001;
/// Seconds between 1601-01-01 and 1970-01-01.
const FILETIME_EPOCH: i64 = 11_644_473_600;

struct HeaderSpec<'a> {
    method: &'a [u8; 5],
    packed: u64,
    original: u64,
    mtime: i64,
    crc: u16,
    is_dir: bool,
    /// Directory part with 0xFF separators and a trailing 0xFF, or empty.
    dir: &'a [u8],
    file: &'a [u8],
    /// Add the 0x42 header with 64-bit sizes.
    large: bool,
}

/// Split "a/b/c" into (b"a\xFFb\xFF", b"c"); a folder keeps its whole path
/// in the directory part, as LHa does.
fn split_name(name: &str, is_dir: bool) -> (Vec<u8>, Vec<u8>) {
    let parts: Vec<&str> = name.split('/').filter(|s| !s.is_empty()).collect();
    let (dirs, file) = if is_dir || parts.is_empty() {
        (&parts[..], "")
    } else {
        (&parts[..parts.len() - 1], parts[parts.len() - 1])
    };
    let mut dir = Vec::new();
    for d in dirs {
        dir.extend_from_slice(d.as_bytes());
        dir.push(0xFF);
    }
    (dir, file.as_bytes().to_vec())
}

fn build_header(h: &HeaderSpec) -> Result<Vec<u8>> {
    let mtime = h.mtime.clamp(0, u32::MAX as i64);
    let mut out = Vec::with_capacity(128 + h.dir.len() + h.file.len());
    out.extend_from_slice(&[0, 0]); // total header size, set below
    out.extend_from_slice(h.method);
    out.extend_from_slice(&(h.packed as u32).to_le_bytes());
    out.extend_from_slice(&(h.original as u32).to_le_bytes());
    out.extend_from_slice(&(mtime as u32).to_le_bytes());
    out.push(if h.is_dir { 0x10 } else { 0x20 }); // MS-DOS attribute
    out.push(2); // header level
    out.extend_from_slice(&h.crc.to_le_bytes());
    out.push(OS_UNIX);

    let filetime = ((h.mtime + FILETIME_EPOCH).max(0) as u64).saturating_mul(10_000_000);
    let mode: u16 = if h.is_dir { 0o040755 } else { 0o100644 };
    let mut exts: Vec<Vec<u8>> = Vec::new();
    exts.push(vec![EXT_COMMON, 0, 0]);
    exts.push([&[EXT_FILENAME][..], h.file].concat());
    if !h.dir.is_empty() {
        exts.push([&[EXT_PATH][..], h.dir].concat());
    }
    exts.push([&[EXT_CODEPAGE][..], &CP_UTF8.to_le_bytes()].concat());
    let mut times = vec![EXT_WINDOWS_TIME];
    for _ in 0..3 {
        // creation, last write, last access
        times.extend_from_slice(&filetime.to_le_bytes());
    }
    exts.push(times);
    exts.push([&[EXT_UNIX_PERM][..], &mode.to_le_bytes()].concat());
    if h.large {
        exts.push(
            [&[EXT_FILE_SIZES][..], &h.packed.to_le_bytes(), &h.original.to_le_bytes()].concat(),
        );
    }

    let mut crc_at = 0;
    for e in &exts {
        let size = e.len() + 2;
        if size > 0xFFFF {
            return Err(SzError::Format("Name too long for an LZH header".into()));
        }
        out.extend_from_slice(&(size as u16).to_le_bytes());
        if e[0] == EXT_COMMON {
            crc_at = out.len() + 1;
        }
        out.extend_from_slice(e);
    }
    out.extend_from_slice(&[0, 0]); // no further extended header
    // A level-2 header whose size ends in a zero byte would read as the
    // end-of-archive marker by level-0/1 aware readers: pad it.
    if out.len() & 0xFF == 0 {
        out.push(0);
    }
    if out.len() > 0xFFFF {
        return Err(SzError::Format("Name too long for an LZH header".into()));
    }
    let total = out.len() as u16;
    out[0..2].copy_from_slice(&total.to_le_bytes());
    let crc = crc16_update(0, &out);
    out[crc_at..crc_at + 2].copy_from_slice(&crc.to_le_bytes());
    Ok(out)
}

// ---------------------------------------------------------------------------
// Archive writer
// ---------------------------------------------------------------------------

type Out = BufWriter<File>;

/// Copy `src` to `out` unchanged; returns (bytes, crc).
fn store<R: Read>(mut src: R, out: &mut Out, on_read: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<(u64, u16)> {
    let mut buf = vec![0u8; CHUNK];
    let mut crc = 0u16;
    let mut n_total = 0u64;
    loop {
        let n = match src.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        on_read(&buf[..n])?;
        crc = crc16_update(crc, &buf[..n]);
        out.write_all(&buf[..n])?;
        n_total += n as u64;
    }
    Ok((n_total, crc))
}

fn open_source(input: &InputFile) -> Result<File> {
    File::open(&input.source)
        .map_err(|e| SzError::Format(format!("Cannot read {}: {e}", input.source.display())))
}

/// Write one regular file: header placeholder, data, then the final header.
fn write_file(out: &mut Out, input: &InputFile, method: Method, effort: Effort, job: &Job) -> Result<u64> {
    let (dir, file) = split_name(&input.name, false);
    let large = input.size > u32::MAX as u64;
    let mut spec = HeaderSpec {
        method: method.id(),
        packed: 0,
        original: 0,
        mtime: input.modified.unwrap_or(0),
        crc: 0,
        is_dir: false,
        dir: &dir,
        file: &file,
        large,
    };
    let header_at = out.stream_position()?;
    let header_len = build_header(&spec)?.len() as u64;
    out.write_all(&vec![0u8; header_len as usize])?;
    let data_at = header_at + header_len;

    // Progress counts source bytes once, even if the file is read twice.
    let mut reported = 0u64;
    let mut seen = 0u64;

    let mut result = None;
    if method != Method::Lh0 && input.size > 0 {
        let mut crc = 0u16;
        let mut original = 0u64;
        let mut on_read = |chunk: &[u8]| -> Result<()> {
            job.check()?;
            crc = crc16_update(crc, chunk);
            original += chunk.len() as u64;
            job.add_bytes(chunk.len() as u64);
            Ok(())
        };
        let src = open_source(input)?;
        // Anything not smaller than the input is stored instead.
        let limit = input.size.saturating_sub(1);
        let packed = compress(src, &mut *out, method, effort, limit, &mut on_read)?;
        reported = original;
        if let Some(packed) = packed {
            if packed < original {
                result = Some((method, packed, original, crc));
            }
        }
    }
    let (method, packed, original, crc) = match result {
        Some(r) => r,
        None => {
            out.seek(SeekFrom::Start(data_at))?;
            let mut on_read = |chunk: &[u8]| -> Result<()> {
                job.check()?;
                let before = seen;
                seen += chunk.len() as u64;
                if seen > reported {
                    job.add_bytes(seen - before.max(reported));
                }
                Ok(())
            };
            let (n, crc) = store(open_source(input)?, out, &mut on_read)?;
            (Method::Lh0, n, n, crc)
        }
    };
    if !large && original > u32::MAX as u64 {
        return Err(SzError::Format(format!(
            "{} grew past 4 GiB while it was being archived",
            input.name
        )));
    }
    let end = data_at + packed;
    spec.method = method.id();
    spec.packed = packed;
    spec.original = original;
    spec.crc = crc;
    let header = build_header(&spec)?;
    debug_assert_eq!(header.len() as u64, header_len);
    out.seek(SeekFrom::Start(header_at))?;
    out.write_all(&header)?;
    out.seek(SeekFrom::Start(end))?;
    Ok(original)
}

fn write_dir(out: &mut Out, input: &InputFile) -> Result<()> {
    let (dir, file) = split_name(&input.name, true);
    let header = build_header(&HeaderSpec {
        method: b"-lhd-",
        packed: 0,
        original: 0,
        mtime: input.modified.unwrap_or(0),
        crc: 0,
        is_dir: true,
        dir: &dir,
        file: &file,
        large: false,
    })?;
    out.write_all(&header)?;
    Ok(())
}

pub fn create(plan: &CreatePlan, inputs: &[InputFile], tmp: &Path, job: &Job) -> Result<Stats> {
    let (method, effort) = level_params(plan.level.min(9));
    let mut out: Out = BufWriter::with_capacity(256 * 1024, File::create(tmp)?);
    let mut stats = Stats::default();
    for input in inputs {
        job.check()?;
        job.file_started(&input.name, input.size);
        if input.link_target.is_some() {
            // LHa's symlink entries do not survive on Windows; leave them out.
            stats.skipped += 1;
            stats.warnings.push(format!("{}: symbolic link skipped", input.name));
            job.file_done();
            continue;
        }
        if input.is_dir {
            write_dir(&mut out, input)?;
        } else {
            stats.bytes += write_file(&mut out, input, method, effort, job)?;
        }
        stats.files += 1;
        job.file_done();
    }
    out.write_all(&[0])?; // end of archive
    let end = out.stream_position()?;
    let file = out.into_inner().map_err(|e| SzError::Io(e.into_error()))?;
    // A stored fallback can leave compressed bytes past the real end.
    file.set_len(end)?;
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc16_check_value() {
        assert_eq!(crc16_update(0, b"123456789"), 0xBB3D);
    }

    #[test]
    fn lengths_respect_limit_and_kraft() {
        // Fibonacci frequencies force very deep plain Huffman trees.
        let mut freq = vec![0u32; 40];
        let (mut a, mut b) = (1u32, 1u32);
        for f in freq.iter_mut().take(30) {
            *f = a;
            (a, b) = (b, a.saturating_add(b));
        }
        let Tree::Codes(lens) = build_tree(&freq, 16) else { panic!() };
        assert!(lens.iter().all(|&l| l as usize <= 16));
        let kraft: u64 = lens.iter().filter(|&&l| l > 0).map(|&l| 1u64 << (16 - l)).sum();
        assert_eq!(kraft, 1 << 16);
    }

    #[test]
    fn header_is_self_consistent() {
        let (dir, file) = split_name("a/b/c.txt", false);
        assert_eq!(dir, b"a\xFFb\xFF");
        assert_eq!(file, b"c.txt");
        let h = build_header(&HeaderSpec {
            method: b"-lh5-",
            packed: 10,
            original: 20,
            mtime: 1_700_000_000,
            crc: 0x1234,
            is_dir: false,
            dir: &dir,
            file: &file,
            large: false,
        })
        .unwrap();
        assert_eq!(u16::from_le_bytes([h[0], h[1]]) as usize, h.len());
        assert_ne!(h[0], 0);
        assert_eq!(&h[2..7], b"-lh5-");
    }

    fn parse(h: &[u8]) -> delharc::header::LhaHeader {
        let mut rd = std::io::Cursor::new(h.to_vec());
        delharc::header::LhaHeader::read(&mut rd).unwrap().unwrap()
    }

    /// Every name length, so the size byte also hits the padded case.
    #[test]
    fn delharc_accepts_every_header_size() {
        for n in 1..600 {
            let name = "n".repeat(n);
            let h = build_header(&HeaderSpec {
                method: b"-lh5-",
                packed: 1,
                original: 2,
                mtime: 0,
                crc: 0,
                is_dir: false,
                dir: b"",
                file: name.as_bytes(),
                large: false,
            })
            .unwrap();
            let parsed = parse(&h);
            assert_eq!(parsed.parse_pathname_to_str(), name);
            assert_eq!(parsed.level, 2);
        }
    }

    #[test]
    fn large_sizes_use_the_0x42_header() {
        let size = 5u64 << 30;
        let h = build_header(&HeaderSpec {
            method: b"-lh5-",
            packed: size - 7,
            original: size,
            mtime: 1_700_000_000,
            crc: 0,
            is_dir: false,
            dir: b"",
            file: b"big.bin",
            large: true,
        })
        .unwrap();
        let parsed = parse(&h);
        assert_eq!(parsed.original_size, size);
        assert_eq!(parsed.compressed_size, size - 7);
    }

    #[test]
    fn folder_header_reads_as_folder() {
        let (dir, file) = split_name("a/b", true);
        let h = build_header(&HeaderSpec {
            method: b"-lhd-",
            packed: 0,
            original: 0,
            mtime: 1_700_000_000,
            crc: 0,
            is_dir: true,
            dir: &dir,
            file: &file,
            large: false,
        })
        .unwrap();
        let parsed = parse(&h);
        assert!(parsed.is_directory());
        assert_eq!(parsed.parse_pathname_to_str(), "a/b/");
        match parsed.parse_last_modified() {
            delharc::header::TimestampResult::Utc(t) => assert_eq!(t.timestamp(), 1_700_000_000),
            _ => panic!("no timestamp"),
        }
    }
}
