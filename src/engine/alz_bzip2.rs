//! A small bzip2 decoder that also reads ALZip's modified bzip2 stream.
//!
//! ALZ method 1 is bzip2 with the framing stripped down (see unalz's
//! `UnAlzBz2decompress.c`):
//!
//! * no `BZh?` stream header, the block size is always 900k;
//! * every block starts with the bytes `DLZ\x01` instead of the 48-bit
//!   `0x314159265359` magic, and there is no block CRC and no "randomised" bit;
//! * the stream ends with `DLZ\x02` instead of `0x177245385090` and has no
//!   combined CRC.
//!
//! The block body (origPtr, symbol map, Huffman tables, MTF/RLE2 data) is the
//! same as in standard bzip2. Block markers are read from the bit stream, so
//! they are not byte aligned. The standard framing is supported as well, which
//! lets the decoder be checked against the `bzip2` crate.

use std::io::{self, Read};

use super::alzegg::data_error;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Variant {
    Standard,
    Alz,
}

const BLOCK_MAGIC: u64 = 0x3141_5926_5359;
const EOS_MAGIC: u64 = 0x1772_4538_5090;
const ALZ_BLOCK: u32 = 0x444C_5A01; // "DLZ\x01"
const ALZ_EOS: u32 = 0x444C_5A02; // "DLZ\x02"

const MAX_GROUPS: usize = 6;
const MAX_ALPHA: usize = 258;
const MAX_CODE_LEN: usize = 20;
const GROUP_SIZE: usize = 50;

struct BitReader<R> {
    inner: R,
    buf: u64,
    nbits: u32,
}

impl<R: Read> BitReader<R> {
    fn new(inner: R) -> Self {
        Self { inner, buf: 0, nbits: 0 }
    }

    fn bits(&mut self, n: u32) -> io::Result<u32> {
        debug_assert!(n <= 32);
        while self.nbits < n {
            let mut b = [0u8; 1];
            loop {
                match self.inner.read(&mut b) {
                    Ok(0) => return Err(data_error("bzip2 data ends too early")),
                    Ok(_) => break,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                }
            }
            self.buf = (self.buf << 8) | b[0] as u64;
            self.nbits += 8;
        }
        self.nbits -= n;
        Ok(((self.buf >> self.nbits) & ((1u64 << n) - 1)) as u32)
    }

    fn bit(&mut self) -> io::Result<bool> {
        Ok(self.bits(1)? == 1)
    }
}

struct Table {
    limit: [i32; MAX_CODE_LEN + 2],
    base: [i32; MAX_CODE_LEN + 2],
    perm: [u16; MAX_ALPHA],
    min_len: u32,
}

impl Table {
    fn new(lens: &[u8]) -> Self {
        let min_len = *lens.iter().min().unwrap_or(&1) as u32;
        let max_len = *lens.iter().max().unwrap_or(&1) as u32;
        let mut perm = [0u16; MAX_ALPHA];
        let mut pp = 0;
        for l in min_len..=max_len {
            for (sym, &len) in lens.iter().enumerate() {
                if len as u32 == l {
                    perm[pp] = sym as u16;
                    pp += 1;
                }
            }
        }
        let mut base = [0i32; MAX_CODE_LEN + 2];
        for &len in lens {
            base[len as usize + 1] += 1;
        }
        for i in 1..base.len() {
            base[i] += base[i - 1];
        }
        let mut limit = [0i32; MAX_CODE_LEN + 2];
        let mut vec = 0i32;
        for i in min_len as usize..=max_len as usize {
            vec += base[i + 1] - base[i];
            limit[i] = vec - 1;
            vec <<= 1;
        }
        for i in min_len as usize + 1..=max_len as usize {
            base[i] = ((limit[i - 1] + 1) << 1) - base[i];
        }
        // Codes longer than max_len never match; decoding then runs past
        // the maximum length and fails.
        for l in limit.iter_mut().skip(max_len as usize + 1) {
            *l = -1;
        }
        Self {
            limit,
            base,
            perm,
            min_len,
        }
    }

    fn decode<R: Read>(&self, br: &mut BitReader<R>) -> io::Result<u16> {
        let mut n = self.min_len;
        let mut v = br.bits(n)? as i32;
        loop {
            if n as usize > MAX_CODE_LEN {
                return Err(data_error("bad bzip2 Huffman code"));
            }
            if v <= self.limit[n as usize] {
                break;
            }
            v = (v << 1) | br.bits(1)? as i32;
            n += 1;
        }
        let idx = v - self.base[n as usize];
        if !(0..MAX_ALPHA as i32).contains(&idx) {
            return Err(data_error("bad bzip2 Huffman code"));
        }
        Ok(self.perm[idx as usize])
    }
}

/// bzip2's own CRC (MSB first, polynomial 0x04C11DB7).
fn bz_crc_update(crc: u32, b: u8) -> u32 {
    let mut c = crc ^ ((b as u32) << 24);
    for _ in 0..8 {
        c = if c & 0x8000_0000 != 0 { (c << 1) ^ 0x04C1_1DB7 } else { c << 1 };
    }
    c
}

