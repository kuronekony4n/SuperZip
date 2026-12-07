//! The setup / uninstall window (`SuperZip-Setup.exe` without `--silent`).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Pos2, Rect, RichText, Stroke, Vec2};

use super::{installed_dir, Options, Report, Source};
use crate::installer;
use crate::settings::Settings;
use crate::theme::{self, Palette};
use crate::ui;
use crate::{tk, tr, trf};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Install,
    Uninstall,
}

#[derive(Clone, Debug)]
pub enum Page {
    Welcome,
    Working,
    Done(Report),
    Removed,
    Failed(String),
}

enum Outcome {
    Installed(Report),
    /// Files to delete after exit (the running uninstaller).
    Removed(Vec<PathBuf>),
}

struct Job {
    progress: Arc<Mutex<(f32, String)>>,
    result: Arc<Mutex<Option<Result<Outcome, String>>>>,
}

pub struct SetupApp {
    mode: Mode,
    opts: Options,
    stub: Arc<Vec<u8>>,
    payload: Option<Arc<Vec<u8>>>,
    source: Option<PathBuf>,
    pub page: Page,
    job: Option<Job>,
    updating: bool,
    desktop: bool,
    launch: bool,
    palette: Palette,
    logo: Option<egui::TextureHandle>,
    pending_delete: Vec<PathBuf>,
}

pub fn run(mode: Mode, opts: Options, stub: Vec<u8>, payload: Option<Vec<u8>>, source: Option<PathBuf>) {
    let title = match mode {
        Mode::Install => "SuperZip Setup",
        Mode::Uninstall => "Uninstall SuperZip",
    };
    let shown_title = match mode {
        Mode::Install => crate::i18n::t_plain(tk!("SuperZip Setup")),
        Mode::Uninstall => crate::i18n::t_plain(tk!("Uninstall SuperZip")),
    };
    let viewport = egui::ViewportBuilder::default()
        .with_title(shown_title)
        .with_inner_size([560.0, 440.0])
        .with_resizable(false)
        .with_maximize_button(false)
        .with_icon(theme::make_icon(64));
    let options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    let _ = eframe::run_native(
        title,
        options,
        Box::new(move |cc| Ok(Box::new(SetupApp::new(cc, mode, opts, stub, payload, source)))),
    );
}

