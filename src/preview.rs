//! Background loading for previews and grid thumbnails.
//!
//! Reading an entry can be slow (big files, solid 7z blocks), so all of it
//! happens off the UI thread. Two queues feed the workers:
//!
//! * **preview** — one request at a time, newest wins (a dedicated thread).
//! * **thumbnails** — a LIFO stack, so whatever the user scrolled to last is
//!   decoded first; old requests fall off the bottom.
//!
//! Every request carries a generation number. Opening another archive bumps
//! it, and workers drop anything from an older generation unprocessed.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use eframe::egui;

use crate::engine::{self, ArchiveInfo};
use crate::tr;

/// Largest entry we will read for a thumbnail.
const THUMB_MAX_BYTES: u64 = 40 * 1024 * 1024;
/// Largest entry we will read for an in-panel preview (audio included).
pub const PREVIEW_MAX_BYTES: u64 = 256 * 1024 * 1024;
/// Text is cut off after this many bytes (still scrollable, just bounded).
const TEXT_MAX_BYTES: usize = 2 * 1024 * 1024;
/// Hex view shows at most this much.
const HEX_MAX_BYTES: usize = 64 * 1024;
/// Images are downscaled to fit inside this box (GPU texture friendly).
const IMAGE_MAX_DIM: u32 = 4096;
/// Pending thumbnail requests kept; older ones are dropped.
const THUMB_QUEUE_CAP: usize = 64;

/// How a file is best shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Image,
    Text,
    Audio,
    Video,
    Archive,
    Document,
    Binary,
}

pub fn classify(ext: &str) -> Kind {
    match ext {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "ico" => Kind::Image,
        "mp3" | "wav" | "flac" | "ogg" | "oga" | "m4a" | "aac" => Kind::Audio,
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "flv" | "m4v" | "mpg" | "mpeg" => {
            Kind::Video
        }
        "zip" | "zipx" | "7z" | "rar" | "tar" | "tgz" | "tbz" | "tbz2" | "txz" | "tzst" | "gz"
        | "bz2" | "xz" | "zst" | "lzh" | "lha" | "cab" | "iso" => Kind::Archive,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp"
        | "epub" => Kind::Document,
        "exe" | "dll" | "sys" | "msi" | "bin" | "dat" | "db" | "sqlite" | "class" | "o" | "obj"
        | "lib" | "so" | "dylib" | "pdb" | "woff" | "woff2" | "ttf" | "otf" => Kind::Binary,
        // Everything else: sniff the bytes and decide text vs binary.
        _ => Kind::Text,
    }
}

/// Short language tag for code-ish files (shown in the preview header).
pub fn language(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "rs" => "Rust",
        "c" | "h" => "C",
        "cpp" | "hpp" | "cc" | "cxx" => "C++",
        "cs" => "C#",
        "js" | "mjs" | "cjs" => "JavaScript",
        "ts" | "tsx" => "TypeScript",
        "py" => "Python",
        "go" => "Go",
        "java" => "Java",
        "kt" => "Kotlin",
        "php" => "PHP",
        "rb" => "Ruby",
        "sh" | "bash" => "Shell",
        "ps1" => "PowerShell",
        "bat" | "cmd" => "Batch",
        "html" | "htm" => "HTML",
        "css" => "CSS",
        "json" => "JSON",
        "xml" => "XML",
        "yml" | "yaml" => "YAML",
        "toml" => "TOML",
        "ini" | "cfg" | "conf" => tr!("Config"),
        "md" => "Markdown",
        "sql" => "SQL",
        "csv" => "CSV",
        "log" => tr!("Log"),
        _ => return None,
    })
}

/// Decoded content, ready to hand to the UI.
pub enum Payload {
    Image {
        image: egui::ColorImage,
        /// Original pixel size (before any downscale).
        size: [usize; 2],
    },
    Text {
        text: String,
        lines: usize,
        encoding: &'static str,
        truncated: bool,
        /// Byte ranges of URLs in `text`, in order.
        links: Vec<std::ops::Range<usize>>,
        /// Parsed document for Markdown files.
        markdown: Option<crate::markdown::Doc>,
    },
    Hex {
        bytes: Vec<u8>,
        total: u64,
    },
    Audio {
        bytes: Arc<Vec<u8>>,
    },
}

