//! LZH creation round trips: build archives with `engine::create`, then read
//! them back through the regular (delharc based) reader.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use superzip::engine::{self, CreatePlan, ExtractPlan, Job, Progress, ReadCtx};
use superzip::format::Format;
use superzip::settings::OverwritePolicy;

/// Deterministic pseudo-random bytes (xorshift64*).
fn noise(len: usize, mut seed: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        seed ^= seed >> 12;
        seed ^= seed << 25;
        seed ^= seed >> 27;
        out.extend_from_slice(&seed.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes());
    }
    out.truncate(len);
    out
}

/// Text-like data with a large vocabulary, so it compresses but still needs
/// many codes (and so many Huffman blocks).
fn wordy(len: usize, seed: u64) -> Vec<u8> {
    const WORDS: &[&str] = &[
        "archive", "header", "window", "match", "length", "position", "huffman", "block",
        "table", "lzh", "lha", "level", "crc", "stream", "bytes", "the", "a", "of", "and",
        "compress", "literal", "slide", "dictionary", "tree", "code", "bits", "zero", "run",
    ];
    let r = noise(len, seed);
    let mut out = Vec::with_capacity(len + 32);
    let mut i = 0;
    while out.len() < len {
        let w = WORDS[r[i % r.len()] as usize % WORDS.len()];
        out.extend_from_slice(w.as_bytes());
        // Sprinkle numbers so long repeats stay rare.
        if r[(i + 1) % r.len()] < 40 {
            out.extend_from_slice(format!(" {}", r[(i + 2) % r.len()]).as_bytes());
        }
        out.push(if r[(i + 3) % r.len()] < 20 { b'\n' } else { b' ' });
        i += 4;
    }
    out.truncate(len);
    out
}

struct Fixture {
    root: PathBuf,
    files: Vec<(String, Vec<u8>)>,
}

