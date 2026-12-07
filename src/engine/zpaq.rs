//! ZPAQ reading (journaling archives written by zpaq 6 and 7, plus the
//! older streaming format where every segment is a file).
//!
//! The decoder is a port of the public domain libzpaq 7.15 reference
//! implementation: the block and segment format, the ZPAQL virtual machine
//! (interpreted, no JIT), every predictor component and the arithmetic
//! decoder. See the ZPAQ specification (zpaq206.pdf) for the format.
//!
//! A journaling archive is a list of transactions. Each one is a `c` block
//! (transaction header holding the size of its data), `d` blocks holding
//! deduplicated file fragments, `h` blocks listing the hash and size of the
//! fragments in each `d` block, and `i` blocks mapping file names to dates,
//! attributes and fragment lists. Later transactions override earlier ones;
//! a date of 0 marks a deletion. Only the latest version is listed.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::rc::Rc;

use sha1::{Digest, Sha1};

use super::{save_stream, ArchiveInfo, ExtractPlan, Job, ReadCtx, Result, SaveOutcome, Stats};
use crate::model::Entry;
use crate::SzError;

/// The 13 byte locator tag zpaq writes in front of every block.
const TAG: [u8; 13] = [
    0x37, 0x6b, 0x53, 0x74, 0xa0, 0x31, 0x83, 0xd3, 0x8c, 0xb2, 0x28, 0xb0, 0xd3,
];

/// Streaming archives with unknown sizes are fully decoded while listing
/// only up to this size, to keep opening big archives fast.
const MEASURE_LIMIT: u64 = 32 << 20;

fn broken(msg: impl Into<String>) -> SzError {
    SzError::Broken(msg.into())
}

/// True when the first bytes look like a ZPAQ archive (locator tag or a
/// bare level 1/2 block header).
pub fn has_signature(head: &[u8]) -> bool {
    if head.len() >= 13 && head[..13] == TAG {
        return true;
    }
    head.len() >= 5 && &head[..3] == b"zPQ" && (head[3] == 1 || head[3] == 2) && head[4] == 1
}

// ---------------------------------------------------------------------------
// Buffered input with an exact position
// ---------------------------------------------------------------------------

struct Src<R> {
    r: R,
    buf: Vec<u8>,
    pos: usize,
    len: usize,
    /// File offset of `buf[0]`.
    base: u64,
    err: Option<io::Error>,
}

impl<R: Read + Seek> Src<R> {
    fn new(r: R) -> Self {
        Self {
            r,
            buf: vec![0u8; 1 << 16],
            pos: 0,
            len: 0,
            base: 0,
            err: None,
        }
    }

    /// Next byte, or -1 at the end of the file.
    #[inline]
    fn get(&mut self) -> i32 {
        if self.pos < self.len {
            let c = self.buf[self.pos];
            self.pos += 1;
            c as i32
        } else {
            self.refill()
        }
    }

    #[cold]
    fn refill(&mut self) -> i32 {
        self.base += self.len as u64;
        self.pos = 0;
        self.len = 0;
        loop {
            match self.r.read(&mut self.buf) {
                Ok(0) => return -1,
                Ok(n) => {
                    self.len = n;
                    self.pos = 1;
                    return self.buf[0] as i32;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    self.err = Some(e);
                    return -1;
                }
            }
        }
    }

    /// A byte that must be present.
    fn byte(&mut self) -> Result<u8> {
        let c = self.get();
        if c < 0 {
            return Err(self.eof());
        }
        Ok(c as u8)
    }

    /// Error for an unexpected end of input (or the read error behind it).
    fn eof(&mut self) -> SzError {
        match self.err.take() {
            Some(e) => SzError::Io(e),
            None => broken("unexpected end of the ZPAQ archive"),
        }
    }

    fn tell(&self) -> u64 {
        self.base + self.pos as u64
    }

    fn seek(&mut self, off: u64) -> Result<()> {
        if off >= self.base && off <= self.base + self.len as u64 {
            self.pos = (off - self.base) as usize;
            return Ok(());
        }
        self.r.seek(SeekFrom::Start(off))?;
        self.base = off;
        self.pos = 0;
        self.len = 0;
        Ok(())
    }
}

/// Allocate a zero-filled (or `v`-filled) vector without aborting on
/// absurd sizes coming from a damaged or hostile header.
fn alloc<T: Clone>(n: usize, v: T) -> Result<Vec<T>> {
    let mut out = Vec::new();
    out.try_reserve_exact(n).map_err(|_| {
        SzError::Unsupported("this ZPAQ model needs more memory than is available".into())
    })?;
    out.resize(n, v);
    Ok(out)
}

fn pow2(bits: u8) -> Result<usize> {
    if bits as u32 >= usize::BITS {
        return Err(SzError::Unsupported(
            "this ZPAQ model needs more memory than is available".into(),
        ));
    }
    Ok(1usize << bits)
}

// ---------------------------------------------------------------------------
// ZPAQL virtual machine
// ---------------------------------------------------------------------------

/// Size in bytes of each component description, by type.
const COMPSIZE: [usize; 10] = [0, 2, 3, 2, 3, 4, 6, 6, 3, 5];
const CONS: u8 = 1;
const CM: u8 = 2;
const ICM: u8 = 3;
const MATCH: u8 = 4;
const AVG: u8 = 5;
const MIX2: u8 = 6;
const MIX: u8 = 7;
const ISSE: u8 = 8;
const SSE: u8 = 9;

fn compsize(t: u8) -> usize {
    COMPSIZE.get(t as usize).copied().unwrap_or(0)
}

#[derive(Default)]
struct Zpaql {
    /// hsize[2] hh hm ph pm n COMP END (128 byte guard) HCOMP END (guard).
    header: Vec<u8>,
    cend: usize,
    hbegin: usize,
    hend: usize,
    a: u32,
    b: u32,
    c: u32,
    d: u32,
    f: bool,
    pc: usize,
    h: Vec<u32>,
    m: Vec<u8>,
    r: Vec<u32>,
    /// Bytes written by OUT.
    out: Vec<u8>,
}

impl Zpaql {
    /// Read a block header (COMP and HCOMP).
    fn read<R: Read + Seek>(src: &mut Src<R>) -> Result<Zpaql> {
        let lo = src.byte()? as usize;
        let hsize = lo + src.byte()? as usize * 256;
        let mut z = Zpaql {
            header: vec![0u8; hsize + 300],
            ..Default::default()
        };
        let hd = &mut z.header;
        hd[0] = (hsize & 255) as u8;
        hd[1] = (hsize >> 8) as u8;
        let mut cend = 2;
        while cend < 7 {
            hd[cend] = src.byte()?;
            cend += 1;
        }
        let n = hd[6] as usize;
        for _ in 0..n {
            let t = src.byte()?;
            let size = compsize(t);
            if size < 1 {
                return Err(broken("invalid ZPAQ component type"));
            }
            if cend + size > hsize {
                return Err(broken("ZPAQ component list overflows the header"));
            }
            hd[cend] = t;
            cend += 1;
            for _ in 1..size {
                hd[cend] = src.byte()?;
                cend += 1;
            }
        }
        hd[cend] = src.byte()?;
        if hd[cend] != 0 {
            return Err(broken("missing ZPAQ COMP end"));
        }
        cend += 1;
        let hbegin = cend + 128;
        let mut hend = hbegin;
        if hend > hsize + 129 {
            return Err(broken("missing ZPAQ HCOMP"));
        }
        while hend < hsize + 129 {
            hd[hend] = src.byte()?;
            hend += 1;
        }
        hd[hend] = src.byte()?;
        if hd[hend] != 0 {
            return Err(broken("missing ZPAQ HCOMP end"));
        }
        hend += 1;
        z.cend = cend;
        z.hbegin = hbegin;
        z.hend = hend;
        Ok(z)
    }

    /// Number of model components.
    fn n(&self) -> usize {
        self.header.get(6).copied().unwrap_or(0) as usize
    }

    fn init(&mut self, hbits: u8, mbits: u8) -> Result<()> {
        if hbits > 32 || mbits > 32 {
            return Err(broken("ZPAQ machine memory too big"));
        }
        self.h = alloc(pow2(hbits)?, 0u32)?;
        self.m = alloc(pow2(mbits)?, 0u8)?;
        self.r = vec![0u32; 256];
        self.a = 0;
        self.b = 0;
        self.c = 0;
        self.d = 0;
        self.pc = 0;
        self.f = false;
        Ok(())
    }

    fn inith(&mut self) -> Result<()> {
        let (hh, hm) = (self.header[2], self.header[3]);
        self.init(hh, hm)
    }

    fn initp(&mut self) -> Result<()> {
        let (ph, pm) = (self.header[4], self.header[5]);
        self.init(ph, pm)
    }

    /// Run the program once with `input` in A.
    fn run(&mut self, input: u32) -> Result<()> {
        self.pc = self.hbegin;
        self.a = input;
        while self.execute()? {}
        Ok(())
    }

    #[inline]
    fn imm(&mut self) -> u8 {
        let v = self.header[self.pc];
        self.pc += 1;
        v
    }

    #[inline]
    fn jump(&mut self) {
        // pc points at the offset byte; offsets are relative to the next op.
        let off = ((self.header[self.pc] as i32 + 128) & 255) - 127;
        self.pc = (self.pc as isize + off as isize).max(0) as usize;
    }

    /// Execute one instruction; false after HALT.
    fn execute(&mut self) -> Result<bool> {
        // Every operand byte is within the 300 byte slack behind the header.
        if self.pc + 2 >= self.header.len() || self.pc < self.cend {
            return Err(broken("ZPAQL execution error"));
        }
        let mm = self.m.len() - 1;
        let hm = self.h.len() - 1;
        macro_rules! mb {
            () => {
                self.m[(self.b as usize) & mm]
            };
        }
        macro_rules! mc {
            () => {
                self.m[(self.c as usize) & mm]
            };
        }
        macro_rules! hd {
            () => {
                self.h[(self.d as usize) & hm]
            };
        }
        let op = self.header[self.pc];
        self.pc += 1;
        match op {
            1 => self.a = self.a.wrapping_add(1),
            2 => self.a = self.a.wrapping_sub(1),
            3 => self.a = !self.a,
            4 => self.a = 0,
            7 => {
                let n = self.imm() as usize;
                self.a = self.r[n];
            }
            8 => std::mem::swap(&mut self.a, &mut self.b),
            9 => self.b = self.b.wrapping_add(1),
            10 => self.b = self.b.wrapping_sub(1),
            11 => self.b = !self.b,
            12 => self.b = 0,
            15 => {
                let n = self.imm() as usize;
                self.b = self.r[n];
            }
            16 => std::mem::swap(&mut self.a, &mut self.c),
            17 => self.c = self.c.wrapping_add(1),
            18 => self.c = self.c.wrapping_sub(1),
            19 => self.c = !self.c,
            20 => self.c = 0,
            23 => {
                let n = self.imm() as usize;
                self.c = self.r[n];
            }
            24 => std::mem::swap(&mut self.a, &mut self.d),
            25 => self.d = self.d.wrapping_add(1),
            26 => self.d = self.d.wrapping_sub(1),
            27 => self.d = !self.d,
            28 => self.d = 0,
            31 => {
                let n = self.imm() as usize;
                self.d = self.r[n];
            }
            32 => {
                let i = (self.b as usize) & mm;
                let x = self.m[i];
                self.m[i] = self.a as u8;
                self.a = (self.a & !255) | x as u32;
            }
            33 => mb!() = mb!().wrapping_add(1),
            34 => mb!() = mb!().wrapping_sub(1),
            35 => mb!() = !mb!(),
            36 => mb!() = 0,
            39 => {
                if self.f {
                    self.jump();
                } else {
                    self.pc += 1;
                }
            }
            40 => {
                let i = (self.c as usize) & mm;
                let x = self.m[i];
                self.m[i] = self.a as u8;
                self.a = (self.a & !255) | x as u32;
            }
            41 => mc!() = mc!().wrapping_add(1),
            42 => mc!() = mc!().wrapping_sub(1),
            43 => mc!() = !mc!(),
            44 => mc!() = 0,
            47 => {
                if !self.f {
                    self.jump();
                } else {
                    self.pc += 1;
                }
            }
            48 => {
                let i = (self.d as usize) & hm;
                std::mem::swap(&mut self.a, &mut self.h[i]);
            }
            49 => hd!() = hd!().wrapping_add(1),
            50 => hd!() = hd!().wrapping_sub(1),
            51 => hd!() = !hd!(),
            52 => hd!() = 0,
            55 => {
                let n = self.imm() as usize;
                self.r[n] = self.a;
            }
            56 => return Ok(false),
            57 => self.out.push(self.a as u8),
            59 => {
                self.a = self
                    .a
                    .wrapping_add(mb!() as u32)
                    .wrapping_add(512)
                    .wrapping_mul(773)
            }
            60 => {
                let v = hd!().wrapping_add(self.a).wrapping_add(512).wrapping_mul(773);
                hd!() = v;
            }
            63 => self.jump(),
            64 => {}
            65 => self.a = self.b,
            66 => self.a = self.c,
            67 => self.a = self.d,
            68 => self.a = mb!() as u32,
            69 => self.a = mc!() as u32,
            70 => self.a = hd!(),
            71 => self.a = self.imm() as u32,
            72 => self.b = self.a,
            73 => {}
            74 => self.b = self.c,
            75 => self.b = self.d,
            76 => self.b = mb!() as u32,
            77 => self.b = mc!() as u32,
            78 => self.b = hd!(),
            79 => self.b = self.imm() as u32,
            80 => self.c = self.a,
            81 => self.c = self.b,
            82 => {}
            83 => self.c = self.d,
            84 => self.c = mb!() as u32,
            85 => self.c = mc!() as u32,
            86 => self.c = hd!(),
            87 => self.c = self.imm() as u32,
            88 => self.d = self.a,
            89 => self.d = self.b,
            90 => self.d = self.c,
            91 => {}
            92 => self.d = mb!() as u32,
            93 => self.d = mc!() as u32,
            94 => self.d = hd!(),
            95 => self.d = self.imm() as u32,
            96 => mb!() = self.a as u8,
            97 => mb!() = self.b as u8,
            98 => mb!() = self.c as u8,
            99 => mb!() = self.d as u8,
            100 => {}
            101 => mb!() = mc!(),
            102 => mb!() = hd!() as u8,
            103 => mb!() = self.imm(),
            104 => mc!() = self.a as u8,
            105 => mc!() = self.b as u8,
            106 => mc!() = self.c as u8,
            107 => mc!() = self.d as u8,
            108 => mc!() = mb!(),
            109 => {}
            110 => mc!() = hd!() as u8,
            111 => mc!() = self.imm(),
            112 => hd!() = self.a,
            113 => hd!() = self.b,
            114 => hd!() = self.c,
            115 => hd!() = self.d,
            116 => hd!() = mb!() as u32,
            117 => hd!() = mc!() as u32,
            118 => {}
            119 => hd!() = self.imm() as u32,
            128..=239 => {
                // Binary operations on A: the low 3 bits pick the operand.
                let x = match op & 7 {
                    0 => self.a,
                    1 => self.b,
                    2 => self.c,
                    3 => self.d,
                    4 => mb!() as u32,
                    5 => mc!() as u32,
                    6 => hd!(),
                    _ => self.imm() as u32,
                };
                let a = self.a;
                match (op - 128) >> 3 {
                    0 => self.a = a.wrapping_add(x),
                    1 => self.a = a.wrapping_sub(x),
                    2 => self.a = a.wrapping_mul(x),
                    3 => self.a = if x != 0 { a / x } else { 0 },
                    4 => self.a = if x != 0 { a % x } else { 0 },
                    5 => self.a = a & x,
                    6 => self.a = a & !x,
                    7 => self.a = a | x,
                    8 => self.a = a ^ x,
                    9 => self.a = a << (x & 31),
                    10 => self.a = a >> (x & 31),
                    11 => self.f = a == x,
                    12 => self.f = a < x,
                    _ => self.f = a > x,
                }
            }
            255 => {
                let lo = self.header[self.pc] as usize;
                let hi = self.header[self.pc + 1] as usize;
                self.pc = self.hbegin + lo + 256 * hi;
                if self.pc >= self.hend {
                    return Err(broken("ZPAQL execution error"));
                }
            }
            _ => return Err(broken("ZPAQL execution error")),
        }
        Ok(true)
    }
}

