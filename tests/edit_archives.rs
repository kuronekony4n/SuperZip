//! Add, delete and rename inside 7z, TAR (plain and compressed) and split
//! ZIP / 7z archives, through the same engine calls the app and `sz` use.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use superzip::engine::{self, ArchiveInfo, CreatePlan, EncKind, Job, Method, Progress, ReadCtx};
use superzip::format::Format;

fn job() -> Job {
    Job::new(Arc::new(Progress::default()))
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("sz_edit_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A small tree: `src/docs/{a,b}.txt`, `src/docs/deep/c.txt`, `src/top.bin`.
fn sample_tree(dir: &Path) -> PathBuf {
    let src = dir.join("src");
    std::fs::create_dir_all(src.join("docs/deep")).unwrap();
    std::fs::write(src.join("docs/a.txt"), "alpha ".repeat(500)).unwrap();
    std::fs::write(src.join("docs/b.txt"), "bravo ".repeat(700)).unwrap();
    std::fs::write(src.join("docs/deep/c.txt"), "charlie").unwrap();
    let bin: Vec<u8> = (0..200_000u32).map(|i| (i.wrapping_mul(2654435761u32) >> 13) as u8).collect();
    std::fs::write(src.join("top.bin"), bin).unwrap();
    src
}

fn create(dir: &Path, name: &str, format: Format, f: impl FnOnce(&mut CreatePlan)) -> PathBuf {
    let src = sample_tree(dir);
    let mut plan = CreatePlan {
        target: dir.join(name),
        format,
        level: 5,
        ..CreatePlan::default()
    };
    f(&mut plan);
    let inputs = engine::build_inputs(&[src.join("docs"), src.join("top.bin")], &[]).unwrap();
    engine::create(&plan, &inputs, &job()).unwrap();
    plan.target
}

fn open(path: &Path, password: Option<&str>) -> ArchiveInfo {
    let ctx = ReadCtx {
        password: password.map(String::from),
        ..Default::default()
    };
    engine::open(path, &ctx).unwrap()
}

/// File name -> contents, read back through the engine.
fn contents(info: &ArchiveInfo) -> BTreeMap<String, Vec<u8>> {
    info.entries
        .iter()
        .filter(|e| !e.is_dir && e.extra.iter().all(|x| !x.starts_with("->")))
        .map(|e| (e.name.clone(), engine::read_entry(info, &e.name).unwrap()))
        .collect()
}

fn names(info: &ArchiveInfo) -> Vec<String> {
    let mut v: Vec<String> = info.entries.iter().map(|e| e.name.trim_end_matches('/').to_string()).collect();
    v.sort();
    v
}

fn new_file(dir: &Path, name: &str, body: &[u8]) -> PathBuf {
    let p = dir.join("new").join(name);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, body).unwrap();
    p
}

/// The full edit cycle on any editable archive at `path`: rename a folder,
/// delete a file, add a file, replace a file. Checks every byte after each
/// step and that the archive still tests clean.
fn edit_cycle(dir: &Path, path: &Path, password: Option<&str>) {
    let mut info = open(path, password);
    assert!(engine::can_modify(&info), "{} should be editable", path.display());
    let before = contents(&info);
    let reopen = |info: &ArchiveInfo| {
        let p = if info.path.exists() { info.path.clone() } else { info.volumes[0].clone() };
        open(&p, password)
    };

    // Rename a folder: everything under it moves.
    engine::rename_entry(&info, "docs", "papers", &job()).unwrap();
    info = reopen(&info);
    let mut want: BTreeMap<String, Vec<u8>> = before
        .iter()
        .map(|(k, v)| (k.replacen("docs/", "papers/", 1), v.clone()))
        .collect();
    assert_eq!(contents(&info), want);
    assert!(names(&info).contains(&"papers/deep".to_string()), "{:?}", names(&info));
    assert!(!names(&info).iter().any(|n| n.starts_with("docs")));

    // Rename one file.
    engine::rename_entry(&info, "papers/b.txt", "papers/b-renamed.txt", &job()).unwrap();
    info = reopen(&info);
    let b = want.remove("papers/b.txt").unwrap();
    want.insert("papers/b-renamed.txt".into(), b);
    assert_eq!(contents(&info), want);

    // Delete a file and a folder.
    engine::delete_entries(&info, &["top.bin".into(), "papers/deep".into()], &job()).unwrap();
    info = reopen(&info);
    want.remove("top.bin");
    want.remove("papers/deep/c.txt");
    assert_eq!(contents(&info), want);
    assert!(!names(&info).iter().any(|n| n.contains("deep")), "{:?}", names(&info));

    // Add a new file, and replace an existing one by adding the same name.
    let added = new_file(dir, "added.txt", b"brand new");
    let mut plan = CreatePlan {
        format: info.format,
        level: 5,
        password: password.map(String::from),
        ..CreatePlan::default()
    };
    if info.format == Format::Zip && password.is_some() {
        plan.encryption = EncKind::Aes256;
    }
    engine::add_files(&info, &[added], &plan, &job()).unwrap();
    info = reopen(&info);
    want.insert("added.txt".into(), b"brand new".to_vec());
    assert_eq!(contents(&info), want);

    let again = new_file(dir, "added.txt", b"replaced contents");
    engine::add_files(&info, &[again], &plan, &job()).unwrap();
    info = reopen(&info);
    want.insert("added.txt".into(), b"replaced contents".to_vec());
    assert_eq!(contents(&info), want);
    assert_eq!(info.entries.iter().filter(|e| e.name == "added.txt").count(), 1);

    engine::test(&info, &job()).unwrap();
    // Nothing left behind next to the archive.
    let leftovers: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains("superzip"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn seven_zip_plain() {
    let dir = scratch("7z");
    let p = create(&dir, "a.7z", Format::SevenZ, |_| {});
    edit_cycle(&dir, &p, None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn seven_zip_keeps_method_and_encryption() {
    let dir = scratch("7z_enc");
    let p = create(&dir, "a.7z", Format::SevenZ, |plan| {
        plan.method = Method::Ppmd;
        plan.password = Some("pw".into());
        plan.encryption = EncKind::SevenZAes;
        plan.encrypt_names = true;
    });
    edit_cycle(&dir, &p, Some("pw"));
    let info = open(&p, Some("pw"));
    assert!(info.entries.iter().filter(|e| !e.is_dir).all(|e| e.method.contains("PPMd")), "{:?}",
        info.entries.iter().map(|e| &e.method).collect::<Vec<_>>());
    assert!(info.entries.iter().filter(|e| !e.is_dir).all(|e| e.encrypted));
    // File names are still hidden without the password.
    assert!(engine::open(&p, &ReadCtx::default()).is_err(), "header encryption was dropped");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn seven_zip_solid_stays_solid() {
    let dir = scratch("7z_solid");
    let src = sample_tree(&dir);
    let p = dir.join("solid.7z");
    // SuperZip writes one block per file; build a solid one directly.
    let mut w = sevenz_rust2::ArchiveWriter::create(&p).unwrap();
    let files = ["docs/a.txt", "docs/b.txt", "docs/deep/c.txt", "top.bin"];
    let entries: Vec<_> = files.iter().map(|f| sevenz_rust2::ArchiveEntry::new_file(f)).collect();
    let readers: Vec<_> = files
        .iter()
        .map(|f| sevenz_rust2::SourceReader::new(std::fs::File::open(src.join(f)).unwrap()))
        .collect();
    w.push_archive_entries(entries, readers).unwrap();
    w.finish().unwrap();
    assert!(open(&p, None).solid);

    engine::delete_entries(&open(&p, None), &["top.bin".into()], &job()).unwrap();
    let info = open(&p, None);
    assert!(info.solid, "a solid archive should stay solid");
    assert_eq!(names(&info), vec!["docs/a.txt", "docs/b.txt", "docs/deep/c.txt"]);
    assert_eq!(engine::read_entry(&info, "docs/deep/c.txt").unwrap(), b"charlie");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn seven_zip_needs_the_password() {
    let dir = scratch("7z_nopw");
    let p = create(&dir, "a.7z", Format::SevenZ, |plan| {
        plan.password = Some("pw".into());
        plan.encryption = EncKind::SevenZAes;
    });
    // Opened without a password (names are visible): editing must not
    // silently drop the encryption or fail half way.
    let info = open(&p, None);
    let before = std::fs::read(&p).unwrap();
    assert!(engine::delete_entries(&info, &["top.bin".into()], &job()).is_err());
    assert_eq!(std::fs::read(&p).unwrap(), before, "archive must be untouched");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tar_family() {
    for (name, format) in [
        ("a.tar", Format::Tar),
        ("a.tgz", Format::Tgz),
        ("a.tbz", Format::Tbz2),
        ("a.txz", Format::Txz),
        ("a.tzst", Format::Tzst),
    ] {
        let dir = scratch(&format!("tar_{}", format.display_name()));
        let p = create(&dir, name, format, |_| {});
        edit_cycle(&dir, &p, None);
        assert_eq!(Format::detect(&p), format);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn tar_keeps_headers_links_and_long_names() {
    let dir = scratch("tar_headers");
    let p = dir.join("h.tar");
    {
        let mut b = tar::Builder::new(std::fs::File::create(&p).unwrap());
        let mut h = tar::Header::new_gnu();
        h.set_size(5);
        h.set_mode(0o750);
        h.set_mtime(1_600_000_000);
        h.set_uid(1234);
        h.set_entry_type(tar::EntryType::Regular);
        b.append_data(&mut h, "bin/run.sh", &b"hello"[..]).unwrap();
        let mut l = tar::Header::new_gnu();
        l.set_entry_type(tar::EntryType::Symlink);
        l.set_size(0);
        l.set_mode(0o777);
        b.append_link(&mut l, "bin/link", "run.sh").unwrap();
        let long = format!("{}/file.txt", "long-folder-name".repeat(8));
        let mut g = tar::Header::new_gnu();
        g.set_size(3);
        g.set_mode(0o644);
        g.set_entry_type(tar::EntryType::Regular);
        b.append_data(&mut g, &long, &b"abc"[..]).unwrap();
        b.finish().unwrap();
    }
    let info = open(&p, None);
    let long_old = format!("{}/file.txt", "long-folder-name".repeat(8));
    let long_new = format!("{}/renamed-{}.txt", "long-folder-name".repeat(8), "x".repeat(80));
    engine::rename_entry(&info, &long_old, &long_new, &job()).unwrap();

    let mut a = tar::Archive::new(std::fs::File::open(&p).unwrap());
    let mut seen = BTreeMap::new();
    for e in a.entries().unwrap() {
        let mut e = e.unwrap();
        let name = e.path().unwrap().to_string_lossy().replace('\\', "/");
        let h = e.header().clone();
        let link = e.link_name().unwrap().map(|l| l.to_string_lossy().into_owned());
        let mut body = Vec::new();
        e.read_to_end(&mut body).unwrap();
        seen.insert(name, (h.mode().unwrap(), h.mtime().unwrap(), h.uid().unwrap_or(0), link, body));
    }
    let run = &seen["bin/run.sh"];
    assert_eq!((run.0, run.1, run.2), (0o750, 1_600_000_000, 1234));
    assert_eq!(run.4, b"hello");
    assert_eq!(seen["bin/link"].3.as_deref(), Some("run.sh"));
    assert_eq!(seen[&long_new].4, b"abc", "{:?}", seen.keys().collect::<Vec<_>>());
    assert!(!seen.contains_key(&long_old));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The split signature that starts a real PKZIP split archive.
fn starts_spanned(p: &Path) -> bool {
    let mut head = [0u8; 4];
    std::fs::File::open(p).unwrap().read_exact(&mut head).unwrap();
    &head == b"PK\x07\x08"
}

fn zip_volumes(dir: &Path, stem: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().unwrap().to_string_lossy().to_lowercase();
            n.starts_with(&format!("{stem}.z"))
        })
        .collect();
    v.sort();
    v
}

#[test]
fn split_zip_is_real_spanned_and_editable() {
    let dir = scratch("zip_split");
    let p = create(&dir, "s.zip", Format::Zip, |plan| {
        plan.level = 0; // stored: big enough to need several volumes
        plan.split = Some(64 * 1024);
    });
    let vols = zip_volumes(&dir, "s");
    assert!(vols.len() >= 2, "{vols:?}");
    assert!(starts_spanned(&vols[0]));
    let info = open(&p, None);
    assert_eq!(info.volumes.len(), vols.len());

    // A rename keeps it a split set of 64 KB volumes.
    engine::rename_entry(&info, "top.bin", "renamed.bin", &job()).unwrap();
    let after = zip_volumes(&dir, "s");
    assert_eq!(after.len(), vols.len(), "{after:?}");
    assert!(starts_spanned(&after[0]));
    for v in &after[..after.len() - 1] {
        assert_eq!(std::fs::metadata(v).unwrap().len(), 64 * 1024, "{}", v.display());
    }
    engine::rename_entry(&open(&p, None), "renamed.bin", "top.bin", &job()).unwrap();

    // The full cycle deletes the big file: what is left fits in one
    // volume, so it becomes a plain .zip and the .z01 pieces go away.
    edit_cycle(&dir, &p, None);
    assert_eq!(zip_volumes(&dir, "s"), vec![p.clone()]);
    assert!(!starts_spanned(&p));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_zip_comment_and_encryption() {
    let dir = scratch("zip_split_enc");
    let p = create(&dir, "e.zip", Format::Zip, |plan| {
        plan.level = 0;
        plan.split = Some(64 * 1024);
        plan.password = Some("pw".into());
        plan.encryption = EncKind::Aes256;
    });
    let info = open(&p, Some("pw"));
    engine::set_comment(&info, "edited comment").unwrap();
    let info = open(&p, Some("pw"));
    assert_eq!(info.comment.as_deref(), Some("edited comment"));
    assert!(zip_volumes(&dir, "e").len() >= 2);
    edit_cycle(&dir, &p, Some("pw"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn old_superzip_split_zip_is_upgraded() {
    // Earlier SuperZip versions cut a normal ZIP into .z01 / .zip pieces.
    let dir = scratch("zip_legacy");
    let p = create(&dir, "old.zip", Format::Zip, |plan| plan.level = 0);
    let total = std::fs::metadata(&p).unwrap().len();
    let mut data = Vec::new();
    std::fs::File::open(&p).unwrap().read_to_end(&mut data).unwrap();
    std::fs::remove_file(&p).unwrap();
    let chunk = 64 * 1024;
    let parts: Vec<&[u8]> = data.chunks(chunk).collect();
    for (i, part) in parts.iter().enumerate() {
        let name = if i + 1 == parts.len() { "old.zip".into() } else { format!("old.z{:02}", i + 1) };
        std::fs::File::create(dir.join(name)).unwrap().write_all(part).unwrap();
    }
    assert!(total > chunk as u64);
    let info = open(&p, None);
    assert!(!starts_spanned(&dir.join("old.z01")));
    let before = contents(&info);
    engine::delete_entries(&info, &["docs/deep".into()], &job()).unwrap();
    let info = open(&p, None);
    let mut want = before;
    want.remove("docs/deep/c.txt");
    assert_eq!(contents(&info), want);
    assert!(starts_spanned(&dir.join("old.z01")), "rewritten as a real split archive");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn numbered_volumes() {
    // 7-Zip style name.7z.001 / name.zip.001: a plain byte split.
    for (name, format) in [("n.7z", Format::SevenZ), ("n.zip", Format::Zip)] {
        let dir = scratch(&format!("numbered_{}", format.display_name()));
        let p = create(&dir, name, format, |plan| plan.level = 0);
        engine::volreader::split_file(&p, &p, 40 * 1024, false).unwrap();
        let first = dir.join(format!("{name}.001"));
        assert!(first.exists() && dir.join(format!("{name}.002")).exists());
        assert!(!p.exists());
        edit_cycle(&dir, &first, None);
        assert!(first.exists());
        assert!(!dir.join("n.z01").exists(), "numbered sets stay numbered");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn cancel_leaves_the_archive_alone() {
    let dir = scratch("cancel");
    let p = create(&dir, "c.7z", Format::SevenZ, |_| {});
    let before = std::fs::read(&p).unwrap();
    let progress = Arc::new(Progress::default());
    progress.cancel.store(true, Ordering::Relaxed);
    let r = engine::delete_entries(&open(&p, None), &["top.bin".into()], &Job::new(progress));
    assert!(r.is_err());
    assert_eq!(std::fs::read(&p).unwrap(), before);
    let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
    assert!(left.iter().all(|n| !n.to_string_lossy().contains("superzip")), "{left:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn not_editable() {
    let dir = scratch("readonly");
    let one = dir.join("one.txt");
    std::fs::write(&one, b"single").unwrap();
    let plan = CreatePlan {
        target: dir.join("x.gz"),
        format: Format::Gz,
        ..CreatePlan::default()
    };
    engine::create(&plan, &engine::build_inputs(&[one], &[]).unwrap(), &job()).unwrap();
    let info = open(&plan.target, None);
    assert!(!engine::can_modify(&info));
    assert!(engine::delete_entries(&info, &["one.txt".into()], &job()).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