pub enum ReqKind {
    Thumb { max: u32 },
    Preview { kind: Kind },
}

struct Req {
    gen: u64,
    archive: Arc<ArchiveInfo>,
    name: String,
    kind: ReqKind,
}

pub struct Res {
    pub gen: u64,
    pub name: String,
    pub thumb: bool,
    pub result: Result<Payload, String>,
}

#[derive(Default)]
struct Queue {
    items: VecDeque<Req>,
    closed: bool,
}

type Shared = Arc<(Mutex<Queue>, Condvar)>;

pub struct Loader {
    gen: Arc<AtomicU64>,
    thumbs: Shared,
    preview: Shared,
    rx: crossbeam_channel::Receiver<Res>,
}

impl Loader {
    pub fn new(ctx: &egui::Context) -> Self {
        let gen = Arc::new(AtomicU64::new(1));
        let thumbs: Shared = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let preview: Shared = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let (tx, rx) = crossbeam_channel::unbounded();
        for i in 0..2 {
            spawn_worker(format!("sz-thumb-{i}"), thumbs.clone(), gen.clone(), tx.clone(), ctx.clone());
        }
        spawn_worker("sz-preview".into(), preview.clone(), gen.clone(), tx, ctx.clone());
        Self {
            gen,
            thumbs,
            preview,
            rx,
        }
    }

    pub fn generation(&self) -> u64 {
        self.gen.load(Ordering::Relaxed)
    }

    /// Forget everything queued (another archive was opened or closed).
    pub fn reset(&self) {
        self.gen.fetch_add(1, Ordering::Relaxed);
        for q in [&self.thumbs, &self.preview] {
            if let Ok(mut g) = q.0.lock() {
                g.items.clear();
            }
        }
    }

    pub fn request_thumb(&self, archive: &Arc<ArchiveInfo>, name: &str, max: u32) {
        let Some(entry) = archive.find(name) else { return };
        if entry.size > THUMB_MAX_BYTES {
            return;
        }
        let req = Req {
            gen: self.generation(),
            archive: archive.clone(),
            name: name.to_string(),
            kind: ReqKind::Thumb { max },
        };
        let (lock, cv) = &*self.thumbs;
        if let Ok(mut q) = lock.lock() {
            q.items.push_back(req);
            while q.items.len() > THUMB_QUEUE_CAP {
                q.items.pop_front();
            }
            cv.notify_one();
        }
    }

    pub fn request_preview(&self, archive: &Arc<ArchiveInfo>, name: &str, kind: Kind) {
        let req = Req {
            gen: self.generation(),
            archive: archive.clone(),
            name: name.to_string(),
            kind: ReqKind::Preview { kind },
        };
        let (lock, cv) = &*self.preview;
        if let Ok(mut q) = lock.lock() {
            // Only the latest preview matters.
            q.items.clear();
            q.items.push_back(req);
            cv.notify_one();
        }
    }