fn fixture(tag: &str) -> Fixture {
    let root = std::env::temp_dir().join(format!("sz_lzh_write_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let src = root.join("src");
    let files: Vec<(String, Vec<u8>)> = vec![
        ("empty.txt".into(), Vec::new()),
        ("hello.txt".into(), b"Hello, LZH! Hello, LZH! Hello, LZH!\n".to_vec()),
        ("text.txt".into(), wordy(20_000, 1)),
        ("random.bin".into(), noise(70_000, 2)),
        ("big.txt".into(), wordy(400_000, 3)),
        ("zeros.bin".into(), vec![0u8; 200_000]),
        ("sub/nested.txt".into(), b"inside a folder\n".repeat(50)),
        ("sub/deeper/more.txt".into(), wordy(5_000, 4)),
        ("한글.txt".into(), "안녕하세요 LZH\n".repeat(20).into_bytes()),
        ("日本語.txt".into(), "こんにちは、世界。\n".repeat(20).into_bytes()),
    ];
    for (name, data) in &files {
        let p = src.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, data).unwrap();
    }
    fs::create_dir_all(src.join("emptydir")).unwrap();
    Fixture { root, files }
}

fn job() -> Job {
    Job::new(Arc::new(Progress::default()))
}

fn create(fx: &Fixture, level: u8, name: &str) -> PathBuf {
    let src = fx.root.join("src");
    let mut paths: Vec<PathBuf> = fs::read_dir(&src).unwrap().map(|e| e.unwrap().path()).collect();
    paths.sort();
    let inputs = engine::build_inputs(&paths, &[]).unwrap();
    let target = fx.root.join(name);
    let plan = CreatePlan {
        target: target.clone(),
        format: Format::Lzh,
        level,
        ..CreatePlan::default()
    };
    engine::create(&plan, &inputs, &job()).unwrap();
    target
}

fn check_roundtrip(fx: &Fixture, archive: &Path, level: u8) {
    let info = engine::open(archive, &ReadCtx::default()).unwrap();
    assert_eq!(info.format, Format::Lzh);
    let names: HashSet<&str> = info.entries.iter().map(|e| e.name.as_str()).collect();
    for dir in ["sub", "sub/deeper", "emptydir"] {
        let e = info.find(dir).unwrap_or_else(|| panic!("missing folder {dir}: {names:?}"));
        assert!(e.is_dir, "{dir} should be a folder");
    }
    for (name, data) in &fx.files {
        let e = info.find(name).unwrap_or_else(|| panic!("missing {name}: {names:?}"));
        assert!(!e.is_dir);
        assert_eq!(e.size, data.len() as u64, "{name} size");
        assert!(e.modified.is_some(), "{name} has a timestamp");
        let back = engine::read_entry(&info, name).unwrap();
        assert!(back == *data, "{name} differs after a round trip (level {level})");
        if level == 0 || data.is_empty() {
            assert_eq!(e.method, "-lh0-", "{name}");
        }
    }
    let rnd = info.find("random.bin").unwrap();
    assert_eq!(rnd.method, "-lh0-", "incompressible data is stored");
    assert_eq!(rnd.packed, rnd.size);
    if level > 0 {
        let want = if level >= 7 { "-lh7-" } else { "-lh5-" };
        for name in ["text.txt", "big.txt", "zeros.bin", "한글.txt"] {
            let e = info.find(name).unwrap();
            assert_eq!(e.method, want, "{name}");
            assert!(e.packed < e.size, "{name} should shrink");
        }
        let zeros = info.find("zeros.bin").unwrap();
        assert!(zeros.packed < 2_000, "200 KB of zeros packed to {}", zeros.packed);
    }

    // Whole-archive test and extraction.
    engine::test(&info, &job()).unwrap();
    let out = fx.root.join(format!("out{level}"));
    let mut plan = ExtractPlan::all_to(&out);
    plan.overwrite = OverwritePolicy::Overwrite;
    engine::extract(&info, &plan, &job()).unwrap();
    for (name, data) in &fx.files {
        let got = fs::read(out.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(got == *data, "{name} differs after extraction");
    }
    assert!(out.join("emptydir").is_dir());
}

#[test]
fn lh5_roundtrip() {
    let fx = fixture("lh5");
    let a = create(&fx, 5, "lh5.lzh");
    check_roundtrip(&fx, &a, 5);
    let _ = fs::remove_dir_all(&fx.root);
}

#[test]
fn lh5_fast_roundtrip() {
    let fx = fixture("lh5fast");
    let a = create(&fx, 1, "fast.lha");
    check_roundtrip(&fx, &a, 1);
    let _ = fs::remove_dir_all(&fx.root);
}

#[test]
fn lh7_roundtrip() {
    let fx = fixture("lh7");
    let a = create(&fx, 9, "lh7.lzh");
    check_roundtrip(&fx, &a, 9);
    let _ = fs::remove_dir_all(&fx.root);
}

#[test]
fn stored_roundtrip() {
    let fx = fixture("lh0");
    let a = create(&fx, 0, "store.lzh");
    check_roundtrip(&fx, &a, 0);
    let _ = fs::remove_dir_all(&fx.root);
}

#[test]
fn lzh_is_creatable() {
    assert!(Format::CREATABLE.contains(&Format::Lzh));
    assert!(Format::Lzh.capability().write);
    assert_eq!(Format::detect(Path::new("x.lha")), Format::Lzh);
}

/// Every level, on data shaped to hit long matches, runs of one byte and
/// matches right at the window edge.
#[test]
fn compressor_edge_cases() {
    let mut edge = wordy(9_000, 7);
    let copy = edge[..300].to_vec();
    edge.extend(noise(8_191 - 300, 8));
    edge.extend_from_slice(&copy); // a match exactly at the lh5 window limit
    edge.extend(vec![b'x'; 1_000]);
    let samples: Vec<Vec<u8>> = vec![
        b"abc".to_vec(),
        b"aaaa".to_vec(),
        vec![7u8; 70_000],
        edge,
        [noise(1_000, 9), noise(1_000, 9)].concat(),
    ];
    let dir = std::env::temp_dir().join(format!("sz_lzh_edge_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    for (k, data) in samples.iter().enumerate() {
        let f = dir.join(format!("s{k}.bin"));
        fs::write(&f, data).unwrap();
        for level in 1..=9u8 {
            let inputs = engine::build_inputs(&[f.clone()], &[]).unwrap();
            let target = dir.join(format!("s{k}_{level}.lzh"));
            let plan = CreatePlan {
                target: target.clone(),
                format: Format::Lzh,
                level,
                ..CreatePlan::default()
            };
            engine::create(&plan, &inputs, &job()).unwrap();
            let info = engine::open(&target, &ReadCtx::default()).unwrap();
            let name = format!("s{k}.bin");
            let back = engine::read_entry(&info, &name).unwrap();
            assert!(back == *data, "sample {k} level {level}");
        }
    }
    let _ = fs::remove_dir_all(&dir);
}