// ---------------------------------------------------------------------------
// Predictor
// ---------------------------------------------------------------------------

struct Tables {
    dt2k: [i32; 256],
    dt: [i32; 1024],
    squash: Vec<u16>,
    stretch: Vec<i16>,
}

fn tables() -> &'static Tables {
    static T: std::sync::OnceLock<Tables> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut dt2k = [0i32; 256];
        for (i, v) in dt2k.iter_mut().enumerate().skip(1) {
            *v = 2048 / i as i32;
        }
        let mut dt = [0i32; 1024];
        for (i, v) in dt.iter_mut().enumerate() {
            *v = (1 << 17) / (i as i32 * 2 + 3) * 2;
        }
        let mut squash = vec![0u16; 4096];
        squash[1376..2720].copy_from_slice(&SQUASH_MID);
        for v in &mut squash[2720..] {
            *v = 32767;
        }
        let mut stretch = vec![0i16; 32768];
        let mut k = 16384;
        for (i, &count) in STRETCH_COUNTS.iter().enumerate() {
            for _ in 0..count {
                stretch[k] = i as i16;
                k += 1;
            }
        }
        for i in 0..16384 {
            stretch[i] = -stretch[32767 - i];
        }
        Tables {
            dt2k,
            dt,
            squash,
            stretch,
        }
    })
}

#[inline]
fn squash(t: &Tables, x: i32) -> i32 {
    t.squash[(x + 2048) as usize] as i32
}

#[inline]
fn stretch(t: &Tables, x: u32) -> i32 {
    t.stretch[x as usize] as i32
}

#[inline]
fn clamp2k(x: i32) -> i32 {
    x.clamp(-2048, 2047)
}

#[inline]
fn clamp512k(x: i32) -> i32 {
    x.clamp(-(1 << 19), (1 << 19) - 1)
}

#[inline]
fn st_next(state: u8, y: i32) -> u8 {
    STATE_TABLE[state as usize * 4 + y as usize]
}

fn st_cminit(state: usize) -> u32 {
    let n0 = STATE_TABLE[state * 4 + 2] as u32;
    let n1 = STATE_TABLE[state * 4 + 3] as u32;
    ((n1 * 2 + 1) << 22) / (n0 + n1 + 1)
}

#[derive(Default)]
struct Component {
    /// Type and parameters, copied from the header.
    cp: [u8; 6],
    limit: usize,
    cxt: usize,
    a: usize,
    b: usize,
    c: usize,
    cm: Vec<u32>,
    ht: Vec<u8>,
    a16: Vec<u16>,
}

struct Predictor {
    c8: u32,
    hmap4: u32,
    p: [i32; 256],
    h: [u32; 256],
    comp: Vec<Component>,
    /// Context model computation (HCOMP).
    z: Zpaql,
    t: &'static Tables,
}

impl Predictor {
    fn new(mut z: Zpaql) -> Result<Predictor> {
        z.inith()?;
        let t = tables();
        let mut pr = Predictor {
            c8: 1,
            hmap4: 1,
            p: [0; 256],
            h: [0; 256],
            comp: Vec::new(),
            z,
            t,
        };
        let n = pr.z.n();
        let mut cp = 7usize;
        for i in 0..n {
            let mut cr = Component::default();
            let size = compsize(pr.z.header[cp]);
            cr.cp[..size].copy_from_slice(&pr.z.header[cp..cp + size]);
            let c = cr.cp;
            match c[0] {
                CONS => pr.p[i] = (c[1] as i32 - 128) * 4,
                CM => {
                    if c[1] > 32 {
                        return Err(broken("max size for CM is 32"));
                    }
                    cr.cm = alloc(pow2(c[1])?, 0x8000_0000u32)?;
                    cr.limit = c[2] as usize * 4;
                }
                ICM => {
                    if c[1] > 26 {
                        return Err(broken("max size for ICM is 26"));
                    }
                    cr.limit = 1023;
                    cr.cm = (0..256).map(st_cminit).collect();
                    cr.ht = alloc(64 * pow2(c[1])?, 0u8)?;
                }
                MATCH => {
                    if c[1] > 32 || c[2] > 32 {
                        return Err(broken("max size for MATCH is 32 32"));
                    }
                    cr.cm = alloc(pow2(c[1])?, 0u32)?;
                    cr.ht = alloc(pow2(c[2])?, 0u8)?;
                    cr.ht[0] = 1;
                }
                AVG => {
                    if c[1] as usize >= i || c[2] as usize >= i {
                        return Err(broken("bad ZPAQ AVG inputs"));
                    }
                }
                MIX2 => {
                    if c[1] > 32 {
                        return Err(broken("max size for MIX2 is 32"));
                    }
                    if c[2] as usize >= i || c[3] as usize >= i {
                        return Err(broken("bad ZPAQ MIX2 inputs"));
                    }
                    cr.c = pow2(c[1])?;
                    cr.a16 = alloc(cr.c, 32768u16)?;
                }
                MIX => {
                    if c[1] > 32 {
                        return Err(broken("max size for MIX is 32"));
                    }
                    if c[2] as usize >= i {
                        return Err(broken("bad ZPAQ MIX input"));
                    }
                    let m = c[3] as usize;
                    if m < 1 || m > i - c[2] as usize {
                        return Err(broken("bad ZPAQ MIX input count"));
                    }
                    cr.c = pow2(c[1])?;
                    let len = cr.c.checked_mul(m).ok_or_else(|| broken("MIX too big"))?;
                    cr.cm = alloc(len, (65536 / m) as u32)?;
                }
                ISSE => {
                    if c[1] > 32 {
                        return Err(broken("max size for ISSE is 32"));
                    }
                    if c[2] as usize >= i {
                        return Err(broken("bad ZPAQ ISSE input"));
                    }
                    cr.ht = alloc(64usize.checked_mul(pow2(c[1])?).unwrap_or(usize::MAX), 0u8)?;
                    cr.cm = vec![0u32; 512];
                    for j in 0..256 {
                        cr.cm[j * 2] = 1 << 15;
                        let s = stretch(t, st_cminit(j) >> 8);
                        cr.cm[j * 2 + 1] = clamp512k(s * 1024) as u32;
                    }
                }
                SSE => {
                    if c[1] > 32 {
                        return Err(broken("max size for SSE is 32"));
                    }
                    if c[2] as usize >= i {
                        return Err(broken("bad ZPAQ SSE input"));
                    }
                    if c[3] as usize > c[4] as usize * 4 {
                        return Err(broken("ZPAQ SSE start > limit*4"));
                    }
                    let len = 32usize.checked_mul(pow2(c[1])?).unwrap_or(usize::MAX);
                    cr.cm = alloc(len, 0u32)?;
                    cr.limit = c[4] as usize * 4;
                    for (j, v) in cr.cm.iter_mut().enumerate() {
                        *v = ((squash(t, (j & 31) as i32 * 64 - 992) as u32) << 17) | c[3] as u32;
                    }
                }
                _ => return Err(broken("unknown ZPAQ component type")),
            }
            pr.comp.push(cr);
            cp += size;
        }
        Ok(pr)
    }

    fn is_modeled(&self) -> bool {
        !self.comp.is_empty()
    }

    /// Probability that the next bit is 1, 0..32767.
    fn predict(&mut self) -> i32 {
        let t = self.t;
        let n = self.comp.len();
        let c8 = self.c8;
        let hmap4 = self.hmap4;
        for i in 0..n {
            let cr = &mut self.comp[i];
            let c = cr.cp;
            let pi = match c[0] {
                CONS => self.p[i],
                CM => {
                    cr.cxt = (self.h[i] ^ hmap4) as usize;
                    let v = cr.cm[cr.cxt & (cr.cm.len() - 1)];
                    stretch(t, v >> 17)
                }
                ICM => {
                    if c8 == 1 || (c8 & 0xf0) == 16 {
                        cr.c = find(&mut cr.ht, c[1] as u32 + 2, self.h[i].wrapping_add(16 * c8));
                    }
                    cr.cxt = cr.ht[cr.c + (hmap4 & 15) as usize] as usize;
                    stretch(t, cr.cm[cr.cxt & 255] >> 8)
                }
                MATCH => {
                    if cr.a == 0 {
                        0
                    } else {
                        let bm = cr.ht.len() - 1;
                        cr.c = ((cr.ht[cr.limit.wrapping_sub(cr.b) & bm] >> (7 - cr.cxt)) & 1) as usize;
                        let v = (t.dt2k[cr.a] as i64 * (1 - 2 * cr.c as i64)) & 32767;
                        stretch(t, v as u32)
                    }
                }
                AVG => {
                    let wt = c[3] as i32;
                    (self.p[c[1] as usize] * wt + self.p[c[2] as usize] * (256 - wt)) >> 8
                }
                MIX2 => {
                    cr.cxt = (self.h[i].wrapping_add(c8 & c[5] as u32) as usize) & (cr.c - 1);
                    let w = cr.a16[cr.cxt] as i32;
                    (w * self.p[c[2] as usize] + (65536 - w) * self.p[c[3] as usize]) >> 16
                }
                MIX => {
                    let m = c[3] as usize;
                    let cx = self.h[i].wrapping_add(c8 & c[5] as u32) as usize;
                    cr.cxt = (cx & (cr.c - 1)) * m;
                    let wt = &cr.cm[cr.cxt..cr.cxt + m];
                    let j0 = c[2] as usize;
                    let mut sum = 0i32;
                    for (j, &w) in wt.iter().enumerate() {
                        sum = sum.wrapping_add(((w as i32) >> 8).wrapping_mul(self.p[j0 + j]));
                    }
                    clamp2k(sum >> 8)
                }
                ISSE => {
                    if c8 == 1 || (c8 & 0xf0) == 16 {
                        cr.c = find(&mut cr.ht, c[1] as u32 + 2, self.h[i].wrapping_add(16 * c8));
                    }
                    cr.cxt = cr.ht[cr.c + (hmap4 & 15) as usize] as usize;
                    let w0 = cr.cm[cr.cxt * 2] as i32;
                    let w1 = cr.cm[cr.cxt * 2 + 1] as i32;
                    clamp2k(
                        w0.wrapping_mul(self.p[c[2] as usize]).wrapping_add(w1.wrapping_mul(64)) >> 16,
                    )
                }
                SSE => {
                    cr.cxt = (self.h[i].wrapping_add(c8)).wrapping_mul(32) as usize;
                    let mut pq = (self.p[c[2] as usize] + 992).clamp(0, 1983);
                    let wt = (pq & 63) as u32;
                    pq >>= 6;
                    cr.cxt += pq as usize;
                    let mask = cr.cm.len() - 1;
                    let v0 = cr.cm[cr.cxt & mask] >> 10;
                    let v1 = cr.cm[(cr.cxt + 1) & mask] >> 10;
                    let r = stretch(t, (v0 * (64 - wt) + v1 * wt) >> 13);
                    cr.cxt += (wt >> 5) as usize;
                    r
                }
                _ => 0,
            };
            self.p[i] = pi;
        }
        squash(t, self.p[n - 1])
    }