impl SetupApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        mode: Mode,
        opts: Options,
        stub: Vec<u8>,
        payload: Option<Vec<u8>>,
        source: Option<PathBuf>,
    ) -> Self {
        let settings = Settings::default();
        theme::install_fonts(&cc.egui_ctx, &settings);
        let dark = !crate::platform::system_prefers_light();
        theme::apply(&cc.egui_ctx, &settings, dark);
        ui::anim::set_motion(settings.motion);
        let updating = installed_dir(&opts.reg_root).is_some();
        SetupApp {
            mode,
            opts,
            stub: Arc::new(stub),
            payload: payload.map(Arc::new),
            source,
            page: Page::Welcome,
            job: None,
            updating,
            desktop: false,
            launch: true,
            palette: theme::palette(dark, settings.accent),
            logo: None,
            pending_delete: Vec::new(),
        }
    }

    fn start(&mut self) {
        let progress = Arc::new(Mutex::new((0.0f32, String::from(tr!("Starting")))));
        let result = Arc::new(Mutex::new(None));
        let (p2, r2) = (progress.clone(), result.clone());
        let mut opts = self.opts.clone();
        opts.desktop = if self.desktop { installer::desktop_dir() } else { None };
        let mode = self.mode;
        let stub = self.stub.clone();
        let payload = self.payload.clone();
        let source = self.source.clone();
        std::thread::spawn(move || {
            let mut report = |f: f32, s: &str| {
                if let Ok(mut g) = p2.lock() {
                    *g = (f, s.to_string());
                }
            };
            let out = match mode {
                Mode::Install => {
                    let src = match (&source, &payload) {
                        (Some(d), _) => Source::Dir(d.clone()),
                        (None, Some(p)) => Source::Payload(p.as_slice()),
                        (None, None) => {
                            *r2.lock().unwrap() = Some(Err(tr!("This setup file is incomplete: it has no program files inside.").into()));
                            return;
                        }
                    };
                    installer::install(&opts, &src, Some(stub.as_slice()), &mut report).map(Outcome::Installed)
                }
                Mode::Uninstall => {
                    report(0.3, tr!("Removing SuperZip"));
                    installer::uninstall(&opts).map(Outcome::Removed)
                }
            };
            *r2.lock().unwrap() = Some(out);
        });
        self.job = Some(Job { progress, result });
        self.page = Page::Working;
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else { return };
        let done = job.result.lock().ok().and_then(|mut g| g.take());
        match done {
            None => ctx.request_repaint_after(std::time::Duration::from_millis(50)),
            Some(Ok(Outcome::Installed(report))) => {
                self.page = Page::Done(report);
                self.job = None;
            }
            Some(Ok(Outcome::Removed(pending))) => {
                self.pending_delete = pending;
                self.page = Page::Removed;
                self.job = None;
            }
            Some(Err(e)) => {
                self.page = Page::Failed(e);
                self.job = None;
            }
        }
    }

    fn header(&mut self, ui: &mut egui::Ui, subtitle: &str) {
        let p = self.palette.clone();
        let logo = self
            .logo
            .get_or_insert_with(|| {
                let px = 128u32;
                let img = egui::ColorImage::from_rgba_unmultiplied([px as usize, px as usize], &theme::render_icon(px));
                ui.ctx().load_texture("setup-logo", img, egui::TextureOptions::LINEAR)
            })
            .clone();
        ui.horizontal(|ui| {
            let t = ui::anim::appear_t(ui.ctx(), egui::Id::new("logo_in"), ui::anim::SLOW);
            ui.add(egui::Image::new((logo.id(), Vec2::splat(64.0))).tint(Color32::WHITE.gamma_multiply(t)));
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.add_space(8.0);
                ui.label(RichText::new("SuperZip").size(24.0).strong().color(p.text));
                ui.label(RichText::new(subtitle).size(12.5).color(p.text_muted));
            });
        });
        ui.add_space(18.0);
    }

    fn welcome(&mut self, ui: &mut egui::Ui) {
        let p = self.palette.clone();
        match self.mode {
            Mode::Install => {
                let sub = if self.updating {
                    trf!("Version {} - updating your installation", env!("CARGO_PKG_VERSION"))
                } else {
                    trf!("Version {} - fast all-in-one archive manager", env!("CARGO_PKG_VERSION"))
                };
                self.header(ui, &sub);
                ui.label(RichText::new(tr!("Install folder")).size(11.5).color(p.text_faint));
                ui.horizontal(|ui| {
                    let path = self.opts.install_dir.to_string_lossy().into_owned();
                    let w = ui.available_width() - 96.0;
                    egui::Frame::new()
                        .fill(p.surface_sunken)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.set_width(w);
                            ui.label(RichText::new(ui::ellipsize(ui, &path, 12.5, w)).size(12.5).color(p.text));
                        });
                    if ui::ghost_button(ui, &p, tr!("Change...")).clicked() {
                        if let Some(dir) = rfd::FileDialog::new().set_title(crate::i18n::t_plain(tk!("Install SuperZip to"))).pick_folder() {
                            // Picking a parent folder installs into a SuperZip folder inside it.
                            self.opts.install_dir = if dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("SuperZip")) {
                                dir
                            } else {
                                dir.join("SuperZip")
                            };
                        }
                    }
                });
                ui.add_space(14.0);
                ui::check(ui, &mut self.opts.associate, tr!("Open archives (zip, 7z, rar, tar, ...) with SuperZip"));
                ui::check(ui, &mut self.opts.context_menu, tr!("Add SuperZip to the Explorer right-click menu"));
                let mut start = self.opts.start_menu.is_some();
                if ui::check(ui, &mut start, tr!("Start menu shortcut")).changed() {
                    self.opts.start_menu = if start { installer::start_menu_dir() } else { None };
                }
                ui::check(ui, &mut self.desktop, tr!("Desktop shortcut"));
                ui::check(ui, &mut self.opts.add_to_path, tr!("Add the sz command-line tool to PATH"));
                ui.add_space(6.0);
                ui.label(
                    RichText::new(tr!("Installs for your account only; no administrator rights needed."))
                        .size(11.5)
                        .color(p.text_faint),
                );
                let label = if self.updating { tr!("Update") } else { tr!("Install") };
                footer(ui, |ui| {
                    if ui::primary_button(ui, &p, label).clicked() {
                        self.start();
                    }
                    if ui::ghost_button(ui, &p, tr!("Cancel")).clicked() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            }
            Mode::Uninstall => {
                self.header(ui, &trf!("Version {}", env!("CARGO_PKG_VERSION")));
                ui.label(RichText::new(tr!("Remove SuperZip from this PC?")).size(16.0).strong().color(p.text));
                ui.add_space(6.0);
                ui.label(
                    RichText::new(tr!(
                        "This removes the program, its shortcuts, the right-click menu entries and the file types. \
                         Archive types go back to the app that opened them before. Your archives and settings are not touched."
                    ))
                    .size(12.5)
                    .color(p.text_muted),
                );
                footer(ui, |ui| {
                    let red = ui::danger_button(ui, &p, tr!("Uninstall"));
                    if red.clicked() {
                        self.start();
                    }
                    if ui::ghost_button(ui, &p, tr!("Cancel")).clicked() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            }
        }
    }

    fn working(&mut self, ui: &mut egui::Ui) {
        let p = self.palette.clone();
        let (frac, step) = self
            .job
            .as_ref()
            .and_then(|j| j.progress.lock().ok().map(|g| g.clone()))
            .unwrap_or((0.0, String::new()));
        let title = if self.mode == Mode::Install { tr!("Installing...") } else { tr!("Uninstalling...") };
        self.header(ui, title);
        ui.add_space(30.0);
        let shown = ui::anim::value_t(ui.ctx(), egui::Id::new("setup_progress"), frac, ui::anim::SLOW);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 8.0), egui::Sense::hover());
        ui::paint_progress_anim(ui, rect, shown, &p, true, false);
        ui.add_space(10.0);
        ui.label(RichText::new(step.lines().next().unwrap_or("")).size(12.5).color(p.text_muted));
    }

    fn done(&mut self, ui: &mut egui::Ui, report: &Report) {
        let p = self.palette.clone();
        self.header(ui, &trf!("Version {}", env!("CARGO_PKG_VERSION")));
        let t = ui::anim::appear_t(ui.ctx(), egui::Id::new("done_in"), ui::anim::SLOW);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(30.0), egui::Sense::hover());
            ui::paint_check_badge(ui.painter(), r.center(), 13.0, t, p.success, Color32::WHITE);
            ui.add_space(6.0);
            let msg = if self.updating { tr!("SuperZip has been updated.") } else { tr!("SuperZip is installed.") };
            ui.label(RichText::new(msg).size(16.0).strong().color(p.text));
        });
        ui.add_space(10.0);
        if self.opts.context_menu {
            ui.label(
                RichText::new(tr!("Right-click any archive for SuperZip > Extract here. On Windows 11 it is under \"Show more options\"."))
                    .size(12.0)
                    .color(p.text_muted),
            );
            ui.add_space(6.0);
        }
        if !report.kept_by_user.is_empty() {
            ui::notice(
                ui,
                &p,
                ui::Tone::Warning,
                &trf!(
                    "These types still open with the app you picked earlier: {}. Windows lets only you switch them.",
                    report.kept_by_user.join(" ")
                ),
            );
            ui.add_space(6.0);
            if ui::ghost_button(ui, &p, tr!("Choose default apps...")).clicked() {
                let _ = std::process::Command::new("explorer.exe")
                    .arg("ms-settings:defaultapps?registeredAppUser=SuperZip")
                    .spawn();
            }
            ui.add_space(6.0);
        }
        ui::check(ui, &mut self.launch, tr!("Launch SuperZip"));
        footer(ui, |ui| {
            if ui::primary_button(ui, &p, tr!("Finish")).clicked() {
                if self.launch {
                    let _ = std::process::Command::new(self.opts.install_dir.join("superzip.exe")).spawn();
                }
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
    }
}

impl eframe::App for SetupApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
        let p = self.palette.clone();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.surface).inner_margin(egui::Margin::same(24)))
            .show(ctx, |ui| {
                // Handlers may switch pages; work on a copy of the current one.
                match self.page.clone() {
                    Page::Welcome => self.welcome(ui),
                    Page::Working => self.working(ui),
                    Page::Done(r) => self.done(ui, &r),
                    Page::Removed => {
                        self.header(ui, tr!("Uninstall complete"));
                        ui.label(RichText::new(tr!("SuperZip has been removed from this PC.")).size(16.0).strong().color(p.text));
                        footer(ui, |ui| {
                            if ui::primary_button(ui, &p, tr!("Close")).clicked() {
                                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        });
                    }
                    Page::Failed(e) => {
                        self.header(ui, tr!("Something went wrong"));
                        ui::notice(ui, &p, ui::Tone::Danger, &e);
                        let mut back = false;
                        footer(ui, |ui| {
                            if ui::primary_button(ui, &p, tr!("Close")).clicked() {
                                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            if ui::ghost_button(ui, &p, tr!("Back")).clicked() {
                                back = true;
                            }
                        });
                        if back {
                            self.page = Page::Welcome;
                        }
                    }
                }
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // The uninstaller cannot delete itself while running.
        if self.mode == Mode::Uninstall && matches!(self.page, Page::Removed) {
            installer::delete_after_exit(&self.pending_delete, &self.opts.install_dir);
        }
    }
}

/// Buttons along the bottom edge, right-aligned.
fn footer(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let rect = ui.available_rect_before_wrap();
    let bar = Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - 40.0), rect.max);
    ui.scope_builder(egui::UiBuilder::new().max_rect(bar).layout(Layout::right_to_left(Align::Center)), add);
}
