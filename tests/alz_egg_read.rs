//! ALZ and EGG reading.
//!
//! `tests/fixtures/alz/*.alz` and `tests/fixtures/egg/*.egg` are built by
//! `tools/make_alz_egg_fixtures.py`; the expected contents below are
//! recomputed here with the same generators. `tests/fixtures/alz/real/` holds
//! archives made by ALZip itself (public domain test data of alkegi/unalz).
//!
//! Set `SUPERZIP_EGG_SAMPLES` to the `test_files` folder of
//! <https://github.com/akolman/EggDotNet> to also check real ALZip-made EGG
//! archives.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use superzip::engine::{self, ArchiveInfo, ExtractPlan, Job, Progress, ReadCtx};
use superzip::format::Format;
use superzip::settings::OverwritePolicy;
use superzip::SzError;

// ---------------------------------------------------------------------------
// Expected contents (mirrors tools/make_alz_egg_fixtures.py)
// ---------------------------------------------------------------------------

fn text(n: usize, seed: u64) -> Vec<u8> {
    const WORDS: [&str; 10] = [
        "alpha", "beta", "gamma", "delta", "ALZip", "EGG", "archive", "test", "압축", "파일",
    ];
    let mut out: Vec<&str> = Vec::new();
    let mut chars = 0usize;
    let mut i = seed;
    while chars < n {
        i = (i.wrapping_mul(1_103_515_245).wrapping_add(12345)) & 0x7FFF_FFFF;
        let w = WORDS[((i >> 8) % WORDS.len() as u64) as usize];
        chars += w.chars().count() + 1;
        out.push(w);
    }
    let mut v = out.join(" ").into_bytes();
    v.truncate(n);
    v
}

fn binary(n: usize, seed: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(n + 8);
    let mut x = seed;
    while out.len() < n {
        x = x
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        out.extend_from_slice(&x.to_le_bytes());
    }
    out.truncate(n);
    out
}

const README: &[u8] = b"Hello from a hand-built archive!\r\n";
const KOREAN_TXT: &str = "안녕하세요, ALZ/EGG!\n";

fn deflate_txt() -> Vec<u8> {
    text(5000, 1)
}
fn bzip2_txt() -> Vec<u8> {
    text(3000, 2)
}
fn lzma_txt() -> Vec<u8> {
    text(4000, 3)
}
fn bin() -> Vec<u8> {
    binary(1024, 4)
}
fn big() -> Vec<u8> {
    text(20000, 5)
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(rel)
}

fn ctx(password: Option<&str>) -> ReadCtx {
    ReadCtx {
        password: password.map(str::to_string),
        ..Default::default()
    }
}