pub struct Decoder<R> {
    br: BitReader<R>,
    variant: Variant,
    block_max: usize,
    started: bool,
    finished: bool,
    combined_crc: u32,
    out: Vec<u8>,
    out_pos: usize,
    tt: Vec<u32>,
}

impl<R: Read> Decoder<R> {
    pub fn new(inner: R, variant: Variant) -> Self {
        Self {
            br: BitReader::new(inner),
            variant,
            block_max: 900_000,
            started: false,
            finished: false,
            combined_crc: 0,
            out: Vec::new(),
            out_pos: 0,
            tt: Vec::new(),
        }
    }

    /// Read the next block into `self.out`; returns false at end of stream.
    fn next_block(&mut self) -> io::Result<bool> {
        if !self.started {
            self.started = true;
            if self.variant == Variant::Standard {
                let b = self.br.bits(8)?;
                let z = self.br.bits(8)?;
                let h = self.br.bits(8)?;
                let lvl = self.br.bits(8)?;
                if b != b'B' as u32 || z != b'Z' as u32 || h != b'h' as u32 || !(0x31..=0x39).contains(&lvl) {
                    return Err(data_error("not a bzip2 stream"));
                }
                self.block_max = (lvl - 0x30) as usize * 100_000;
            }
        }
        let stored_crc;
        match self.variant {
            Variant::Standard => {
                let magic = ((self.br.bits(24)? as u64) << 24) | self.br.bits(24)? as u64;
                if magic == EOS_MAGIC {
                    let c = self.br.bits(32)?;
                    if c != self.combined_crc {
                        return Err(data_error("bzip2 stream CRC error"));
                    }
                    return Ok(false);
                }
                if magic != BLOCK_MAGIC {
                    return Err(data_error("bad bzip2 block header"));
                }
                stored_crc = Some(self.br.bits(32)?);
                if self.br.bit()? {
                    return Err(data_error("randomised bzip2 blocks are not supported"));
                }
            }
            Variant::Alz => {
                let magic = self.br.bits(32)?;
                if magic == ALZ_EOS {
                    return Ok(false);
                }
                if magic != ALZ_BLOCK {
                    return Err(data_error("bad ALZ bzip2 block header"));
                }
                stored_crc = None;
            }
        }
        let orig_ptr = self.br.bits(24)? as usize;

        // Symbol map.
        let used_groups = self.br.bits(16)?;
        let mut seq_to_unseq = Vec::with_capacity(256);
        for i in 0..16 {
            if used_groups & (0x8000 >> i) != 0 {
                let bits = self.br.bits(16)?;
                for j in 0..16 {
                    if bits & (0x8000 >> j) != 0 {
                        seq_to_unseq.push((i * 16 + j) as u8);
                    }
                }
            }
        }
        if seq_to_unseq.is_empty() {
            return Err(data_error("bzip2 block uses no symbols"));
        }
        let alpha = seq_to_unseq.len() + 2;

        // Selectors.
        let n_groups = self.br.bits(3)? as usize;
        if !(2..=MAX_GROUPS).contains(&n_groups) {
            return Err(data_error("bad bzip2 table count"));
        }
        let n_selectors = self.br.bits(15)? as usize;
        if n_selectors == 0 {
            return Err(data_error("bad bzip2 selector count"));
        }
        let mut mtf_groups: Vec<u8> = (0..n_groups as u8).collect();
        let mut selectors = Vec::with_capacity(n_selectors.min(18_002));
        for _ in 0..n_selectors {
            let mut j = 0usize;
            while self.br.bit()? {
                j += 1;
                if j >= n_groups {
                    return Err(data_error("bad bzip2 selector"));
                }
            }
            let v = mtf_groups[j];
            mtf_groups.copy_within(0..j, 1);
            mtf_groups[0] = v;
            // bzip2 1.0.8 ignores selectors past the useful maximum.
            if selectors.len() < 18_002 {
                selectors.push(v);
            }
        }

        // Code length tables.
        let mut tables = Vec::with_capacity(n_groups);
        for _ in 0..n_groups {
            let mut lens = vec![0u8; alpha];
            let mut curr = self.br.bits(5)? as i32;
            for l in lens.iter_mut() {
                loop {
                    if !(1..=MAX_CODE_LEN as i32).contains(&curr) {
                        return Err(data_error("bad bzip2 code length"));
                    }
                    if !self.br.bit()? {
                        break;
                    }
                    if self.br.bit()? {
                        curr -= 1;
                    } else {
                        curr += 1;
                    }
                }
                *l = curr as u8;
            }
            tables.push(Table::new(&lens));
        }

        // MTF / RLE2 decoding.
        let eob = (alpha - 1) as u16;
        let mut yy: [u8; 256] = [0; 256];
        for (i, y) in yy.iter_mut().enumerate() {
            *y = i as u8;
        }
        let mut counts = [0u32; 256];
        self.tt.clear();
        self.tt.reserve(self.block_max.min(1 << 20));
        let mut group_no = 0usize;
        let mut group_pos = 0usize;
        let mut cur_table = 0usize;
        let mut run: u32 = 0;
        let mut run_weight: u32 = 1;
        loop {
            if group_pos == 0 {
                if group_no >= selectors.len() {
                    return Err(data_error("bzip2 selectors exhausted"));
                }
                cur_table = selectors[group_no] as usize;
                group_no += 1;
                group_pos = GROUP_SIZE;
            }
            group_pos -= 1;
            let sym = tables[cur_table].decode(&mut self.br)?;
            if sym <= 1 {
                // RUNA / RUNB
                if run_weight > (1 << 21) {
                    return Err(data_error("bzip2 run too long"));
                }
                run += run_weight << sym;
                run_weight <<= 1;
                continue;
            }
            if run > 0 {
                let b = seq_to_unseq[yy[0] as usize];
                if self.tt.len() + run as usize > self.block_max {
                    return Err(data_error("bzip2 block too large"));
                }
                counts[b as usize] += run;
                self.tt.extend(std::iter::repeat(b as u32).take(run as usize));
                run = 0;
                run_weight = 1;
            }
            if sym == eob {
                break;
            }
            if self.tt.len() >= self.block_max {
                return Err(data_error("bzip2 block too large"));
            }
            let nn = (sym - 1) as usize;
            let v = yy[nn];
            yy.copy_within(0..nn, 1);
            yy[0] = v;
            let b = seq_to_unseq[v as usize];
            counts[b as usize] += 1;
            self.tt.push(b as u32);
        }
        let n = self.tt.len();
        if orig_ptr >= n.max(1) {
            return Err(data_error("bad bzip2 origin pointer"));
        }

        // Inverse BWT.
        let mut cftab = [0u32; 256];
        let mut sum = 0u32;
        for (c, &k) in cftab.iter_mut().zip(counts.iter()) {
            *c = sum;
            sum += k;
        }
        for i in 0..n {
            let b = (self.tt[i] & 0xff) as usize;
            let slot = cftab[b] as usize;
            self.tt[slot] |= (i as u32) << 8;
            cftab[b] += 1;
        }

        // Walk the vector and undo the initial run-length encoding.
        self.out.clear();
        self.out_pos = 0;
        let mut pos = self.tt[orig_ptr] >> 8;
        let mut last: i32 = -1;
        let mut same = 0;
        let mut crc = 0xffff_ffffu32;
        let mut i = 0;
        while i < n {
            let t = self.tt[pos as usize];
            let b = (t & 0xff) as u8;
            pos = t >> 8;
            i += 1;
            if same == 4 {
                for _ in 0..b {
                    self.out.push(last as u8);
                    crc = bz_crc_update(crc, last as u8);
                }
                same = 0;
                last = -1;
                continue;
            }
            if b as i32 == last {
                same += 1;
            } else {
                same = 1;
                last = b as i32;
            }
            self.out.push(b);
            crc = bz_crc_update(crc, b);
        }
        let crc = !crc;
        if let Some(stored) = stored_crc {
            if stored != crc {
                return Err(data_error("bzip2 block CRC error"));
            }
            self.combined_crc = self.combined_crc.rotate_left(1) ^ crc;
        }
        Ok(true)
    }
}

