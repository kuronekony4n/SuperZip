//! Archive engine: opening, extracting, testing, creating and updating.

pub mod alz;
mod alz_bzip2;
mod alzegg;
pub(crate) mod ar;
pub(crate) mod arj;
mod cab;
pub(crate) mod codec;
pub(crate) mod cpio;
pub mod egg;
mod iso;
pub mod lzh;
pub mod lzh_write;
mod members;
pub(crate) mod msi;
pub mod rar;
pub mod recover;
pub mod repair;
pub(crate) mod rpm;
pub mod sevenz;
pub(crate) mod sfx;
pub mod stream;
pub mod tar_backend;
pub mod text;
mod udf;
pub mod volreader;
pub mod zip_backend;
pub mod zipspan;
pub mod zpaq;

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::format::Format;
use crate::model::Entry;
use crate::settings::OverwritePolicy;
use crate::SzError;

pub type Result<T> = std::result::Result<T, SzError>;

// ---------------------------------------------------------------------------
// Progress
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct Stats {
    pub files: usize,
    pub bytes: u64,
    pub skipped: usize,
    pub warnings: Vec<String>,
    pub elapsed: f64,
}

impl Stats {
    pub fn summary(&self) -> String {
        // `files` counts every entry that was processed, including folders.
        let mut s = format!(
            "{} item(s), {} processed in {:.1}s",
            self.files,
            crate::model::format_size(self.bytes),
            self.elapsed
        );
        if self.skipped > 0 {
            s.push_str(&format!(", {} skipped", self.skipped));
        }
        s
    }
}

/// Shared, lock-light progress channel between a worker thread and the UI.
pub struct Progress {
    pub files_total: AtomicUsize,
    pub files_done: AtomicUsize,
    pub bytes_total: AtomicU64,
    pub bytes_done: AtomicU64,
    pub current: Mutex<String>,
    pub cancel: AtomicBool,
    pub paused: AtomicBool,
    pub finished: AtomicBool,
    pub result: Mutex<Option<std::result::Result<Stats, String>>>,
    pub started: Mutex<Option<Instant>>,
    pub title: Mutex<String>,
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            files_total: AtomicUsize::new(0),
            files_done: AtomicUsize::new(0),
            bytes_total: AtomicU64::new(0),
            bytes_done: AtomicU64::new(0),
            current: Mutex::new(String::new()),
            cancel: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            result: Mutex::new(None),
            started: Mutex::new(None),
            title: Mutex::new(String::new()),
        }
    }
}

impl Progress {
    pub fn fraction(&self) -> f32 {
        let total = self.bytes_total.load(Ordering::Relaxed);
        if total == 0 {
            let ft = self.files_total.load(Ordering::Relaxed);
            if ft == 0 {
                return 0.0;
            }
            return (self.files_done.load(Ordering::Relaxed) as f32 / ft as f32).clamp(0.0, 1.0);
        }
        (self.bytes_done.load(Ordering::Relaxed) as f32 / total as f32).clamp(0.0, 1.0)
    }

    pub fn elapsed(&self) -> f64 {
        self.started
            .lock()
            .ok()
            .and_then(|g| *g)
            .map(|t| t.elapsed().as_secs_f64())
            .unwrap_or(0.0)
    }

    pub fn finish(&self, r: std::result::Result<Stats, String>) {
        if let Ok(mut slot) = self.result.lock() {
            *slot = Some(r);
        }
        self.finished.store(true, Ordering::SeqCst);
    }

    pub fn take_result(&self) -> Option<std::result::Result<Stats, String>> {
        self.result.lock().ok().and_then(|mut g| g.take())
    }
}

/// Worker-side handle.
#[derive(Clone)]
pub struct Job {
    pub p: Arc<Progress>,
    /// Internet zone of the archive being extracted; written to every file
    /// so Windows keeps warning about programs that came from the web.
    zone: Option<u8>,
}

impl Job {
    pub fn new(p: Arc<Progress>) -> Self {
        if let Ok(mut s) = p.started.lock() {
            *s = Some(Instant::now());
        }
        Self { p, zone: None }
    }

    fn with_zone(&self, zone: Option<u8>) -> Self {
        Self { p: self.p.clone(), zone }
    }

    pub fn set_totals(&self, files: usize, bytes: u64) {
        self.p.files_total.store(files, Ordering::Relaxed);
        self.p.bytes_total.store(bytes, Ordering::Relaxed);
    }

    pub fn set_title(&self, t: impl Into<String>) {
        if let Ok(mut g) = self.p.title.lock() {
            *g = t.into();
        }
    }

    pub fn file_started(&self, name: &str, _size: u64) {
        if let Ok(mut g) = self.p.current.lock() {
            g.clear();
            g.push_str(name);
        }
    }

    pub fn add_bytes(&self, n: u64) {
        self.p.bytes_done.fetch_add(n, Ordering::Relaxed);
    }

    pub fn file_done(&self) {
        self.p.files_done.fetch_add(1, Ordering::Relaxed);
    }

    pub fn warn(&self, msg: impl Into<String>) {
        if let Ok(mut g) = self.p.current.lock() {
            // Warnings are surfaced by the UI on completion; keep a bounded note.
            let note = msg.into();
            if g.len() < 4000 {
                g.push_str(" | ");
                g.push_str(&note);
            }
        }
    }

    /// Returns Err(Cancelled) when the user pressed Stop; blocks while paused.
    pub fn check(&self) -> Result<()> {
        loop {
            if self.p.cancel.load(Ordering::Relaxed) {
                return Err(SzError::Cancelled);
            }
            if !self.p.paused.load(Ordering::Relaxed) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(60));
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.p.cancel.load(Ordering::Relaxed)
    }
}

