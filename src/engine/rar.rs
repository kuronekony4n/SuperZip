//! RAR 1.5 to 7 reading through RARLAB's UnRAR library.
//!
//! The library is called directly: it pushes unpacked data into a callback,
//! so files go straight to disk whatever their size, and it can report the
//! comment, exact dates, links and missing volumes.
//!
//! `unrar_sys` supplies the compiled library and the function signatures.
//! Its structs are laid out with natural alignment while UnRAR packs them to
//! one byte, so every field after the first pointer is misplaced there; the
//! packed versions below match `dll.hpp`.

use std::ffi::{c_int, c_void};
use std::path::{Path, PathBuf};

use unrar_sys as native;

/// UnRAR's character type: UTF-16 on Windows, UTF-32 elsewhere.
type WChar = native::WCHAR;

use super::members::{copy_target, Copies};
use super::{save_dir, settle, ArchiveInfo, ExtractPlan, Job, ReadCtx, Result, SaveFile, Stats};
use crate::model::Entry;
use crate::SzError;

const LIST_SPLIT: u32 = 2; // RAR_OM_LIST_INCSPLIT
const EXTRACT: u32 = 1; // RAR_OM_EXTRACT
const OP_SKIP: c_int = 0;
const OP_TEST: c_int = 1;
/// Not in `unrar_sys`: the dictionary is above the 4 GB default limit.
const ERAR_LARGE_DICT: c_int = 25;
const UCM_LARGEDICT: u32 = 5;

const SPLIT_BEFORE: u32 = 0x01;
const ENCRYPTED: u32 = 0x04;
const DIRECTORY: u32 = 0x20;

/// Comments are capped at 64K characters by the format.
const COMMENT_CHARS: usize = 64 * 1024 + 1;
const LINK_CHARS: usize = 4096;

#[repr(C, packed)]
struct OpenData {
    arc_name: *const u8,
    arc_name_w: *const WChar,
    open_mode: u32,
    open_result: u32,
    cmt_buf: *mut u8,
    cmt_buf_size: u32,
    cmt_size: u32,
    cmt_state: u32,
    flags: u32,
    callback: Option<native::Callback>,
    user_data: native::LPARAM,
    op_flags: u32,
    cmt_buf_w: *mut WChar,
    reserved: [u32; 25],
}

#[repr(C, packed)]
struct HeaderData {
    arc_name: [u8; 1024],
    arc_name_w: [WChar; 1024],
    file_name: [u8; 1024],
    file_name_w: [WChar; 1024],
    flags: u32,
    pack_size: u32,
    pack_size_high: u32,
    unp_size: u32,
    unp_size_high: u32,
    host_os: u32,
    file_crc: u32,
    file_time: u32,
    unp_ver: u32,
    method: u32,
    file_attr: u32,
    cmt_buf: *mut u8,
    cmt_buf_size: u32,
    cmt_size: u32,
    cmt_state: u32,
    dict_size: u32,
    hash_type: u32,
    hash: [u8; 32],
    redir_type: u32,
    redir_name: *mut WChar,
    redir_name_size: u32,
    dir_target: u32,
    mtime_low: u32,
    mtime_high: u32,
    ctime_low: u32,
    ctime_high: u32,
    atime_low: u32,
    atime_high: u32,
    arc_name_ex: *mut WChar,
    arc_name_ex_size: u32,
    file_name_ex: *mut WChar,
    file_name_ex_size: u32,
    reserved: [u32; 982],
}

