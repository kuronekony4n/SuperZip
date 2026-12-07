//! Password manager, password recovery and archive repair dialogs.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText, Vec2};

use super::icons::Icon;
use super::{
    anim, autofocus, dialog_footer, dialog_footer_split, dialog_with, field, ghost_button, group,
    hint, lead, notice, password_input, path_input, primary_action, primary_button, text_input,
    two_columns, DialogHead, Tone,
};
use crate::app::{App, PasswordRequest};
use crate::engine::recover::RecoverOptions;
use crate::{tk, tr, trf};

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
            let mut reset = false;
            let head = DialogHead::icon(Icon::Lock).subtitle(tr!("Locked with a master password"));
            let (closed, _) =
                dialog_with(ctx, "passman_master", tr!("Password Manager"), head, &p, 440.0, |ui| {
                    field(ui, &p, tr!("Master password"), None, |ui| {
                        let resp = password_input(
                            ui,
                            &p,
                            &mut d.master,
                            &mut d.show_values,
                            f32::INFINITY,
                            tr!("Enter the master password"),
                        );
                        autofocus(ui, &resp);
                    });
                    if let Some(err) = &d.master_error {
                        notice(ui, &p, Tone::Danger, err);
                    }
                    hint(ui, &p, tr!("Forgot it? Reset deletes the vault and every stored password."));
                    dialog_footer_split(
                        ui,
                        &p,
                        |ui| {
                            if ghost_button(ui, &p, tr!("Reset vault"))
                                .on_hover_text(tr!("Delete every stored password and the master password"))
                                .clicked()
                            {
                                reset = true;
                            }
                        },
                        |ui| {
                            if primary_action(ui, &p, tr!("Unlock")) {
                                action = Some(1);
                            }
                            if ghost_button(ui, &p, tr!("Cancel")).clicked() {
                                action = Some(3);
                            }
                        },
                    );
                });
            if closed {
                keep = false;
            }
            if reset {
                action = Some(2);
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
                    None => d.master_error = Some(tr!("Invalid master password").into()),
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

        let subtitle = match d.entries.len() {
            0 => tr!("No saved passwords").to_string(),
            1 => tr!("1 saved password").to_string(),
            n => trf!("{} saved passwords", n),
        };
        let head = DialogHead::icon(Icon::Lock).subtitle(&subtitle);
        let (closed, _) = dialog_with(ctx, "passman", tr!("Password Manager"), head, &p, 600.0, |ui| {
            if !d.has_master {
                notice(
                    ui,
                    &p,
                    Tone::Warning,
                    tr!("Passwords are stored unencrypted until you set a master password."),
                );
            }
            // Toolbar above the list.
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!editing, |ui| {
                    if ghost_button(ui, &p, tr!("+  Add password")).clicked() {
                        action = Some(12);
                    }
                });
                ui.with_layout(crate::ui::end_to_start(egui::Align::Center), |ui| {
                    super::check(ui, &mut d.show_values, tr!("Show passwords"));
                });
            });
            egui::Frame::new()
                .fill(if p.dark { p.surface_sunken } else { p.surface_alt })
                .stroke(egui::Stroke::new(1.0_f32, p.border))
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::same(4))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if d.entries.is_empty() {
                        let (rect, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 96.0),
                            egui::Sense::hover(),
                        );
                        let c = rect.center();
                        ui.painter().text(
                            egui::pos2(c.x, c.y - 9.0),
                            egui::Align2::CENTER_CENTER,
                            tr!("No saved passwords"),
                            egui::FontId::proportional(13.5),
                            p.text,
                        );
                        ui.painter().text(
                            egui::pos2(c.x, c.y + 11.0),
                            egui::Align2::CENTER_CENTER,
                            tr!("Click \u{201c}Add password\u{201d} to save one."),
                            egui::FontId::proportional(12.0),
                            p.text_faint,
                        );
                        return;
                    }
                    egui::ScrollArea::vertical()
                        .max_height(240.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            let mut remove: Option<usize> = None;
                            let mut edit: Option<usize> = None;
                            for (i, e) in d.entries.iter().enumerate() {
                                let (rect, resp) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), 34.0),
                                    egui::Sense::hover(),
                                );
                                let active = d.edit_index == Some(i);
                                let t = anim::hover_t(ui.ctx(), resp.id.with("hov"), resp.hovered());
                                let fill = if active { p.selection } else { anim::with_alpha(p.hover, t) };
                                ui.painter().rect_filled(rect, egui::CornerRadius::same(7), fill);
                                let (name, color) = if e.display.is_empty() {
                                    (tr!("Unnamed"), p.text_faint)
                                } else {
                                    (e.display.as_str(), p.text)
                                };
                                ui.painter().text(
                                    egui::pos2(rect.min.x + 12.0, rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    super::ellipsize(ui, name, 13.0, rect.width() * 0.42),
                                    egui::FontId::proportional(13.0),
                                    color,
                                );
                                let shown = if d.show_values {
                                    e.password.clone()
                                } else {
                                    "•".repeat(e.password.chars().count().clamp(6, 12))
                                };
                                ui.painter().text(
                                    egui::pos2(rect.min.x + rect.width() * 0.48, rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    super::ellipsize(ui, &shown, 12.5, rect.width() * 0.34),
                                    egui::FontId::monospace(12.0),
                                    p.text_muted,
                                );
                                // Row actions: fade in on hover, always reachable.
                                for (k, (icon, tip, danger)) in
                                    [(Icon::Edit, tr!("Edit"), false), (Icon::Close, tr!("Delete"), true)]
                                        .into_iter()
                                        .enumerate()
                                {
                                    let r = egui::Rect::from_center_size(
                                        egui::pos2(rect.max.x - 20.0 - 30.0 * (1 - k) as f32, rect.center().y),
                                        Vec2::splat(26.0),
                                    );
                                    let br = ui
                                        .interact(r, egui::Id::new(("pm_act", i, k)), egui::Sense::click())
                                        .on_hover_text(tip);
                                    let bt = super::hover_fill(ui, r, br.id.with("hov"), br.hovered(), 6, p.hover);
                                    let base = anim::lerp_color(p.text_faint, if danger { p.danger } else { p.text }, bt);
                                    let alpha = 0.55 + 0.45 * t.max(bt);
                                    super::icons::paint(ui, r.shrink(6.0), icon, anim::with_alpha(base, alpha), p.surface, 1.4);
                                    if br.clicked() {
                                        if danger {
                                            remove = Some(i);
                                        } else {
                                            edit = Some(i);
                                        }
                                    }
                                }
                            }
                            if let Some(i) = edit {
                                d.edit_index = Some(i);
                                d.edit_password = d.entries[i].password.clone();
                                d.edit_display = d.entries[i].display.clone();
                            }
                            if let Some(i) = remove {
                                d.entries.remove(i);
                                if d.edit_index == Some(i) {
                                    d.edit_index = None;
                                }
                            }
                        });
                });
            if editing {
                group(ui, &p, tr!("Edit password"), |ui| {
                    two_columns(
                        ui,
                        |ui| {
                            field(ui, &p, tr!("Password"), None, |ui| {
                                let resp = password_input(
                                    ui,
                                    &p,
                                    &mut d.edit_password,
                                    &mut d.show_values,
                                    f32::INFINITY,
                                    "",
                                );
                                autofocus(ui, &resp);
                            });
                        },
                        |ui| {
                            field(ui, &p, tr!("Display name (optional)"), None, |ui| {
                                text_input(ui, &p, &mut d.edit_display, f32::INFINITY, tr!("e.g. Work archives"));
                            });
                        },
                    );
                    ui.horizontal(|ui| {
                        ui.with_layout(crate::ui::end_to_start(egui::Align::Center), |ui| {
                            if primary_action(ui, &p, tr!("Save")) {
                                action = Some(10);
                            }
                            if ghost_button(ui, &p, tr!("Cancel")).clicked() {
                                action = Some(11);
                            }
                        });
                    });
                });
            }
            dialog_footer_split(
                ui,
                &p,
                |ui| {
                    let label = if d.has_master { tr!("Change master password…") } else { tr!("Set master password…") };
                    if ghost_button(ui, &p, label).clicked() {
                        action = Some(13);
                    }
                    if d.has_master && ghost_button(ui, &p, tr!("Remove master password")).clicked() {
                        action = Some(14);
                    }
                },
                |ui| {
                    // While editing, Enter belongs to the edit form's Save.
                    let close = if editing {
                        primary_button(ui, &p, tr!("Done")).clicked()
                    } else {
                        primary_action(ui, &p, tr!("Done"))
                    };
                    if close {
                        keep = false;
                    }
                },
            );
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
            Some(11) => {
                // Cancelling a brand-new, still empty entry removes it again.
                if let Some(i) = d.edit_index {
                    if i < d.entries.len() && d.entries[i].password.is_empty() && d.entries[i].display.is_empty() {
                        d.entries.remove(i);
                    }
                }
                d.edit_index = None;
            }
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
                    title: tr!("Set Master Password").into(),
                    description:
                        tr!("Enter a master password for the password manager. At least 8 characters are recommended.")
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

        let subtitle = info
            .as_ref()
            .and_then(|i| i.path.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| tr!("No archive open").into());
        let head = DialogHead::icon(Icon::Lock).subtitle(&subtitle);
        let (closed, _) = dialog_with(ctx, "recover", tr!("Password Recovery"), head, &p, 560.0, |ui| {
            if info.is_none() {
                notice(ui, &p, Tone::Warning, tr!("Open an encrypted archive before starting the recovery."));
            }
            ui.add_enabled_ui(!d.running, |ui| {
                group(ui, &p, tr!("Characters to try"), |ui| {
                    two_columns(
                        ui,
                        |ui| {
                            super::check(ui, &mut d.digits, tr!("Digits (0–9)"));
                            super::check(ui, &mut d.lower, tr!("Lowercase (a–z)"));
                            super::check(ui, &mut d.upper, tr!("Uppercase (A–Z)"));
                        },
                        |ui| {
                            super::check(ui, &mut d.symbols, tr!("Symbols (!@#$…)"));
                            super::check(ui, &mut d.space, tr!("Space"));
                        },
                    );
                });
                two_columns(
                    ui,
                    |ui| {
                        field(ui, &p, tr!("Password length"), None, |ui| {
                            super::slider(ui, &p, &mut d.min_len, 1..=8, 1.0, f32::INFINITY, 64.0, |n| {
                                trf!("min {}", format!("{n:.0}"))
                            });
                            super::slider(ui, &p, &mut d.max_len, 1..=8, 1.0, f32::INFINITY, 64.0, |n| {
                                trf!("max {}", format!("{n:.0}"))
                            });
                        });
                    },
                    |ui| {
                        field(ui, &p, tr!("Known prefix"), Some(tr!("Characters the password starts with.")), |ui| {
                            text_input(ui, &p, &mut d.prefix, f32::INFINITY, tr!("e.g. http://"));
                        });
                    },
                );
            });
            if let Some(found) = &d.found {
                egui::Frame::new()
                    .fill(anim::with_alpha(p.success, if p.dark { 0.13 } else { 0.08 }))
                    .stroke(egui::Stroke::new(1.0_f32, anim::with_alpha(p.success, 0.4)))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(tr!("Password found:")).size(12.5).color(p.text));
                            ui.label(RichText::new(found).size(15.0).strong().monospace().color(p.text));
                            ui.with_layout(crate::ui::end_to_start(egui::Align::Center), |ui| {
                                if ghost_button(ui, &p, tr!("Copy")).clicked() {
                                    copy = true;
                                }
                            });
                        });
                    });
            }
            if d.running {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(tr!("Trying passwords…")).size(12.5).color(p.text_muted));
                });
            }
            dialog_footer_split(
                ui,
                &p,
                |ui| {
                    ui.label(
                        RichText::new(trf!("{} candidates", group_digits(keyspace)))
                            .size(12.0)
                            .color(p.text_faint),
                    );
                },
                |ui| {
                    if !d.running {
                        ui.add_enabled_ui(info.is_some() && keyspace > 0, |ui| {
                            if primary_action(ui, &p, tr!("Start")) {
                                start = true;
                            }
                        });
                    } else if super::danger_button(ui, &p, tr!("Stop")).clicked() {
                        if let Some(job) = &self.job {
                            job.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
                        }
                    }
                    if ghost_button(ui, &p, tr!("Close")).clicked() {
                        keep = false;
                    }
                },
            );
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
                self.start_job(crate::app::JobKind::Recover, tr!("Recovering"), move |job| {
                    let found = crate::engine::recover::recover(&info2, &opts, &job)?;
                    if let Ok(mut g) = slot.lock() {
                        *g = found.clone();
                    }
                    Ok(crate::engine::Stats {
                        files: usize::from(found.is_some()),
                        ..Default::default()
                    })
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

        let head = DialogHead::icon(Icon::Test).subtitle(tr!("Rebuild a damaged ZIP file's index"));
        let (closed, _) = dialog_with(ctx, "repair", tr!("Repair Archive"), head, &p, 540.0, |ui| {
            lead(
                ui,
                &p,
                tr!("Rebuilds the central directory from the local file headers. \
                 Use it when a ZIP opens with errors or looks empty. The original is not changed."),
            );
            ui.add_space(2.0);
            field(ui, &p, tr!("Damaged archive"), None, |ui| {
                browse = path_input(ui, &p, &mut d.src, tr!("Select a .zip file"));
            });
            field(ui, &p, tr!("Save the repaired copy as"), Some(tr!("Leave empty to save it as <name>_repaired.zip next to the original.")), |ui| {
                text_input(ui, &p, &mut d.dest, f32::INFINITY, "");
            });
            if let Some(res) = &d.result {
                let tone = if d.running {
                    Tone::Accent
                } else if res.as_str() == tr!("Select a file (.zip) before you start the repair.") || res.starts_with("Select") || res.to_lowercase().contains("fail") || res.to_lowercase().contains("error") {
                    Tone::Warning
                } else {
                    Tone::Success
                };
                notice(ui, &p, tone, res);
            }
            dialog_footer(ui, &p, |ui| {
                if d.running {
                    ui.add_enabled_ui(false, |ui| {
                        primary_button(ui, &p, tr!("Repairing…"));
                    });
                    ui.spinner();
                } else if primary_action(ui, &p, tr!("Repair")) {
                    start = true;
                }
                if ghost_button(ui, &p, tr!("Close")).clicked() {
                    keep = false;
                }
            });
        });
        if closed {
            keep = false;
        }
        if browse {
            if let Some(f) = rfd::FileDialog::new()
                .set_title(crate::i18n::t_plain(tk!("Select the archive to repair")))
                .add_filter(crate::i18n::t_plain(tk!("ZIP archive")), &["zip"])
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
                d.result = Some(tr!("Select a file (.zip) before you start the repair.").into());
                self.dialogs.repair = Some(d);
                return;
            }
            let dest = if d.dest.trim().is_empty() {
                crate::engine::repair::default_dest(&src)
            } else {
                PathBuf::from(&d.dest)
            };
            d.running = true;
            d.result = Some(tr!("Repairing…").into());
            let dest2 = dest.clone();
            self.start_job(crate::app::JobKind::Repair, tr!("Repairing"), move |job| {
                crate::engine::repair::repair_zip(&src, &dest2, &job)
            });
        }
        if keep {
            self.dialogs.repair = Some(d);
        }
    }
}

/// 1234567 → "1,234,567".
fn group_digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}