// ---------------------------------------------------------------------------
// Opening
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
pub struct ReadCtx {
    pub password: Option<String>,
    /// Explicit legacy code page, `None` means auto detect.
    pub encoding: Option<&'static encoding_rs::Encoding>,
    pub auto_detect: bool,
    pub ignore_crc: bool,
}

#[derive(Clone)]
pub struct ArchiveInfo {
    pub path: PathBuf,
    pub format: Format,
    pub entries: Vec<Entry>,
    pub comment: Option<String>,
    pub solid: bool,
    pub volumes: Vec<PathBuf>,
    pub ctx: ReadCtx,
    /// True when a password was needed and accepted.
    pub encrypted: bool,
    /// Some formats carry an archive level attribute block.
    pub host_os: Option<String>,
    /// Problems met while reading the list (a missing volume, a truncated
    /// download). The entries that could be read are still there.
    pub warnings: Vec<String>,
}

impl ArchiveInfo {
    pub fn total_size(&self) -> u64 {
        self.entries.iter().filter(|e| !e.is_dir).map(|e| e.size).sum()
    }
    pub fn total_packed(&self) -> u64 {
        self.entries.iter().filter(|e| !e.is_dir).map(|e| e.packed).sum()
    }
    pub fn entry_names(&self) -> Vec<String> {
        self.entries.iter().map(|e| e.name.clone()).collect()
    }
    pub fn find(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.name == name)
    }
    pub fn needs_password(&self) -> bool {
        self.entries.iter().any(|e| e.encrypted)
    }
}

/// Open an archive and read its entry list.
pub fn open(path: &Path, ctx: &ReadCtx) -> Result<ArchiveInfo> {
    if !path.exists() {
        return Err(SzError::Format(format!(
            "Cannot open file ({})",
            path.display()
        )));
    }
    let mut format = Format::detect(path);
    // Resolve the on-disk chain of split volumes.
    let mut volumes = match format {
        Format::Zip | Format::ZipX | Format::SevenZ => volreader::volume_list(path),
        Format::Alz => alz::volume_list(path),
        Format::Egg => egg::volume_list(path),
        Format::Rar4 | Format::Rar5 => rar::volume_list(path),
        _ => volreader::numbered_volumes(path),
    };
    let effective = match format {
        Format::Zip | Format::ZipX => volumes.last(),
        // Reading starts at the first part, whichever one was opened.
        Format::Rar4 | Format::Rar5 => volumes.first(),
        _ => None,
    }
    .cloned()
    .unwrap_or_else(|| path.to_path_buf());

    let mut warnings = Vec::new();
    let (entries, comment, solid) = match format {
        Format::Zip | Format::ZipX => zip_backend::list(&effective, &volumes, ctx)?,
        Format::SevenZ => sevenz::list(path, ctx)?,
        Format::Rar4 | Format::Rar5 => {
            let l = rar::list(&effective, ctx)?;
            // A lone archive next to one named like a part of it.
            if !l.volume {
                volumes = vec![effective.clone()];
            }
            warnings = l.warnings;
            if effective != path {
                format = Format::detect(&effective);
            }
            (l.entries, l.comment, l.solid)
        }
        Format::Lzh => lzh::list(path, ctx)?,
        Format::Alz => alz::list(path, ctx)?,
        Format::Egg => egg::list(path, ctx)?,
        Format::Zpaq => zpaq::list(path, ctx)?,
        _ => match members::walker(format) {
            Some(walk) => {
                let (entries, w) = members::list(&*walk, path, ctx)?;
                warnings = w;
                (entries, None, false)
            }
            None => {
                return Err(SzError::Format(format!(
                    "Unknown file format ({})",
                    path.display()
                )))
            }
        },
    };

    let encrypted = entries.iter().any(|e| e.encrypted);
    Ok(ArchiveInfo {
        path: effective,
        format,
        entries,
        comment,
        solid,
        volumes,
        ctx: ctx.clone(),
        encrypted,
        host_os: None,
        warnings,
    })
}

// ---------------------------------------------------------------------------
// Extraction
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct ExtractPlan {
    pub dest: PathBuf,
    /// `true` extracts everything; otherwise only `names`.
    pub all: bool,
    pub names: HashSet<String>,
    pub overwrite: OverwritePolicy,
    /// `e` mode: drop directory names.
    pub flat: bool,
    pub password: Option<String>,
    /// Delete the archive file after a successful extraction.
    pub delete_after: bool,
}

impl ExtractPlan {
    pub fn all_to(dest: impl Into<PathBuf>) -> Self {
        Self {
            dest: dest.into(),
            all: true,
            names: HashSet::new(),
            overwrite: OverwritePolicy::Ask,
            flat: false,
            password: None,
            delete_after: false,
        }
    }

    pub fn selects(&self, name: &str) -> bool {
        self.all || self.names.contains(name)
    }

    pub fn selected_entries<'a>(&'a self, info: &'a ArchiveInfo) -> Vec<&'a Entry> {
        info.entries.iter().filter(|e| self.selects(&e.name)).collect()
    }
}