    /// Train the model on bit `y`.
    fn update(&mut self, y: i32) -> Result<()> {
        let t = self.t;
        let n = self.comp.len();
        let hmap4 = self.hmap4;
        for i in 0..n {
            let cr = &mut self.comp[i];
            let c = cr.cp;
            match c[0] {
                CM | SSE => train(t, cr, y),
                ICM => {
                    let idx = cr.c + (hmap4 & 15) as usize;
                    cr.ht[idx] = st_next(cr.ht[idx], y);
                    let pn = &mut cr.cm[cr.cxt & 255];
                    let e = (((y * 32767) as u32).wrapping_sub(*pn >> 8) as i32) >> 2;
                    *pn = pn.wrapping_add(e as u32);
                }
                MATCH => {
                    if cr.c as i32 != y {
                        cr.a = 0;
                    }
                    let bm = cr.ht.len() - 1;
                    let pos = cr.limit & bm;
                    cr.ht[pos] = cr.ht[pos].wrapping_mul(2).wrapping_add(y as u8);
                    cr.cxt += 1;
                    if cr.cxt == 8 {
                        cr.cxt = 0;
                        cr.limit = (cr.limit + 1) & bm;
                        let cmask = cr.cm.len() - 1;
                        let hi = self.h[i] as usize & cmask;
                        if cr.a == 0 {
                            cr.b = cr.limit.wrapping_sub(cr.cm[hi] as usize);
                            if cr.b & bm != 0 {
                                while cr.a < 255
                                    && cr.ht[cr.limit.wrapping_sub(cr.a + 1) & bm]
                                        == cr.ht[cr.limit.wrapping_sub(cr.a + cr.b + 1) & bm]
                                {
                                    cr.a += 1;
                                }
                            }
                        } else if cr.a < 255 {
                            cr.a += 1;
                        }
                        cr.cm[hi] = cr.limit as u32;
                    }
                }
                MIX2 => {
                    let err = ((y * 32767 - squash(t, self.p[i])) * c[4] as i32) >> 5;
                    let mut w = cr.a16[cr.cxt] as i32;
                    let d = self.p[c[2] as usize] - self.p[c[3] as usize];
                    w += (err.wrapping_mul(d) + (1 << 12)) >> 13;
                    cr.a16[cr.cxt] = w.clamp(0, 65535) as u16;
                }
                MIX => {
                    let m = c[3] as usize;
                    let err = ((y * 32767 - squash(t, self.p[i])) * c[4] as i32) >> 4;
                    let j0 = c[2] as usize;
                    let cxt = cr.cxt;
                    for j in 0..m {
                        let w = cr.cm[cxt + j] as i32;
                        let dw = (err.wrapping_mul(self.p[j0 + j]).wrapping_add(1 << 12)) >> 13;
                        cr.cm[cxt + j] = clamp512k(w.wrapping_add(dw)) as u32;
                    }
                }
                ISSE => {
                    let err = y * 32767 - squash(t, self.p[i]);
                    let k = cr.cxt * 2;
                    let w0 = cr.cm[k] as i32;
                    let w1 = cr.cm[k + 1] as i32;
                    let d0 = (err.wrapping_mul(self.p[c[2] as usize]).wrapping_add(1 << 12)) >> 13;
                    cr.cm[k] = clamp512k(w0.wrapping_add(d0)) as u32;
                    cr.cm[k + 1] = clamp512k(w1.wrapping_add((err + 16) >> 5)) as u32;
                    let idx = cr.c + (hmap4 & 15) as usize;
                    cr.ht[idx] = st_next(cr.cxt as u8, y);
                }
                _ => {}
            }
        }

        // Save bit y in c8, hmap4.
        self.c8 += self.c8 + y as u32;
        if self.c8 >= 256 {
            self.z.run(self.c8 - 256)?;
            self.hmap4 = 1;
            self.c8 = 1;
            let hm = self.z.h.len() - 1;
            for i in 0..n {
                self.h[i] = self.z.h[i & hm];
            }
        } else if (16..32).contains(&self.c8) {
            self.hmap4 = ((self.hmap4 & 0xf) << 5) | ((y as u32) << 4) | 1;
        } else {
            self.hmap4 = (self.hmap4 & 0x1f0) | (((self.hmap4 & 0xf) * 2 + y as u32) & 0xf);
        }
        Ok(())
    }
}

/// Reduce the prediction error of a CM or SSE slot.
#[inline]
fn train(t: &Tables, cr: &mut Component, y: i32) {
    let mask = cr.cm.len() - 1;
    let pn = &mut cr.cm[cr.cxt & mask];
    let count = (*pn & 0x3ff) as usize;
    let error = y * 32767 - (*pn >> 17) as i32;
    let delta = (error.wrapping_mul(t.dt[count]) & -1024).wrapping_add((count < cr.limit) as i32);
    *pn = pn.wrapping_add(delta as u32);
}

/// Find (or make) the row for `cxt` in an ICM/ISSE hash table of 16 byte
/// rows. Element 0 of a row is a check byte, element 1 its priority.
fn find(ht: &mut [u8], sizebits: u32, cxt: u32) -> usize {
    let chk = (cxt.wrapping_shr(sizebits) & 255) as u8;
    let h0 = (cxt.wrapping_mul(16) as usize) & (ht.len() - 16);
    if ht[h0] == chk {
        return h0;
    }
    let h1 = h0 ^ 16;
    if ht[h1] == chk {
        return h1;
    }
    let h2 = h0 ^ 32;
    if ht[h2] == chk {
        return h2;
    }
    let pick = if ht[h0 + 1] <= ht[h1 + 1] && ht[h0 + 1] <= ht[h2 + 1] {
        h0
    } else if ht[h1 + 1] < ht[h2 + 1] {
        h1
    } else {
        h2
    };
    ht[pick..pick + 16].fill(0);
    ht[pick] = chk;
    pick
}

// ---------------------------------------------------------------------------
// Arithmetic decoder, post-processor, block reader
// ---------------------------------------------------------------------------

struct Decoder {
    low: u32,
    high: u32,
    curr: u32,
    pr: Predictor,
}

impl Decoder {
    fn new(pr: Predictor) -> Self {
        let modeled = pr.is_modeled();
        Decoder {
            low: if modeled { 1 } else { 0 },
            high: if modeled { 0xFFFF_FFFF } else { 0 },
            curr: 0,
            pr,
        }
    }

    #[inline]
    fn decode<R: Read + Seek>(&mut self, src: &mut Src<R>, p: u32) -> Result<i32> {
        if self.curr < self.low || self.curr > self.high {
            return Err(broken("ZPAQ data is corrupted"));
        }
        let mid = self.low + (((self.high - self.low) as u64 * p as u64) >> 16) as u32;
        let y = if self.curr <= mid {
            self.high = mid;
            1
        } else {
            self.low = mid + 1;
            0
        };
        while (self.high ^ self.low) < 0x0100_0000 {
            self.high = (self.high << 8) | 255;
            self.low <<= 8;
            self.low += (self.low == 0) as u32;
            let c = src.get();
            if c < 0 {
                return Err(src.eof());
            }
            self.curr = (self.curr << 8) | c as u32;
        }
        Ok(y)
    }

    /// Next byte of the segment, or -1 at its end.
    fn decompress<R: Read + Seek>(&mut self, src: &mut Src<R>) -> Result<i32> {
        if self.pr.is_modeled() {
            if self.curr == 0 {
                for _ in 0..4 {
                    self.curr = (self.curr << 8) | src.byte()? as u32;
                }
            }
            if self.decode(src, 0)? == 1 {
                if self.curr != 0 {
                    return Err(broken("ZPAQ end of stream is damaged"));
                }
                return Ok(-1);
            }
            let mut c = 1u32;
            while c < 256 {
                let p = self.pr.predict() as u32 * 2 + 1;
                c += c + self.decode(src, p)? as u32;
                self.pr.update((c & 1) as i32)?;
            }
            Ok((c - 256) as i32)
        } else {
            if self.curr == 0 {
                for _ in 0..4 {
                    self.curr = (self.curr << 8) | src.byte()? as u32;
                }
                if self.curr == 0 {
                    return Ok(-1);
                }
            }
            self.curr -= 1;
            Ok(src.byte()? as i32)
        }
    }

    /// Skip to the end of the compressed data and return the next byte.
    fn skip<R: Read + Seek>(&mut self, src: &mut Src<R>) -> i32 {
        let mut c = -1;
        if self.pr.is_modeled() {
            while self.curr == 0 {
                c = src.get();
                if c < 0 {
                    return -1;
                }
                self.curr = c as u32;
            }
            while self.curr != 0 {
                c = src.get();
                if c < 0 {
                    return -1;
                }
                self.curr = (self.curr << 8) | c as u32;
            }
            loop {
                c = src.get();
                if c != 0 {
                    return c;
                }
            }
        } else {
            if self.curr == 0 {
                for _ in 0..4 {
                    c = src.get();
                    if c < 0 {
                        break;
                    }
                    self.curr = (self.curr << 8) | c as u32;
                }
            }
            while self.curr > 0 {
                while self.curr > 0 {
                    self.curr -= 1;
                    if src.get() < 0 {
                        return -1;
                    }
                }
                for _ in 0..4 {
                    c = src.get();
                    if c < 0 {
                        break;
                    }
                    self.curr = (self.curr << 8) | c as u32;
                }
            }
            if c >= 0 {
                c = src.get();
            }
            c
        }
    }
}

struct PostProcessor {
    state: u8,
    hsize: usize,
    ph: u8,
    pm: u8,
    z: Zpaql,
}

impl PostProcessor {
    fn new(ph: u8, pm: u8) -> Self {
        PostProcessor {
            state: 0,
            hsize: 0,
            ph,
            pm,
            z: Zpaql::default(),
        }
    }

    /// Feed one decoded byte (-1 at the end of a segment). Output goes to
    /// `self.z.out`.
    fn write(&mut self, c: i32) -> Result<()> {
        match self.state {
            0 => {
                if c < 0 {
                    return Err(broken("unexpected end of ZPAQ segment"));
                }
                self.state = (c + 1) as u8;
                if self.state > 2 {
                    return Err(broken("unknown ZPAQ post-processing type"));
                }
            }
            1 => {
                if c >= 0 {
                    self.z.out.push(c as u8);
                }
            }
            2 => {
                if c < 0 {
                    return Err(broken("unexpected end of ZPAQ segment"));
                }
                self.hsize = c as usize;
                self.state = 3;
            }
            3 => {
                if c < 0 {
                    return Err(broken("unexpected end of ZPAQ segment"));
                }
                self.hsize += c as usize * 256;
                if self.hsize < 1 {
                    return Err(broken("empty ZPAQ PCOMP"));
                }
                let mut hdr = vec![0u8; self.hsize + 300];
                hdr[4] = self.ph;
                hdr[5] = self.pm;
                self.z.header = hdr;
                self.z.cend = 8;
                self.z.hbegin = 8 + 128;
                self.z.hend = self.z.hbegin;
                self.state = 4;
            }
            4 => {
                if c < 0 {
                    return Err(broken("unexpected end of ZPAQ segment"));
                }
                let he = self.z.hend;
                self.z.header[he] = c as u8;
                self.z.hend += 1;
                if self.z.hend - self.z.hbegin == self.hsize {
                    let hs = self.z.cend - 2 + self.z.hend - self.z.hbegin;
                    self.z.header[0] = (hs & 255) as u8;
                    self.z.header[1] = (hs >> 8) as u8;
                    self.z.initp()?;
                    self.state = 5;
                }
            }
            _ => self.z.run(c as u32)?,
        }
        Ok(())
    }
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum SegState {
    Filename,
    Data,
    SegEnd,
}

/// One ZPAQ block being decoded.
struct BlockReader {
    dec: Decoder,
    pp: PostProcessor,
    /// Data of a segment was skipped: the model can't continue.
    skipped: bool,
    state: SegState,
}

impl BlockReader {
    /// Scan forward to the next block and read its header. `None` at the
    /// end of the file.
    fn find<R: Read + Seek>(src: &mut Src<R>) -> Result<Option<BlockReader>> {
        // Rolling hashes of the last 16 bytes, primed as if the tag was
        // just read so that a bare "zPQ" at the start is found too.
        let (mut h1, mut h2, mut h3, mut h4) =
            (0x3D49_B113u32, 0x29EB_7F93u32, 0x2614_BE13u32, 0x3828_EB13u32);
        loop {
            let c = src.get();
            if c < 0 {
                if let Some(e) = src.err.take() {
                    return Err(SzError::Io(e));
                }
                return Ok(None);
            }
            let c = c as u32;
            h1 = h1.wrapping_mul(12).wrapping_add(c);
            h2 = h2.wrapping_mul(20).wrapping_add(c);
            h3 = h3.wrapping_mul(28).wrapping_add(c);
            h4 = h4.wrapping_mul(44).wrapping_add(c);
            if h1 == 0xB16B_88F1 && h2 == 0xFF53_76F1 && h3 == 0x72AC_5BF1 && h4 == 0x2F90_9AF1 {
                break;
            }
        }
        let level = src.byte()?;
        if level != 1 && level != 2 {
            return Err(SzError::Unsupported(format!("ZPAQ level {level}")));
        }
        if src.byte()? != 1 {
            return Err(SzError::Unsupported("unknown ZPAQL type".into()));
        }
        let z = Zpaql::read(src)?;
        if level == 1 && z.n() == 0 {
            return Err(broken("ZPAQ level 1 requires at least 1 component"));
        }
        let (ph, pm) = (z.header[4], z.header[5]);
        let pr = Predictor::new(z)?;
        Ok(Some(BlockReader {
            dec: Decoder::new(pr),
            pp: PostProcessor::new(ph, pm),
            skipped: false,
            state: SegState::Filename,
        }))
    }

    /// Start the next segment: `Some((filename, comment))`, or `None` at
    /// the end of the block.
    fn next_segment<R: Read + Seek>(&mut self, src: &mut Src<R>) -> Result<Option<(Vec<u8>, Vec<u8>)>> {
        debug_assert!(self.state == SegState::Filename);
        match src.get() {
            1 => {}
            255 => return Ok(None),
            -1 => return Err(src.eof()),
            _ => return Err(broken("missing ZPAQ segment or end of block")),
        }
        let mut name = Vec::new();
        loop {
            match src.byte()? {
                0 => break,
                c => name.push(c),
            }
        }
        let mut comment = Vec::new();
        loop {
            match src.byte()? {
                0 => break,
                c => comment.push(c),
            }
        }
        if src.byte()? != 0 {
            return Err(broken("missing ZPAQ reserved byte"));
        }
        self.state = SegState::Data;
        Ok(Some((name, comment)))
    }

    /// Decode up to `n` symbols of the current segment, appending the
    /// post-processed output to `out`. Returns false at the segment end.
    fn decompress<R: Read + Seek>(&mut self, src: &mut Src<R>, mut n: usize, out: &mut Vec<u8>) -> Result<bool> {
        if self.state != SegState::Data {
            return Ok(false);
        }
        if self.skipped {
            return Err(broken("ZPAQ segment after a skipped segment"));
        }
        // Load PCOMP (or the PASS marker) at the start of the block.
        while self.pp.state & 3 != 1 {
            let c = self.dec.decompress(src)?;
            self.pp.write(c)?;
        }
        let mut more = true;
        while n > 0 {
            let c = self.dec.decompress(src)?;
            self.pp.write(c)?;
            if c < 0 {
                self.state = SegState::SegEnd;
                more = false;
                break;
            }
            n -= 1;
        }
        out.append(&mut self.pp.z.out);
        Ok(more)
    }

