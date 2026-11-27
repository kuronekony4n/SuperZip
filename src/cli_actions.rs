//! Command-line actions used by the Explorer context menu.
//!
//! ```text
//! superzip.exe --extract-here      <archive>   smart extract next to it, then exit
//! superzip.exe --extract-to-folder <archive>   extract into "<archive name>\", then exit
//! superzip.exe --extract           <archive>   open the extract dialog
//! superzip.exe --test              <archive>   open and test the archive
//! superzip.exe --add <file-or-folder>...       open "add to archive" with all of them
//! ```
//!
//! Explorer starts one process per selected item. For `--add` the processes
//! meet in a small queue folder: the first one becomes the leader, waits a
//! moment for the others to drop their paths in, then opens one dialog with
//! all of them; the rest exit quietly.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CliAction {
    ExtractHere,
    ExtractToFolder,
    ExtractDialog,
    Test,
}

impl CliAction {
    pub fn from_flag(flag: &str) -> Option<Self> {
        match flag {
            "--extract-here" => Some(Self::ExtractHere),
            "--extract-to-folder" => Some(Self::ExtractToFolder),
            "--extract" => Some(Self::ExtractDialog),
            "--test" => Some(Self::Test),
            _ => None,
        }
    }

    /// Quick actions close the window once they succeed.
    pub fn exits_when_done(self) -> bool {
        matches!(self, Self::ExtractHere | Self::ExtractToFolder)
    }
}

static ARGS_OVERRIDE: OnceLock<Vec<String>> = OnceLock::new();

/// Replace the process arguments the app reads (used after `--add` merging).
pub fn set_args(args: Vec<String>) {
    let _ = ARGS_OVERRIDE.set(args);
}

/// Arguments after the program name.
pub fn args() -> Vec<String> {
    ARGS_OVERRIDE
        .get()
        .cloned()
        .unwrap_or_else(|| std::env::args().skip(1).collect())
}

/// How long the leader waits for sibling processes to queue their paths.
const GATHER: Duration = Duration::from_millis(600);
/// A leader lock older than this is from a crashed process.
const STALE: Duration = Duration::from_secs(15);

/// Merge `--add` paths from every process Explorer started for one
/// selection. Returns all paths for the leader, `None` for the others
/// (their paths were handed to the leader).
pub fn gather_add_paths(mine: &[PathBuf]) -> Option<Vec<PathBuf>> {
    gather_in(&std::env::temp_dir().join("superzip-add-queue"), mine)
}

fn gather_in(dir: &Path, mine: &[PathBuf]) -> Option<Vec<PathBuf>> {
    if std::fs::create_dir_all(dir).is_err() {
        return Some(mine.to_vec());
    }
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let my_file = dir.join(format!("{stamp}-{}.queue", std::process::id()));
    let body: Vec<String> = mine.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    if std::fs::write(&my_file, body.join("\n")).is_err() {
        return Some(mine.to_vec());
    }
    let lock = dir.join("leader.lock");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(meta) = std::fs::metadata(&lock) {
            let old = meta.modified().ok().and_then(|m| m.elapsed().ok()).unwrap_or_default();
            if old > STALE {
                let _ = std::fs::remove_file(&lock);
            }
        }
        if std::fs::OpenOptions::new().write(true).create_new(true).open(&lock).is_ok() {
            std::thread::sleep(GATHER);
            let all = collect(dir);
            let _ = std::fs::remove_file(&lock);
            return Some(if all.is_empty() { mine.to_vec() } else { all });
        }
        // Someone else leads. Once our file is gone they have our paths.
        std::thread::sleep(Duration::from_millis(50));
        if !my_file.exists() {
            return None;
        }
        if Instant::now() > deadline {
            let _ = std::fs::remove_file(&my_file);
            return Some(mine.to_vec());
        }
    }
}

/// Read and remove every queued file, oldest first, without duplicates.
fn collect(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "queue")).collect())
        .unwrap_or_default();
    files.sort();
    let mut out: Vec<PathBuf> = Vec::new();
    for f in files {
        if let Ok(text) = std::fs::read_to_string(&f) {
            for line in text.lines().filter(|l| !l.trim().is_empty()) {
                let p = PathBuf::from(line);
                if !out.contains(&p) {
                    out.push(p);
                }
            }
        }
        let _ = std::fs::remove_file(&f);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_processes_merge_into_one_leader() {
        let dir = std::env::temp_dir().join(format!("sz-queue-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let handles: Vec<_> = (0..5)
            .map(|i| {
                let dir = dir.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(i * 30));
                    gather_in(&dir, &[PathBuf::from(format!("C:/x/file{i}.txt"))])
                })
            })
            .collect();
        let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let leaders: Vec<_> = results.iter().flatten().collect();
        assert_eq!(leaders.len(), 1, "exactly one process opens the dialog");
        let mut got: Vec<String> = leaders[0].iter().map(|p| p.to_string_lossy().into_owned()).collect();
        got.sort();
        let want: Vec<String> = (0..5).map(|i| format!("C:/x/file{i}.txt")).collect();
        assert_eq!(got, want, "the leader gets every selected item");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn flags_parse() {
        assert_eq!(CliAction::from_flag("--extract-here"), Some(CliAction::ExtractHere));
        assert!(CliAction::ExtractToFolder.exits_when_done());
        assert!(!CliAction::Test.exits_when_done());
        assert_eq!(CliAction::from_flag("--nope"), None);
    }
}