/// Extract with a given plan, reporting into `job`.
pub fn extract(info: &ArchiveInfo, plan: &ExtractPlan, job: &Job) -> Result<Stats> {
    let started = Instant::now();
    let selected = plan.selected_entries(info);
    let bytes: u64 = selected.iter().map(|e| e.size).sum();
    job.set_totals(selected.len(), bytes);
    job.set_title(if plan.all { "Extracting" } else { "Extracting selected" });

    std::fs::create_dir_all(&plan.dest)?;
    let job = &job.with_zone(zone_of(&info.path));

    let mut stats = match info.format {
        Format::Zip | Format::ZipX => zip_backend::extract(info, plan, job)?,
        Format::SevenZ => sevenz::extract(info, plan, job)?,
        Format::Rar4 | Format::Rar5 => rar::extract(info, plan, job)?,
        Format::Lzh => lzh::extract(info, plan, job)?,
        Format::Alz => alz::extract(info, plan, job)?,
        Format::Egg => egg::extract(info, plan, job)?,
        Format::Zpaq => zpaq::extract(info, plan, job)?,
        other => match members::walker(other) {
            Some(walk) => members::extract(&*walk, info, plan, job)?,
            None => return Err(SzError::Unsupported("This format cannot be extracted".into())),
        },
    };
    stats.elapsed = started.elapsed().as_secs_f64();

    if plan.delete_after && stats.warnings.is_empty() {
        let _ = std::fs::remove_file(&info.path);
        for v in &info.volumes {
            if v != &info.path {
                let _ = std::fs::remove_file(v);
            }
        }
    }
    Ok(stats)
}

/// Decode every entry to validate CRCs and structure.
pub fn test(info: &ArchiveInfo, job: &Job) -> Result<Stats> {
    let started = Instant::now();
    job.set_totals(info.entries.len(), info.total_size());
    job.set_title("Testing archive");
    let mut stats = match info.format {
        Format::Zip | Format::ZipX => zip_backend::test(info, job)?,
        Format::SevenZ => sevenz::test(info, job)?,
        Format::Rar4 | Format::Rar5 => rar::test(info, job)?,
        Format::Lzh => lzh::test(info, job)?,
        Format::Alz => alz::test(info, job)?,
        Format::Egg => egg::test(info, job)?,
        Format::Zpaq => zpaq::test(info, job)?,
        other => match members::walker(other) {
            Some(walk) => members::test(&*walk, info, job)?,
            None => return Err(SzError::Unsupported("This format cannot be tested".into())),
        },
    };
    stats.elapsed = started.elapsed().as_secs_f64();
    Ok(stats)
}

/// Read one entry fully into memory (preview / editor support).
pub fn read_entry(info: &ArchiveInfo, name: &str) -> Result<Vec<u8>> {
    match info.format {
        Format::Zip | Format::ZipX => zip_backend::read_entry(info, name),
        Format::SevenZ => sevenz::read_entry(info, name),
        Format::Rar4 | Format::Rar5 => rar::read_entry(info, name),
        Format::Lzh => lzh::read_entry(info, name),
        Format::Alz => alz::read_entry(info, name),
        Format::Egg => egg::read_entry(info, name),
        Format::Zpaq => zpaq::read_entry(info, name),
        other => match members::walker(other) {
            Some(walk) => members::read_entry(&*walk, info, name),
            None => Err(SzError::Unsupported("Cannot read this entry".into())),
        },
    }
}

// ---------------------------------------------------------------------------
// Creating
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EncKind {
    None,
    /// Legacy PKWARE encryption, readable by every ZIP tool.
    ZipCrypto,
    Aes128,
    Aes256,
    /// 7z always uses AES-256.
    SevenZAes,
}

impl EncKind {
    pub fn label(&self) -> &'static str {
        match self {
            EncKind::None => crate::tk!("None"),
            EncKind::ZipCrypto => crate::tk!("ZipCrypto (compatible)"),
            EncKind::Aes128 => "AES-128",
            EncKind::Aes256 => "AES-256",
            EncKind::SevenZAes => "AES-256",
        }
    }
}

/// Compression method picked in the New Archive dialog (`-m:` on the CLI).
/// Only ZIP and 7z offer a choice; every other format ignores it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Method {
    Deflate,
    /// Deflate encoded with Zopfli: a few percent smaller, many times slower.
    /// Every ZIP tool reads it.
    Zopfli,
    Lzma2,
    Ppmd,
    Zstd,
    Brotli,
    Lz4,
}

impl Method {
    /// Methods offered for a format, the default first. Empty when the
    /// format has no choice.
    pub fn choices(format: Format) -> &'static [Method] {
        match format {
            Format::Zip => &[Method::Deflate, Method::Zopfli],
            Format::SevenZ => &[
                Method::Lzma2,
                Method::Ppmd,
                Method::Zstd,
                Method::Brotli,
                Method::Lz4,
            ],
            _ => &[],
        }
    }

    pub fn default_for(format: Format) -> Method {
        Method::choices(format).first().copied().unwrap_or(Method::Deflate)
    }

    /// `self` when the format offers it, else the format's default.
    pub fn for_format(self, format: Format) -> Method {
        if Method::choices(format).contains(&self) {
            self
        } else {
            Method::default_for(format)
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Method::Deflate => "Deflate",
            Method::Zopfli => crate::tk!("Deflate (Zopfli, slow)"),
            Method::Lzma2 => "LZMA2",
            Method::Ppmd => crate::tk!("PPMd (best for text)"),
            Method::Zstd => "Zstandard",
            Method::Brotli => "Brotli",
            Method::Lz4 => crate::tk!("LZ4 (fastest)"),
        }
    }

    /// Short stable name, used by the CLI and the settings file.
    pub fn id(&self) -> &'static str {
        match self {
            Method::Deflate => "deflate",
            Method::Zopfli => "zopfli",
            Method::Lzma2 => "lzma2",
            Method::Ppmd => "ppmd",
            Method::Zstd => "zstd",
            Method::Brotli => "brotli",
            Method::Lz4 => "lz4",
        }
    }

    pub fn from_id(s: &str) -> Option<Method> {
        let s = s.trim().to_ascii_lowercase();
        [
            Method::Deflate,
            Method::Zopfli,
            Method::Lzma2,
            Method::Ppmd,
            Method::Zstd,
            Method::Brotli,
            Method::Lz4,
        ]
        .into_iter()
        .find(|m| m.id() == s)
    }

    /// True when the stock 7-Zip release cannot open archives using it
    /// (Zstandard, Brotli and LZ4 need 7-Zip ZS or NanaZip).
    pub fn needs_7zip_zs(&self) -> bool {
        matches!(self, Method::Zstd | Method::Brotli | Method::Lz4)
    }
}