    /// Finish the segment (skipping undecoded data) and return its SHA-1
    /// if one was stored.
    fn segment_end<R: Read + Seek>(&mut self, src: &mut Src<R>) -> Result<Option<[u8; 20]>> {
        let c = match self.state {
            SegState::Data => {
                // Later segments can't be decoded once data was skipped.
                self.skipped = true;
                self.dec.skip(src)
            }
            _ => src.get(),
        };
        self.state = SegState::Filename;
        match c {
            254 => Ok(None),
            253 => {
                let mut h = [0u8; 20];
                for v in h.iter_mut() {
                    *v = src.byte()?;
                }
                Ok(Some(h))
            }
            -1 => Err(src.eof()),
            _ => Err(broken("missing ZPAQ end of segment marker")),
        }
    }
}

fn sha1_of(data: &[u8]) -> [u8; 20] {
    let d = Sha1::digest(data);
    let mut out = [0u8; 20];
    out.copy_from_slice(&d[..]);
    out
}

// ---------------------------------------------------------------------------
// Archive index
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct Frag {
    sha1: [u8; 20],
    /// Uncompressed size, -1 when unknown.
    usize: i64,
    /// Index into `Index::blocks`, `usize::MAX` when unknown.
    block: usize,
}

struct DBlock {
    offset: u64,
    /// First fragment ID stored in the block.
    start: u32,
    /// Number of fragments in the block.
    frags: u32,
    /// Compressed size.
    bsize: u64,
    /// Uncompressed size (fragments plus the trailer).
    usize: u64,
}

/// A segment of a streaming archive.
#[derive(Clone, Copy)]
struct SegLoc {
    /// Offset at which to start looking for the block.
    block: u64,
    /// Segment number inside the block.
    seg: u32,
}

#[derive(Clone)]
enum Data {
    Frags(Vec<u32>),
    Stream(Vec<SegLoc>),
}

#[derive(Clone)]
struct FileRec {
    /// Decimal YYYYMMDDHHMMSS in UTC, 0 = deleted, -1 = unknown.
    date: i64,
    attr: u64,
    data: Data,
    /// Known size of a streaming file.
    size: Option<u64>,
}

#[derive(Default)]
struct Index {
    frags: Vec<Frag>,
    blocks: Vec<DBlock>,
    /// Stored name -> latest version.
    files: BTreeMap<String, FileRec>,
    versions: usize,
    streaming: bool,
    /// Compressed size of the streaming data (to decide whether to measure).
    stream_bytes: u64,
}

fn le32(s: &[u8]) -> u32 {
    u32::from_le_bytes([s[0], s[1], s[2], s[3]])
}

fn le64(s: &[u8]) -> i64 {
    i64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]])
}

fn open_src(path: &Path) -> Result<Src<File>> {
    Ok(Src::new(super::open_read(path)?))
}

/// Reject encrypted archives: they start with a random 32 byte salt and
/// zpaq makes sure the first byte is neither 'z' nor '7'.
fn check_plain<R: Read + Seek>(src: &mut Src<R>) -> Result<()> {
    let mut head = [0u8; 4];
    let mut n = 0;
    while n < 4 {
        let c = src.get();
        if c < 0 {
            break;
        }
        head[n] = c as u8;
        n += 1;
    }
    src.seek(0)?;
    if n == 0 {
        return Ok(());
    }
    let plain = (n == 4 && &head == b"7kSt") || (n == 4 && &head[..3] == b"zPQ" && head[3] >= 1);
    if plain {
        return Ok(());
    }
    if n == 4 {
        return Err(SzError::Unsupported(
            "this ZPAQ archive is encrypted (zpaq -key); encrypted ZPAQ archives are not supported"
                .into(),
        ));
    }
    Err(broken("not a ZPAQ archive"))
}

fn digits(s: &[u8]) -> Option<u64> {
    if s.is_empty() || !s.iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut v = 0u64;
    for &c in s {
        v = v.checked_mul(10)?.checked_add((c - b'0') as u64)?;
    }
    Some(v)
}

fn plausible_date(d: u64) -> bool {
    (19_000_000_000_000..30_000_000_000_000).contains(&d)
}

/// Read the archive structure. `d` blocks are jumped over using the sizes
/// in the transaction headers, so this is fast even for big archives.
fn read_index<R: Read + Seek>(src: &mut Src<R>, default_name: &str) -> Result<Index> {
    check_plain(src)?;
    let mut ix = Index {
        frags: vec![Frag::default()],
        ..Default::default()
    };
    let mut data_offset = 0u64;
    let mut last_file = default_name.to_string();
    let mut first_seg = true;
    let mut journaling = false;
    'outer: loop {
        let block_start = src.tell();
        let Some(mut br) = BlockReader::find(src)? else {
            break;
        };
        let mut seg_no = 0u32;
        let mut streaming_block = false;
        while let Some((name, comment)) = br.next_segment(src)? {
            let name = String::from_utf8_lossy(&name).replace('\\', "/");
            if comment.len() >= 4 && comment.ends_with(b"jDC\x01") {
                if streaming_block {
                    return Err(broken("mixed journaling and streaming ZPAQ block"));
                }
                journaling = true;
                let nb = name.as_bytes();
                if nb.len() != 28 || &nb[..3] != b"jDC" {
                    return Err(broken("bad ZPAQ journaling block name"));
                }
                let usize_: u64 = {
                    let end = comment.iter().position(|c| !c.is_ascii_digit()).unwrap_or(comment.len());
                    digits(&comment[..end]).unwrap_or(0)
                };
                if usize_ > 0xffff_ffff {
                    return Err(broken("ZPAQ journaling block too big"));
                }
                let fdate = digits(&nb[3..17]).filter(|d| plausible_date(*d));
                let num = digits(&nb[18..28]).filter(|n| *n <= 0xffff_ffff);
                let (Some(_fdate), Some(num)) = (fdate, num) else {
                    return Err(broken("bad ZPAQ journaling block name"));
                };
                let kind = nb[17];
                let mut os = Vec::new();
                if matches!(kind, b'c' | b'h' | b'i') {
                    os.reserve(usize_ as usize);
                    while br.decompress(src, 1 << 16, &mut os)? {
                        if os.len() as u64 > usize_ {
                            return Err(broken("bad ZPAQ block size"));
                        }
                    }
                    let sum = br.segment_end(src)?;
                    if os.len() as u64 != usize_ {
                        return Err(broken("bad ZPAQ block size"));
                    }
                    if let Some(sum) = sum {
                        if sum != sha1_of(&os) {
                            return Err(broken("ZPAQ index checksum error"));
                        }
                    }
                } else {
                    br.segment_end(src)?;
                }
                match kind {
                    b'c' => {
                        if os.len() < 8 {
                            return Err(broken("ZPAQ transaction header too small"));
                        }
                        // The block's end byte (255) follows the segment.
                        data_offset = src.tell() + 1;
                        let jmp = le64(&os);
                        if jmp < 0 {
                            // Incomplete (interrupted) transaction: ignore it.
                            break 'outer;
                        }
                        ix.versions += 1;
                        if jmp > 0 {
                            src.seek(data_offset + jmp as u64)?;
                            continue 'outer;
                        }
                    }
                    b'h' => {
                        if os.len() % 24 != 4 {
                            return Err(broken("bad ZPAQ fragment table size"));
                        }
                        let n = (os.len() - 4) / 24;
                        if num < 1 || num + n as u64 > 0xffff_ffff {
                            return Err(broken("bad ZPAQ fragment table"));
                        }
                        let bsize = le32(&os) as u64;
                        let bi = ix.blocks.len();
                        let mut usize_total = 8u64;
                        for i in 0..n {
                            let id = num as usize + i;
                            if ix.frags.len() <= id {
                                ix.frags.resize(id + 1, Frag::default());
                            }
                            let rec = &os[4 + i * 24..4 + (i + 1) * 24];
                            let f = &mut ix.frags[id];
                            f.sha1.copy_from_slice(&rec[..20]);
                            let size = le32(&rec[20..]);
                            if size > 0x7fff_ffff {
                                return Err(broken("ZPAQ fragment too big"));
                            }
                            f.usize = size as i64;
                            f.block = bi;
                            usize_total += size as u64 + 4;
                        }
                        ix.blocks.push(DBlock {
                            offset: data_offset,
                            start: num as u32,
                            frags: n as u32,
                            bsize,
                            usize: usize_total,
                        });
                        data_offset += bsize;
                    }
                    b'i' => {
                        let mut s = &os[..];
                        while s.len() >= 9 {
                            let date = le64(s);
                            s = &s[8..];
                            let Some(len) = s.iter().position(|&c| c == 0) else {
                                return Err(broken("ZPAQ file name too long"));
                            };
                            let fname = String::from_utf8_lossy(&s[..len]).into_owned();
                            s = &s[len + 1..];
                            if date == 0 {
                                ix.files.remove(&fname);
                                continue;
                            }
                            if s.len() < 4 {
                                return Err(broken("missing ZPAQ attributes"));
                            }
                            let na = le32(s) as usize;
                            s = &s[4..];
                            if na > s.len() || na > 65535 {
                                return Err(broken("ZPAQ attributes too long"));
                            }
                            let mut attr = 0u64;
                            for (i, &b) in s[..na].iter().enumerate().take(8) {
                                attr |= (b as u64) << (i * 8);
                            }
                            s = &s[na..];
                            if s.len() < 4 {
                                return Err(broken("missing ZPAQ fragment list"));
                            }
                            let ni = le32(s) as usize;
                            s = &s[4..];
                            if ni > s.len() / 4 {
                                return Err(broken("ZPAQ fragment list too long"));
                            }
                            let ptrs: Vec<u32> = (0..ni).map(|i| le32(&s[i * 4..])).collect();
                            s = &s[ni * 4..];
                            ix.files.insert(
                                fname,
                                FileRec {
                                    date,
                                    attr,
                                    data: Data::Frags(ptrs),
                                    size: None,
                                },
                            );
                        }
                    }
                    b'd' => {}
                    _ => return Err(broken("unexpected ZPAQ journaling block")),
                }
            } else {
                // Streaming format: a named segment starts a file, unnamed
                // ones continue the previous file.
                if journaling {
                    return Err(broken("mixed journaling and streaming ZPAQ archive"));
                }
                streaming_block = true;
                ix.streaming = true;
                br.segment_end(src)?;
                let named = !name.is_empty();
                if named {
                    last_file = name.clone();
                }
                let loc = SegLoc {
                    block: block_start,
                    seg: seg_no,
                };
                if named || first_seg {
                    let (date, attr, size) = parse_stream_comment(&comment);
                    ix.files.insert(
                        last_file.clone(),
                        FileRec {
                            date,
                            attr,
                            data: Data::Stream(vec![loc]),
                            size,
                        },
                    );
                } else if let Some(rec) = ix.files.get_mut(&last_file) {
                    if let Data::Stream(v) = &mut rec.data {
                        v.push(loc);
                    }
                    // Older tools store each segment's size in its comment.
                    let (_, _, more) = parse_stream_comment(&comment);
                    rec.size = match (rec.size, more) {
                        (Some(a), Some(b)) => Some(a + b),
                        _ => None,
                    };
                }
            }
            seg_no += 1;
            first_seg = false;
        }
        if streaming_block {
            ix.stream_bytes += src.tell().saturating_sub(block_start);
        }
    }
    Ok(ix)
}

/// Comments of streaming segments: zpaq 7 writes "date [attr]" (like
/// "20240102030405 w32"); older tools write the uncompressed size.
fn parse_stream_comment(comment: &[u8]) -> (i64, u64, Option<u64>) {
    let text = String::from_utf8_lossy(comment);
    let mut parts = text.split_whitespace();
    let mut date = -1i64;
    let mut attr = 0u64;
    let mut size = None;
    if let Some(first) = parts.next() {
        if let Some(v) = digits(first.as_bytes()) {
            if first.len() == 14 && plausible_date(v) {
                date = v as i64;
            } else {
                size = Some(v);
            }
        }
    }
    if let Some(second) = parts.next() {
        let b = second.as_bytes();
        if b.len() > 1 && (b[0] == b'w' || b[0] == b'u') {
            if let Some(v) = digits(&b[1..]) {
                attr = b[0] as u64 | (v << 8);
            }
        }
    }
    (date, attr, size)
}

// ---------------------------------------------------------------------------
// Names, dates, attributes
// ---------------------------------------------------------------------------

/// Archive name for display: '/' separated, drive letter colon dropped
/// ("C:/x" -> "C/x"), no leading slash.
fn display_name(raw: &str) -> String {
    let mut s = raw.replace('\\', "/");
    let b = s.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        s = if b.len() > 2 && b[2] != b'/' {
            format!("{}/{}", &s[..1], &s[2..])
        } else {
            format!("{}{}", &s[..1], &s[2..])
        };
    }
    s.trim_start_matches('/').to_string()
}

fn date_parts(d: i64) -> Option<chrono::NaiveDateTime> {
    if d <= 0 {
        return None;
    }
    let sec = (d % 100) as u32;
    let min = (d / 100 % 100) as u32;
    let hour = (d / 10_000 % 100) as u32;
    let day = (d / 1_000_000 % 100) as u32;
    let month = (d / 100_000_000 % 100) as u32;
    let year = (d / 10_000_000_000) as i32;
    chrono::NaiveDate::from_ymd_opt(year, month, day)?.and_hms_opt(hour, min, sec)
}

/// Unix time of a decimal UTC date.
fn unix_time(d: i64) -> Option<i64> {
    date_parts(d).map(|n| n.and_utc().timestamp())
}

struct Item {
    name: String,
    rec: FileRec,
    is_dir: bool,
    size: Option<u64>,
}

/// Latest version of every file, sorted by name, with display names.
fn items(ix: &Index) -> Vec<Item> {
    let mut out = Vec::with_capacity(ix.files.len());
    for (raw, rec) in &ix.files {
        let name = display_name(raw);
        if name.is_empty() || name == "/" {
            continue;
        }
        let is_dir = name.ends_with('/');
        let size = match &rec.data {
            Data::Frags(ptrs) => {
                let mut total = 0u64;
                let mut known = true;
                for &p in ptrs {
                    match ix.frags.get(p as usize) {
                        Some(f) if p > 0 && f.usize >= 0 => total += f.usize as u64,
                        _ => known = false,
                    }
                }
                known.then_some(total)
            }
            Data::Stream(_) => rec.size,
        };
        out.push(Item {
            name,
            rec: rec.clone(),
            is_dir,
            size,
        });
    }
    out
}