impl<R: Read> Read for Decoder<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        while self.out_pos >= self.out.len() {
            if self.finished {
                return Ok(0);
            }
            if !self.next_block()? {
                self.finished = true;
                self.out.clear();
                self.out_pos = 0;
                return Ok(0);
            }
        }
        let n = buf.len().min(self.out.len() - self.out_pos);
        buf[..n].copy_from_slice(&self.out[self.out_pos..self.out_pos + n]);
        self.out_pos += n;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn sample(len: usize) -> Vec<u8> {
        // Mix of runs, text and noise so every code path gets exercised.
        let mut v = Vec::with_capacity(len);
        let mut x: u32 = 12345;
        while v.len() < len {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            match (x >> 16) % 4 {
                0 => v.extend(std::iter::repeat((x >> 8) as u8).take(((x >> 3) % 300) as usize)),
                1 => v.extend_from_slice(b"The quick brown fox jumps over the lazy dog. "),
                _ => v.push((x >> 24) as u8),
            }
        }
        v.truncate(len);
        v
    }

    fn compress(data: &[u8], level: u32) -> Vec<u8> {
        let mut enc = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::new(level));
        enc.write_all(data).unwrap();
        enc.finish().unwrap()
    }

    #[test]
    fn standard_streams_match_libbzip2() {
        for (len, level) in [(0usize, 9u32), (1, 9), (5000, 9), (350_000, 1), (1_000_000, 9)] {
            let data = sample(len);
            let packed = compress(&data, level);
            let mut out = Vec::new();
            Decoder::new(&packed[..], Variant::Standard)
                .read_to_end(&mut out)
                .unwrap();
            assert_eq!(out, data, "len {len} level {level}");
        }
    }

    #[test]
    fn corrupt_stream_fails() {
        let data = sample(20_000);
        let mut packed = compress(&data, 9);
        let mid = packed.len() / 2;
        packed[mid] ^= 0x55;
        let mut out = Vec::new();
        assert!(Decoder::new(&packed[..], Variant::Standard)
            .read_to_end(&mut out)
            .is_err());
    }
}