fn wide(units: &[WChar]) -> String {
    let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    #[cfg(windows)]
    {
        String::from_utf16_lossy(&units[..end])
    }
    #[cfg(not(windows))]
    {
        units[..end]
            .iter()
            .map(|&c| char::from_u32(c as u32).unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    }
}

fn to_wide(text: &str) -> Vec<WChar> {
    #[cfg(windows)]
    {
        text.encode_utf16().collect()
    }
    #[cfg(not(windows))]
    {
        text.chars().map(|c| c as WChar).collect()
    }
}

/// Where the unpacked data of the current file goes.
enum Sink {
    Discard,
    /// Test: only count.
    Count,
    Memory(Vec<u8>),
    File(SaveFile),
}

/// Shared with the C callback for as long as the archive is open.
struct State {
    password: Option<Vec<WChar>>,
    password_asked: bool,
    missing_volume: Option<String>,
    /// Dictionary size a file needs, in bytes, when there isn't enough RAM.
    dict_too_big: Option<u64>,
    sink: Sink,
    job: Option<Job>,
    /// Why the callback stopped the library (cancel, disk full).
    stop: Option<SzError>,
}

impl State {
    fn data(&mut self, chunk: &[u8]) -> bool {
        let r = match &self.job {
            Some(job) => job.check().and_then(|_| match &mut self.sink {
                Sink::File(f) => f.write(job, chunk),
                Sink::Count => {
                    job.add_bytes(chunk.len() as u64);
                    Ok(())
                }
                _ => Ok(()),
            }),
            None => Ok(()),
        };
        if let Sink::Memory(v) = &mut self.sink {
            v.extend_from_slice(chunk);
        }
        match r {
            Ok(()) => true,
            Err(e) => {
                self.stop = Some(e);
                false
            }
        }
    }
}

extern "C" fn callback(
    msg: native::UINT,
    user: native::LPARAM,
    p1: native::LPARAM,
    p2: native::LPARAM,
) -> c_int {
    if user == 0 {
        return 0;
    }
    // SAFETY: `user` is the State owned by the `Rar` that made this call; no
    // other reference to it exists while the library runs.
    let state = unsafe { &mut *(user as *mut State) };
    match msg as u32 {
        native::UCM_PROCESSDATA => {
            // SAFETY: the library passes a buffer of p2 bytes.
            let chunk = unsafe { std::slice::from_raw_parts(p1 as *const u8, p2.max(0) as usize) };
            if state.data(chunk) {
                1
            } else {
                -1
            }
        }
        native::UCM_NEEDPASSWORDW => {
            state.password_asked = true;
            match &state.password {
                Some(p) if p2 > 1 => {
                    let n = p.len().min(p2 as usize - 1);
                    // SAFETY: p1 is a buffer of p2 wide characters.
                    unsafe {
                        std::ptr::copy_nonoverlapping(p.as_ptr(), p1 as *mut WChar, n);
                        *(p1 as *mut WChar).add(n) = 0;
                    }
                    1
                }
                _ => -1,
            }
        }
        native::UCM_NEEDPASSWORD => -1,
        native::UCM_CHANGEVOLUMEW if p2 == 0 => {
            // The next volume was not found. SAFETY: NUL-terminated name.
            let name = unsafe {
                let p = p1 as *const WChar;
                let mut n = 0;
                while n < 4096 && *p.add(n) != 0 {
                    n += 1;
                }
                wide(std::slice::from_raw_parts(p, n))
            };
            state.missing_volume = Some(name);
            -1
        }
        UCM_LARGEDICT => {
            let need = (p1 as u64) * 1024;
            if need <= available_ram() {
                1
            } else {
                state.dict_too_big = Some(need);
                0
            }
        }
        _ => 0,
    }
}

#[cfg(not(windows))]
fn available_ram() -> u64 {
    let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    info.lines()
        .find_map(|l| l.strip_prefix("MemAvailable:"))
        .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
        .map_or(0, |kib| kib * 1024)
}

#[cfg(windows)]
fn available_ram() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: plain struct of integers, length set as the call requires.
    unsafe {
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut m) == 0 {
            return 0;
        }
        m.ullAvailPhys
    }
}

/// How a RAR5 entry points at another file.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Link {
    None,
    /// Symbolic link or junction.
    Symlink,
    /// Hard link or "save identical files as references": the data is that
    /// of another entry in the archive.
    Copy,
}

struct Header {
    name: String,
    flags: u32,
    packed: u64,
    size: u64,
    unix: bool,
    crc: u32,
    hash_type: u32,
    version: u32,
    method: u32,
    attributes: u32,
    mtime: Option<i64>,
    link: Link,
    target: String,
}

impl Header {
    fn is_dir(&self) -> bool {
        self.flags & DIRECTORY != 0
    }
    fn encrypted(&self) -> bool {
        self.flags & ENCRYPTED != 0
    }
}

struct Rar {
    handle: *const native::Handle,
    state: *mut State,
    raw: Box<HeaderData>,
    link_buf: Vec<WChar>,
    solid: bool,
    volume: bool,
    comment: Option<String>,
}

impl Drop for Rar {
    fn drop(&mut self) {
        // SAFETY: both were created in `open` and are released only here.
        unsafe {
            if !self.handle.is_null() {
                native::RARCloseArchive(self.handle);
            }
            drop(Box::from_raw(self.state));
        }
    }
}