#[derive(Clone)]
pub struct SfxMeta {
    pub title: String,
    pub run: String,
    pub target: String,
    pub autoclose: bool,
    pub message: String,
}

impl Default for SfxMeta {
    fn default() -> Self {
        Self {
            title: String::new(),
            run: String::new(),
            target: String::new(),
            autoclose: true,
            message: String::new(),
        }
    }
}

#[derive(Clone)]
pub struct CreatePlan {
    pub target: PathBuf,
    pub format: Format,
    pub level: u8,
    /// Ignored unless `Method::choices(format)` offers it.
    pub method: Method,
    pub password: Option<String>,
    pub encryption: EncKind,
    pub encrypt_names: bool,
    pub split: Option<u64>,
    pub comment: Option<String>,
    pub threads: usize,
    pub store_symlinks: bool,
    pub sfx: bool,
    pub sfx_meta: SfxMeta,
    pub test_after: bool,
    /// Delete the source files after a successful creation.
    pub delete_src: bool,
    pub force_zip64: bool,
    pub utf8_names: bool,
}

impl Default for CreatePlan {
    fn default() -> Self {
        Self {
            target: PathBuf::new(),
            format: Format::Zip,
            level: 5,
            method: Method::Deflate,
            password: None,
            encryption: EncKind::None,
            encrypt_names: false,
            split: None,
            comment: None,
            threads: 0,
            store_symlinks: true,
            sfx: false,
            sfx_meta: SfxMeta::default(),
            test_after: false,
            delete_src: false,
            force_zip64: false,
            utf8_names: true,
        }
    }
}

/// One file or folder to be added to a new archive.
#[derive(Clone, Debug)]
pub struct InputFile {
    pub source: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<i64>,
    /// Symlink target, when the input itself is a symlink.
    pub link_target: Option<PathBuf>,
}

/// Expand user selected paths into a flat list of archive members.
pub fn build_inputs(paths: &[PathBuf], exclude: &[String]) -> Result<Vec<InputFile>> {
    let mut out: Vec<InputFile> = Vec::new();
    for p in paths {
        let meta = std::fs::symlink_metadata(p).map_err(|e| {
            SzError::Format(format!("Cannot read {}: {e}", p.display()))
        })?;
        let base = p
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".to_string());

        if meta.is_dir() {
            out.push(InputFile {
                source: p.clone(),
                name: base.clone(),
                is_dir: true,
                size: 0,
                modified: mtime_secs(&meta),
                link_target: None,
            });
            for entry in walkdir::WalkDir::new(p).follow_links(false) {
                let entry = match entry {
                    Ok(e) => e,
                    Err(_) => continue,
                };
                if entry.path() == p {
                    continue;
                }
                let rel = entry
                    .path()
                    .strip_prefix(p)
                    .unwrap_or(entry.path())
                    .to_string_lossy()
                    .replace('\\', "/");
                let name = format!("{base}/{rel}");
                if is_excluded(&name, exclude) {
                    continue;
                }
                let m = match entry.metadata() {
                    Ok(m) => m,
                    Err(_) => continue,
                };
                let ft = entry.file_type();
                out.push(InputFile {
                    source: entry.path().to_path_buf(),
                    name,
                    is_dir: ft.is_dir(),
                    size: if ft.is_file() { m.len() } else { 0 },
                    modified: mtime_secs(&m),
                    link_target: if ft.is_symlink() {
                        std::fs::read_link(entry.path()).ok()
                    } else {
                        None
                    },
                });
            }
        } else {
            if !is_excluded(&base, exclude) {
                out.push(InputFile {
                    source: p.clone(),
                    name: base,
                    is_dir: false,
                    size: meta.len(),
                    modified: mtime_secs(&meta),
                    link_target: if meta.is_symlink() {
                        std::fs::read_link(p).ok()
                    } else {
                        None
                    },
                });
            }
        }
    }
    // Folders first keeps tar/zip readers happy.
    out.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
    Ok(out)
}

fn mtime_secs(m: &std::fs::Metadata) -> Option<i64> {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
}

pub fn is_excluded(name: &str, patterns: &[String]) -> bool {
    if patterns.is_empty() {
        return false;
    }
    let base = name.rsplit('/').next().unwrap_or(name).to_ascii_lowercase();
    patterns.iter().any(|p| glob_match(p, &base) || glob_match(p, &name.to_ascii_lowercase()))
}

