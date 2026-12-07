//! ISO 9660 reading against images made by pycdlib
//! (`tools/make-iso-fixtures.py`): Rock Ridge, Joliet and plain names.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use superzip::engine::{self, ExtractPlan, Job, Progress, ReadCtx};
use superzip::format::Format;

const HELLO: &[u8] = b"hello from rock ridge\n";
const UNICODE: &str = "日本語のファイル.txt";

fn big() -> Vec<u8> {
    (0..70_000u32).map(|i| ((i * 7 + i / 251) & 0xFF) as u8).collect()
}

fn long_name() -> String {
    format!(
        "a-really-long-file-name-that-iso9660-level-1-could-never-hold-{}.txt",
        "x".repeat(120)
    )
}

/// Unpack `tests/fixtures/iso/<name>.iso.gz` into a temp dir.
fn fixture(name: &str) -> (PathBuf, PathBuf) {
    fixture_in(name, name)
}

fn fixture_in(name: &str, tag: &str) -> (PathBuf, PathBuf) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/iso")
        .join(format!("{name}.iso.gz"));
    let mut gz = flate2::read::GzDecoder::new(std::fs::File::open(&src).unwrap());
    let mut raw = Vec::new();
    gz.read_to_end(&mut raw).unwrap();
    let dir = std::env::temp_dir().join(format!("sz_iso_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let iso = dir.join(format!("{name}.iso"));
    std::fs::write(&iso, raw).unwrap();
    (dir, iso)
}

fn job() -> Job {
    Job::new(Arc::new(Progress::default()))
}

fn names(info: &engine::ArchiveInfo) -> Vec<String> {
    info.entries.iter().map(|e| e.name.clone()).collect()
}

#[test]
fn rock_ridge_names_modes_links_and_deep_folders() {
    for fixture_name in ["rockridge", "rockridge_joliet"] {
        let (dir, iso) = fixture(fixture_name);
        assert_eq!(Format::detect(&iso), Format::Iso);
        let info = engine::open(&iso, &ReadCtx::default()).unwrap();
        let all = names(&info);

        // Rock Ridge wins over Joliet: case-preserved, long and Unicode names.
        assert!(all.contains(&"Hello.txt".to_string()), "{fixture_name}: {all:?}");
        assert!(all.contains(&long_name()), "{fixture_name}: long name missing");
        assert!(all.contains(&UNICODE.to_string()));

        // Ten levels deep: relocated through rr_moved and put back in place.
        let deep = (1..=10).map(|n| format!("dir{n}")).collect::<Vec<_>>().join("/") + "/deep.txt";
        assert!(all.contains(&deep), "{fixture_name}: {all:?}");
        assert!(
            !all.iter().any(|n| n.starts_with("rr_moved/") && n.ends_with("deep.txt")),
            "relocated folder listed twice: {all:?}"
        );

        // POSIX permissions.
        let mode = |n: &str| info.find(n).unwrap().attributes_text();
        assert_eq!(mode("Hello.txt"), "-rw-r--r--");
        assert_eq!(mode("script.sh"), "-rwxr-xr-x");
        assert_eq!(mode("big.bin"), "-rw-------");
        assert_eq!(mode(&deep), "-r--r--r--");
        assert!(mode("dir1").starts_with('d'));

        // Symlinks are listed with their target and skipped on extraction.
        let link = info.find("link-to-hello").unwrap();
        assert!(link.extra.contains(&"-> Hello.txt".to_string()), "{:?}", link.extra);
        let abs = info.find("abs-link").unwrap();
        assert!(abs.extra.contains(&"-> /usr/share/../lib/x".to_string()), "{:?}", abs.extra);

        // Contents.
        assert_eq!(engine::read_entry(&info, "Hello.txt").unwrap(), HELLO);
        assert_eq!(engine::read_entry(&info, "big.bin").unwrap(), big());
        assert_eq!(engine::read_entry(&info, &deep).unwrap(), b"deep file\n");
        assert_eq!(engine::read_entry(&info, UNICODE).unwrap(), UNICODE.as_bytes());

        let stats = engine::test(&info, &job()).unwrap();
        assert_eq!(stats.files, 6);

        let out = dir.join("out");
        let stats = engine::extract(&info, &ExtractPlan::all_to(&out), &job()).unwrap();
        assert_eq!(stats.files, 6);
        assert_eq!(stats.skipped, 2, "the two symlinks");
        assert_eq!(std::fs::read(out.join("big.bin")).unwrap(), big());
        assert_eq!(std::fs::read(out.join(&deep)).unwrap(), b"deep file\n");
        assert!(out.join(long_name()).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn joliet_names() {
    let (dir, iso) = fixture("joliet");
    let info = engine::open(&iso, &ReadCtx::default()).unwrap();
    let all = names(&info);
    assert!(all.contains(&"Hello.txt".to_string()), "{all:?}");
    assert!(all.contains(&UNICODE.to_string()), "{all:?}");
    assert!(all.contains(&"Dir1/Dir2/Dir3/Dir4/deep.txt".to_string()), "{all:?}");
    assert!(info.entries.iter().all(|e| e.host_os.is_none()));
    assert_eq!(engine::read_entry(&info, "big.bin").unwrap(), big());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn plain_names() {
    let (dir, iso) = fixture("plain");
    let info = engine::open(&iso, &ReadCtx::default()).unwrap();
    let all = names(&info);
    assert!(all.contains(&"HELLO.TXT".to_string()), "{all:?}");
    assert!(all.contains(&"D1/D2/D3/D4/DEEP.TXT".to_string()), "{all:?}");
    assert_eq!(engine::read_entry(&info, "HELLO.TXT").unwrap(), HELLO);
    assert_eq!(engine::test(&info, &job()).unwrap().files, 4);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn truncated_image_fails_the_test() {
    let (dir, iso) = fixture_in("rockridge", "truncated");
    let info = engine::open(&iso, &ReadCtx::default()).unwrap();
    // Cut the tail off (file data sits after the directories): the listing
    // was read already, reading every file must now fail.
    let raw = std::fs::read(&iso).unwrap();
    std::fs::write(&iso, &raw[..raw.len() - 40_000]).unwrap();
    assert!(engine::test(&info, &job()).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