impl Rar {
    fn open(path: &Path, mode: u32, password: Option<&str>, job: Option<&Job>) -> Result<Self> {
        // Tell "no such file / no access" apart from RAR level problems.
        super::open_read(path)?;
        #[cfg(windows)]
        let name: Vec<u16> = {
            use std::os::windows::ffi::OsStrExt;
            super::long_path(path).as_os_str().encode_wide().chain(Some(0)).collect()
        };
        // Elsewhere the path goes in as raw bytes: the wide form would depend
        // on the C locale, and a file name need not be valid UTF-8.
        #[cfg(not(windows))]
        let name: Vec<u8> = {
            use std::os::unix::ffi::OsStrExt;
            path.as_os_str().as_bytes().iter().copied().chain(Some(0)).collect()
        };
        let state = Box::into_raw(Box::new(State {
            password: password.filter(|p| !p.is_empty()).map(to_wide),
            password_asked: false,
            missing_volume: None,
            dict_too_big: None,
            sink: Sink::Discard,
            job: job.cloned(),
            stop: None,
        }));
        let mut comment: Vec<WChar> = vec![0; COMMENT_CHARS];
        // SAFETY: all-zero is a valid value for these plain C structs.
        let mut data: OpenData = unsafe { std::mem::zeroed() };
        #[cfg(windows)]
        {
            data.arc_name_w = name.as_ptr();
        }
        #[cfg(not(windows))]
        {
            data.arc_name = name.as_ptr();
        }
        data.open_mode = mode;
        data.callback = Some(callback);
        data.user_data = state as native::LPARAM;
        data.cmt_buf_w = comment.as_mut_ptr();
        data.cmt_buf_size = comment.len() as u32;
        // SAFETY: `data` matches RAROpenArchiveDataEx and the buffers outlive
        // the call.
        let handle = unsafe {
            native::RAROpenArchiveEx(std::ptr::addr_of!(data) as *const native::OpenArchiveDataEx)
        };
        let flags = data.flags;
        let has_comment = data.cmt_state != 0;
        let code = data.open_result as c_int;
        let mut rar = Rar {
            handle,
            state,
            // SAFETY: as above.
            raw: Box::new(unsafe { std::mem::zeroed() }),
            link_buf: vec![0; LINK_CHARS],
            solid: flags & native::ROADF_SOLID != 0,
            volume: flags & native::ROADF_VOLUME != 0,
            comment: has_comment
                .then(|| wide(&comment).replace("\r\n", "\n").trim_end().to_string())
                .filter(|c| !c.is_empty()),
        };
        if code != native::ERAR_SUCCESS || rar.handle.is_null() {
            return Err(rar.error(code));
        }
        Ok(rar)
    }

    fn state(&mut self) -> &mut State {
        // SAFETY: the library only touches it during calls made by `self`.
        unsafe { &mut *self.state }
    }

    /// Turn a library code into an error message people can act on.
    fn error(&mut self, code: c_int) -> SzError {
        let state = self.state();
        if let Some(e) = state.stop.take() {
            return e;
        }
        if let Some(need) = state.dict_too_big.take() {
            return SzError::Unsupported(format!(
                "this RAR needs {} of free memory to unpack",
                crate::model::format_size(need)
            ));
        }
        match code {
            native::ERAR_MISSING_PASSWORD => SzError::Format("Password is needed".into()),
            native::ERAR_BAD_PASSWORD => SzError::Password,
            native::ERAR_EOPEN => match state.missing_volume.take() {
                Some(v) => {
                    let v = Path::new(&v)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or(v);
                    SzError::Broken(format!("the next part of the archive is missing ({v})"))
                }
                None => SzError::Broken("the archive cannot be opened".into()),
            },
            // The header block of an archive with encrypted names decodes to
            // garbage under a wrong password.
            native::ERAR_BAD_DATA if state.password_asked && state.password.is_none() => {
                SzError::Format("Password is needed".into())
            }
            native::ERAR_BAD_DATA => SzError::Broken("the data is damaged (CRC mismatch)".into()),
            native::ERAR_BAD_ARCHIVE => SzError::Broken("this is not a RAR archive".into()),
            native::ERAR_UNKNOWN_FORMAT => {
                SzError::Unsupported("this RAR uses a compression method newer than this version of SuperZip".into())
            }
            native::ERAR_NO_MEMORY | ERAR_LARGE_DICT => {
                SzError::Unsupported("there is not enough memory to unpack this RAR".into())
            }
            native::ERAR_EREAD => SzError::Broken("the archive cannot be read to the end".into()),
            other => SzError::Broken(format!("RAR error {other}")),
        }
    }