fn packed_size(ix: &Index, rec: &FileRec) -> u64 {
    let Data::Frags(ptrs) = &rec.data else {
        return 0;
    };
    let mut packed = 0f64;
    for &p in ptrs {
        if let Some(f) = ix.frags.get(p as usize) {
            if let Some(b) = ix.blocks.get(f.block) {
                if b.usize > 0 && f.usize > 0 {
                    packed += f.usize as f64 * b.bsize as f64 / b.usize as f64;
                }
            }
        }
    }
    packed.round() as u64
}

fn default_name(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "data".into())
}

fn load(path: &Path) -> Result<(Src<File>, Index)> {
    let mut src = open_src(path)?;
    let ix = read_index(&mut src, &default_name(path))?;
    Ok((src, ix))
}

// ---------------------------------------------------------------------------
// Reading file contents
// ---------------------------------------------------------------------------

/// Decoded `d` block: the fragments it holds, back to back.
struct BlockData {
    data: Vec<u8>,
    /// Offset of fragment `start + i` in `data`.
    offs: Vec<usize>,
}

/// Fetches fragments, decoding every needed `d` block once and keeping it
/// only while later reads still need it.
struct FragStore<'a, R> {
    src: Src<R>,
    ix: &'a Index,
    /// Per block: number of fragments (from its start) that must be decoded.
    need: Vec<u32>,
    /// Per block: fragment references still to be read.
    refs: Vec<usize>,
    cache: HashMap<usize, Rc<BlockData>>,
    job: Option<&'a Job>,
    /// Streaming cursor: decoder positioned inside a block.
    stream: Option<StreamPos>,
}

struct StreamPos {
    block: u64,
    next_seg: u32,
    /// A segment was started and not finished (its reader stopped early).
    open: bool,
    br: BlockReader,
}

impl<'a, R: Read + Seek> FragStore<'a, R> {
    fn new(src: Src<R>, ix: &'a Index, files: &[&FileRec], job: Option<&'a Job>) -> Self {
        let mut need = vec![0u32; ix.blocks.len()];
        let mut refs = vec![0usize; ix.blocks.len()];
        for rec in files {
            if let Data::Frags(ptrs) = &rec.data {
                for &p in ptrs {
                    if let Some(f) = ix.frags.get(p as usize) {
                        if let Some(b) = ix.blocks.get(f.block) {
                            refs[f.block] += 1;
                            let k = p - b.start + 1;
                            need[f.block] = need[f.block].max(k);
                        }
                    }
                }
            }
        }
        FragStore {
            src,
            ix,
            need,
            refs,
            cache: HashMap::new(),
            job,
            stream: None,
        }
    }

    fn check(&self) -> Result<()> {
        match self.job {
            Some(j) => j.check(),
            None => Ok(()),
        }
    }

    /// Fragment `id` as (block data, start, len).
    fn frag(&mut self, id: u32) -> Result<(Rc<BlockData>, usize, usize)> {
        let ix = self.ix;
        let f = ix
            .frags
            .get(id as usize)
            .filter(|_| id > 0)
            .ok_or_else(|| broken(format!("ZPAQ fragment {id} is missing")))?;
        if f.usize < 0 {
            return Err(broken("ZPAQ fragment size is unknown"));
        }
        let bi = f.block;
        let b = ix
            .blocks
            .get(bi)
            .ok_or_else(|| broken(format!("ZPAQ fragment {id} has no data block")))?;
        let data = match self.cache.get(&bi) {
            Some(d) => d.clone(),
            None => {
                let d = Rc::new(self.decode_block(bi)?);
                self.cache.insert(bi, d.clone());
                d
            }
        };
        let k = (id - b.start) as usize;
        let start = data.offs[k];
        let len = f.usize as usize;
        if self.refs[bi] > 0 {
            self.refs[bi] -= 1;
        }
        if self.refs[bi] == 0 {
            self.cache.remove(&bi);
        }
        Ok((data, start, len))
    }

    fn decode_block(&mut self, bi: usize) -> Result<BlockData> {
        let ix = self.ix;
        let b = &ix.blocks[bi];
        let count = (self.need[bi].max(1)).min(b.frags) as usize;
        let mut offs = Vec::with_capacity(count);
        let mut total = 0usize;
        for i in 0..count {
            let f = &ix.frags[b.start as usize + i];
            offs.push(total);
            total += f.usize.max(0) as usize;
        }
        self.src.seek(b.offset)?;
        let mut br = BlockReader::find(&mut self.src)?
            .ok_or_else(|| broken("ZPAQ data block not found"))?;
        let mut out: Vec<u8> = Vec::new();
        out.try_reserve_exact(total + 1024).map_err(|_| {
            SzError::Unsupported("not enough memory for this ZPAQ block".into())
        })?;
        while br.next_segment(&mut self.src)?.is_some() {
            while out.len() < total && br.decompress(&mut self.src, 1 << 14, &mut out)? {
                self.check()?;
            }
            if out.len() >= total {
                break;
            }
            br.segment_end(&mut self.src)?;
        }
        if out.len() < total {
            return Err(broken("unexpected end of ZPAQ compressed data"));
        }
        out.truncate(total);
        for i in 0..count {
            let f = &ix.frags[b.start as usize + i];
            let s = offs[i];
            if sha1_of(&out[s..s + f.usize as usize]) != f.sha1 {
                return Err(broken(format!(
                    "ZPAQ fragment {} checksum error",
                    b.start as usize + i
                )));
            }
        }
        Ok(BlockData { data: out, offs })
    }

    /// Put the streaming cursor at the start of segment `loc` (its header
    /// read), decoding earlier segments of the same block when needed.
    fn stream_seek(&mut self, loc: SegLoc) -> Result<()> {
        let reuse = matches!(&self.stream,
            Some(s) if s.block == loc.block && !s.open && s.next_seg <= loc.seg);
        if !reuse {
            self.stream = None;
            self.src.seek(loc.block)?;
            let br = BlockReader::find(&mut self.src)?
                .ok_or_else(|| broken("ZPAQ block not found"))?;
            self.stream = Some(StreamPos {
                block: loc.block,
                next_seg: 0,
                open: false,
                br,
            });
        }
        let src = &mut self.src;
        let job = self.job;
        let sp = self.stream.as_mut().expect("stream cursor");
        let mut sink = Vec::new();
        while sp.next_seg < loc.seg {
            if sp.br.next_segment(src)?.is_none() {
                return Err(broken("ZPAQ segment not found"));
            }
            while sp.br.decompress(src, 1 << 14, &mut sink)? {
                sink.clear();
                if let Some(j) = job {
                    j.check()?;
                }
            }
            sp.br.segment_end(src)?;
            sp.next_seg += 1;
        }
        if sp.br.next_segment(src)?.is_none() {
            return Err(broken("ZPAQ segment not found"));
        }
        sp.open = true;
        Ok(())
    }

    /// Decode more of the current streaming segment; false at its end
    /// (after verifying the checksum).
    fn stream_more(&mut self, out: &mut Vec<u8>, sha: &mut Sha1) -> Result<bool> {
        self.check()?;
        let src = &mut self.src;
        let sp = self.stream.as_mut().expect("stream cursor");
        let start = out.len();
        let more = sp.br.decompress(src, 1 << 14, out)?;
        sha.update(&out[start..]);
        if !more {
            let sum = sp.br.segment_end(src)?;
            sp.next_seg += 1;
            sp.open = false;
            let got = std::mem::replace(sha, Sha1::new());
            if let Some(sum) = sum {
                if got.finalize()[..] != sum[..] {
                    return Err(broken("ZPAQ segment checksum error"));
                }
            }
        }
        Ok(more)
    }
}

/// `Read` over one file's contents.
struct FileReader<'s, 'a, R> {
    store: &'s mut FragStore<'a, R>,
    data: &'s Data,
    next: usize,
    cur: Option<(Rc<BlockData>, usize, usize)>,
    /// Streaming: pending decoded bytes and whether a segment is open.
    pending: Vec<u8>,
    ppos: usize,
    seg_open: bool,
    sha: Sha1,
    err: Option<SzError>,
}

impl<'s, 'a, R: Read + Seek> FileReader<'s, 'a, R> {
    fn new(store: &'s mut FragStore<'a, R>, data: &'s Data) -> Self {
        FileReader {
            store,
            data,
            next: 0,
            cur: None,
            pending: Vec::new(),
            ppos: 0,
            seg_open: false,
            sha: Sha1::new(),
            err: None,
        }
    }

    fn fill(&mut self, buf: &mut [u8]) -> Result<usize> {
        match self.data {
            Data::Frags(ptrs) => loop {
                if let Some((d, start, len)) = &mut self.cur {
                    if *len > 0 {
                        let n = (*len).min(buf.len());
                        buf[..n].copy_from_slice(&d.data[*start..*start + n]);
                        *start += n;
                        *len -= n;
                        return Ok(n);
                    }
                }
                self.cur = None;
                let Some(&id) = ptrs.get(self.next) else {
                    return Ok(0);
                };
                self.next += 1;
                self.cur = Some(self.store.frag(id)?);
            },
            Data::Stream(segs) => loop {
                if self.ppos < self.pending.len() {
                    let n = (self.pending.len() - self.ppos).min(buf.len());
                    buf[..n].copy_from_slice(&self.pending[self.ppos..self.ppos + n]);
                    self.ppos += n;
                    return Ok(n);
                }
                self.pending.clear();
                self.ppos = 0;
                if !self.seg_open {
                    let Some(&loc) = segs.get(self.next) else {
                        return Ok(0);
                    };
                    self.next += 1;
                    self.store.stream_seek(loc)?;
                    self.seg_open = true;
                    self.sha = Sha1::new();
                }
                let more = self.store.stream_more(&mut self.pending, &mut self.sha)?;
                if !more {
                    self.seg_open = false;
                }
            },
        }
    }
}

impl<R: Read + Seek> Read for FileReader<'_, '_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        match self.fill(buf) {
            Ok(n) => Ok(n),
            Err(e) => {
                let msg = e.to_string();
                self.err = Some(e);
                Err(io::Error::other(msg))
            }
        }
    }
}

/// Order in which files are read: by position of their data in the
/// archive, so blocks are decoded once and released quickly.
fn data_key(rec: &FileRec) -> (u64, u32) {
    match &rec.data {
        Data::Frags(p) => (p.first().copied().unwrap_or(0) as u64, 0),
        Data::Stream(s) => s.first().map(|l| (l.block, l.seg)).unwrap_or((0, 0)),
    }
}

/// Measure streaming files whose size is not stored, for small archives.
fn measure_stream_sizes(path: &Path, ix: &Index, list: &mut [Item]) -> Result<()> {
    if !ix.streaming || ix.stream_bytes > MEASURE_LIMIT {
        return Ok(());
    }
    if list.iter().all(|it| it.is_dir || it.size.is_some()) {
        return Ok(());
    }
    let src = open_src(path)?;
    let mut order: Vec<usize> = (0..list.len()).filter(|&i| !list[i].is_dir).collect();
    order.sort_by_key(|&i| data_key(&list[i].rec));
    let recs: Vec<&FileRec> = order.iter().map(|&i| &list[i].rec).collect();
    let mut store = FragStore::new(src, ix, &recs, None);
    let mut sizes = Vec::new();
    let mut buf = vec![0u8; 1 << 16];
    for &i in &order {
        let mut rd = FileReader::new(&mut store, &list[i].rec.data);
        let mut total = 0u64;
        loop {
            match rd.fill(&mut buf)? {
                0 => break,
                n => total += n as u64,
            }
        }
        sizes.push((i, total));
    }
    for (i, s) in sizes {
        list[i].size = Some(s);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Backend interface
// ---------------------------------------------------------------------------

pub fn list(path: &Path, _ctx: &ReadCtx) -> Result<(Vec<Entry>, Option<String>, bool)> {
    let (_, ix) = load(path)?;
    let mut list = items(&ix);
    measure_stream_sizes(path, &ix, &mut list)?;
    let mut entries = Vec::with_capacity(list.len());
    for (i, it) in list.iter().enumerate() {
        let mut e = Entry::new(i, it.name.clone());
        e.is_dir = it.is_dir;
        e.size = if it.is_dir { 0 } else { it.size.unwrap_or(0) };
        e.packed = packed_size(&ix, &it.rec);
        e.method = "ZPAQ".into();
        e.modified = date_parts(it.rec.date)
            .map(|n| n.and_utc().with_timezone(&chrono::Local));
        let attr = it.rec.attr;
        match (attr & 255) as u8 {
            b'w' => e.attributes = Some((attr >> 8) as u32),
            b'u' => {
                let mode = ((attr >> 8) & 0xFFFF_FFFF) as u32;
                e.extra.push(format!("mode {:o}", mode));
            }
            _ => {}
        }
        if !it.is_dir && it.size.is_none() {
            e.extra.push("size unknown (streaming ZPAQ)".into());
        }
        entries.push(e);
    }
    // ZPAQ always models a whole block at once.
    Ok((entries, None, true))
}

/// Selected items in data order (folders first).
fn selected<'i>(list: &'i [Item], pick: impl Fn(&str) -> bool) -> Vec<&'i Item> {
    let mut out: Vec<&Item> = list.iter().filter(|it| pick(&it.name)).collect();
    out.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| data_key(&a.rec).cmp(&data_key(&b.rec)))
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