fn open(rel: &str, password: Option<&str>) -> ArchiveInfo {
    let path = fixture(rel);
    engine::open(&path, &ctx(password)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn job() -> Job {
    Job::new(Arc::new(Progress::default()))
}

fn temp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("superzip-alzegg-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn plan(dest: &Path, password: Option<&str>) -> ExtractPlan {
    let mut p = ExtractPlan::all_to(dest);
    p.overwrite = OverwritePolicy::Overwrite;
    p.password = password.map(str::to_string);
    p
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = flate2::Crc::new();
    c.update(data);
    c.sum()
}

/// Names, sizes and bytes of every expected file, via read_entry, a full
/// extraction and a test run.
fn check_files(info: &ArchiveInfo, expected: &[(&str, Vec<u8>)], tag: &str) {
    for (name, data) in expected {
        let e = info
            .find(name)
            .unwrap_or_else(|| panic!("{tag}: no entry {name}; have {:?}", info.entry_names()));
        assert!(!e.is_dir, "{tag}: {name} is not a folder");
        assert_eq!(e.size, data.len() as u64, "{tag}: size of {name}");
        let got = engine::read_entry(info, name).unwrap_or_else(|err| panic!("{tag}: read {name}: {err}"));
        assert!(got == *data, "{tag}: contents of {name} differ");
    }

    let dest = temp_dir(tag);
    let stats = engine::extract(info, &plan(&dest, info.ctx.password.as_deref()), &job())
        .unwrap_or_else(|e| panic!("{tag}: extract: {e}"));
    assert!(stats.warnings.is_empty(), "{tag}: warnings {:?}", stats.warnings);
    for (name, data) in expected {
        let got = std::fs::read(dest.join(name)).unwrap_or_else(|_| panic!("{tag}: {name} not extracted"));
        assert!(got == *data, "{tag}: extracted {name} differs");
    }
    let _ = std::fs::remove_dir_all(&dest);

    let stats = engine::test(info, &job()).unwrap_or_else(|e| panic!("{tag}: test: {e}"));
    assert_eq!(stats.files, info.entries.len(), "{tag}: tested entries");
}

fn names(info: &ArchiveInfo) -> Vec<String> {
    info.entry_names()
}

// ---------------------------------------------------------------------------
// ALZ, hand-built
// ---------------------------------------------------------------------------

#[test]
fn alz_detected_by_content() {
    assert_eq!(Format::detect(&fixture("alz/basic.alz")), Format::Alz);
    // Content sniffing, not only the extension.
    let copy = temp_dir("alz-sniff").join("renamed.bin");
    std::fs::copy(fixture("alz/basic.alz"), &copy).unwrap();
    assert_eq!(Format::detect(&copy), Format::Alz);
}

#[test]
fn alz_basic_methods_folders_and_korean_names() {
    let info = open("alz/basic.alz", None);
    assert_eq!(info.format, Format::Alz);
    assert_eq!(
        names(&info),
        ["readme.txt", "docs", "docs/deflate.txt", "docs/bzip2.txt", "empty.txt", "한글파일.txt"]
    );
    let docs = info.find("docs").unwrap();
    assert!(docs.is_dir);
    assert_eq!(info.find("readme.txt").unwrap().method, "Store");
    assert_eq!(info.find("docs/deflate.txt").unwrap().method, "Deflate");
    assert_eq!(info.find("docs/bzip2.txt").unwrap().method, "BZip2");
    assert_eq!(info.find("docs/bzip2.txt").unwrap().crc, Some(crc32(&bzip2_txt())));
    let m = info.find("readme.txt").unwrap().modified.unwrap();
    assert_eq!(m.format("%Y-%m-%d %H:%M:%S").to_string(), "2024-05-06 07:08:10");
    assert!(!info.needs_password());
    check_files(
        &info,
        &[
            ("readme.txt", README.to_vec()),
            ("docs/deflate.txt", deflate_txt()),
            ("docs/bzip2.txt", bzip2_txt()),
            ("empty.txt", Vec::new()),
            ("한글파일.txt", KOREAN_TXT.as_bytes().to_vec()),
        ],
        "alz-basic",
    );
}

#[test]
fn alz_explicit_code_page_is_used_for_names() {
    let mut c = ctx(None);
    c.encoding = Some(encoding_rs::SHIFT_JIS);
    let info = engine::open(&fixture("alz/basic.alz"), &c).unwrap();
    // CP949 bytes read as Shift-JIS: not the Korean name any more.
    assert!(!names(&info).iter().any(|n| n == "한글파일.txt"));
}

#[test]
fn alz_zipcrypto() {
    let info = open("alz/zipcrypto.alz", Some("alz-secret"));
    assert!(info.needs_password());
    for e in &info.entries {
        assert!(e.encrypted);
        assert_eq!(e.enc_method.as_deref(), Some("ZipCrypto"));
    }
    check_files(
        &info,
        &[
            ("secret.txt", deflate_txt()),
            ("data.bin", bin()),
            ("descriptor.txt", README.to_vec()),
        ],
        "alz-zipcrypto",
    );
}

#[test]
fn alz_wrong_or_missing_password() {
    assert_password_errors("alz/zipcrypto.alz", "secret.txt");
}

/// Same outcomes as the ZIP backend: a wrong password is `SzError::Password`
/// everywhere; a missing one is "Password is needed" for extract and test
/// and `SzError::Password` for a single entry read.
fn assert_password_errors(rel: &str, entry: &str) {
    // Listing works without a password.
    let info = open(rel, None);
    assert!(info.needs_password());
    let dest = temp_dir(&format!("nopw-{}", rel.replace('/', "_")));
    // Like ZIP: unencrypted entries are still extracted; with nothing
    // extractable the error asks for the password.
    let plain = info.entries.iter().filter(|e| !e.encrypted && !e.is_dir).count();
    match engine::extract(&info, &plan(&dest, None), &job()) {
        Err(SzError::Format(m)) if plain == 0 => assert_eq!(m, "Password is needed"),
        Ok(stats) if plain > 0 => assert_eq!(stats.files, plain, "{rel}"),
        other => panic!("{rel}: extract without password: {:?}", other.map(|s| s.files)),
    }
    match engine::test(&info, &job()) {
        Err(SzError::Format(m)) => assert_eq!(m, "Password is needed"),
        other => panic!("{rel}: test without password: {:?}", other.map(|s| s.files)),
    }
    assert!(matches!(engine::read_entry(&info, entry), Err(SzError::Password)));

    let info = open(rel, Some("not the password"));
    assert!(matches!(
        engine::extract(&info, &plan(&dest, Some("not the password")), &job()),
        Err(SzError::Password)
    ));
    assert!(matches!(engine::test(&info, &job()), Err(SzError::Password)));
    assert!(matches!(engine::read_entry(&info, entry), Err(SzError::Password)));
    let _ = std::fs::remove_dir_all(&dest);
}

#[test]
fn alz_split_volumes() {
    let info = open("alz/split.alz", None);
    assert_eq!(info.volumes.len(), 4);
    check_files(
        &info,
        &[("part1.txt", big()[..3000].to_vec()), ("part2.txt", deflate_txt())],
        "alz-split",
    );
}

#[test]
fn alz_missing_last_volume_keeps_complete_entries() {
    let dir = temp_dir("alz-split-missing");
    for v in ["split.alz", "split.a00", "split.a01"] {
        std::fs::copy(fixture(&format!("alz/{v}")), dir.join(v)).unwrap();
    }
    let info = engine::open(&dir.join("split.alz"), &ctx(None)).unwrap();
    // part2.txt is complete in the first volumes; part1.txt is cut off.
    assert_eq!(names(&info), ["part2.txt"]);
    assert_eq!(engine::read_entry(&info, "part2.txt").unwrap(), deflate_txt());
}

#[test]
fn alz_unsupported_method_is_reported() {
    let info = open("alz/method3.alz", None);
    assert_eq!(names(&info), ["ok.txt", "obfuscated.txt"]);
    assert!(matches!(
        engine::read_entry(&info, "obfuscated.txt"),
        Err(SzError::Unsupported(_))
    ));
    assert!(matches!(engine::test(&info, &job()), Err(SzError::Unsupported(_))));
    // Extraction writes what it can and warns about the rest.
    let dest = temp_dir("alz-method3");
    let stats = engine::extract(&info, &plan(&dest, None), &job()).unwrap();
    assert_eq!(std::fs::read(dest.join("ok.txt")).unwrap(), README);
    assert_eq!(stats.warnings.len(), 1);
    assert!(!dest.join("obfuscated.txt").exists());
}

#[test]
fn alz_damaged_data_fails_the_crc_check() {
    let mut bytes = std::fs::read(fixture("alz/basic.alz")).unwrap();
    // Flip a byte inside readme.txt's stored data.
    let at = bytes
        .windows(README.len())
        .position(|w| w == README)
        .unwrap();
    bytes[at + 3] ^= 0x20;
    let path = temp_dir("alz-damaged").join("damaged.alz");
    std::fs::write(&path, bytes).unwrap();
    let info = engine::open(&path, &ctx(None)).unwrap();
    assert!(matches!(engine::read_entry(&info, "readme.txt"), Err(SzError::Broken(_))));
    assert!(matches!(engine::test(&info, &job()), Err(SzError::Broken(_))));
}

// ---------------------------------------------------------------------------
// ALZ, made by ALZip (alkegi/unalz test data, CC0)
// ---------------------------------------------------------------------------

/// (name, size, CRC-32) of the files in the alkegi "SOURCE" set.
const ALKEGI_SOURCE: &[(&str, u64, u32)] = &[
    ("binary.bin", 1024, 0xb70b4c26),
    ("empty.txt", 0, 0x00000000),
    ("euckr_content.txt", 71, 0x3e3e0f3f),
    ("hello.txt", 131, 0x1b239eb9),
    ("large.txt", 131364, 0xfe5598ec),
    ("repeated.txt", 720, 0x33ab076a),
    ("뷁테스트.txt", 72, 0x64205eb3),
    ("한글파일.txt", 56, 0xf223d6ec),
    ("subdir/inner.txt", 28, 0xda872f18),
    ("subdir/nested/deep.txt", 20, 0xaab59c3d),
];

fn check_real(rel: &str, password: Option<&str>, expected: &[(&str, u64, u32)]) {
    let info = open(rel, password);
    for (name, size, crc) in expected {
        let e = info
            .find(name)
            .unwrap_or_else(|| panic!("{rel}: no entry {name}; have {:?}", info.entry_names()));
        assert_eq!(e.size, *size, "{rel}: size of {name}");
        let data = engine::read_entry(&info, name).unwrap_or_else(|err| panic!("{rel}: {name}: {err}"));
        assert_eq!(data.len() as u64, *size, "{rel}: {name}");
        assert_eq!(crc32(&data), *crc, "{rel}: CRC of {name}");
    }
    let stats = engine::test(&info, &job()).unwrap_or_else(|e| panic!("{rel}: test: {e}"));
    assert_eq!(stats.files, info.entries.len());
}

#[test]
fn alz_real_deflate_with_cp949_names() {
    // Includes 뷁, which exists in CP949 but not in plain EUC-KR.
    check_real("alz/real/normal.alz", None, ALKEGI_SOURCE);
}

#[test]
fn alz_real_zipcrypto() {
    check_real("alz/real/zip20.alz", Some("test1234"), ALKEGI_SOURCE);
    check_real("alz/real/enc_store.alz", Some("test1234"), &[("text.txt", 3600, 0x2c19aec0)]);
    check_real(
        "alz/real/enc_deflate.alz",
        Some("test1234"),
        &[("a.txt", 3150, 0x7a553a9d), ("b.bin", 512, 0x7735137b)],
    );
    assert_password_errors("alz/real/zip20.alz", "hello.txt");
}

#[test]
fn alz_real_bzip2() {
    check_real(
        "alz/real/bzip2.alz",
        None,
        &[("a.txt", 2340, 0xcf5af352), ("b.txt", 2160, 0x7b6217fe)],
    );
    check_real("alz/real/bzip2_dlz.alz", None, &[("text.txt", 3600, 0x2c19aec0)]);
    let info = open("alz/real/bzip2.alz", None);
    assert!(info.entries.iter().all(|e| e.method == "BZip2"));
}

#[test]
fn alz_real_store_deflate_and_empty_files() {
    let five: &[(&str, u64, u32)] = &[
        ("empty.txt", 0, 0x00000000),
        ("precompressed.gz", 95, 0x6a94d1bc),
        ("prog.sys", 2060, 0xb54ccab2),
        ("random.bin", 4096, 0x1bb92dfc),
        ("text.txt", 3150, 0x7a553a9d),
    ];
    check_real("alz/real/deflate_empty.alz", None, five);
    check_real("alz/real/store_empty.alz", None, five);
    check_real("alz/real/deflate_pure.alz", None, &[("text.txt", 9000, 0x1859c604)]);
    check_real("alz/real/store_old.alz", None, &[("text.txt", 3600, 0x2c19aec0)]);
}

#[test]
fn alz_real_folders() {
    let info = open("alz/real/dir_tree.alz", None);
    assert!(info.find("work/tree/empty_folder").unwrap().is_dir);
    check_real(
        "alz/real/dir_tree.alz",
        None,
        &[
            ("work/tree/top.txt", 10, 0xfb2ea7cf),
            ("work/tree/sub/one.txt", 8, 0xd874ffc9),
            ("work/tree/sub/deeper/two.txt", 8, 0xf359ac0a),
            ("work/tree/sub/deeper/deepest/three.txt", 16, 0x75ec5dfb),
        ],
    );
    let dest = temp_dir("alz-real-dirs");
    engine::extract(&info, &plan(&dest, None), &job()).unwrap();
    assert!(dest.join("work/tree/empty_folder").is_dir());
}

#[test]
fn alz_real_split() {
    let info = open("alz/real/split_store.alz", None);
    assert_eq!(info.volumes.len(), 3);
    check_real(
        "alz/real/split_store.alz",
        None,
        &[
            ("part0.bin", 40000, 0xcee0afee),
            ("part1.bin", 40000, 0x00bd73ad),
            ("part2.bin", 40000, 0x18b848e0),
            ("part3.bin", 40000, 0xd0333732),
        ],
    );
}

// ---------------------------------------------------------------------------
// EGG, hand-built
// ---------------------------------------------------------------------------

#[test]
fn egg_detected_by_content() {
    let copy = temp_dir("egg-sniff").join("renamed.bin");
    std::fs::copy(fixture("egg/basic.egg"), &copy).unwrap();
    assert_eq!(Format::detect(&copy), Format::Egg);
}

#[test]
fn egg_basic_methods_folders_comments() {
    let info = open("egg/basic.egg", None);
    assert_eq!(info.format, Format::Egg);
    assert!(!info.solid);
    assert_eq!(info.comment.as_deref(), Some("EGG fixture comment"));
    assert_eq!(
        names(&info),
        [
            "readme.txt",
            "docs",
            "docs/deflate.txt",
            "docs/bzip2.txt",
            "docs/lzma.txt",
            "empty.txt",
            "한국어/파일.txt",
            "unix.sh",
            "multi.txt",
        ]
    );
    let readme = info.find("readme.txt").unwrap();
    assert_eq!(readme.comment.as_deref(), Some("first file"));
    assert_eq!(readme.attributes, Some(0x01)); // read only
    assert_eq!(readme.host_os.as_deref(), Some("Windows"));
    let m = readme.modified.unwrap().with_timezone(&chrono::Utc);
    assert_eq!(m.format("%Y-%m-%d %H:%M:%S").to_string(), "2024-05-06 07:08:10");
    assert!(info.find("docs").unwrap().is_dir);
    assert_eq!(info.find("docs/deflate.txt").unwrap().method, "Deflate");
    assert_eq!(info.find("docs/bzip2.txt").unwrap().method, "BZip2");
    assert_eq!(info.find("docs/lzma.txt").unwrap().method, "LZMA");
    assert_eq!(info.find("docs/lzma.txt").unwrap().crc, Some(crc32(&lzma_txt())));
    let sh = info.find("unix.sh").unwrap();
    assert_eq!(sh.host_os.as_deref(), Some("Unix"));
    assert!(sh.extra.iter().any(|x| x == "mode 100755"));
    check_files(
        &info,
        &[
            ("readme.txt", README.to_vec()),
            ("docs/deflate.txt", deflate_txt()),
            ("docs/bzip2.txt", bzip2_txt()),
            ("docs/lzma.txt", lzma_txt()),
            ("empty.txt", Vec::new()),
            ("한국어/파일.txt", KOREAN_TXT.as_bytes().to_vec()),
            ("unix.sh", b"#!/bin/sh\necho hi\n".to_vec()),
            // Two blocks: deflate, then stored.
            ("multi.txt", big()),
        ],
        "egg-basic",
    );
}

#[test]
fn egg_legacy_code_page_name() {
    let info = open("egg/cp949_name.egg", None);
    assert_eq!(names(&info), ["한글.txt"]);
    assert_eq!(engine::read_entry(&info, "한글.txt").unwrap(), README);
}

#[test]
fn egg_encryption() {
    let info = open("egg/encrypted.egg", Some("egg-secret"));
    let method = |n: &str| info.find(n).unwrap().enc_method.clone();
    assert_eq!(method("aes256.txt").as_deref(), Some("AES-256"));
    assert_eq!(method("aes128.bin").as_deref(), Some("AES-128"));
    assert_eq!(method("zipcrypto.txt").as_deref(), Some("ZipCrypto"));
    assert_eq!(method("zip_multi.txt").as_deref(), Some("ZipCrypto"));
    assert!(!info.find("plain.txt").unwrap().encrypted);
    check_files(
        &info,
        &[
            ("aes256.txt", deflate_txt()),
            ("aes128.bin", bin()),
            ("zipcrypto.txt", bzip2_txt()),
            ("plain.txt", README.to_vec()),
            ("zip_multi.txt", big()),
        ],
        "egg-encrypted",
    );
}

#[test]
fn egg_wrong_or_missing_password() {
    assert_password_errors("egg/encrypted.egg", "aes256.txt");
    // Every cipher rejects a wrong password up front.
    let info = open("egg/encrypted.egg", Some("wrong"));
    for n in ["aes256.txt", "aes128.bin", "zipcrypto.txt"] {
        assert!(matches!(engine::read_entry(&info, n), Err(SzError::Password)), "{n}");
    }
    // The unencrypted entry still reads.
    assert_eq!(engine::read_entry(&info, "plain.txt").unwrap(), README);
}

#[test]
fn egg_aes_tampering_is_detected() {
    let info = open("egg/encrypted.egg", Some("egg-secret"));
    let e = info.find("aes256.txt").unwrap();
    // Find the AES-256 data and flip one byte of it.
    let mut bytes = std::fs::read(fixture("egg/encrypted.egg")).unwrap();
    let block_magic = 0x02B5_0C13u32.to_le_bytes();
    let first_block = bytes.windows(4).position(|w| w == block_magic).unwrap();
    let data_at = first_block + 4 + 1 + 1 + 4 + 4 + 4 + 4;
    assert!(e.packed > 10);
    bytes[data_at + 5] ^= 1;
    let path = temp_dir("egg-tamper").join("tampered.egg");
    std::fs::write(&path, bytes).unwrap();
    let info = engine::open(&path, &ctx(Some("egg-secret"))).unwrap();
    match engine::read_entry(&info, "aes256.txt") {
        Err(SzError::Broken(_)) => {}
        other => panic!("expected a broken-data error, got {:?}", other.map(|v| v.len())),
    }
}

#[test]
fn egg_solid() {
    let info = open("egg/solid.egg", None);
    assert!(info.solid);
    assert_eq!(names(&info), ["a.txt", "sub", "sub/b.txt", "sub/empty.txt", "c.bin"]);
    check_files(
        &info,
        &[
            ("a.txt", deflate_txt()),
            ("sub/b.txt", bzip2_txt()),
            ("sub/empty.txt", Vec::new()),
            ("c.bin", bin()),
        ],
        "egg-solid",
    );
    // Extracting only a later file still walks the stream correctly.
    let dest = temp_dir("egg-solid-one");
    let mut p = plan(&dest, None);
    p.all = false;
    p.names = HashSet::from(["c.bin".to_string()]);
    let stats = engine::extract(&info, &p, &job()).unwrap();
    assert_eq!(stats.files, 1);
    assert_eq!(std::fs::read(dest.join("c.bin")).unwrap(), bin());
    assert!(!dest.join("a.txt").exists());
}

#[test]
fn egg_split_volumes() {
    let info = open("egg/split.vol1.egg", None);
    assert_eq!(info.volumes.len(), 3);
    let expected = [("big.txt", big()[..6000].to_vec()), ("small.txt", deflate_txt())];
    check_files(&info, &expected, "egg-split");
    // Opening a later volume finds the whole set.
    let info = open("egg/split.vol2.egg", None);
    assert_eq!(info.volumes.len(), 3);
    assert_eq!(engine::read_entry(&info, "small.txt").unwrap(), deflate_txt());
}

#[test]
fn egg_split_missing_volume() {
    let dir = temp_dir("egg-split-missing");
    for v in ["split.vol1.egg", "split.vol2.egg"] {
        std::fs::copy(fixture(&format!("egg/{v}")), dir.join(v)).unwrap();
    }
    let err = engine::open(&dir.join("split.vol1.egg"), &ctx(None)).err().expect("must fail");
    assert!(err.to_string().contains("missing"), "{err}");
}

#[test]
fn egg_azo_is_listed_but_not_unpacked() {
    let info = open("egg/azo.egg", None);
    assert_eq!(names(&info), ["ok.txt", "packed.azo", "after.txt"]);
    assert_eq!(info.find("packed.azo").unwrap().method, "AZO");
    match engine::read_entry(&info, "packed.azo") {
        Err(SzError::Unsupported(m)) => assert_eq!(m, "AZO compression is not supported"),
        other => panic!("expected the AZO error, got {:?}", other.map(|v| v.len())),
    }
    assert!(matches!(engine::test(&info, &job()), Err(SzError::Unsupported(_))));
    let dest = temp_dir("egg-azo");
    let stats = engine::extract(&info, &plan(&dest, None), &job()).unwrap();
    assert_eq!(stats.warnings.len(), 1);
    assert!(stats.warnings[0].contains("AZO compression is not supported"));
    assert_eq!(std::fs::read(dest.join("ok.txt")).unwrap(), README);
    assert_eq!(std::fs::read(dest.join("after.txt")).unwrap(), bzip2_txt());
    assert!(!dest.join("packed.azo").exists());
}

// ---------------------------------------------------------------------------
// EGG, made by ALZip (opt-in: EggDotNet test files, not redistributed here)
// ---------------------------------------------------------------------------

#[test]
fn egg_real_samples_if_available() {
    let Some(dir) = std::env::var_os("SUPERZIP_EGG_SAMPLES").map(PathBuf::from) else {
        eprintln!("SUPERZIP_EGG_SAMPLES not set; skipping real EGG samples");
        return;
    };
    let pw = "password12345!";
    // (file, size, CRC-32) from EggDotNet's test table.
    let lorem: &[(&str, u64, u32)] = &[
        ("lorem_ipsum_short.txt", 525, 0x3AAE00F7),
        ("lorem_ipsum_long.pdf", 66_431, 0x798BEF9F),
        ("lorem_ipsum_long.tif", 1_195_080, 0x90D70968),
        ("lorem_ipsum_medium.txt", 3_950, 0xAE4BAE1D),
        ("lorem_ipsum_long.txt", 15_238, 0xEE3EDF61),
        ("lorem_ipsum.zip", 1_242_971, 0x32AE3E83),
    ];
    let check = |file: &str, password: Option<&str>, prefix: &str, files: &[(&str, u64, u32)]| {
        let info = engine::open(&dir.join(file), &ctx(password)).unwrap_or_else(|e| panic!("{file}: {e}"));
        for (name, size, crc) in files {
            let full = format!("{prefix}{name}");
            let data = engine::read_entry(&info, &full).unwrap_or_else(|e| panic!("{file}: {full}: {e}"));
            assert_eq!(data.len() as u64, *size, "{file}: {full}");
            // The table writes CRCs byte-reversed.
            assert_eq!(crc32(&data), crc.swap_bytes(), "{file}: {full}");
        }
        engine::test(&info, &job()).unwrap_or_else(|e| panic!("{file}: test: {e}"));
        info
    };
    for f in ["defaults.egg", "defaults_normal.egg", "defaults_nocompress.egg"] {
        check(f, None, "", lorem);
    }
    let info = check("default_lzma_pri_compress_ratio.egg", None, "", lorem);
    assert!(info.entries.iter().any(|e| e.method == "LZMA"));
    let info = check("defaults_bz_optimized.egg", None, "", lorem);
    assert!(info.entries.iter().any(|e| e.method == "BZip2"));
    let info = check("solid_defaults.egg", None, "s2/", lorem);
    assert!(info.solid);
    let long = &lorem[4..5];
    for (f, label) in [
        ("lorem_long_zipEnc.egg", "ZipCrypto"),
        ("lorem_long_aes128.egg", "AES-128"),
        ("lorem_long_aes256.egg", "AES-256"),
        ("lorem_long_store_lea128.egg", "LEA-128"),
        ("lorem_long_store_lea256.egg", "LEA-256"),
    ] {
        let info = check(f, Some(pw), "", long);
        assert_eq!(info.entries[0].enc_method.as_deref(), Some(label), "{f}");
        let bad = engine::open(&dir.join(f), &ctx(Some("badpassword"))).unwrap();
        assert!(matches!(engine::read_entry(&bad, "lorem_ipsum_long.txt"), Err(SzError::Password)), "{f}");
    }
    let info = engine::open(&dir.join("lorem_long_zipEnc.egg"), &ctx(None)).unwrap();
    assert_eq!(info.comment.as_deref(), Some("Lorem long text encrypted with ZIP"));
    assert_eq!(info.entries[0].comment.as_deref(), Some("This file is encrypted using ZIP."));
    let info = engine::open(&dir.join("small_kor.egg"), &ctx(None)).unwrap();
    assert_eq!(names(&info), ["작은.txt"]);
    assert_eq!(engine::read_entry(&info, "작은.txt").unwrap(), b"Hello, world!");
    let info = engine::open(&dir.join("small_shift.egg"), &ctx(None)).unwrap();
    assert_eq!(names(&info), ["小さい.txt"]);
    let info = engine::open(&dir.join("number.vol1.egg"), &ctx(None)).unwrap();
    assert_eq!(info.volumes.len(), 2);
    engine::test(&info, &job()).unwrap();
    let info = engine::open(&dir.join("azoshort_txt.egg"), &ctx(None)).unwrap();
    assert!(matches!(engine::test(&info, &job()), Err(SzError::Unsupported(_))));
    let info = engine::open(&dir.join("defaults.alz"), &ctx(None)).unwrap();
    engine::test(&info, &job()).unwrap();
}