    /// Results that arrived since the last call (current generation only).
    pub fn drain(&self, max: usize) -> Vec<Res> {
        let gen = self.generation();
        let mut out = Vec::new();
        while out.len() < max {
            match self.rx.try_recv() {
                Ok(r) if r.gen == gen => out.push(r),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        out
    }

    pub fn has_pending_results(&self) -> bool {
        !self.rx.is_empty()
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        for q in [&self.thumbs, &self.preview] {
            if let Ok(mut g) = q.0.lock() {
                g.closed = true;
            }
            q.1.notify_all();
        }
    }
}

fn spawn_worker(
    name: String,
    queue: Shared,
    gen: Arc<AtomicU64>,
    tx: crossbeam_channel::Sender<Res>,
    ctx: egui::Context,
) {
    let _ = std::thread::Builder::new().name(name).spawn(move || loop {
        let req = {
            let (lock, cv) = &*queue;
            let Ok(mut q) = lock.lock() else { return };
            loop {
                if q.closed {
                    return;
                }
                // LIFO: the most recently requested item first.
                if let Some(r) = q.items.pop_back() {
                    break r;
                }
                q = match cv.wait(q) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
        };
        if req.gen != gen.load(Ordering::Relaxed) {
            continue;
        }
        let thumb = matches!(req.kind, ReqKind::Thumb { .. });
        let result = load(&req);
        if req.gen != gen.load(Ordering::Relaxed) {
            continue;
        }
        if tx
            .send(Res {
                gen: req.gen,
                name: req.name,
                thumb,
                result,
            })
            .is_err()
        {
            return;
        }
        ctx.request_repaint();
    });
}

fn load(req: &Req) -> Result<Payload, String> {
    let entry = req
        .archive
        .find(&req.name)
        .ok_or_else(|| tr!("The file is no longer in the archive").to_string())?;
    if entry.size > PREVIEW_MAX_BYTES {
        return Err(tr!("This file is too large to preview").into());
    }
    let bytes = engine::read_entry(&req.archive, &req.name).map_err(|e| e.to_string())?;
    match req.kind {
        ReqKind::Thumb { max } => decode_image(&bytes, max),
        ReqKind::Preview { kind } => match kind {
            Kind::Image => decode_image(&bytes, IMAGE_MAX_DIM),
            Kind::Audio => Ok(Payload::Audio {
                bytes: Arc::new(bytes),
            }),
            Kind::Text => Ok(if looks_binary(&bytes) {
                hex(bytes)
            } else {
                let ext = req.name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                decode_text(&bytes, crate::markdown::is_markdown(&ext))
            }),
            _ => Ok(hex(bytes)),
        },
    }
}

fn decode_image(bytes: &[u8], max: u32) -> Result<Payload, String> {
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let size = [img.width() as usize, img.height() as usize];
    let img = if img.width() > max || img.height() > max {
        img.thumbnail(max, max)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
    Ok(Payload::Image { image, size })
}

fn hex(mut bytes: Vec<u8>) -> Payload {
    let total = bytes.len() as u64;
    bytes.truncate(HEX_MAX_BYTES);
    Payload::Hex { bytes, total }
}

/// Heuristic: NUL bytes or lots of control characters mean binary.
pub fn looks_binary(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(8192)];
    if head.starts_with(&[0xFF, 0xFE]) || head.starts_with(&[0xFE, 0xFF]) {
        return false; // UTF-16 text
    }
    if head.contains(&0) {
        return true;
    }
    let control = head
        .iter()
        .filter(|&&b| b < 0x09 || (b > 0x0D && b < 0x20) || b == 0x7F)
        .count();
    control * 20 > head.len().max(1)
}

/// Markdown larger than this is shown as source only.
const MARKDOWN_MAX_BYTES: usize = 512 * 1024;

fn decode_text(bytes: &[u8], markdown: bool) -> Payload {
    let truncated = bytes.len() > TEXT_MAX_BYTES;
    let slice = &bytes[..bytes.len().min(TEXT_MAX_BYTES)];
    let (text, encoding) = if slice.starts_with(&[0xFF, 0xFE]) {
        (encoding_rs::UTF_16LE.decode(slice).0.into_owned(), "UTF-16 LE")
    } else if slice.starts_with(&[0xFE, 0xFF]) {
        (encoding_rs::UTF_16BE.decode(slice).0.into_owned(), "UTF-16 BE")
    } else if let Ok(s) = std::str::from_utf8(slice.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(slice)) {
        (s.to_string(), "UTF-8")
    } else if truncated && std::str::from_utf8(&slice[..slice.len().saturating_sub(4)]).is_ok() {
        // Cut in the middle of a multi-byte character.
        (String::from_utf8_lossy(slice).into_owned(), "UTF-8")
    } else {
        let mut det = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Allow);
        det.feed(slice, !truncated);
        let enc = det.guess(None, chardetng::Utf8Detection::Allow);
        (enc.decode(slice).0.into_owned(), enc.name())
    };
    // Normalise line endings and tabs for display.
    let text = text.replace("\r\n", "\n").replace('\t', "    ");
    let lines = text.lines().count().max(1);
    let links = find_links(&text);
    let markdown = (markdown && text.len() <= MARKDOWN_MAX_BYTES).then(|| crate::markdown::parse(&text));
    Payload::Text {
        text,
        lines,
        encoding,
        truncated,
        links,
        markdown,
    }
}

/// Byte ranges of web links in plain text: `http(s)://`, `ftp://`,
/// `mailto:` and bare `www.` addresses. Trailing punctuation and unbalanced
/// closing brackets are left out, so "(see https://x.org)." links just the URL.
pub fn find_links(text: &str) -> Vec<std::ops::Range<usize>> {
    const STARTS: [&str; 5] = ["https://", "http://", "ftp://", "mailto:", "www."];
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if !matches!(c, b'h' | b'H' | b'f' | b'F' | b'm' | b'M' | b'w' | b'W') {
            i += 1;
            continue;
        }
        // Must start a word: "xhttp://" or "awww." is not a link.
        if i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_' || b[i - 1] == b'.') {
            i += 1;
            continue;
        }
        let Some(prefix) = STARTS
            .iter()
            .find(|p| b.len() >= i + p.len() && b[i..i + p.len()].eq_ignore_ascii_case(p.as_bytes()))
        else {
            i += 1;
            continue;
        };
        let mut end = i + prefix.len();
        while end < b.len() {
            let c = b[end];
            // ASCII only: CJK text often follows a URL without a space.
            if c <= b' ' || c >= 0x7F || matches!(c, b'<' | b'>' | b'"' | b'`' | b'{' | b'}' | b'|' | b'\\' | b'^') {
                break;
            }
            end += 1;
        }
        // Trim trailing punctuation and unbalanced closers.
        loop {
            let Some(&last) = b[..end].last() else { break };
            let unbalanced = |open: u8, close: u8| {
                last == close && {
                    let s = &b[i..end];
                    s.iter().filter(|&&x| x == close).count() > s.iter().filter(|&&x| x == open).count()
                }
            };
            if matches!(last, b'.' | b',' | b';' | b':' | b'!' | b'?' | b'\'' | b'*' | b'_')
                || unbalanced(b'(', b')')
                || unbalanced(b'[', b']')
            {
                end -= 1;
            } else {
                break;
            }
        }
        let body = &text[i + prefix.len()..end];
        let ok = match *prefix {
            "www." => body.contains('.') && body.len() > 2,
            "mailto:" => body.contains('@'),
            _ => body.len() > 1 && !body.starts_with('/'),
        };
        if ok {
            out.push(i..end);
            i = end;
        } else {
            i += prefix.len();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_basics() {
        assert_eq!(classify("png"), Kind::Image);
        assert_eq!(classify("mp3"), Kind::Audio);
        assert_eq!(classify("mkv"), Kind::Video);
        assert_eq!(classify("7z"), Kind::Archive);
        assert_eq!(classify("rs"), Kind::Text);
        assert_eq!(classify("exe"), Kind::Binary);
    }

    #[test]
    fn binary_sniffing() {
        assert!(!looks_binary(b"hello world\nline two\n"));
        assert!(looks_binary(&[0x4D, 0x5A, 0x90, 0x00, 0x03, 0x00]));
        assert!(!looks_binary(&[0xFF, 0xFE, b'h', 0, b'i', 0]));
    }

    #[test]
    fn text_decoding() {
        let Payload::Text { text, lines, encoding, truncated, .. } = decode_text(b"a\r\nb\tc\n", false) else {
            panic!("expected text");
        };
        assert_eq!(text, "a\nb    c\n");
        assert_eq!(lines, 2);
        assert_eq!(encoding, "UTF-8");
        assert!(!truncated);
    }

    #[test]
    fn utf16_text() {
        let bytes = [0xFF, 0xFE, b'h', 0, b'i', 0];
        let Payload::Text { text, encoding, .. } = decode_text(&bytes, false) else {
            panic!("expected text");
        };
        assert_eq!(text, "hi");
        assert_eq!(encoding, "UTF-16 LE");
    }

    #[test]
    fn link_detection() {
        let t = "Visit https://example.com/a_(b). Or (www.site.org), mailto:me@x.io!";
        let found: Vec<&str> = find_links(t).into_iter().map(|r| &t[r]).collect();
        assert_eq!(found, ["https://example.com/a_(b)", "www.site.org", "mailto:me@x.io"]);
        // CJK right after the URL, and non-links.
        let t = "配布元：https://booth.pm/ja/items/1の説明 shttp://no http:// www.x";
        let found: Vec<&str> = find_links(t).into_iter().map(|r| &t[r]).collect();
        assert_eq!(found, ["https://booth.pm/ja/items/1"]);
    }
}
