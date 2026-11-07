//! Minimal self-extracting archive stub.
//!
//! Built as `superzip-sfx.exe`; `SuperZip` prepends this executable to a ZIP
//! payload and appends a small footer. Running the result asks for a target
//! folder and extracts the payload.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui;
use superzip::engine::{self, ExtractPlan, Progress, ReadCtx};
use superzip::settings::OverwritePolicy;

const MAGIC: &[u8; 8] = b"SZSFX\x00\x01\x00";

struct Footer {
    meta: String,
    payload_off: u64,
    payload_len: u64,
}

fn read_footer() -> Option<Footer> {
    let exe = std::env::current_exe().ok()?;
    let mut f = std::fs::File::open(&exe).ok()?;
    let size = f.metadata().ok()?.len();
    if size < 28 {
        return None;
    }
    // magic(8) offsets are at the very end.
    f.seek(SeekFrom::End(-8)).ok()?;
    let mut magic = [0u8; 8];
    f.read_exact(&mut magic).ok()?;
    if &magic != MAGIC {
        return None;
    }
    let mut buf = [0u8; 4];
    f.seek(SeekFrom::End(-28)).ok()?;
    f.read_exact(&mut buf).ok()?;
    let meta_len = u32::from_le_bytes(buf) as u64;
    let mut buf8 = [0u8; 8];
    f.read_exact(&mut buf8).ok()?;
    let payload_len = u64::from_le_bytes(buf8);
    f.read_exact(&mut buf8).ok()?;
    let payload_off = u64::from_le_bytes(buf8);
    if payload_off + payload_len > size {
        return None;
    }
    let mut meta = vec![0u8; meta_len as usize];
    f.seek(SeekFrom::Start(size - 28 - meta_len)).ok()?;
    f.read_exact(&mut meta).ok()?;
    Some(Footer {
        meta: String::from_utf8_lossy(&meta).to_string(),
        payload_off,
        payload_len,
    })
}

fn meta_value(meta: &str, key: &str) -> String {
    let pattern = format!("\"{key}\":\"");
    if let Some(i) = meta.find(&pattern) {
        let rest = &meta[i + pattern.len()..];
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(c) = chars.next() {
            if c == '"' {
                break;
            }
            if c == '\\' {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            } else {
                out.push(c);
            }
        }
        return out;
    }
    String::new()
}

fn meta_bool(meta: &str, key: &str) -> bool {
    let pattern = format!("\"{key}\":");
    if let Some(i) = meta.find(&pattern) {
        let rest = &meta[i + pattern.len()..];
        return rest.starts_with("true");
    }
    false
}

struct SfxApp {
    title: String,
    message: String,
    run: String,
    autoclose: bool,
    dest: String,
    password: String,
    show_password: bool,
    payload: PathBuf,
    progress: Option<Arc<Progress>>,
    outcome: Option<Result<String, String>>,
    started: bool,
}

impl SfxApp {
    fn extract(&mut self, ctx: &egui::Context) {
        let progress = Arc::new(Progress::default());
        self.progress = Some(progress.clone());
        let payload = self.payload.clone();
        let dest = PathBuf::from(&self.dest);
        let password = if self.password.is_empty() {
            None
        } else {
            Some(self.password.clone())
        };
        let title = self.title.clone();
        let run = self.run.clone();
        let autoclose = self.autoclose;
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let job = engine::Job::new(progress.clone());
            if let Ok(mut t) = progress.title.lock() {
                *t = title;
            }
            let result = (|| -> Result<String, String> {
                std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
                let ctx = ReadCtx {
                    password: password.clone(),
                    encoding: None,
                    auto_detect: true,
                    ignore_crc: false,
                };
                let info = engine::open(&payload, &ctx).map_err(|e| e.to_string())?;
                let plan = ExtractPlan {
                    dest: dest.clone(),
                    all: true,
                    names: Default::default(),
                    overwrite: OverwritePolicy::Overwrite,
                    flat: false,
                    password,
                    delete_after: false,
                };
                let stats = engine::extract(&info, &plan, &job).map_err(|e| e.to_string())?;
                if !run.is_empty() {
                    let target = dest.join(&run);
                    if target.exists() {
                        let _ = std::process::Command::new(&target)
                            .current_dir(&dest)
                            .spawn();
                    }
                }
                let _ = std::fs::remove_file(&payload);
                if autoclose {
                    ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Ok(stats.summary())
            })();
            progress.finish(Ok(Default::default()));
            let _ = result;
        });
    }
}