/// Tiny glob matcher supporting `*` and `?`.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (None::<usize>, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Create an archive from a resolved input list.
pub fn create(plan: &CreatePlan, inputs: &[InputFile], job: &Job) -> Result<Stats> {
    if plan.sfx && !cfg!(windows) {
        return Err(SzError::Unsupported("self-extracting archives can only be created on Windows".into()));
    }
    let started = Instant::now();
    let files = inputs.iter().filter(|i| !i.is_dir).count();
    let bytes: u64 = inputs.iter().map(|i| i.size).sum();
    job.set_totals(files.max(1), bytes);
    job.set_title("Archiving");

    if let Some(parent) = plan.target.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    // Write to a temporary file next to the target so a failed run never
    // leaves a half archive behind.
    let tmp = temp_path_for(&plan.target);
    let mut stats = match plan.format {
        Format::Zip | Format::ZipX => zip_backend::create(plan, inputs, &tmp, job)?,
        Format::SevenZ => sevenz::create(plan, inputs, &tmp, job)?,
        Format::Tar | Format::Tgz | Format::Tbz2 | Format::Txz | Format::Tzst => {
            tar_backend::create(plan, inputs, &tmp, job)?
        }
        Format::Gz | Format::Bz2 | Format::Xz | Format::Zst => {
            stream::create(plan, inputs, &tmp, job)?
        }
        Format::Lzh => lzh_write::create(plan, inputs, &tmp, job)?,
        _ => {
            return Err(SzError::Unsupported(format!(
                "{} archives cannot be created",
                plan.format.display_name()
            )))
        }
    };

    // Split volumes, if requested.
    if let Some(size) = plan.split {
        let made = if matches!(plan.format, Format::Zip | Format::ZipX) {
            zipspan::write(&tmp, &plan.target, size)
        } else {
            volreader::split_file(&tmp, &plan.target, size, false)
        };
        made.map_err(|e| SzError::Format(format!("Cannot split the archive: {e}")))?;
    } else {
        // Move into place (replace an existing target).
        if plan.target.exists() {
            let _ = std::fs::remove_file(&plan.target);
        }
        std::fs::rename(&tmp, &plan.target).map_err(|e| {
            SzError::Format(format!("Cannot write {}: {e}", plan.target.display()))
        })?;
    }

    if plan.sfx {
        zip_backend::make_sfx(&plan.target, &plan.sfx_meta)?;
    }

    stats.elapsed = started.elapsed().as_secs_f64();

    if plan.delete_src {
        for i in inputs.iter().filter(|i| !i.is_dir) {
            let _ = std::fs::remove_file(&i.source);
        }
        for i in inputs.iter().filter(|i| i.is_dir) {
            let _ = std::fs::remove_dir_all(&i.source);
        }
    }
    Ok(stats)
}

fn temp_path_for(target: &Path) -> PathBuf {
    let dir = target.parent().unwrap_or(Path::new("."));
    let name = target
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "archive".into());
    dir.join(format!(".{name}.superzip-tmp"))
}

// ---------------------------------------------------------------------------
// Writing helpers shared by every backend
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
pub enum SaveOutcome {
    Written(u64),
    Skipped,
}

/// Windows reserved device names cannot be used as file names.
fn reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
            | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9"
            | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
    )
}

pub fn sanitize_component(part: &str) -> Option<String> {
    let cleaned: String = part
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            c if (c as u32) < 0x20 => '_',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim_end_matches([' ', '.']).to_string();
    if cleaned.is_empty() || cleaned == "." {
        return None;
    }
    if reserved(&cleaned) {
        return Some(format!("_{cleaned}"));
    }
    Some(cleaned)
}

/// Convert an archive member name into a safe relative path.
pub fn relative_path(name: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    let normalised = name.replace('\\', "/");
    let mut any = false;
    for part in normalised.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None;
        }
        // Strip a leading drive letter such as "C:".
        let part = part.trim_end_matches(':');
        if part.is_empty() {
            continue;
        }
        let comp = sanitize_component(part)?;
        out.push(comp);
        any = true;
    }
    if any {
        Some(out)
    } else {
        None
    }
}

/// Path for an entry name, honouring flat (no directories) extraction.
pub fn destination(root: &Path, name: &str, flat: bool) -> Option<PathBuf> {
    if flat {
        let base = name.rsplit('/').next().unwrap_or(name);
        let comp = sanitize_component(base)?;
        Some(root.join(comp))
    } else {
        let rel = relative_path(name)?;
        Some(root.join(rel))
    }
}

/// Add the extended-length prefix on Windows when the path is long.
pub fn long_path(p: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let s = p.to_string_lossy();
        if s.len() > 240 && !s.starts_with("\\\\?\\") {
            let abs = if p.is_absolute() {
                p.to_path_buf()
            } else {
                std::env::current_dir()
                    .map(|c| c.join(p))
                    .unwrap_or_else(|_| p.to_path_buf())
            };
            let s = abs.to_string_lossy().replace('/', "\\");
            if s.starts_with("\\\\") {
                return PathBuf::from(format!("\\\\?\\UNC\\{}", &s[2..]));
            }
            return PathBuf::from(format!("\\\\?\\{s}"));
        }
    }
    p.to_path_buf()
}

/// An output file being written. Backends that push data (UnRAR) use it
/// directly; the others go through [`save_stream`].
pub(crate) struct SaveFile {
    out: Option<File>,
    path: PathBuf,
    written: u64,
    zone: Option<u8>,
}