pub fn extract(info: &ArchiveInfo, plan: &ExtractPlan, job: &Job) -> Result<Stats> {
    let (src, ix) = load(&info.path)?;
    let list = items(&ix);
    let chosen = selected(&list, |n| plan.selects(n));
    let recs: Vec<&FileRec> = chosen.iter().filter(|it| !it.is_dir).map(|it| &it.rec).collect();
    let mut store = FragStore::new(src, &ix, &recs, Some(job));
    let mut stats = Stats::default();
    for it in chosen {
        job.check()?;
        let size = it.size.unwrap_or(0);
        job.file_started(&it.name, size);
        let mtime = unix_time(it.rec.date);
        let mut rd = FileReader::new(&mut store, &it.rec.data);
        let res = if it.is_dir {
            save_stream(job, &plan.dest, &it.name, true, 0, mtime, plan.flat, plan.overwrite, io::empty())
        } else {
            save_stream(job, &plan.dest, &it.name, false, size, mtime, plan.flat, plan.overwrite, &mut rd)
        };
        let out = match res {
            Ok(o) => o,
            Err(e) => {
                if job.is_cancelled() {
                    return Err(SzError::Cancelled);
                }
                return Err(rd.err.take().unwrap_or(e));
            }
        };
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
    let (src, ix) = load(&info.path)?;
    let list = items(&ix);
    let chosen = selected(&list, |_| true);
    let recs: Vec<&FileRec> = chosen.iter().filter(|it| !it.is_dir).map(|it| &it.rec).collect();
    let mut store = FragStore::new(src, &ix, &recs, Some(job));
    let mut stats = Stats::default();
    let mut buf = vec![0u8; 128 * 1024];
    for it in chosen {
        job.check()?;
        job.file_started(&it.name, it.size.unwrap_or(0));
        if !it.is_dir {
            let mut rd = FileReader::new(&mut store, &it.rec.data);
            let mut total = 0u64;
            loop {
                job.check()?;
                match rd.fill(&mut buf)? {
                    0 => break,
                    n => {
                        total += n as u64;
                        job.add_bytes(n as u64);
                    }
                }
            }
            if let Some(s) = it.size {
                if s != total {
                    return Err(broken(format!("{}: size mismatch", it.name)));
                }
            }
            stats.bytes += total;
        }
        stats.files += 1;
        job.file_done();
    }
    Ok(stats)
}

pub fn read_entry(info: &ArchiveInfo, name: &str) -> Result<Vec<u8>> {
    let (src, ix) = load(&info.path)?;
    let list = items(&ix);
    let it = list
        .iter()
        .find(|it| it.name == name)
        .ok_or_else(|| SzError::Format("File not found inside the archive".into()))?;
    let mut out = Vec::new();
    if it.is_dir {
        return Ok(out);
    }
    let mut store = FragStore::new(src, &ix, &[&it.rec], None);
    let mut rd = FileReader::new(&mut store, &it.rec.data);
    let mut buf = vec![0u8; 1 << 16];
    loop {
        match rd.fill(&mut buf)? {
            0 => break,
            n => out.extend_from_slice(&buf[..n]),
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Tables from libzpaq 7.15 (public domain)
// ---------------------------------------------------------------------------

// State table: STATE_TABLE[state*4] -> next state if 0, next if 1, n0, n1.
// SQUASH_MID: the middle 1344 entries of squash(), 32768/(1+exp(-x/64)).
// STRETCH_COUNTS: how many times each value appears in the top half of
// stretch(), its inverse.
const STATE_TABLE: [u8; 1024] = [
    1, 2, 0, 0, 3, 5, 1, 0, 4, 6, 0, 1, 7, 9, 2, 0,
    8, 11, 1, 1, 8, 11, 1, 1, 10, 12, 0, 2, 13, 15, 3, 0,
    14, 17, 2, 1, 14, 17, 2, 1, 16, 19, 1, 2, 16, 19, 1, 2,
    18, 20, 0, 3, 21, 23, 4, 0, 22, 25, 3, 1, 22, 25, 3, 1,
    24, 27, 2, 2, 24, 27, 2, 2, 26, 29, 1, 3, 26, 29, 1, 3,
    28, 30, 0, 4, 31, 33, 5, 0, 32, 35, 4, 1, 32, 35, 4, 1,
    34, 37, 3, 2, 34, 37, 3, 2, 36, 39, 2, 3, 36, 39, 2, 3,
    38, 41, 1, 4, 38, 41, 1, 4, 40, 42, 0, 5, 43, 33, 6, 0,
    44, 47, 5, 1, 44, 47, 5, 1, 46, 49, 4, 2, 46, 49, 4, 2,
    48, 51, 3, 3, 48, 51, 3, 3, 50, 53, 2, 4, 50, 53, 2, 4,
    52, 55, 1, 5, 52, 55, 1, 5, 40, 56, 0, 6, 57, 45, 7, 0,
    58, 47, 6, 1, 58, 47, 6, 1, 60, 63, 5, 2, 60, 63, 5, 2,
    62, 65, 4, 3, 62, 65, 4, 3, 64, 67, 3, 4, 64, 67, 3, 4,
    66, 69, 2, 5, 66, 69, 2, 5, 52, 71, 1, 6, 52, 71, 1, 6,
    54, 72, 0, 7, 73, 59, 8, 0, 74, 61, 7, 1, 74, 61, 7, 1,
    76, 63, 6, 2, 76, 63, 6, 2, 78, 81, 5, 3, 78, 81, 5, 3,
    80, 83, 4, 4, 80, 83, 4, 4, 82, 85, 3, 5, 82, 85, 3, 5,
    66, 87, 2, 6, 66, 87, 2, 6, 68, 89, 1, 7, 68, 89, 1, 7,
    70, 90, 0, 8, 91, 59, 9, 0, 92, 77, 8, 1, 92, 77, 8, 1,
    94, 79, 7, 2, 94, 79, 7, 2, 96, 81, 6, 3, 96, 81, 6, 3,
    98, 101, 5, 4, 98, 101, 5, 4, 100, 103, 4, 5, 100, 103, 4, 5,
    82, 105, 3, 6, 82, 105, 3, 6, 84, 107, 2, 7, 84, 107, 2, 7,
    86, 109, 1, 8, 86, 109, 1, 8, 70, 110, 0, 9, 111, 59, 10, 0,
    112, 77, 9, 1, 112, 77, 9, 1, 114, 97, 8, 2, 114, 97, 8, 2,
    116, 99, 7, 3, 116, 99, 7, 3, 62, 101, 6, 4, 62, 101, 6, 4,
    80, 83, 5, 5, 80, 83, 5, 5, 100, 67, 4, 6, 100, 67, 4, 6,
    102, 119, 3, 7, 102, 119, 3, 7, 104, 121, 2, 8, 104, 121, 2, 8,
    86, 123, 1, 9, 86, 123, 1, 9, 70, 124, 0, 10, 125, 59, 11, 0,
    126, 77, 10, 1, 126, 77, 10, 1, 128, 97, 9, 2, 128, 97, 9, 2,
    60, 63, 8, 3, 60, 63, 8, 3, 66, 69, 3, 8, 66, 69, 3, 8,
    104, 131, 2, 9, 104, 131, 2, 9, 86, 133, 1, 10, 86, 133, 1, 10,
    70, 134, 0, 11, 135, 59, 12, 0, 136, 77, 11, 1, 136, 77, 11, 1,
    138, 97, 10, 2, 138, 97, 10, 2, 104, 141, 2, 10, 104, 141, 2, 10,
    86, 143, 1, 11, 86, 143, 1, 11, 70, 144, 0, 12, 145, 59, 13, 0,
    146, 77, 12, 1, 146, 77, 12, 1, 148, 97, 11, 2, 148, 97, 11, 2,
    104, 151, 2, 11, 104, 151, 2, 11, 86, 153, 1, 12, 86, 153, 1, 12,
    70, 154, 0, 13, 155, 59, 14, 0, 156, 77, 13, 1, 156, 77, 13, 1,
    158, 97, 12, 2, 158, 97, 12, 2, 104, 161, 2, 12, 104, 161, 2, 12,
    86, 163, 1, 13, 86, 163, 1, 13, 70, 164, 0, 14, 165, 59, 15, 0,
    166, 77, 14, 1, 166, 77, 14, 1, 168, 97, 13, 2, 168, 97, 13, 2,
    104, 171, 2, 13, 104, 171, 2, 13, 86, 173, 1, 14, 86, 173, 1, 14,
    70, 174, 0, 15, 175, 59, 16, 0, 176, 77, 15, 1, 176, 77, 15, 1,
    178, 97, 14, 2, 178, 97, 14, 2, 104, 181, 2, 14, 104, 181, 2, 14,
    86, 183, 1, 15, 86, 183, 1, 15, 70, 184, 0, 16, 185, 59, 17, 0,
    186, 77, 16, 1, 186, 77, 16, 1, 74, 97, 15, 2, 74, 97, 15, 2,
    104, 89, 2, 15, 104, 89, 2, 15, 86, 187, 1, 16, 86, 187, 1, 16,
    70, 188, 0, 17, 189, 59, 18, 0, 190, 77, 17, 1, 86, 191, 1, 17,
    70, 192, 0, 18, 193, 59, 19, 0, 194, 77, 18, 1, 86, 195, 1, 18,
    70, 196, 0, 19, 193, 59, 20, 0, 197, 77, 19, 1, 86, 198, 1, 19,
    70, 196, 0, 20, 199, 77, 20, 1, 86, 200, 1, 20, 201, 77, 21, 1,
    86, 202, 1, 21, 203, 77, 22, 1, 86, 204, 1, 22, 205, 77, 23, 1,
    86, 206, 1, 23, 207, 77, 24, 1, 86, 208, 1, 24, 209, 77, 25, 1,
    86, 210, 1, 25, 211, 77, 26, 1, 86, 212, 1, 26, 213, 77, 27, 1,
    86, 214, 1, 27, 215, 77, 28, 1, 86, 216, 1, 28, 217, 77, 29, 1,
    86, 218, 1, 29, 219, 77, 30, 1, 86, 220, 1, 30, 221, 77, 31, 1,
    86, 222, 1, 31, 223, 77, 32, 1, 86, 224, 1, 32, 225, 77, 33, 1,
    86, 226, 1, 33, 227, 77, 34, 1, 86, 228, 1, 34, 229, 77, 35, 1,
    86, 230, 1, 35, 231, 77, 36, 1, 86, 232, 1, 36, 233, 77, 37, 1,
    86, 234, 1, 37, 235, 77, 38, 1, 86, 236, 1, 38, 237, 77, 39, 1,
    86, 238, 1, 39, 239, 77, 40, 1, 86, 240, 1, 40, 241, 77, 41, 1,
    86, 242, 1, 41, 243, 77, 42, 1, 86, 244, 1, 42, 245, 77, 43, 1,
    86, 246, 1, 43, 247, 77, 44, 1, 86, 248, 1, 44, 249, 77, 45, 1,
    86, 250, 1, 45, 251, 77, 46, 1, 86, 252, 1, 46, 253, 77, 47, 1,
    86, 254, 1, 47, 253, 77, 48, 1, 86, 254, 1, 48, 0, 0, 0, 0,
];

const SQUASH_MID: [u16; 1344] = [
    0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 3, 3, 3,
    3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3,
    4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 5, 5,
    5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 6, 6, 6, 6, 6, 6,
    6, 6, 6, 6, 7, 7, 7, 7, 7, 7, 7, 7, 8, 8, 8, 8,
    8, 8, 8, 8, 9, 9, 9, 9, 9, 9, 10, 10, 10, 10, 10, 10,
    10, 11, 11, 11, 11, 11, 12, 12, 12, 12, 12, 13, 13, 13, 13, 13,
    14, 14, 14, 14, 15, 15, 15, 15, 15, 16, 16, 16, 17, 17, 17, 17,
    18, 18, 18, 18, 19, 19, 19, 20, 20, 20, 21, 21, 21, 22, 22, 22,
    23, 23, 23, 24, 24, 25, 25, 25, 26, 26, 27, 27, 28, 28, 28, 29,
    29, 30, 30, 31, 31, 32, 32, 33, 33, 34, 34, 35, 36, 36, 37, 37,
    38, 38, 39, 40, 40, 41, 42, 42, 43, 44, 44, 45, 46, 46, 47, 48,
    49, 49, 50, 51, 52, 53, 54, 54, 55, 56, 57, 58, 59, 60, 61, 62,
    63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 76, 77, 78, 79,
    81, 82, 83, 84, 86, 87, 88, 90, 91, 93, 94, 96, 97, 99, 100, 102,
    103, 105, 107, 108, 110, 112, 114, 115, 117, 119, 121, 123, 125, 127, 129, 131,
    133, 135, 137, 139, 141, 144, 146, 148, 151, 153, 155, 158, 160, 163, 165, 168,
    171, 173, 176, 179, 182, 184, 187, 190, 193, 196, 199, 202, 206, 209, 212, 215,
    219, 222, 226, 229, 233, 237, 240, 244, 248, 252, 256, 260, 264, 268, 272, 276,
    281, 285, 289, 294, 299, 303, 308, 313, 318, 323, 328, 333, 338, 343, 349, 354,
    360, 365, 371, 377, 382, 388, 394, 401, 407, 413, 420, 426, 433, 440, 446, 453,
    460, 467, 475, 482, 490, 497, 505, 513, 521, 529, 537, 545, 554, 562, 571, 580,
    589, 598, 607, 617, 626, 636, 646, 656, 666, 676, 686, 697, 708, 719, 730, 741,
    752, 764, 776, 788, 800, 812, 825, 837, 850, 863, 876, 890, 903, 917, 931, 946,
    960, 975, 990, 1005, 1020, 1036, 1051, 1067, 1084, 1100, 1117, 1134, 1151, 1169, 1186, 1204,
    1223, 1241, 1260, 1279, 1298, 1318, 1338, 1358, 1379, 1399, 1421, 1442, 1464, 1486, 1508, 1531,
    1554, 1577, 1600, 1624, 1649, 1673, 1698, 1724, 1749, 1775, 1802, 1829, 1856, 1883, 1911, 1940,
    1968, 1998, 2027, 2057, 2087, 2118, 2149, 2181, 2213, 2245, 2278, 2312, 2345, 2380, 2414, 2450,
    2485, 2521, 2558, 2595, 2633, 2671, 2709, 2748, 2788, 2828, 2869, 2910, 2952, 2994, 3037, 3080,
    3124, 3168, 3213, 3259, 3305, 3352, 3399, 3447, 3496, 3545, 3594, 3645, 3696, 3747, 3799, 3852,
    3906, 3960, 4014, 4070, 4126, 4182, 4240, 4298, 4356, 4416, 4476, 4537, 4598, 4660, 4723, 4786,
    4851, 4916, 4981, 5048, 5115, 5183, 5251, 5320, 5390, 5461, 5533, 5605, 5678, 5752, 5826, 5901,
    5977, 6054, 6131, 6210, 6289, 6369, 6449, 6530, 6613, 6695, 6779, 6863, 6949, 7035, 7121, 7209,
    7297, 7386, 7476, 7566, 7658, 7750, 7842, 7936, 8030, 8126, 8221, 8318, 8415, 8513, 8612, 8712,
    8812, 8913, 9015, 9117, 9221, 9324, 9429, 9534, 9640, 9747, 9854, 9962, 10071, 10180, 10290, 10401,
    10512, 10624, 10737, 10850, 10963, 11078, 11192, 11308, 11424, 11540, 11658, 11775, 11893, 12012, 12131, 12251,
    12371, 12491, 12612, 12734, 12856, 12978, 13101, 13224, 13347, 13471, 13595, 13719, 13844, 13969, 14095, 14220,
    14346, 14472, 14599, 14725, 14852, 14979, 15106, 15233, 15361, 15488, 15616, 15744, 15872, 16000, 16128, 16256,
    16384, 16511, 16639, 16767, 16895, 17023, 17151, 17279, 17406, 17534, 17661, 17788, 17915, 18042, 18168, 18295,
    18421, 18547, 18672, 18798, 18923, 19048, 19172, 19296, 19420, 19543, 19666, 19789, 19911, 20033, 20155, 20276,
    20396, 20516, 20636, 20755, 20874, 20992, 21109, 21227, 21343, 21459, 21575, 21689, 21804, 21917, 22030, 22143,
    22255, 22366, 22477, 22587, 22696, 22805, 22913, 23020, 23127, 23233, 23338, 23443, 23546, 23650, 23752, 23854,
    23955, 24055, 24155, 24254, 24352, 24449, 24546, 24641, 24737, 24831, 24925, 25017, 25109, 25201, 25291, 25381,
    25470, 25558, 25646, 25732, 25818, 25904, 25988, 26072, 26154, 26237, 26318, 26398, 26478, 26557, 26636, 26713,
    26790, 26866, 26941, 27015, 27089, 27162, 27234, 27306, 27377, 27447, 27516, 27584, 27652, 27719, 27786, 27851,
    27916, 27981, 28044, 28107, 28169, 28230, 28291, 28351, 28411, 28469, 28527, 28585, 28641, 28697, 28753, 28807,
    28861, 28915, 28968, 29020, 29071, 29122, 29173, 29222, 29271, 29320, 29368, 29415, 29462, 29508, 29554, 29599,
    29643, 29687, 29730, 29773, 29815, 29857, 29898, 29939, 29979, 30019, 30058, 30096, 30134, 30172, 30209, 30246,
    30282, 30317, 30353, 30387, 30422, 30455, 30489, 30522, 30554, 30586, 30618, 30649, 30680, 30710, 30740, 30769,
    30799, 30827, 30856, 30884, 30911, 30938, 30965, 30992, 31018, 31043, 31069, 31094, 31118, 31143, 31167, 31190,
    31213, 31236, 31259, 31281, 31303, 31325, 31346, 31368, 31388, 31409, 31429, 31449, 31469, 31488, 31507, 31526,
    31544, 31563, 31581, 31598, 31616, 31633, 31650, 31667, 31683, 31700, 31716, 31731, 31747, 31762, 31777, 31792,
    31807, 31821, 31836, 31850, 31864, 31877, 31891, 31904, 31917, 31930, 31942, 31955, 31967, 31979, 31991, 32003,
    32015, 32026, 32037, 32048, 32059, 32070, 32081, 32091, 32101, 32111, 32121, 32131, 32141, 32150, 32160, 32169,
    32178, 32187, 32196, 32205, 32213, 32222, 32230, 32238, 32246, 32254, 32262, 32270, 32277, 32285, 32292, 32300,
    32307, 32314, 32321, 32327, 32334, 32341, 32347, 32354, 32360, 32366, 32373, 32379, 32385, 32390, 32396, 32402,
    32407, 32413, 32418, 32424, 32429, 32434, 32439, 32444, 32449, 32454, 32459, 32464, 32468, 32473, 32478, 32482,
    32486, 32491, 32495, 32499, 32503, 32507, 32511, 32515, 32519, 32523, 32527, 32530, 32534, 32538, 32541, 32545,
    32548, 32552, 32555, 32558, 32561, 32565, 32568, 32571, 32574, 32577, 32580, 32583, 32585, 32588, 32591, 32594,
    32596, 32599, 32602, 32604, 32607, 32609, 32612, 32614, 32616, 32619, 32621, 32623, 32626, 32628, 32630, 32632,
    32634, 32636, 32638, 32640, 32642, 32644, 32646, 32648, 32650, 32652, 32653, 32655, 32657, 32659, 32660, 32662,
    32664, 32665, 32667, 32668, 32670, 32671, 32673, 32674, 32676, 32677, 32679, 32680, 32681, 32683, 32684, 32685,
    32686, 32688, 32689, 32690, 32691, 32693, 32694, 32695, 32696, 32697, 32698, 32699, 32700, 32701, 32702, 32703,
    32704, 32705, 32706, 32707, 32708, 32709, 32710, 32711, 32712, 32713, 32713, 32714, 32715, 32716, 32717, 32718,
    32718, 32719, 32720, 32721, 32721, 32722, 32723, 32723, 32724, 32725, 32725, 32726, 32727, 32727, 32728, 32729,
    32729, 32730, 32730, 32731, 32731, 32732, 32733, 32733, 32734, 32734, 32735, 32735, 32736, 32736, 32737, 32737,
    32738, 32738, 32739, 32739, 32739, 32740, 32740, 32741, 32741, 32742, 32742, 32742, 32743, 32743, 32744, 32744,
    32744, 32745, 32745, 32745, 32746, 32746, 32746, 32747, 32747, 32747, 32748, 32748, 32748, 32749, 32749, 32749,
    32749, 32750, 32750, 32750, 32750, 32751, 32751, 32751, 32752, 32752, 32752, 32752, 32752, 32753, 32753, 32753,
    32753, 32754, 32754, 32754, 32754, 32754, 32755, 32755, 32755, 32755, 32755, 32756, 32756, 32756, 32756, 32756,
    32757, 32757, 32757, 32757, 32757, 32757, 32757, 32758, 32758, 32758, 32758, 32758, 32758, 32759, 32759, 32759,
    32759, 32759, 32759, 32759, 32759, 32760, 32760, 32760, 32760, 32760, 32760, 32760, 32760, 32761, 32761, 32761,
    32761, 32761, 32761, 32761, 32761, 32761, 32761, 32762, 32762, 32762, 32762, 32762, 32762, 32762, 32762, 32762,
    32762, 32762, 32762, 32763, 32763, 32763, 32763, 32763, 32763, 32763, 32763, 32763, 32763, 32763, 32763, 32763,
    32763, 32764, 32764, 32764, 32764, 32764, 32764, 32764, 32764, 32764, 32764, 32764, 32764, 32764, 32764, 32764,
    32764, 32764, 32764, 32764, 32765, 32765, 32765, 32765, 32765, 32765, 32765, 32765, 32765, 32765, 32765, 32765,
    32765, 32765, 32765, 32765, 32765, 32765, 32765, 32765, 32765, 32765, 32765, 32765, 32765, 32765, 32766, 32766,
    32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766,
    32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766,
    32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766, 32766, 32767, 32767, 32767, 32767, 32767, 32767,
];

const STRETCH_COUNTS: [u8; 712] = [
    64, 128, 128, 128, 128, 128, 127, 128, 127, 128, 127, 127, 127, 127, 126, 126,
    126, 126, 126, 125, 125, 124, 125, 124, 123, 123, 123, 123, 122, 122, 121, 121,
    120, 120, 119, 119, 118, 118, 118, 116, 117, 115, 116, 114, 114, 113, 113, 112,
    112, 111, 110, 110, 109, 108, 108, 107, 106, 106, 105, 104, 104, 102, 103, 101,
    101, 100, 99, 98, 98, 97, 96, 96, 94, 94, 94, 92, 92, 91, 90, 89,
    89, 88, 87, 86, 86, 84, 84, 84, 82, 82, 81, 80, 79, 79, 78, 77,
    76, 76, 75, 74, 73, 73, 72, 71, 70, 70, 69, 68, 67, 67, 66, 65,
    65, 64, 63, 62, 62, 61, 61, 59, 59, 59, 57, 58, 56, 56, 55, 54,
    54, 53, 52, 52, 51, 51, 50, 49, 49, 48, 48, 47, 47, 45, 46, 44,
    45, 43, 43, 43, 42, 41, 41, 40, 40, 40, 39, 38, 38, 37, 37, 36,
    36, 36, 35, 34, 34, 34, 33, 32, 33, 32, 31, 31, 30, 31, 29, 30,
    28, 29, 28, 28, 27, 27, 27, 26, 26, 25, 26, 24, 25, 24, 24, 23,
    23, 23, 23, 22, 22, 21, 22, 21, 20, 21, 20, 19, 20, 19, 19, 19,
    18, 18, 18, 18, 17, 17, 17, 17, 16, 16, 16, 16, 15, 15, 15, 15,
    15, 14, 14, 14, 14, 13, 14, 13, 13, 13, 12, 13, 12, 12, 12, 11,
    12, 11, 11, 11, 11, 11, 10, 11, 10, 10, 10, 10, 9, 10, 9, 9,
    9, 9, 9, 8, 9, 8, 9, 8, 8, 8, 7, 8, 8, 7, 7, 8,
    7, 7, 7, 6, 7, 7, 6, 6, 7, 6, 6, 6, 6, 6, 6, 5,
    6, 5, 6, 5, 5, 5, 5, 5, 5, 5, 5, 5, 4, 5, 4, 5,
    4, 4, 5, 4, 4, 4, 4, 4, 4, 3, 4, 4, 3, 4, 4, 3,
    3, 4, 3, 3, 3, 4, 3, 3, 3, 3, 3, 3, 2, 3, 3, 3,
    2, 3, 2, 3, 3, 2, 2, 3, 2, 2, 3, 2, 2, 2, 2, 3,
    2, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 1, 2, 2, 2, 1,
    2, 1, 2, 2, 1, 2, 1, 2, 1, 1, 2, 1, 1, 2, 1, 1,
    2, 1, 1, 1, 1, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 1, 1, 0,
    1, 1, 1, 0, 1, 1, 1, 0, 1, 1, 0, 1, 1, 0, 1, 0,
    1, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1,
    0, 1, 0, 1, 0, 1, 0, 0, 1, 0, 1, 0, 0, 1, 0, 1,
    0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 0, 1,
    0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0,
    0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0,
    0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0,
    1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 1, 0,
];

#[cfg(test)]
mod tests {
    //! Round trips through a test-only encoder that mirrors libzpaq's
    //! `Encoder` and `Compressor`, using the same predictor. These check
    //! every component and both coding paths for self-consistency; the
    //! integration tests in `tests/zpaq_read.rs` check real zpaq output.

    use super::*;
    use std::io::Cursor;
    use std::sync::Arc;

    // libzpaq's built-in models (min.cfg, mid.cfg, max.cfg).
    const MODEL1: &[u8] = &[
        26, 0, 1, 2, 0, 0, 2, 3, 16, 8, 19, 0, 0, 96, 4, 28, 59, 10, 59, 112, 25, 10, 59, 10, 59,
        112, 56, 0,
    ];
    const MODEL2: &[u8] = &[
        69, 0, 3, 3, 0, 0, 8, 3, 5, 8, 13, 0, 8, 17, 1, 8, 18, 2, 8, 18, 3, 8, 19, 4, 4, 22, 24, 7,
        16, 0, 7, 24, 255, 0, 17, 104, 74, 4, 95, 1, 59, 112, 10, 25, 59, 112, 10, 25, 59, 112, 10,
        25, 59, 112, 10, 25, 59, 112, 10, 25, 59, 10, 59, 112, 25, 69, 207, 8, 112, 56, 0,
    ];
    const MODEL3: &[u8] = &[
        196, 0, 5, 9, 0, 0, 22, 1, 160, 3, 5, 8, 13, 1, 8, 16, 2, 8, 18, 3, 8, 19, 4, 8, 19, 5, 8,
        20, 6, 4, 22, 24, 3, 17, 8, 19, 9, 3, 13, 3, 13, 3, 13, 3, 14, 7, 16, 0, 15, 24, 255, 7, 8,
        0, 16, 10, 255, 6, 0, 15, 16, 24, 0, 9, 8, 17, 32, 255, 6, 8, 17, 18, 16, 255, 9, 16, 19,
        32, 255, 6, 0, 19, 20, 16, 0, 0, 17, 104, 74, 4, 95, 2, 59, 112, 10, 25, 59, 112, 10, 25,
        59, 112, 10, 25, 59, 112, 10, 25, 59, 112, 10, 25, 59, 10, 59, 112, 10, 25, 59, 112, 10,
        25, 69, 183, 32, 239, 64, 47, 14, 231, 91, 47, 10, 25, 60, 26, 48, 134, 151, 20, 112, 63,
        9, 70, 223, 0, 39, 3, 25, 112, 26, 52, 25, 25, 74, 10, 4, 59, 112, 25, 10, 4, 59, 112, 25,
        10, 4, 59, 112, 25, 65, 143, 212, 72, 4, 59, 112, 8, 143, 216, 8, 68, 175, 60, 60, 25, 69,
        207, 9, 112, 25, 25, 25, 25, 25, 112, 56, 0,
    ];
    /// One of every component type: CM ICM MATCH CONST AVG MIX2 ISSE MIX SSE.
    const ALL_COMPONENTS: &[u8] = &[
        63, 0, 4, 4, 0, 0, 9, //
        2, 8, 255, // 0 CM
        3, 6, // 1 ICM
        4, 8, 12, // 2 MATCH
        1, 160, // 3 CONST
        5, 0, 1, 128, // 4 AVG
        6, 4, 2, 4, 24, 255, // 5 MIX2
        8, 6, 5, // 6 ISSE
        7, 4, 0, 7, 24, 255, // 7 MIX
        9, 6, 7, 32, 255, // 8 SSE
        0, //
        28, 112, 25, 60, 25, 96, 9, 59, 112, 25, 112, 25, 112, 25, 112, 25, 112, 25, 112, 25, 112,
        56, 0,
    ];
    /// No components: stored (unmodeled) data.
    const STORED: &[u8] = &[7, 0, 0, 0, 0, 0, 0, 0, 0];
    /// PCOMP that XORs every byte with 0x55 (and outputs nothing at EOS).
    const PCOMP_XOR: &[u8] = &[239, 255, 39, 3, 199, 0x55, 57, 56];

    fn header(bytes: &[u8]) -> Zpaql {
        let mut src = Src::new(Cursor::new(bytes.to_vec()));
        let z = Zpaql::read(&mut src).unwrap();
        assert_eq!(src.tell(), bytes.len() as u64, "header length");
        z
    }

    struct Encoder {
        low: u32,
        high: u32,
        pr: Predictor,
        buf: Vec<u8>,
        out: Vec<u8>,
    }

    impl Encoder {
        fn new(hdr: &[u8]) -> Self {
            let pr = Predictor::new(header(hdr)).unwrap();
            let modeled = pr.is_modeled();
            Encoder {
                low: if modeled { 1 } else { 0 },
                high: 0xFFFF_FFFF,
                pr,
                buf: Vec::new(),
                out: Vec::new(),
            }
        }

        fn encode(&mut self, y: i32, p: u32) {
            let mid = self.low + (((self.high - self.low) as u64 * p as u64) >> 16) as u32;
            if y == 1 {
                self.high = mid;
            } else {
                self.low = mid + 1;
            }
            while (self.high ^ self.low) < 0x0100_0000 {
                self.out.push((self.high >> 24) as u8);
                self.high = (self.high << 8) | 255;
                self.low <<= 8;
                self.low += (self.low == 0) as u32;
            }
        }

        fn compress(&mut self, c: i32) {
            if self.pr.is_modeled() {
                if c == -1 {
                    self.encode(1, 0);
                } else {
                    self.encode(0, 0);
                    for i in (0..8).rev() {
                        let p = self.pr.predict() as u32 * 2 + 1;
                        let y = (c >> i) & 1;
                        self.encode(y, p);
                        self.pr.update(y).unwrap();
                    }
                }
            } else {
                if !self.buf.is_empty() && (c < 0 || self.buf.len() == 1 << 16) {
                    let n = self.buf.len() as u32;
                    self.out.extend_from_slice(&n.to_be_bytes());
                    self.out.append(&mut self.buf);
                }
                if c >= 0 {
                    self.buf.push(c as u8);
                }
            }
        }
    }

    struct Seg<'a> {
        name: &'a str,
        comment: String,
        data: &'a [u8],
    }

    /// One block in libzpaq's layout: tag, header, segments, end byte.
    fn block(hdr: &[u8], pcomp: Option<&[u8]>, segs: &[Seg]) -> Vec<u8> {
        let mut out = TAG.to_vec();
        out.extend_from_slice(b"zPQ");
        out.push(if hdr[6] == 0 { 2 } else { 1 });
        out.push(1);
        out.extend_from_slice(hdr);
        let mut enc = Encoder::new(hdr);
        for (i, s) in segs.iter().enumerate() {
            out.push(1);
            out.extend_from_slice(s.name.as_bytes());
            out.push(0);
            out.extend_from_slice(s.comment.as_bytes());
            out.push(0);
            out.push(0);
            if i == 0 {
                match pcomp {
                    Some(p) => {
                        enc.compress(1);
                        enc.compress((p.len() & 255) as i32);
                        enc.compress((p.len() >> 8) as i32);
                        for &b in p {
                            enc.compress(b as i32);
                        }
                    }
                    None => enc.compress(0),
                }
            }
            for &b in s.data {
                let b = if pcomp.is_some() { b ^ 0x55 } else { b };
                enc.compress(b as i32);
            }
            enc.compress(-1);
            out.append(&mut enc.out);
            out.extend_from_slice(&[0, 0, 0, 0, 253]);
            out.extend_from_slice(&sha1_of(s.data));
        }
        out.push(255);
        out
    }

    fn sample(n: usize, seed: u32) -> Vec<u8> {
        let text = b"The quick brown fox jumps over the lazy dog. ZPAQ test data 0123456789\n";
        let mut x = seed;
        let mut out = Vec::with_capacity(n);
        while out.len() < n {
            if (out.len() / 500) % 3 == 2 {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                out.push((x >> 16) as u8);
            } else {
                out.push(text[out.len() % text.len()]);
            }
        }
        out
    }

    fn write_tmp(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("superzip-zpaq-unit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        p
    }

    fn job() -> Job {
        Job::new(Arc::new(super::super::Progress::default()))
    }

    #[test]
    fn tables_match_libzpaq() {
        let t = tables();
        let mut stsum = 0u32;
        for i in (0..32768u32).rev() {
            stsum = stsum.wrapping_mul(3).wrapping_add(stretch(t, i) as u32);
        }
        let mut sqsum = 0u32;
        for i in (0..4096).rev() {
            sqsum = sqsum.wrapping_mul(3).wrapping_add(squash(t, i - 2048) as u32);
        }
        assert_eq!(stsum, 3_887_533_746);
        assert_eq!(sqsum, 2_278_286_169);
    }

    #[test]
    fn built_in_headers_parse() {
        for hdr in [MODEL1, MODEL2, MODEL3, ALL_COMPONENTS, STORED] {
            Predictor::new(header(hdr)).unwrap();
        }
    }

    /// Streaming archive: one block per model, two files per block, the
    /// second split over two segments.
    #[test]
    fn streaming_round_trip_every_model() {
        let cases: [(&str, &[u8], Option<&[u8]>); 7] = [
            ("stored", STORED, None),
            ("stored_pcomp", STORED, Some(PCOMP_XOR)),
            ("m1", MODEL1, None),
            ("m2", MODEL2, None),
            ("m3", MODEL3, None),
            ("all", ALL_COMPONENTS, None),
            ("all_pcomp", ALL_COMPONENTS, Some(PCOMP_XOR)),
        ];
        let mut arc = Vec::new();
        let mut expect = Vec::new();
        for (i, (tag, hdr, pcomp)) in cases.iter().enumerate() {
            let a = sample(3000 + i * 111, i as u32);
            let b = sample(5000, 99 + i as u32);
            let (b1, b2) = b.split_at(1234);
            let a_name = format!("{tag}/a.bin");
            let b_name = format!("{tag}/b.bin");
            arc.extend(block(
                hdr,
                *pcomp,
                &[
                    Seg { name: &a_name, comment: "20240102030405 w32".into(), data: &a },
                    Seg { name: &b_name, comment: "20240102030406".into(), data: b1 },
                    Seg { name: "", comment: String::new(), data: b2 },
                ],
            ));
            expect.push((a_name, a));
            expect.push((b_name, b));
        }
        let path = write_tmp("streaming.zpaq", &arc);
        let info = super::super::open(&path, &ReadCtx::default()).unwrap();
        assert_eq!(info.format, crate::format::Format::Zpaq);
        assert_eq!(info.entries.len(), expect.len());
        for (name, data) in &expect {
            let e = info.find(name).unwrap_or_else(|| panic!("{name} missing"));
            assert_eq!(e.size, data.len() as u64, "{name} size");
            assert_eq!(&read_entry(&info, name).unwrap(), data, "{name} data");
        }
        let a = info.find("m3/a.bin").unwrap();
        assert_eq!(a.attributes, Some(32));
        assert_eq!(
            a.modified.map(|d| d.with_timezone(&chrono::Utc).to_rfc3339()),
            Some("2024-01-02T03:04:05+00:00".into())
        );
        let stats = super::super::test(&info, &job()).unwrap();
        assert_eq!(stats.files, expect.len());

        let dest = path.with_extension("out");
        let _ = std::fs::remove_dir_all(&dest);
        let mut plan = ExtractPlan::all_to(&dest);
        plan.overwrite = crate::settings::OverwritePolicy::Overwrite;
        super::super::extract(&info, &plan, &job()).unwrap();
        for (name, data) in &expect {
            assert_eq!(&std::fs::read(dest.join(name)).unwrap(), data, "{name} extracted");
        }

        // A damaged byte in the compressed data must be reported, not panic.
        let mut bad = arc.clone();
        let mid = bad.len() / 2;
        bad[mid] ^= 0x40;
        let path = write_tmp("streaming-bad.zpaq", &bad);
        if let Ok(info) = super::super::open(&path, &ReadCtx::default()) {
            assert!(super::super::test(&info, &job()).is_err());
        }
    }

    fn jdc(date: u64, kind: char, num: u32) -> String {
        format!("jDC{date:014}{kind}{num:010}")
    }

    fn stored_block(name: &str, data: &[u8]) -> Vec<u8> {
        block(
            STORED,
            None,
            &[Seg { name, comment: format!("{} jDC\x01", data.len()), data }],
        )
    }

    /// A journaling transaction with modeled data blocks.
    fn transaction(
        date: u64,
        first_frag: u32,
        blocks: &[(&[u8], Vec<Vec<u8>>)],
        files: &[(&str, u64, Vec<u32>)],
        corrupt_hash: bool,
    ) -> Vec<u8> {
        let mut dblocks = Vec::new();
        let mut hblocks = Vec::new();
        let mut frag = first_frag;
        for (hdr, frags) in blocks {
            let mut data: Vec<u8> = frags.concat();
            for f in frags {
                data.extend_from_slice(&(f.len() as u32).to_le_bytes());
            }
            data.extend_from_slice(&frag.to_le_bytes());
            data.extend_from_slice(&(frags.len() as u32).to_le_bytes());
            let d = block(
                hdr,
                None,
                &[Seg {
                    name: &jdc(date, 'd', frag),
                    comment: format!("{} jDC\x01", data.len()),
                    data: &data,
                }],
            );
            let mut h = (d.len() as u32).to_le_bytes().to_vec();
            for f in frags {
                let mut sum = sha1_of(f);
                sum[0] ^= corrupt_hash as u8;
                h.extend_from_slice(&sum);
                h.extend_from_slice(&(f.len() as u32).to_le_bytes());
            }
            hblocks.extend(stored_block(&jdc(date, 'h', frag), &h));
            frag += frags.len() as u32;
            dblocks.extend(d);
        }
        let mut idx = Vec::new();
        for (name, fdate, ptrs) in files {
            idx.extend_from_slice(&fdate.to_le_bytes());
            idx.extend_from_slice(name.as_bytes());
            idx.push(0);
            if *fdate != 0 {
                idx.extend_from_slice(&5u32.to_le_bytes());
                idx.push(b'w');
                idx.extend_from_slice(&32u32.to_le_bytes());
                idx.extend_from_slice(&(ptrs.len() as u32).to_le_bytes());
                for p in ptrs {
                    idx.extend_from_slice(&p.to_le_bytes());
                }
            }
        }
        let mut out = stored_block(&jdc(date, 'c', first_frag), &(dblocks.len() as i64).to_le_bytes());
        out.extend(dblocks);
        out.extend(hblocks);
        out.extend(stored_block(&jdc(date, 'i', 1), &idx));
        out
    }

    #[test]
    fn journaling_versions_dedup_and_deletes() {
        let a = sample(4000, 1);
        let b1 = sample(2500, 2);
        let b2 = sample(2600, 3);
        let c = sample(1000, 4);
        let (a1, a2) = a.split_at(1500);
        let mut arc = transaction(
            20240101000000,
            1,
            &[(MODEL3, vec![a1.to_vec(), a2.to_vec(), b1.clone()]), (MODEL1, vec![c.clone()])],
            &[
                ("dir/", 20240101000000, vec![]),
                ("dir/a.txt", 20240101000001, vec![1, 2]),
                ("dir/b.txt", 20240101000002, vec![3]),
                ("c.txt", 20240101000003, vec![4]),
                ("empty.txt", 20240101000004, vec![]),
            ],
            false,
        );
        let v2 = |corrupt| {
            transaction(
                20240202000000,
                5,
                &[(ALL_COMPONENTS, vec![b2.clone()])],
                &[
                    ("dir/b.txt", 20240202000001, vec![5]),
                    ("c.txt", 0, vec![]),
                    ("d.txt", 20240202000002, vec![1, 2]),
                ],
                corrupt,
            )
        };
        let mut bad = arc.clone();
        bad.extend(v2(true));
        // Version 2: b changes, c is deleted, d duplicates a.
        arc.extend(v2(false));
        // An interrupted third transaction is ignored.
        arc.extend(stored_block(&jdc(20240303000000, 'c', 6), &(-1i64).to_le_bytes()));

        let path = write_tmp("journal.zpaq", &arc);
        let info = super::super::open(&path, &ReadCtx::default()).unwrap();
        let mut names = info.entry_names();
        names.sort();
        assert_eq!(names, ["d.txt", "dir/", "dir/a.txt", "dir/b.txt", "empty.txt"]);
        assert!(info.find("dir/").unwrap().is_dir);
        assert_eq!(info.find("dir/b.txt").unwrap().size, b2.len() as u64);
        assert_eq!(read_entry(&info, "dir/a.txt").unwrap(), a);
        assert_eq!(read_entry(&info, "d.txt").unwrap(), a);
        assert_eq!(read_entry(&info, "dir/b.txt").unwrap(), b2);
        assert_eq!(read_entry(&info, "empty.txt").unwrap(), b"");
        let stats = super::super::test(&info, &job()).unwrap();
        assert_eq!(stats.files, 5);
        assert_eq!(stats.bytes, (a.len() * 2 + b2.len()) as u64);

        let dest = path.with_extension("out");
        let _ = std::fs::remove_dir_all(&dest);
        let mut plan = ExtractPlan::all_to(&dest);
        plan.overwrite = crate::settings::OverwritePolicy::Overwrite;
        let stats = super::super::extract(&info, &plan, &job()).unwrap();
        assert_eq!(stats.files, 5);
        assert_eq!(std::fs::read(dest.join("d.txt")).unwrap(), a);
        assert_eq!(std::fs::read(dest.join("dir/b.txt")).unwrap(), b2);
        assert!(dest.join("dir").is_dir());
        assert_eq!(std::fs::read(dest.join("empty.txt")).unwrap().len(), 0);

        // A fragment whose hash doesn't match is an error.
        let path = write_tmp("journal-bad.zpaq", &bad);
        let info = super::super::open(&path, &ReadCtx::default()).unwrap();
        assert!(read_entry(&info, "dir/b.txt").is_err());
        assert_eq!(read_entry(&info, "dir/a.txt").unwrap(), a);
    }

    #[test]
    fn encrypted_is_rejected() {
        let mut bytes = vec![0x91u8; 32];
        bytes.extend(sample(200, 7));
        let path = write_tmp("enc.zpaq", &bytes);
        match super::super::open(&path, &ReadCtx::default()) {
            Err(SzError::Unsupported(m)) => assert!(m.contains("encrypted"), "{m}"),
            Err(e) => panic!("unexpected error {e}"),
            Ok(_) => panic!("encrypted archive opened"),
        }
    }

    #[test]
    fn names_and_comments() {
        assert_eq!(display_name("C:/Users/x.txt"), "C/Users/x.txt");
        assert_eq!(display_name("C:x"), "C/x");
        assert_eq!(display_name("/abs/dir/"), "abs/dir/");
        assert_eq!(display_name("a\\b"), "a/b");
        assert_eq!(unix_time(19700101000100), Some(60));
        assert_eq!(
            parse_stream_comment(b"20240102030405 w34"),
            (20240102030405, b'w' as u64 | 34 << 8, None)
        );
        assert_eq!(parse_stream_comment(b"1234"), (-1, 0, Some(1234)));
    }
}