    fn next(&mut self) -> Result<Option<Header>> {
        self.link_buf[0] = 0;
        self.raw.redir_name = self.link_buf.as_mut_ptr();
        self.raw.redir_name_size = self.link_buf.len() as u32;
        // SAFETY: `raw` matches RARHeaderDataEx.
        let code = unsafe {
            native::RARReadHeaderEx(
                self.handle,
                std::ptr::addr_of!(*self.raw) as *const native::HeaderDataEx,
            )
        };
        match code {
            native::ERAR_SUCCESS => {}
            native::ERAR_END_ARCHIVE => return Ok(None),
            other => return Err(self.error(other)),
        }
        let h = &self.raw;
        let name_units = h.file_name_w;
        let join = |low: u32, high: u32| (u64::from(high) << 32) | u64::from(low);
        const EPOCH: u64 = 116_444_736_000_000_000; // 1601 -> 1970, in 100 ns
        let ticks = join(h.mtime_low, h.mtime_high);
        let link = match h.redir_type {
            0 => Link::None,
            4 | 5 => Link::Copy,
            _ => Link::Symlink,
        };
        Ok(Some(Header {
            name: wide(&name_units).replace('\\', "/"),
            flags: h.flags,
            packed: join(h.pack_size, h.pack_size_high),
            size: join(h.unp_size, h.unp_size_high),
            unix: h.host_os == 3,
            crc: h.file_crc,
            hash_type: h.hash_type,
            version: h.unp_ver,
            method: h.method,
            attributes: h.file_attr,
            mtime: (ticks > EPOCH).then(|| ((ticks - EPOCH) / 10_000_000) as i64),
            link,
            target: wide(&self.link_buf).replace('\\', "/"),
        }))
    }

    fn process(&mut self, op: c_int) -> Result<()> {
        // SAFETY: valid handle; no destination names are needed.
        let code = unsafe {
            native::RARProcessFileW(self.handle, op, std::ptr::null(), std::ptr::null())
        };
        match code {
            native::ERAR_SUCCESS => Ok(()),
            other => Err(self.error(other)),
        }
    }

    fn skip(&mut self) -> Result<()> {
        self.state().sink = Sink::Discard;
        self.process(OP_SKIP)
    }

    /// Unpack the current file into `sink`, which is handed back either way.
    fn unpack(&mut self, sink: Sink) -> (Sink, Result<()>) {
        self.state().sink = sink;
        let r = self.process(OP_TEST);
        (std::mem::replace(&mut self.state().sink, Sink::Discard), r)
    }
}

/// "RAR5 Normal", "RAR4 Best", "Store".
fn method_label(h: &Header) -> String {
    let level = match h.method {
        0x30 => return "Store".into(),
        0x31 => "Fastest",
        0x32 => "Fast",
        0x33 => "Normal",
        0x34 => "Good",
        0x35 => "Best",
        _ => "",
    };
    let family = match h.version {
        0..=28 => "RAR2",
        29..=49 => "RAR4",
        50..=69 => "RAR5",
        _ => "RAR7",
    };
    format!("{family} {level}").trim_end().to_string()
}

fn is_password_error(e: &SzError) -> bool {
    matches!(e, SzError::Password) || matches!(e, SzError::Format(m) if m == "Password is needed")
}

/// The reason without the "The file is broken:" prefix, for warnings.
fn reason(e: &SzError) -> String {
    match e {
        SzError::Broken(m) | SzError::Unsupported(m) | SzError::Format(m) => m.clone(),
        other => other.to_string(),
    }
}

pub struct Listing {
    pub entries: Vec<Entry>,
    pub comment: Option<String>,
    pub solid: bool,
    /// Part of a multi-volume set.
    pub volume: bool,
    pub warnings: Vec<String>,
}

