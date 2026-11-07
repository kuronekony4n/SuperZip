//! Password manager, password recovery and archive repair dialogs.

use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText, Vec2};

use super::{dialog, dialog_footer, ghost_button, hline, primary_button, section_label};
use crate::app::{App, PasswordRequest, RecoverDlg};
use crate::engine::recover::RecoverOptions;

impl App {
    pub fn open_passman(&mut self) {
        let mut dlg = crate::app::PassmanDlg::default();
        if !dlg.needs_master {
            dlg.unlocked = true;
        }
        self.dialogs.passman = Some(dlg);
    }

    pub fn ui_passman_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialogs.passman.take() else {
            return;
        };
        let p = self.palette.clone();
        let mut keep = true;
        let mut action: Option<u8> = None;
        let editing = d.edit_index.is_some();

        if d.needs_master && !d.unlocked {
            let (closed, _) = dialog(ctx, "passman_master", "Password Manager", &p, 460.0, |ui| {
                ui.label(
                    RichText::new(
                        "Enter the master password to open the password manager. \
                         Reset deletes every stored password.",
                    )
                    .size(12.0)
                    .color(p.text_muted),
                );
                ui.add_space(10.0);
                section_label(ui, &p, "Master password");
                ui.add_space(4.0);
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut d.master)
                        .password(true)
                        .desired_width(360.0)
                        .margin(egui::Margin::symmetric(8, 6)),
                );
                if !resp.has_focus() {
                    resp.request_focus();
                }
                if let Some(err) = &d.master_error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(err).size(11.5).color(p.danger));
                }
                dialog_footer(ui, &p, |ui| {
                    if primary_button(ui, &p, "Unlock").clicked() {
                        action = Some(1);
                    }
                    ui.add_space(8.0);
                    if ghost_button(ui, &p, "Reset").clicked() {
                        action = Some(2);
                    }
                    ui.add_space(8.0);
                    if ghost_button(ui, &p, "Cancel").clicked() {
                        action = Some(3);
                    }
                });
            });
            if closed {
                keep = false;
            }
            match action {
                Some(1) => match crate::passman::Vault::unlock(&d.master) {
                    Some(v) => {
                        d.entries = v.entries;
                        d.unlocked = true;
                        d.needs_master = false;
                        self.passman_master = Some(d.master.clone());
                        d.master_error = None;
                    }
                    None => d.master_error = Some("Invalid master password".into()),
                },
                Some(2) => {
                    let _ = std::fs::remove_file(crate::passman::Vault::path());
                    d.entries.clear();
                    d.needs_master = false;
                    d.unlocked = true;
                    d.has_master = false;
                    self.passman_master = None;
                    self.save_passman();
                }
                Some(3) => keep = false,
                _ => {}
            }
            if keep {
                self.dialogs.passman = Some(d);
            }
            return;
        }

        let (closed, _) = dialog(ctx, "passman", "Password Manager", &p, 620.0, |ui| {
            if !d.has_master {
                ui.label(
                    RichText::new(
                        "Passwords are stored unencrypted until a master password is set.",
                    )
                    .size(11.5)
                    .color(p.warning),
                );
                ui.add_space(8.0);
            }
            egui::ScrollArea::vertical()
                .max_height(260.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if d.entries.is_empty() {
                        ui.label(
                            RichText::new("No passwords stored")
                                .size(11.5)
                                .color(p.text_faint),
                        );
                        return;
                    }
                    let mut remove: Option<usize> = None;
                    let mut edit: Option<usize> = None;
                    for (i, e) in d.entries.iter().enumerate() {
                        let (rect, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 30.0),
                            egui::Sense::hover(),
                        );
                        if resp.hovered() {
                            ui.painter().rect_filled(
                                rect,
                                egui::CornerRadius::same(6),
                                p.hover,
                            );
                        }
                        ui.painter().text(
                            egui::Pos2::new(rect.min.x + 8.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            if e.display.is_empty() {
                                "(no name)"
                            } else {
                                &e.display
                            },
                            egui::FontId::proportional(12.0),
                            p.text,
                        );
                        let shown = if d.show_values {
                            e.password.clone()
                        } else {
                            "•".repeat(e.password.chars().count().min(16))
                        };
                        ui.painter().text(
                            egui::Pos2::new(rect.max.x - 90.0, rect.center().y),
                            egui::Align2::RIGHT_CENTER,
                            shown,
                            egui::FontId::monospace(11.5),
                            p.text_muted,
                        );
                        let btn_w = 26.0;
                        let edit_rect = egui::Rect::from_min_size(
                            egui::Pos2::new(rect.max.x - 70.0, rect.center().y - 10.0),
                            Vec2::new(btn_w, 20.0),
                        );
                        let del_rect = egui::Rect::from_min_size(
                            egui::Pos2::new(rect.max.x - 38.0, rect.center().y - 10.0),
                            Vec2::new(btn_w, 20.0),
                        );
                        if ui
                            .interact(edit_rect, egui::Id::new(("pe", i)), egui::Sense::click())
                            .on_hover_text("Edit")
                            .clicked()
                        {
                            edit = Some(i);
                        }
                        if ui
                            .interact(del_rect, egui::Id::new(("pd", i)), egui::Sense::click())
                            .on_hover_text("Delete")
                            .clicked()
                        {
                            remove = Some(i);
                        }
                        super::icons::paint(
                            ui,
                            edit_rect.shrink(5.0),
                            super::icons::Icon::Edit,
                            p.text_faint,
                            p.surface,
                            1.3,
                        );
                        super::icons::paint(
                            ui,
                            del_rect.shrink(5.0),
                            super::icons::Icon::Close,
                            p.danger,
                            p.surface,
                            1.4,
                        );
                    }
                    if let Some(i) = edit {
                        d.edit_index = Some(i);
                        d.edit_password = d.entries[i].password.clone();
                        d.edit_display = d.entries[i].display.clone();
                    }
                    if let Some(i) = remove {
                        d.entries.remove(i);
                    }
                });
            ui.add_space(8.0);
            if editing {
                hline(ui, &p);
                ui.add_space(6.0);
                section_label(ui, &p, "Password");
                ui.add(
                    egui::TextEdit::singleline(&mut d.edit_password)
                        .password(!d.show_values)
                        .desired_width(400.0)
                        .margin(egui::Margin::symmetric(8, 6)),
                );
                section_label(ui, &p, "Display name (optional)");
                ui.add(
                    egui::TextEdit::singleline(&mut d.edit_display)
                        .desired_width(400.0)
                        .margin(egui::Margin::symmetric(8, 6)),
                );
                ui.horizontal(|ui| {
                    if primary_button(ui, &p, "Save").clicked() {
                        action = Some(10);
                    }
                    if ghost_button(ui, &p, "Cancel").clicked() {
                        action = Some(11);
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    if ghost_button(ui, &p, "Add").clicked() {
                        action = Some(12);
                    }
                    ui.add_space(6.0);
                    if ghost_button(ui, &p, "Set master password…").clicked() {
                        action = Some(13);
                    }
                    if d.has_master && ghost_button(ui, &p, "Remove master password").clicked() {
                        action = Some(14);
                    }
                    ui.add_space(6.0);
                    ui.checkbox(&mut d.show_values, "Show passwords");
                });
            }
            dialog_footer(ui, &p, |ui| {
                if primary_button(ui, &p, "Close").clicked() {
                    keep = false;
                }
            });
        });

        if closed {
            keep = false;
        }
        match action {
            Some(10) => {
                if let Some(i) = d.edit_index {
                    if i < d.entries.len() {
                        d.entries[i].password = d.edit_password.clone();
                        d.entries[i].display = d.edit_display.clone();
                    }
                }
                d.edit_index = None;
                self.save_passman();
            }
            Some(11) => d.edit_index = None,
            Some(12) => {
                d.edit_index = Some(d.entries.len());
                d.entries.push(crate::passman::PasswordEntry {
                    display: String::new(),
                    password: String::new(),
                });
                d.edit_password.clear();
                d.edit_display.clear();
            }
            Some(13) => {
                self.dialogs.passman = Some(d);
                self.dialogs.password = Some(crate::app::PasswordDlg {
                    title: "Set Master Password".into(),
                    description:
                        "Enter a master password for the password manager. At least 8 characters are recommended."
                            .into(),
                    value: String::new(),
                    confirm: String::new(),
                    show: false,
                    ask_confirm: true,
                    apply_all: false,
                    request: PasswordRequest::MasterNew,
                    error: None,
                });
                return;
            }
            Some(14) => {
                self.passman_master = None;
                d.has_master = false;
                self.save_passman();
            }
            _ => {}
        }
        if keep {
            self.dialogs.passman = Some(d);
        }
    }

    // -------------------------------------------------------------------
    // Password recovery
    // -------------------------------------------------------------------

    pub fn ui_recover_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialogs.recover.take() else {
            return;
        };
        let p = self.palette.clone();
        let mut keep = true;
        let mut start = false;
        let mut copy = false;
        let info = self.archive.clone();

        // Pick up a result from the worker thread.
        if let Some(slot) = &d.slot {
            if let Ok(mut g) = slot.lock() {
                if let Some(pw) = g.take() {
                    d.found = Some(pw);
                    d.running = false;
                }
            }
        }

        let (closed, _) = dialog(ctx, "recover", "Password Recovery", &p, 560.0, |ui| {
            match &info {
                Some(i) => {
                    ui.label(
                        RichText::new(i.path.to_string_lossy().to_string())
                            .size(11.5)
                            .color(p.text_muted),
                    );
                }
                None => {
                    ui.label(
                        RichText::new("Open an encrypted archive before starting the recovery.")
                            .size(11.5)
                            .color(p.warning),
                    );
                }
            }
            ui.add_space(10.0);
            section_label(ui, &p, "Character types");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.checkbox(&mut d.digits, "Digit (0-9)");
                ui.checkbox(&mut d.lower, "Lowercase (a-z)");
                ui.checkbox(&mut d.upper, "Uppercase (A-Z)");
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut d.symbols, "Special characters");
                ui.checkbox(&mut d.space, "Space");
            });
            ui.add_space(8.0);
            section_label(ui, &p, "Length");
            ui.horizontal(|ui| {
                ui.add(egui::Slider::new(&mut d.min_len, 1..=8).text("min"));
                ui.add(egui::Slider::new(&mut d.max_len, 1..=8).text("max"));
            });
            ui.horizontal(|ui| {
                ui.label("Prefix");
                ui.add(
                    egui::TextEdit::singleline(&mut d.prefix)
                        .desired_width(220.0)
                        .hint_text("e.g. http://"),
                );
            });
            ui.add_space(8.0);
            let keyspace: u64 = {
                let mut set = std::collections::HashSet::new();
                if d.digits {
                    for c in b'0'..=b'9' {
                        set.insert(c);
                    }
                }
                if d.lower {
                    for c in b'a'..=b'z' {
                        set.insert(c);
                    }
                }
                if d.upper {
                    for c in b'A'..=b'Z' {
                        set.insert(c);
                    }
                }
                if d.symbols {
                    for c in b"!@#$%^&*()-_=+[]{};:,.<>?/".iter() {
                        set.insert(*c);
                    }
                }
                if d.space {
                    set.insert(b' ');
                }
                (0..=d.max_len)
                    .filter(|l| *l >= d.min_len)
                    .map(|l| (set.len() as u64).saturating_pow(l as u32))
                    .sum()
            };
            ui.label(
                RichText::new(format!("Keyspace: {} candidates", keyspace))
                    .size(11.0)
                    .color(p.text_faint),
            );
            if let Some(found) = &d.found {
                ui.add_space(10.0);
                egui::Frame::new()
                    .fill(p.accent_soft)
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Recovered password:").size(11.5).color(p.text),
                            );
                            ui.label(
                                RichText::new(found)
                                    .size(14.0)
                                    .strong()
                                    .monospace()
                                    .color(p.accent),
                            );
                        });
                    });
            }
            if d.running {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        RichText::new("Recovering the password…").size(11.5).color(p.text_muted),
                    );
                });
            }
            dialog_footer(ui, &p, |ui| {
                if d.found.is_some() && ghost_button(ui, &p, "Copy").clicked() {
                    copy = true;
                }
                if !d.running {
                    if ui
                        .add_enabled(
                            info.is_some() && keyspace > 0,
                            egui::Button::new(RichText::new("START").strong()),
                        )
                        .clicked()
                    {
                        start = true;
                    }
                } else if super::danger_button(ui, &p, "Cancel").clicked() {
                    if let Some(job) = &self.job {
                        job.cancel
                            .store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                }
                ui.add_space(8.0);
                if ghost_button(ui, &p, "Close").clicked() {
                    keep = false;
                }
            });
        });

        if closed {
            keep = false;
        }
        if copy {
            if let Some(pw) = &d.found {
                ctx.copy_text(pw.clone());
            }
        }
        if start {
            if let Some(info) = info {
                let mut charset = Vec::new();
                if d.digits {
                    charset.extend_from_slice(b"0123456789");
                }
                if d.lower {
                    charset.extend_from_slice(b"abcdefghijklmnopqrstuvwxyz");
                }
                if d.upper {
                    charset.extend_from_slice(b"ABCDEFGHIJKLMNOPQRSTUVWXYZ");
                }
                if d.symbols {
                    charset.extend_from_slice(b"!@#$%^&*()-_=+[]{};:,.<>?/");
                }
                if d.space {
                    charset.push(b' ');
                }
                charset.sort_unstable();
                charset.dedup();
                let opts = RecoverOptions {
                    charset,
                    min_len: d.min_len,
                    max_len: d.max_len.max(d.min_len),
                    prefix: d.prefix.clone(),
                    threads: d.threads,
                    limit: 0,
                };
                let slot: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
                d.slot = Some(slot.clone());
                d.running = true;
                d.found = None;
                let info2 = info.clone();
                self.start_job(crate::app::JobKind::Recover, "Recovering", move |job| {
                    let found = crate::engine::recover::recover(&info2, &opts, &job)?;
                    if let Ok(mut g) = slot.lock() {
                        *g = found.clone();
                    }
                    let mut stats = crate::engine::Stats::default();
                    stats.files = if found.is_some() { 1 } else { 0 };
                    Ok(stats)
                });
            }
        }
        if keep {
            self.dialogs.recover = Some(d);
        }
    }

    // -------------------------------------------------------------------
    // Repair
    // -------------------------------------------------------------------

    pub fn ui_repair_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialogs.repair.take() else {
            return;
        };
        let p = self.palette.clone();
        let mut keep = true;
        let mut start = false;
        let mut browse = false;

        let (closed, _) = dialog(ctx, "repair", "Repair Archive", &p, 560.0, |ui| {
            ui.label(
                RichText::new(
                    "Rebuilds the ZIP central directory from the local file headers. \
                     Useful when the archive opens with errors or looks empty.",
                )
                .size(11.5)
                .color(p.text_muted),
            );
            ui.add_space(10.0);
            section_label(ui, &p, "File to repair");
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut d.src)
                        .desired_width(400.0)
                        .margin(egui::Margin::symmetric(8, 5)),
                );
                if ghost_button(ui, &p, "Browse…").clicked() {
                    browse = true;
                }
            });
            ui.add_space(8.0);
            section_label(ui, &p, "Repaired file");
            ui.add(
                egui::TextEdit::singleline(&mut d.dest)
                    .hint_text("Leave empty for <name>_repaired.zip")
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(8, 5)),
            );
            if let Some(res) = &d.result {
                ui.add_space(10.0);
                ui.label(RichText::new(res).size(12.0).color(p.success));
            }
            dialog_footer(ui, &p, |ui| {
                if d.running {
                    ui.spinner();
                } else if primary_button(ui, &p, "Start Repair").clicked() {
                    start = true;
                }
                ui.add_space(8.0);
                if ghost_button(ui, &p, "Close").clicked() {
                    keep = false;
                }
            });
        });
        if closed {
            keep = false;
        }
        if browse {
            if let Some(f) = rfd::FileDialog::new()
                .set_title("Select the archive to repair")
                .add_filter("ZIP archive", &["zip"])
                .pick_file()
            {
                d.dest = crate::engine::repair::default_dest(&f)
                    .to_string_lossy()
                    .to_string();
                d.src = f.to_string_lossy().to_string();
            }
            keep = true;
        }
        if start {
            let src = PathBuf::from(&d.src);
            if !src.exists() {
                d.result = Some("Select a file (.zip) before you start the repair.".into());
                self.dialogs.repair = Some(d);
                return;
            }
            let dest = if d.dest.trim().is_empty() {
                crate::engine::repair::default_dest(&src)
            } else {
                PathBuf::from(&d.dest)
            };
            d.running = true;
            d.result = Some("Repairing…".into());
            let dest2 = dest.clone();
            self.start_job(crate::app::JobKind::Repair, "Repairing", move |job| {
                crate::engine::repair::repair_zip(&src, &dest2, &job)
            });
        }
        if keep {
            self.dialogs.repair = Some(d);
        }
    }
}

use std::path::PathBuf;

#[allow(dead_code)]
fn unused(_d: RecoverDlg) {}