impl SaveFile {
    /// Pick the target path under the overwrite policy and create the file.
    /// `None` means the entry is skipped.
    pub(crate) fn create(
        job: &Job,
        root: &Path,
        name: &str,
        flat: bool,
        policy: OverwritePolicy,
    ) -> Result<Option<Self>> {
        let Some(path) = destination(root, name, flat) else {
            return Ok(None);
        };
        let mut path = long_path(&path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if path.exists() {
            let free_name = |path: &Path| {
                let dir = path.parent().unwrap_or(Path::new("."));
                let base = path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "file".into());
                crate::model::unique_path(dir, &base)
            };
            match policy {
                OverwritePolicy::Skip => {
                    job.file_done();
                    return Ok(None);
                }
                OverwritePolicy::Rename => path = free_name(&path),
                _ => {}
            }
            if path.is_dir() {
                path = free_name(&path);
            }
        }
        let out = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)
            .map_err(|e| SzError::Format(format!("Cannot create {}: {e}", path.display())))?;
        Ok(Some(Self {
            out: Some(out),
            path,
            written: 0,
            zone: job.zone,
        }))
    }

    pub(crate) fn write(&mut self, job: &Job, data: &[u8]) -> Result<()> {
        if let Some(out) = self.out.as_mut() {
            out.write_all(data)?;
        }
        self.written += data.len() as u64;
        job.add_bytes(data.len() as u64);
        Ok(())
    }

    /// Close the file and stamp it. Returns its path and size.
    pub(crate) fn finish(mut self, job: &Job, mtime: Option<i64>) -> (PathBuf, u64) {
        self.out = None;
        // The zone mark counts as a write, so the time is set after it.
        if let Some(zone) = self.zone {
            set_zone(&self.path, zone);
        }
        if let Some(t) = mtime {
            let tt = filetime::FileTime::from_unix_time(t, 0);
            let _ = filetime::set_file_mtime(&self.path, tt);
        }
        job.file_done();
        (std::mem::take(&mut self.path), self.written)
    }

    /// Drop a file whose data turned out to be damaged.
    pub(crate) fn discard(mut self) {
        self.out = None;
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Write one member from `reader` into the destination tree.
#[allow(clippy::too_many_arguments)]
pub fn save_stream<R: Read>(
    job: &Job,
    root: &Path,
    name: &str,
    is_dir: bool,
    size: u64,
    mtime: Option<i64>,
    flat: bool,
    policy: OverwritePolicy,
    reader: R,
) -> Result<SaveOutcome> {
    let _ = size;
    job.check()?;
    if is_dir {
        return Ok(save_dir(job, root, name, flat));
    }
    Ok(match save_file(job, root, name, mtime, flat, policy, reader)? {
        Some((_, n)) => SaveOutcome::Written(n),
        None => SaveOutcome::Skipped,
    })
}

pub(crate) fn save_dir(job: &Job, root: &Path, name: &str, flat: bool) -> SaveOutcome {
    // Without folder names there is no folder to make.
    let path = if flat { None } else { destination(root, name, false) };
    let Some(path) = path else {
        return SaveOutcome::Skipped;
    };
    let _ = std::fs::create_dir_all(long_path(&path));
    job.file_done();
    SaveOutcome::Written(0)
}

/// Like [`save_stream`] for a file, returning where it was written.
///
/// A failing reader means damaged data and is reported as
/// [`SzError::Broken`]; callers may carry on with the next entry. Every
/// other error (disk full, no access) is about the destination.
pub(crate) fn save_file<R: Read>(
    job: &Job,
    root: &Path,
    name: &str,
    mtime: Option<i64>,
    flat: bool,
    policy: OverwritePolicy,
    mut reader: R,
) -> Result<Option<(PathBuf, u64)>> {
    let Some(mut file) = SaveFile::create(job, root, name, flat, policy)? else {
        return Ok(None);
    };
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        let step = job.check().and_then(|_| match reader.read(&mut buf) {
            Ok(n) => file.write(job, &buf[..n]).map(|_| n),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok(usize::MAX),
            Err(e) => Err(SzError::Broken(format!("{name}: {e}"))),
        });
        match step {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) => {
                file.discard();
                return Err(e);
            }
        }
    }
    Ok(Some(file.finish(job, mtime)))
}

// ---------------------------------------------------------------------------
// Mark of the Web
// ---------------------------------------------------------------------------

/// The internet zone Windows recorded for a downloaded file: 3 (Internet)
/// or 4 (Restricted). Trusted and local zones need no mark.
pub fn zone_of(path: &Path) -> Option<u8> {
    // Elsewhere ":Zone.Identifier" would name an ordinary neighbouring file.
    if !cfg!(windows) {
        return None;
    }
    let mut ads = path.as_os_str().to_os_string();
    ads.push(":Zone.Identifier");
    let mut text = String::new();
    File::open(ads).ok()?.take(4096).read_to_string(&mut text).ok()?;
    let zone: u8 = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("ZoneId="))?
        .trim()
        .parse()
        .ok()?;
    (3..=4).contains(&zone).then_some(zone)
}

/// Best effort: FAT and network drives have no alternate streams.
pub fn set_zone(path: &Path, zone: u8) {
    if !cfg!(windows) {
        return;
    }
    let mut ads = path.as_os_str().to_os_string();
    ads.push(":Zone.Identifier");
    let _ = std::fs::write(ads, format!("[ZoneTransfer]\r\nZoneId={zone}\r\n"));
}

/// Files that failed during an extraction or test that kept going.
///
/// One damaged file must not hold back the rest of the archive, but if
/// nothing at all came out the first problem is the result.
pub(crate) fn settle(stats: Stats) -> Result<Stats> {
    if stats.files == 0 && stats.skipped == 0 {
        if let Some(first) = stats.warnings.first() {
            return Err(SzError::Broken(first.clone()));
        }
    }
    Ok(stats)
}

// ---------------------------------------------------------------------------
// Editing: add, delete, rename, comment
// ---------------------------------------------------------------------------
//
// Every edit rebuilds the archive into a temporary file next to it: each
// existing entry is kept (under its old or a new name) or dropped, then new
// files are appended. The result replaces the archive, or is split again
// into the same kind and size of volumes.

/// What an edit does to an existing entry: `Some(name)` keeps it under that
/// name, `None` drops it.
pub type Renamer<'a> = &'a dyn Fn(&str) -> Option<String>;