pub fn list(path: &Path, ctx: &ReadCtx) -> Result<Listing> {
    let mut rar = Rar::open(path, LIST_SPLIT, ctx.password.as_deref(), None)?;
    let mut entries: Vec<Entry> = Vec::new();
    let mut warnings = Vec::new();
    let mut cut_at_start = false;
    loop {
        let h = match rar.next() {
            Ok(Some(h)) => h,
            Ok(None) => break,
            // Keep what could be read from a truncated or incomplete set.
            Err(e) if !entries.is_empty() && !is_password_error(&e) => {
                warnings.push(reason(&e));
                break;
            }
            Err(e) => return Err(e),
        };
        let continued = h.flags & SPLIT_BEFORE != 0;
        let crc = (h.hash_type == native_hash::CRC32 && !h.is_dir()).then_some(h.crc);
        match entries.last_mut() {
            // A file that spans volumes has one header per volume; the last
            // one carries the checksum of the whole file.
            Some(last) if continued && last.name == h.name => {
                last.packed += h.packed;
                last.crc = crc;
            }
            _ => {
                if continued {
                    cut_at_start = true;
                }
                let mut e = Entry::new(entries.len(), h.name.clone());
                e.is_dir = h.is_dir();
                e.size = if e.is_dir { 0 } else { h.size };
                e.packed = h.packed;
                e.crc = crc;
                e.encrypted = h.encrypted();
                if e.encrypted {
                    e.enc_method = Some(
                        match h.version {
                            50.. => "AES-256",
                            29..=49 => "AES-128",
                            _ => "RAR 2.0",
                        }
                        .into(),
                    );
                }
                e.method = if e.is_dir { String::new() } else { method_label(&h) };
                e.attributes = Some(h.attributes);
                e.host_os = Some(if h.unix { "Unix" } else { "Windows" }.into());
                e.modified = h
                    .mtime
                    .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
                    .map(|d| d.with_timezone(&chrono::Local));
                match h.link {
                    Link::Symlink => e.extra.push(format!("-> {}", h.target)),
                    Link::Copy => e.extra.push(format!("= {}", h.target)),
                    Link::None => {}
                }
                entries.push(e);
            }
        }
        if let Err(e) = rar.skip() {
            if is_password_error(&e) {
                return Err(e);
            }
            warnings.push(reason(&e));
            break;
        }
    }
    if cut_at_start {
        warnings.push("the first part of the archive is missing".into());
    }
    Ok(Listing {
        entries,
        comment: rar.comment.take(),
        solid: rar.solid,
        volume: rar.volume,
        warnings,
    })
}

mod native_hash {
    pub const CRC32: u32 = 1; // RAR_HASH_CRC32
}

/// What to do after one file failed.
enum After {
    /// Note it and go on with the next file.
    Continue,
    /// Note it; nothing after this point can be read.
    Stop,
}

struct Pass {
    stats: Stats,
    /// An encrypted file unpacked fine, so the password is right.
    password_ok: bool,
}

impl Pass {
    fn new() -> Self {
        Pass {
            stats: Stats::default(),
            password_ok: false,
        }
    }

    fn failed(&mut self, h: &Header, e: SzError) -> Result<After> {
        if is_password_error(&e) {
            return Err(e);
        }
        match &e {
            // RAR4 has no password check: a wrong one shows up as a bad CRC.
            SzError::Broken(m) if h.encrypted() && !self.password_ok && m.contains("CRC") => {
                Err(SzError::Password)
            }
            SzError::Broken(m) => {
                let stop = !m.contains("CRC");
                self.stats.warnings.push(format!("{}: {m}", h.name));
                Ok(if stop { After::Stop } else { After::Continue })
            }
            SzError::Unsupported(m) => {
                self.stats.warnings.push(format!("{}: {m}", h.name));
                Ok(After::Continue)
            }
            // Cancelled, disk full, no access.
            _ => Err(e),
        }
    }
}

