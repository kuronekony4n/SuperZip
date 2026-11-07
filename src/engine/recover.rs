//! Password recovery (brute force) for ZIP archives.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use rayon::prelude::*;
use zip::ZipArchive;

use super::{ArchiveInfo, Job, Result, Stats};
use crate::SzError;

#[derive(Clone, Debug)]
pub struct RecoverOptions {
    pub charset: Vec<u8>,
    pub min_len: usize,
    pub max_len: usize,
    pub prefix: String,
    pub threads: usize,
    /// Stop after this many attempts (0 = unlimited).
    pub limit: u64,
}

impl Default for RecoverOptions {
    fn default() -> Self {
        Self {
            charset: b"abcdefghijklmnopqrstuvwxyz0123456789".to_vec(),
            min_len: 1,
            max_len: 4,
            prefix: String::new(),
            threads: 0,
            limit: 0,
        }
    }
}

fn candidate(charset: &[u8], len: usize, mut index: u64, prefix: &str) -> String {
    let base = charset.len() as u64;
    let mut out = vec![0u8; len];
    for i in (0..len).rev() {
        out[i] = charset[(index % base) as usize];
        index /= base;
    }
    let mut s = String::with_capacity(prefix.len() + len);
    s.push_str(prefix);
    s.push_str(&String::from_utf8_lossy(&out));
    s
}

/// Verify a password against a ZIP entry.
pub fn try_zip_password(path: &Path, index: usize, password: &str) -> bool {
    let Ok(f) = File::open(path) else {
        return false;
    };
    let Ok(mut archive) = ZipArchive::new(f) else {
        return false;
    };
    let opened = archive.by_index_decrypt(index, password.as_bytes());
    let Ok(mut entry) = opened else {
        return false;
    };
    // Reading to the end validates the CRC (ZipCrypto) or the AES MAC.
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        match entry.read(&mut buf) {
            Ok(0) => return true,
            Ok(n) => {
                total += n as u64;
                if total > 8 * 1024 * 1024 {
                    return true;
                }
            }
            Err(_) => return false,
        }
    }
}

/// Try every password in the configured keyspace.
pub fn recover(info: &ArchiveInfo, opts: &RecoverOptions, job: &Job) -> Result<Option<String>> {
    if info.format != crate::format::Format::Zip && info.format != crate::format::Format::ZipX {
        return Err(SzError::Unsupported(
            "Password recovery supports ZIP archives".into(),
        ));
    }
    if opts.charset.is_empty() || opts.min_len == 0 || opts.max_len < opts.min_len {
        return Err(SzError::Format("Select at least one character type".into()));
    }
    // Smallest encrypted entry gives the fastest verification.
    let target = info
        .entries
        .iter()
        .filter(|e| e.encrypted && !e.is_dir)
        .min_by_key(|e| e.size)
        .ok_or_else(|| SzError::Format("This archive has no password set".into()))?;

    let hit: Mutex<Option<String>> = Mutex::new(None);
    let stop = AtomicBool::new(false);
    let tried = AtomicU64::new(0);
    let path = info.path.clone();
    let index = target.index;
    let charset = opts.charset.clone();
    let prefix = opts.prefix.clone();
    let threads = if opts.threads == 0 {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
    } else {
        opts.threads
    };
    job.set_title("Recovering the password");

    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .map_err(|e| SzError::Other(e.to_string()))?;

    let mut found = None;
    for len in opts.min_len..=opts.max_len {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let total = (charset.len() as u64).saturating_pow(len as u32);
        if total == 0 {
            break;
        }
        job.p.files_total.store(total as usize, Ordering::Relaxed);
        let result = pool.install(|| {
            (0..total).into_par_iter().try_for_each(|i| {
                if stop.load(Ordering::Relaxed) {
                    return Err(());
                }
                if let Err(_e) = job.check() {
                    stop.store(true, Ordering::Relaxed);
                    return Err(());
                }
                let n = tried.fetch_add(1, Ordering::Relaxed);
                if opts.limit > 0 && n >= opts.limit {
                    stop.store(true, Ordering::Relaxed);
                    return Err(());
                }
                if n % 512 == 0 {
                    job.p.bytes_done.store(n as u64, Ordering::Relaxed);
                    let pw = candidate(&charset, len, i, &prefix);
                    job.file_started(&pw, 0);
                }
                let pw = candidate(&charset, len, i, &prefix);
                if try_zip_password(&path, index, &pw) {
                    if let Ok(mut slot) = hit.lock() {
                        *slot = Some(pw);
                    }
                    stop.store(true, Ordering::Relaxed);
                    return Err(());
                }
                Ok(())
            })
        });
        let _ = result;
        if let Some(p) = hit.lock().ok().and_then(|mut g| g.take()) {
            found = Some(p);
            break;
        }
        if job.is_cancelled() {
            return Err(SzError::Cancelled);
        }
    }
    Ok(found)
}

/// Quick validation used by the password dialog.
pub fn verify(info: &ArchiveInfo, password: &str) -> bool {
    let Some(entry) = info.entries.iter().find(|e| e.encrypted && !e.is_dir) else {
        return true;
    };
    match info.format {
        crate::format::Format::Zip | crate::format::Format::ZipX => {
            try_zip_password(&info.path, entry.index, password)
        }
        _ => {
            // Other formats: attempt a single entry read.
            let mut ctx = info.ctx.clone();
            ctx.password = Some(password.to_string());
            match crate::engine::open(&info.path, &ctx) {
                Ok(fresh) => crate::engine::read_entry(&fresh, &entry.name).is_ok(),
                Err(_) => false,
            }
        }
    }
}

#[allow(dead_code)]
fn unused(_s: Stats) {}