/// A self-extracting `.exe` would lose its stub if rewritten as a plain
/// archive.
fn is_sfx(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))
}

pub fn can_modify(info: &ArchiveInfo) -> bool {
    info.format.capability().modify && !is_sfx(&info.path)
}

fn check_editable(info: &ArchiveInfo) -> Result<()> {
    if can_modify(info) {
        Ok(())
    } else if is_sfx(&info.path) {
        Err(SzError::Unsupported("Self-extracting archives cannot be modified".into()))
    } else {
        Err(SzError::Unsupported(format!(
            "{} archives cannot be modified",
            info.format.display_name()
        )))
    }
}

/// Settings for re-encoding during a delete or rename (7z and compressed
/// TAR recompress; ZIP copies entries as they are).
fn edit_plan(info: &ArchiveInfo) -> CreatePlan {
    CreatePlan {
        target: info.path.clone(),
        format: info.format,
        level: crate::settings::Settings::load().compression_level,
        password: info.ctx.password.clone(),
        ..CreatePlan::default()
    }
}

/// Add files and folders. A file with the same name as an existing entry
/// replaces it.
pub fn add_files(info: &ArchiveInfo, paths: &[PathBuf], plan: &CreatePlan, job: &Job) -> Result<Stats> {
    check_editable(info)?;
    let exclude = crate::settings::Settings::load().excluded_patterns();
    let mut inputs = build_inputs(paths, &exclude)?;
    let existing_dirs: HashSet<&str> = info
        .entries
        .iter()
        .filter(|e| e.is_dir)
        .map(|e| e.name.trim_end_matches('/'))
        .collect();
    inputs.retain(|i| !(i.is_dir && existing_dirs.contains(i.name.as_str())));
    let replaced: HashSet<String> = inputs.iter().filter(|i| !i.is_dir).map(|i| i.name.clone()).collect();
    job.set_totals(inputs.len().max(1), inputs.iter().map(|i| i.size).sum());
    job.set_title("Adding files");
    rebuild(
        info,
        job,
        &|n| (!replaced.contains(n)).then(|| n.to_string()),
        &inputs,
        plan,
    )
}

/// Delete entries; deleting a folder deletes everything under it.
pub fn delete_entries(info: &ArchiveInfo, names: &[String], job: &Job) -> Result<Stats> {
    check_editable(info)?;
    let gone: Vec<String> = names.iter().map(|n| n.trim_end_matches('/').to_string()).collect();
    job.set_totals(info.entries.len().max(1), 0);
    job.set_title("Deleting entries");
    rebuild(
        info,
        job,
        &|n| {
            let n_trim = n.trim_end_matches('/');
            let hit = gone
                .iter()
                .any(|d| n_trim == d || n_trim.starts_with(&format!("{d}/")));
            (!hit).then(|| n.to_string())
        },
        &[],
        &edit_plan(info),
    )
}

/// Rename an entry; renaming a folder moves everything under it.
pub fn rename_entry(info: &ArchiveInfo, from: &str, to: &str, job: &Job) -> Result<Stats> {
    check_editable(info)?;
    let from = from.trim_end_matches('/');
    let to = to.trim_end_matches('/');
    if from != to && info.entries.iter().any(|e| e.name.trim_end_matches('/') == to) {
        return Err(SzError::Format("The same file name already exists".into()));
    }
    job.set_totals(info.entries.len().max(1), 0);
    job.set_title("Renaming");
    rebuild(
        info,
        job,
        &|n| {
            let slash = if n.ends_with('/') { "/" } else { "" };
            let n_trim = n.trim_end_matches('/');
            Some(if n_trim == from {
                format!("{to}{slash}")
            } else if let Some(rest) = n_trim.strip_prefix(&format!("{from}/")) {
                format!("{to}/{rest}{slash}")
            } else {
                n.to_string()
            })
        },
        &[],
        &edit_plan(info),
    )
}

pub fn set_comment(info: &ArchiveInfo, comment: &str) -> Result<()> {
    if !info.format.capability().comment {
        return Err(SzError::Unsupported(
            "This format has no archive comment".into(),
        ));
    }
    check_editable(info)?;
    let tmp = temp_path_for(&info.path);
    if let Err(e) = zip_backend::set_comment(info, comment, &tmp) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    replace_archive(info, &tmp)
}

fn rebuild(
    info: &ArchiveInfo,
    job: &Job,
    keep: Renamer,
    extra: &[InputFile],
    plan: &CreatePlan,
) -> Result<Stats> {
    let tmp = temp_path_for(&info.path);
    let started = Instant::now();
    let result = match info.format {
        Format::Zip | Format::ZipX => zip_backend::rebuild(info, job, keep, extra, plan, &tmp),
        Format::SevenZ => sevenz::rebuild(info, job, keep, extra, plan, &tmp),
        Format::Tar | Format::Tgz | Format::Tbz2 | Format::Txz | Format::Tzst => {
            tar_backend::rebuild(info, job, keep, extra, plan, &tmp)
        }
        _ => Err(SzError::Unsupported(format!(
            "{} archives cannot be modified",
            info.format.display_name()
        ))),
    }
    // A cancel after the last entry must still leave the archive alone.
    .and_then(|s| job.check().map(|_| s));
    let mut stats = match result {
        Ok(s) => s,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
    };
    replace_archive(info, &tmp)?;
    stats.elapsed = started.elapsed().as_secs_f64();
    Ok(stats)
}