pub fn extract(info: &ArchiveInfo, plan: &ExtractPlan, job: &Job) -> Result<Stats> {
    let password = plan.password.clone().or_else(|| info.ctx.password.clone());
    let mut rar = Rar::open(&info.path, EXTRACT, password.as_deref(), Some(job))?;
    let mut pass = Pass::new();
    let mut left = plan.selected_entries(info).len();
    // Links to other entries, resolved once those are on disk.
    let mut copies = Copies::new(info);

    while left > 0 {
        let h = match rar.next() {
            Ok(Some(h)) => h,
            Ok(None) => break,
            Err(e) if is_password_error(&e) || pass.stats.files == 0 => return Err(e),
            Err(e) => {
                pass.stats.warnings.push(reason(&e));
                break;
            }
        };
        job.check()?;
        let wanted = plan.selects(&h.name);
        if wanted {
            left -= 1;
            job.file_started(&h.name, h.size);
        }
        let sink = if !wanted {
            None
        } else if h.is_dir() {
            save_dir(job, &plan.dest, &h.name, plan.flat);
            None
        } else if h.link == Link::Copy {
            copies.defer(&h.name, &h.target, h.mtime);
            None
        } else if h.link == Link::Symlink {
            // Creating symlinks needs extra rights on Windows.
            pass.stats.skipped += 1;
            None
        } else if h.flags & SPLIT_BEFORE != 0 {
            pass.stats
                .warnings
                .push(format!("{}: it starts in a part that is missing", h.name));
            None
        } else {
            let file = SaveFile::create(job, &plan.dest, &h.name, plan.flat, plan.overwrite)?;
            if file.is_none() {
                pass.stats.skipped += 1;
            }
            file
        };
        let result = match sink {
            None => rar.skip(),
            Some(file) => {
                let (sink, r) = rar.unpack(Sink::File(file));
                if let Sink::File(file) = sink {
                    match &r {
                        Ok(()) => {
                            let (path, n) = file.finish(job, h.mtime);
                            pass.password_ok |= h.encrypted();
                            pass.stats.files += 1;
                            pass.stats.bytes += n;
                            copies.saved(&h.name, path);
                        }
                        Err(_) => file.discard(),
                    }
                }
                r
            }
        };
        if let Err(e) = result {
            if matches!(pass.failed(&h, e)?, After::Stop) {
                break;
            }
        }
    }
    drop(rar);

    copies.finish(plan, job, &mut pass.stats, &|name| {
        read_named(&info.path, password.as_deref(), name)
    })?;
    settle(pass.stats)
}

pub fn test(info: &ArchiveInfo, job: &Job) -> Result<Stats> {
    let mut rar = Rar::open(&info.path, EXTRACT, info.ctx.password.as_deref(), Some(job))?;
    let mut pass = Pass::new();
    loop {
        let h = match rar.next() {
            Ok(Some(h)) => h,
            Ok(None) => break,
            Err(e) if is_password_error(&e) || pass.stats.files == 0 => return Err(e),
            Err(e) => {
                pass.stats.warnings.push(reason(&e));
                break;
            }
        };
        job.check()?;
        job.file_started(&h.name, h.size);
        let r = if h.flags & SPLIT_BEFORE != 0 {
            pass.stats
                .warnings
                .push(format!("{}: it starts in a part that is missing", h.name));
            rar.skip()
        } else {
            rar.unpack(Sink::Count).1
        };
        match r {
            Ok(()) => {
                pass.password_ok |= h.encrypted();
                pass.stats.files += 1;
                pass.stats.bytes += h.size;
                job.file_done();
            }
            Err(e) => {
                if matches!(pass.failed(&h, e)?, After::Stop) {
                    break;
                }
            }
        }
    }
    settle(pass.stats)
}

pub fn read_entry(info: &ArchiveInfo, name: &str) -> Result<Vec<u8>> {
    let name = info.find(name).and_then(copy_target).unwrap_or(name);
    read_named(&info.path, info.ctx.password.as_deref(), name)
}

fn read_named(path: &Path, password: Option<&str>, name: &str) -> Result<Vec<u8>> {
    let mut rar = Rar::open(path, EXTRACT, password, None)?;
    while let Some(h) = rar.next()? {
        if h.name != name {
            rar.skip()?;
            continue;
        }
        // The header is not trusted for the allocation.
        let room = h.size.min(64 * 1024 * 1024) as usize;
        let (sink, r) = rar.unpack(Sink::Memory(Vec::with_capacity(room)));
        return match (sink, r) {
            (Sink::Memory(v), Ok(())) => Ok(v),
            (_, Err(SzError::Broken(m))) if h.encrypted() && h.version < 50 && m.contains("CRC") => {
                Err(SzError::Password)
            }
            (_, Err(e)) => Err(e),
            _ => Err(SzError::Broken("no data".into())),
        };
    }
    Err(SzError::Format("Entry not found".into()))
}

