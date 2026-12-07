//! ZPAQ reading, checked against archives made by the reference zpaq 7.15
//! tool. See `tests/fixtures/zpaq/README.md` for how each one was made.
//!
//! The fixtures are committed; a missing one fails the test (rebuild them
//! with `make_fixtures.sh`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use superzip::engine::{self, ArchiveInfo, ExtractPlan, Job, Progress, ReadCtx};
use superzip::format::Format;
use superzip::settings::OverwritePolicy;
use superzip::SzError;

const REQUIRED: &[&str] = &[
    "m0.zpaq",
    "m1.zpaq",
    "m2.zpaq",
    "m3.zpaq",
    "m4.zpaq",
    "m5.zpaq",
    "versions.zpaq",
    "encrypted.zpaq",
];

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/zpaq")
}

/// Path of a required fixture; panics when it is missing.
fn fixture(name: &str) -> Option<PathBuf> {
    assert!(REQUIRED.contains(&name), "{name} is not a required fixture");
    let p = dir().join(name);
    assert!(p.exists(), "fixture {name} is missing; run tests/fixtures/zpaq/make_fixtures.sh");
    Some(p)
}

fn src(rel: &str) -> Vec<u8> {
    std::fs::read(dir().join("src").join(rel)).unwrap()
}

fn job() -> Job {
    Job::new(Arc::new(Progress::default()))
}

fn utc(info: &ArchiveInfo, name: &str) -> String {
    info.find(name)
        .unwrap()
        .modified
        .map(|d| d.with_timezone(&chrono::Utc).format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_default()
}

/// Open, then check names, sizes, contents (read_entry and extraction),
/// and that `test` passes.
fn check(path: &Path, files: &BTreeMap<&str, Vec<u8>>, dirs_under: &str) -> ArchiveInfo {
    let info = engine::open(path, &ReadCtx::default())
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert_eq!(info.format, Format::Zpaq);

    let listed: Vec<&str> = info
        .entries
        .iter()
        .filter(|e| !e.is_dir)
        .map(|e| e.name.as_str())
        .collect();
    let expected: Vec<&str> = files.keys().copied().collect();
    let mut listed_sorted = listed.clone();
    listed_sorted.sort();
    assert_eq!(listed_sorted, expected, "{}", path.display());
    for e in info.entries.iter().filter(|e| e.is_dir) {
        assert!(e.name.ends_with('/'), "folder {}", e.name);
        assert!(e.name.starts_with(dirs_under), "folder {}", e.name);
    }

    for (name, data) in files {
        let e = info.find(name).unwrap();
        assert_eq!(e.size, data.len() as u64, "{name} size");
        assert_eq!(&engine::read_entry(&info, name).unwrap(), data, "{name} content");
    }

    let stats = engine::test(&info, &job()).unwrap_or_else(|e| panic!("test {}: {e}", path.display()));
    assert_eq!(stats.files, info.entries.len());
    assert_eq!(stats.bytes, files.values().map(|d| d.len() as u64).sum::<u64>());

    let out = std::env::temp_dir().join(format!(
        "superzip-zpaq-it-{}-{}",
        std::process::id(),
        path.file_stem().unwrap().to_string_lossy()
    ));
    let _ = std::fs::remove_dir_all(&out);
    let mut plan = ExtractPlan::all_to(&out);
    plan.overwrite = OverwritePolicy::Overwrite;
    engine::extract(&info, &plan, &job()).unwrap();
    for (name, data) in files {
        assert_eq!(&std::fs::read(out.join(name)).unwrap(), data, "{name} extracted");
    }
    let _ = std::fs::remove_dir_all(&out);
    info
}

fn data_files() -> BTreeMap<&'static str, Vec<u8>> {
    let mut m = BTreeMap::new();
    for rel in ["data/empty.txt", "data/hello.txt", "data/sub/notes.md", "data/sub/random.bin"] {
        m.insert(rel, src(rel));
    }
    m
}

#[test]
fn every_method_level() {
    for level in 0..=5 {
        let Some(path) = fixture(&format!("m{level}.zpaq")) else {
            return;
        };
        let info = check(&path, &data_files(), "data/");
        assert!(info.find("data/sub/notes.md").unwrap().attributes.is_some());
        assert_eq!(utc(&info, "data/hello.txt"), "2021-03-04 05:06:07");
        assert_eq!(info.find("data/empty.txt").unwrap().size, 0);
    }
}

#[test]
fn latest_version_with_dedup_and_deletes() {
    let Some(path) = fixture("versions.zpaq") else {
        return;
    };
    let a = src("ver_v1/a.txt");
    let mut files = BTreeMap::new();
    files.insert("ver/a.txt", a.clone());
    files.insert("ver/b.txt", src("ver_v2/b.txt"));
    files.insert("ver/d.txt", a);
    let info = check(&path, &files, "ver/");
    assert!(info.find("ver/c.txt").is_none(), "deleted file is listed");
    assert_eq!(utc(&info, "ver/a.txt"), "2021-01-01 10:00:00");
    assert_eq!(utc(&info, "ver/b.txt"), "2022-02-02 12:00:00");
}

#[test]
fn encrypted_archive_is_reported() {
    let Some(path) = fixture("encrypted.zpaq") else {
        return;
    };
    match engine::open(&path, &ReadCtx::default()) {
        Err(SzError::Unsupported(m)) => assert!(m.contains("encrypted"), "{m}"),
        Err(e) => panic!("unexpected error: {e}"),
        Ok(_) => panic!("encrypted archive opened"),
    }
}

#[test]
fn detected_by_content() {
    let Some(path) = fixture("m1.zpaq") else {
        return;
    };
    let copy = std::env::temp_dir().join(format!("superzip-zpaq-it-{}.bin", std::process::id()));
    std::fs::copy(&path, &copy).unwrap();
    assert_eq!(Format::detect(&copy), Format::Zpaq);
    let _ = std::fs::remove_file(copy);
}

#[test]
fn streaming_format() {
    for name in ["streaming.zpaq", "streaming_cm.zpaq"] {
        let path = dir().join(name);
        if !path.exists() {
            eprintln!("skipping: optional fixture {name} not present");
            continue;
        }
        check(&path, &data_files(), "data/");
    }
}