impl eframe::App for SfxApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(p) = &self.progress {
            if let Some(result) = p.take_result() {
                let _ = result;
            }
            if p.finished.load(std::sync::atomic::Ordering::SeqCst) && self.outcome.is_none() {
                self.outcome = Some(Ok("Extraction completed.".into()));
            }
        }
        let dark = ctx.style().visuals.dark_mode;
        let bg = if dark {
            egui::Color32::from_rgb(23, 26, 32)
        } else {
            egui::Color32::from_rgb(250, 251, 253)
        };
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(bg).inner_margin(egui::Margin::same(22)))
            .show(ctx, |ui| {
                ui.set_width(460.0);
                if !self.title.is_empty() {
                    ui.label(egui::RichText::new(&self.title).size(17.0).strong());
                    ui.add_space(4.0);
                }
                if !self.message.is_empty() {
                    ui.label(egui::RichText::new(&self.message).size(12.0));
                    ui.add_space(8.0);
                }
                ui.label("Path to extract:");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.dest)
                            .desired_width(340.0)
                            .margin(egui::Margin::symmetric(8, 5)),
                    );
                    if ui.button("Browse…").clicked() {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            self.dest = dir.to_string_lossy().to_string();
                        }
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.password)
                            .password(!self.show_password)
                            .hint_text("Password (if required)")
                            .desired_width(240.0)
                            .margin(egui::Margin::symmetric(8, 5)),
                    );
                    ui.checkbox(&mut self.show_password, "Show");
                });
                ui.add_space(10.0);
                if let Some(p) = &self.progress {
                    let f = p.fraction();
                    ui.add(egui::ProgressBar::new(f).desired_width(440.0));
                    let cur = p.current.lock().map(|g| g.clone()).unwrap_or_default();
                    ui.label(egui::RichText::new(cur).size(11.0));
                }
                if let Some(Ok(msg)) = &self.outcome {
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new(msg).size(12.0));
                }
                if let Some(Err(err)) = &self.outcome {
                    ui.add_space(8.0);
                    ui.colored_label(egui::Color32::from_rgb(220, 38, 38), err);
                }
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if self.progress.is_none() {
                        if ui.button(egui::RichText::new("Start").strong()).clicked() {
                            self.started = true;
                            self.extract(ctx);
                        }
                    }
                    if ui.button("Close").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            });
        ctx.request_repaint_after(std::time::Duration::from_millis(120));
    }
}

fn main() -> eframe::Result<()> {
    let Some(footer) = read_footer() else {
        // Not an SFX payload: just report it.
        eprintln!("This executable is not a SuperZip self-extracting archive.");
        std::process::exit(2);
    };
    // Copy the payload to a temp file so the archiver can seek normally.
    let temp_dir = std::env::temp_dir().join("SuperZip");
    let _ = std::fs::create_dir_all(&temp_dir);
    let payload = temp_dir.join(format!("sfx-{}.zip", std::process::id()));
    {
        let exe = std::env::current_exe().unwrap_or_default();
        let mut src = std::fs::File::open(exe).expect("open self");
        src.seek(SeekFrom::Start(footer.payload_off)).expect("seek");
        let mut out = std::fs::File::create(&payload).expect("create payload");
        std::io::copy(&mut src.take(footer.payload_len), &mut out).expect("copy payload");
    }

    let title = meta_value(&footer.meta, "title");
    let message = meta_value(&footer.meta, "message");
    let run = meta_value(&footer.meta, "run");
    let target = meta_value(&footer.meta, "target");
    let autoclose = meta_bool(&footer.meta, "autoclose");
    let dest = if target.is_empty() {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .unwrap_or_default()
            .to_string_lossy()
            .to_string()
    } else {
        target
    };

    let app = SfxApp {
        title: if title.is_empty() {
            "SuperZip Self-Extracting Archive".into()
        } else {
            title
        },
        message,
        run,
        autoclose,
        dest,
        password: String::new(),
        show_password: false,
        payload,
        progress: None,
        outcome: None,
        started: false,
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SuperZip Self-Extracting Archive")
            .with_inner_size([520.0, 320.0])
            .with_resizable(false),
        ..Default::default()
    };
    eframe::run_native(
        "SuperZip Self-Extracting Archive",
        options,
        Box::new(|cc| {
            superzip::theme::apply(
                &cc.egui_ctx,
                &superzip::settings::Settings::default(),
                true,
            );
            Ok(Box::new(app))
        }),
    )
}