/// Every volume of the set `path` belongs to, the first one first.
///
/// * `name.part1.rar`, `name.part02.rar`, … (a self-extracting set starts
///   with `name.part1.exe`)
/// * `name.rar`, `name.r00`, `name.r01`, …, `name.s00`, …
pub fn volume_list(path: &Path) -> Vec<PathBuf> {
    let single = || vec![path.to_path_buf()];
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return single();
    };
    let dir = path.parent().unwrap_or(Path::new(""));
    let read_dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    let siblings = |rank: &dyn Fn(&str) -> Option<u32>| {
        let mut found: Vec<(u32, PathBuf)> = std::fs::read_dir(read_dir)
            .map(|rd| {
                rd.flatten()
                    .filter_map(|e| {
                        let n = e.file_name().to_str()?.to_string();
                        Some((rank(&n.to_lowercase())?, dir.join(n)))
                    })
                    .collect()
            })
            .unwrap_or_default();
        found.sort();
        found.into_iter().map(|(_, p)| p).collect::<Vec<_>>()
    };

    let lower = name.to_lowercase();
    if let Some((stem, _)) = part_number(&lower) {
        let set = siblings(&|n| part_number(n).filter(|(s, _)| *s == stem).map(|(_, i)| i));
        return if set.is_empty() { single() } else { set };
    }
    let stem = match lower.rsplit_once('.') {
        Some((s, "rar" | "exe")) => s,
        Some((s, ext)) if old_volume_rank(ext).is_some() => s,
        _ => return single(),
    };
    if lower.ends_with(".rar") && !dir.join(format!("{}.r00", &name[..name.len() - 4])).exists() {
        return single();
    }
    let set = siblings(&|n| match n.rsplit_once('.')? {
        (s, "rar") if s == stem => Some(0),
        (s, ext) if s == stem => old_volume_rank(ext),
        _ => None,
    });
    if set.is_empty() {
        single()
    } else {
        set
    }
}

/// `name.part12.rar` -> (`name`, 12)
fn part_number(lower: &str) -> Option<(&str, u32)> {
    let body = lower.strip_suffix(".rar").or_else(|| lower.strip_suffix(".exe"))?;
    let (stem, part) = body.rsplit_once(".part")?;
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((stem, part.parse().ok()?))
}

/// `r00` -> 1, `r99` -> 100, `s00` -> 101, …
pub fn old_volume_rank(ext: &str) -> Option<u32> {
    let b = ext.as_bytes();
    if b.len() != 3 || !(b'r'..=b'z').contains(&b[0]) || !b[1].is_ascii_digit() || !b[2].is_ascii_digit() {
        return None;
    }
    Some(1 + u32::from(b[0] - b'r') * 100 + u32::from(b[1] - b'0') * 10 + u32::from(b[2] - b'0'))
}

const _: () = {
    // Sizes of the packed C structs on 64-bit targets, from dll.hpp.
    assert!(std::mem::size_of::<*const c_void>() != 8 || std::mem::size_of::<OpenData>() == 176);
    assert!(std::mem::size_of::<*const c_void>() != 8 || std::mem::size_of::<HeaderData>() == 6148 + 2048 * std::mem::size_of::<WChar>());
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_names() {
        assert_eq!(part_number("a.part1.rar"), Some(("a", 1)));
        assert_eq!(part_number("a.b.part012.rar"), Some(("a.b", 12)));
        assert_eq!(part_number("a.party.rar"), None);
        assert_eq!(part_number("a.part.rar"), None);
        assert_eq!(old_volume_rank("r00"), Some(1));
        assert_eq!(old_volume_rank("s05"), Some(106));
        assert_eq!(old_volume_rank("rar"), None);
        assert_eq!(old_volume_rank("001"), None);
    }

    #[test]
    fn sets_start_at_the_first_part() {
        let dir = std::env::temp_dir().join(format!("sz-rarvol-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for n in [
            "x.part2.rar", "x.part10.rar", "X.part1.rar", "y.part1.rar", "old.rar", "old.r01",
            "old.r00", "solo.rar", "other.r00",
        ] {
            std::fs::write(dir.join(n), b"").unwrap();
        }
        let names = |f: &str| -> Vec<String> {
            volume_list(&dir.join(f))
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        };
        let parts = ["X.part1.rar", "x.part2.rar", "x.part10.rar"];
        assert_eq!(names("x.part2.rar"), parts);
        assert_eq!(names("X.part1.rar"), parts);
        assert_eq!(names("old.r01"), ["old.rar", "old.r00", "old.r01"]);
        assert_eq!(names("old.rar"), ["old.rar", "old.r00", "old.r01"]);
        assert_eq!(names("solo.rar"), ["solo.rar"]);
        assert_eq!(names("other.r00"), ["other.r00"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