/// Put a rebuilt archive in place of the original. A split archive is
/// split again into the same kind and size of volumes; the new volumes are
/// written to a staging folder first, so a failure leaves the old set.
fn replace_archive(info: &ArchiveInfo, tmp: &Path) -> Result<()> {
    let fail = |e: std::io::Error| SzError::Format(format!("Cannot replace the archive: {e}"));
    // The new file must not lose the "from the internet" mark.
    let zone = zone_of(&info.path);
    let mark = |p: &Path| {
        if let Some(z) = zone {
            set_zone(p, z);
        }
    };
    if info.volumes.len() <= 1 {
        std::fs::rename(tmp, &info.path).map_err(fail)?;
        mark(&info.path);
        return Ok(());
    }
    let first = &info.volumes[0];
    let size = std::fs::metadata(first).map_err(fail)?.len();
    let dir = first.parent().map(Path::to_path_buf).unwrap_or_default();
    let stage = dir.join(format!(".superzip-edit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(fail)?;
    let file_name = |p: &Path| p.file_name().map(|n| n.to_os_string()).unwrap_or_default();

    let made = if zipspan::is_zip_set(&info.volumes) {
        let last = info.volumes.last().unwrap();
        zipspan::write(tmp, &stage.join(file_name(last)), size)
    } else {
        // name.7z.001 -> name.7z; a set that now fits in one volume keeps
        // the .001 name, so the path that was opened stays valid.
        let first_name = file_name(first).to_string_lossy().into_owned();
        let base = first_name
            .rsplit_once('.')
            .map(|(b, _)| b.to_string())
            .unwrap_or(first_name.clone());
        volreader::split_file(tmp, &stage.join(base), size, false).and_then(|v| {
            if v.len() == 1 {
                let keep = stage.join(&first_name);
                std::fs::rename(&v[0], &keep)?;
                Ok(vec![keep])
            } else {
                Ok(v)
            }
        })
    };
    let made = match made {
        Ok(m) => m,
        Err(e) => {
            let _ = std::fs::remove_file(tmp);
            let _ = std::fs::remove_dir_all(&stage);
            return Err(fail(e));
        }
    };
    for old in &info.volumes {
        std::fs::remove_file(old).map_err(fail)?;
    }
    for new in &made {
        let to = dir.join(file_name(new));
        std::fs::rename(new, &to).map_err(fail)?;
        mark(&to);
    }
    let _ = std::fs::remove_dir_all(&stage);
    Ok(())
}

// ---------------------------------------------------------------------------
// Extraction pre-scan (used to resolve the "duplicate file" dialog)
// ---------------------------------------------------------------------------

/// Destination paths that already exist for the given selection.
pub fn find_conflicts(info: &ArchiveInfo, plan: &ExtractPlan) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in plan.selected_entries(info) {
        if e.is_dir {
            continue;
        }
        if let Some(p) = destination(&plan.dest, &e.name, plan.flat) {
            if p.exists() {
                out.push(p);
            }
        }
    }
    out
}

/// Free space on the volume containing `path`.
pub fn free_space(path: &Path) -> Option<u64> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let mut free = 0u64;
        let mut total = 0u64;
        let mut avail = 0u64;
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        wide.push(0);
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut avail as *mut u64,
                &mut total as *mut u64,
                &mut free as *mut u64,
            )
        };
        if ok != 0 {
            return Some(avail);
        }
        None
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        // SAFETY: a NUL-terminated path and a correctly sized out struct.
        unsafe {
            let mut s: libc::statvfs = std::mem::zeroed();
            (libc::statvfs(c.as_ptr(), &mut s) == 0).then(|| s.f_bavail as u64 * s.f_frsize as u64)
        }
    }
}

#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

pub fn open_read(path: &Path) -> Result<File> {
    File::open(path).map_err(|e| {
        let msg = if e.kind() == io::ErrorKind::PermissionDenied {
            format!("Cannot open file ({}) because access is denied", path.display())
        } else {
            format!("Cannot open file ({})", path.display())
        };
        SzError::Format(msg)
    })
}

/// The bytes of an archive: joined from its `.001`, `.002`, … pieces, or
/// taken from inside a self-extracting program.
pub(crate) fn open_source(path: &Path) -> Result<Box<dyn volreader::ReadSeek>> {
    let volumes = volreader::numbered_volumes(path);
    if volumes.len() > 1 {
        return read_seek(path, &volumes);
    }
    let file = open_read(path)?;
    match sfx::find(path) {
        Some(p) => Ok(Box::new(zip_backend::SubFile::open(path, p.start, p.len)?)),
        None => Ok(Box::new(file)),
    }
}

pub fn read_seek(path: &Path, volumes: &[PathBuf]) -> Result<Box<dyn volreader::ReadSeek>> {
    if volumes.len() > 1 {
        volreader::VolumeReader::open_any(volumes).map_err(SzError::Io)
    } else {
        Ok(Box::new(open_read(path)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert!(glob_match("*.txt", "a.txt"));
        assert!(!glob_match("*.txt", "a.txt.bak"));
        assert!(glob_match("thumbs.db", "thumbs.db"));
        assert!(glob_match("a?c", "abc"));
        // Patterns are compared case-insensitively by is_excluded().
        assert!(is_excluded("dir/Thumbs.db", &["thumbs.db".to_string()]));
        assert!(!is_excluded("dir/keep.txt", &["thumbs.db".to_string()]));
    }

    #[test]
    fn sanitizing() {
        assert_eq!(sanitize_component("a:b").unwrap(), "a_b");
        assert_eq!(sanitize_component("..").is_none(), true);
        assert_eq!(sanitize_component("CON").unwrap(), "_CON");
        assert_eq!(
            relative_path("../../etc/passwd").is_none(),
            true,
            "path traversal must be rejected"
        );
        assert!(relative_path("dir/file.txt").is_some());
    }
}
