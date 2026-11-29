//! Application dialogs (extract, create, password, duplicates, about, ...).
//!
//! Every dialog is built from the shared pieces in `ui/mod.rs`: `dialog_with`
//! (header + body + footer band), `field`, `text_input`, `password_input`,
//! `combo`, `group`/`card`, `choice`, `segmented` and `notice`.

use std::path::PathBuf;

use eframe::egui::{self, RichText, Vec2};

use super::icons::Icon;
use super::{
    autofocus, card, choice, combo, dialog_footer, dialog_footer_split, dialog_with, field,
    ghost_button, group, hint, kv_row, lead, notice, password_input, path_input, primary_action,
    segmented, text_area, text_input, two_columns, DialogHead, Tone,
};
use crate::app::{App, CreateDlg, DropDlg, DuplicateDlg, PasswordDlg, RenameDlg, SfxDlg};
use crate::engine::{CreatePlan, EncKind, ExtractPlan, SfxMeta};
use crate::format::Format;
use crate::model::format_size;
use crate::settings::{OverwritePolicy, SubfolderMode};

fn ext_with_dot(format: Format) -> &'static str {
    match format {
        Format::Zip => ".zip",
        Format::ZipX => ".zipx",
        Format::SevenZ => ".7z",
        Format::Tar => ".tar",
        Format::Tgz => ".tar.gz",
        Format::Tbz2 => ".tar.bz2",
        Format::Txz => ".tar.xz",
        Format::Tzst => ".tar.zst",
        Format::Gz => ".gz",
        Format::Bz2 => ".bz2",
        Format::Xz => ".xz",
        Format::Zst => ".zst",
        _ => ".zip",
    }
}

const SPLIT_CHOICES: &[(&str, u64)] = &[
    ("No split", 0),
    ("25 MB (Gmail)", 25 * 1024 * 1024),
    ("100 MB", 100 * 1024 * 1024),
    ("300 MB", 300 * 1024 * 1024),
    ("650 MB (CD)", 650 * 1024 * 1024),
    ("700 MB (CD)", 700 * 1024 * 1024),
    ("4 GB (FAT32)", 4 * 1024 * 1024 * 1024),
];

impl App {
    // -------------------------------------------------------------------
    // Extract
    // -------------------------------------------------------------------

    pub fn ui_extract_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialogs.extract.take() else {
            return;
        };
        let p = self.palette.clone();
        let info = self.archive.clone();
        let mut keep = true;
        let mut start = false;
        let mut browse = false;
        let has_encrypted = info
            .as_ref()
            .map(|i| i.entries.iter().any(|e| e.encrypted))
            .unwrap_or(false);
        let mut remember = d.remember;
        let total = info.as_ref().map(|i| i.entries.len()).unwrap_or(0);
        let archive_name = info
            .as_ref()
            .and_then(|i| i.path.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let subtitle = format!(
            "{archive_name} · {} item(s) · {}",
            if d.all { total } else { d.count },
            format_size(d.bytes)
        );

        let head = DialogHead::icon(Icon::Extract).subtitle(&subtitle);
        let (closed, _) = dialog_with(ctx, "extract", "Extract Files", head, &p, 560.0, |ui| {
            field(ui, &p, "Destination folder", None, |ui| {
                browse = path_input(ui, &p, &mut d.dest, "Folder to extract into");
            });
            ui.add_space(4.0);
            field(ui, &p, "Files", None, |ui| {
                let sel = format!("Selected ({})", d.count);
                let all = format!("All files ({total})");
                let mut all_flag = d.all;
                if segmented(ui, &p, &mut all_flag, &[(false, sel.as_str()), (true, all.as_str())]) {
                    d.all = all_flag;
                    if all_flag {
                        d.count = total;
                    }
                }
            });
            ui.add_space(4.0);
            group(ui, &p, "Options", |ui| {
                let mut sub = d.subfolder == SubfolderMode::ArchiveName;
                if super::check(ui, &mut sub, "Extract into a folder named after the archive")
                    .changed()
                {
                    d.subfolder = if sub {
                        SubfolderMode::ArchiveName
                    } else {
                        SubfolderMode::None
                    };
                }
                super::check(ui, &mut d.flat, "Ignore folder paths (put every file in one folder)");
                super::check(ui, &mut d.delete_after, "Delete the archive after extracting");
            });
            ui.add_space(4.0);
            two_columns(
                ui,
                |ui| {
                    field(ui, &p, "If a file already exists", None, |ui| {
                        combo(ui, &p, "overwrite", d.overwrite.label(), f32::INFINITY, |ui| {
                            for policy in [
                                OverwritePolicy::Ask,
                                OverwritePolicy::Overwrite,
                                OverwritePolicy::Skip,
                                OverwritePolicy::Rename,
                            ] {
                                ui.selectable_value(&mut d.overwrite, policy, policy.label());
                            }
                        });
                    });
                },
                |ui| {
                    if has_encrypted {
                        field(ui, &p, "Password", None, |ui| {
                            password_input(
                                ui,
                                &p,
                                &mut d.password,
                                &mut d.show_password,
                                f32::INFINITY,
                                "Needed for encrypted files",
                            );
                        });
                    }
                },
            );

            dialog_footer_split(
                ui,
                &p,
                |ui| {
                    super::check(ui, &mut remember, "Remember these settings");
                },
                |ui| {
                    if primary_action(ui, &p, "Extract") {
                        start = true;
                    }
                    if ghost_button(ui, &p, "Cancel").clicked() {
                        keep = false;
                    }
                },
            );
        });

        if closed {
            keep = false;
        }
        if browse {
            if let Some(dir) = rfd::FileDialog::new()
                .set_title("Select the destination folder")
                .set_directory(if d.dest.is_empty() {
                    std::env::current_dir().unwrap_or_default()
                } else {
                    PathBuf::from(&d.dest)
                })
                .pick_folder()
            {
                d.dest = dir.to_string_lossy().to_string();
            }
            keep = true;
        }
        d.remember = remember;
        if start {
            if let Some(info) = info {
                let names = if d.all {
                    std::collections::HashSet::new()
                } else {
                    self.selection.clone()
                };
                let mut plan = ExtractPlan {
                    dest: PathBuf::from(&d.dest),
                    all: d.all,
                    names,
                    overwrite: d.overwrite,
                    flat: d.flat,
                    password: if d.password.is_empty() {
                        info.ctx.password.clone()
                    } else {
                        Some(d.password.clone())
                    },
                    delete_after: d.delete_after,
                };
                if d.subfolder == SubfolderMode::ArchiveName {
                    plan.dest = plan.dest.join(crate::app::single_stem(&info.path));
                }
                if remember {
                    self.settings.last_extract_dir = d.dest.clone();
                    self.settings.last_overwrite = d.overwrite;
                    self.settings.last_subfolder = d.subfolder;
                    self.settings.remember_extract_settings = true;
                }
                self.begin_extract(plan, SubfolderMode::None);
            }
        } else if keep {
            self.dialogs.extract = Some(d);
        }
    }

    // -------------------------------------------------------------------
    // Create
    // -------------------------------------------------------------------

    pub fn ui_create_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialogs.create.take() else {
            return;
        };
        let p = self.palette.clone();
        let mut keep = true;
        let mut start = false;
        let mut browse_dir = false;
        let mut add_files = false;
        let mut open_sfx = false;
        let subtitle = format!(
            "{} file(s) · {}",
            d.total_files,
            format_size(d.total_bytes)
        );

        let head = DialogHead::icon(Icon::New).subtitle(&subtitle);
        let (closed, _) = dialog_with(ctx, "create", "New Archive", head, &p, 620.0, |ui| {
            // Name + format
            let fmt_w = 180.0;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                let name_w = ui.available_width() - fmt_w - 16.0;
                ui.vertical(|ui| {
                    ui.set_width(name_w);
                    field(ui, &p, "Archive name", None, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let ext = ext_with_dot(d.format);
                            let ext_w = super::text_width(ui, ext, 12.5) + 6.0;
                            let resp = text_input(ui, &p, &mut d.name, name_w - ext_w - 6.0, "archive");
                            autofocus(ui, &resp);
                            ui.label(RichText::new(ext).size(12.5).color(p.text_faint));
                        });
                    });
                });
                ui.vertical(|ui| {
                    ui.set_width(fmt_w);
                    field(ui, &p, "Format", None, |ui| {
                        combo(ui, &p, "format", d.format.display_name(), fmt_w, |ui| {
                            for f in Format::CREATABLE {
                                if ui
                                    .selectable_value(&mut d.format, *f, f.display_name())
                                    .clicked()
                                {
                                    // Sensible default encryption per format.
                                    d.encryption = if *f == Format::SevenZ {
                                        EncKind::SevenZAes
                                    } else {
                                        EncKind::ZipCrypto
                                    };
                                }
                            }
                        });
                    });
                });
            });
            field(ui, &p, "Save to", None, |ui| {
                browse_dir = path_input(ui, &p, &mut d.dest_dir, "Folder for the new archive");
            });
            ui.add_space(2.0);
            two_columns(
                ui,
                |ui| {
                    field(ui, &p, "Compression level", None, |ui| {
                        ui.set_min_height(super::FIELD_H);
                        super::slider(ui, &p, &mut d.level, 0..=9, 1.0, f32::INFINITY, 96.0, |n| {
                            format!("{} · {}", n as u8, level_name(n as u8))
                        });
                    });
                },
                |ui| {
                    field(ui, &p, "Split into volumes", None, |ui| {
                        let split_val = crate::settings::parse_size(&d.split).unwrap_or(0);
                        let current = if split_val == 0 {
                            "No split"
                        } else {
                            SPLIT_CHOICES
                                .iter()
                                .find(|(_, v)| *v == split_val)
                                .map(|(l, _)| *l)
                                .unwrap_or("Custom size")
                        };
                        ui.horizontal(|ui| {
                            let w = ui.available_width();
                            combo(ui, &p, "split", current, w * 0.58, |ui| {
                                for (label, size) in SPLIT_CHOICES {
                                    if ui.selectable_label(*size == split_val, *label).clicked() {
                                        d.split = if *size == 0 {
                                            String::new()
                                        } else {
                                            format!("{}MB", size / (1024 * 1024))
                                        };
                                    }
                                }
                            });
                            text_input(ui, &p, &mut d.split, f32::INFINITY, "e.g. 100MB");
                        });
                    });
                },
            );

            let can_encrypt = matches!(d.format, Format::Zip | Format::ZipX | Format::SevenZ);
            group(ui, &p, "Encryption", |ui| {
                ui.add_enabled_ui(can_encrypt, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let w = (ui.available_width() - 20.0) / 3.0;
                        ui.vertical(|ui| {
                            ui.set_width(w);
                            field(ui, &p, "Method", None, |ui| {
                                combo(ui, &p, "enc", d.encryption.label(), w, |ui| {
                                    for kind in [
                                        EncKind::None,
                                        EncKind::ZipCrypto,
                                        EncKind::Aes256,
                                        EncKind::Aes128,
                                    ] {
                                        if kind == EncKind::Aes128 && d.format == Format::SevenZ {
                                            continue;
                                        }
                                        ui.selectable_value(&mut d.encryption, kind, kind.label());
                                    }
                                });
                            });
                        });
                        let on = d.encryption != EncKind::None;
                        ui.add_enabled_ui(on, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(w);
                                field(ui, &p, "Password", None, |ui| {
                                    password_input(ui, &p, &mut d.password, &mut d.show_password, w, "");
                                });
                            });
                            ui.vertical(|ui| {
                                ui.set_width(w);
                                field(ui, &p, "Repeat password", None, |ui| {
                                    password_input(ui, &p, &mut d.password2, &mut d.show_password, w, "");
                                });
                            });
                        });
                    });
                    if d.format == Format::SevenZ {
                        super::check(ui, &mut d.encrypt_names, "Encrypt file names");
                    }
                });
                if !can_encrypt {
                    hint(ui, &p, "This format cannot be encrypted. Choose ZIP, ZIPX or 7z.");
                }
            });

            let label = if d.advanced { "Fewer options" } else { "More options" };
            if super::expand_button(ui, &p, label, d.advanced) {
                d.advanced = !d.advanced;
            }
            if d.advanced {
                card(ui, &p, |ui| {
                    two_columns(
                        ui,
                        |ui| {
                            super::check(ui, &mut d.test_after, "Test the archive afterwards");
                            super::check(ui, &mut d.store_symlinks, "Store symbolic links");
                        },
                        |ui| {
                            super::check(ui, &mut d.delete_src, "Delete the source files");
                            super::check(ui, &mut d.each_name, "One archive per file / folder");
                        },
                    );
                    ui.horizontal(|ui| {
                        let can_sfx = matches!(d.format, Format::Zip | Format::ZipX);
                        ui.add_enabled(
                            can_sfx,
                            egui::Checkbox::new(&mut d.sfx, "Create a self-extracting .exe"),
                        );
                        if can_sfx {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ghost_button(ui, &p, "SFX Settings…").clicked() {
                                    open_sfx = true;
                                }
                            });
                        }
                    });
                    field(ui, &p, "Comment", None, |ui| {
                        text_area(ui, &p, &mut d.comment, 2, "Optional text stored in the archive");
                    });
                });
            }

            dialog_footer_split(
                ui,
                &p,
                |ui| {
                    if ghost_button(ui, &p, "Add Files…").clicked() {
                        add_files = true;
                    }
                },
                |ui| {
                    if primary_action(ui, &p, "Create") {
                        start = true;
                    }
                    if ghost_button(ui, &p, "Cancel").clicked() {
                        keep = false;
                    }
                },
            );
        });

        if closed {
            keep = false;
        }
        if browse_dir {
            if let Some(dir) = rfd::FileDialog::new()
                .set_title("Target folder")
                .pick_folder()
            {
                d.dest_dir = dir.to_string_lossy().to_string();
            }
            keep = true;
        }
        if add_files {
            if let Some(files) = rfd::FileDialog::new()
                .set_title("Add Files to Archive")
                .pick_files()
            {
                d.inputs.extend(files);
                let (f, b) = self.measure(&d.inputs);
                d.total_files = f;
                d.total_bytes = b;
            }
            keep = true;
        }
        if open_sfx {
            self.dialogs.sfx = Some(SfxDlg {
                title: self.sfx_cfg.title.clone(),
                run: self.sfx_cfg.run.clone(),
                target: self.sfx_cfg.target.clone(),
                autoclose: self.sfx_cfg.autoclose,
                message: self.sfx_cfg.message.clone(),
            });
            keep = true;
        }

        if start {
            if let Some(err) = self.validate_create(&d) {
                self.toast(&err, true);
                self.dialogs.create = Some(d);
                return;
            }
            self.launch_create(&d);
        } else if keep {
            self.dialogs.create = Some(d);
        }
    }

    fn validate_create(&self, d: &CreateDlg) -> Option<String> {
        if d.name.trim().is_empty() {
            return Some("The filename is incorrect".into());
        }
        if d.name.contains(['\\', '/', '<', '>', ':', '"', '|', '?', '*']) {
            return Some("Cannot use the file name with ? : \\ / * < > | \"".into());
        }
        if d.inputs.is_empty() {
            return Some("There are no files to archive".into());
        }
        if d.encryption != EncKind::None {
            if d.password.is_empty() {
                return Some("Password is needed".into());
            }
            if d.password != d.password2 {
                return Some("Passwords do not match".into());
            }
        }
        if !d.split.trim().is_empty() && crate::settings::parse_size(&d.split).is_none() {
            return Some("Invalid split file size".into());
        }
        if d.format.is_single_stream() && d.inputs.len() > 1 && !d.each_name {
            return Some(
                "A .gz/.bz2/.xz/.zst archive can only hold one file. Enable \"Compress to each file/folder name\"."
                    .into(),
            );
        }
        None
    }

    fn launch_create(&mut self, d: &CreateDlg) {
        let split = crate::settings::parse_size(&d.split);
        let dir = PathBuf::from(&d.dest_dir);
        let base_plan = CreatePlan {
            target: PathBuf::new(),
            format: d.format,
            level: d.level,
            password: if d.encryption == EncKind::None {
                None
            } else {
                Some(d.password.clone())
            },
            encryption: d.encryption,
            encrypt_names: d.encrypt_names,
            split,
            comment: if d.comment.trim().is_empty() {
                None
            } else {
                Some(d.comment.clone())
            },
            threads: 0,
            store_symlinks: d.store_symlinks,
            sfx: d.sfx && matches!(d.format, Format::Zip | Format::ZipX),
            sfx_meta: self.sfx_cfg.clone(),
            test_after: d.test_after,
            delete_src: d.delete_src,
            force_zip64: self.settings.force_zip64,
            utf8_names: self.settings.use_utf8_names,
        };
        self.settings.last_format = d.format.extension().to_string();
        self.settings.compression_level = d.level;

        if d.each_name {
            let mut plans: Vec<(CreatePlan, Vec<crate::engine::InputFile>)> = Vec::new();
            let exclude = self.settings.excluded_patterns();
            for input in &d.inputs {
                let stem = input
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "archive".into());
                let mut plan = base_plan.clone();
                plan.target = dir.join(format!("{stem}{}", ext_with_dot(d.format)));
                match crate::engine::build_inputs(std::slice::from_ref(input), &exclude) {
                    Ok(files) if !files.is_empty() => plans.push((plan, files)),
                    Ok(_) => {}
                    Err(e) => {
                        self.toast(&e.to_string(), true);
                        return;
                    }
                }
            }
            if plans.is_empty() {
                self.toast("There are no files to archive", true);
                return;
            }
            self.job = Some(crate::jobs::spawn_create_each(plans));
            self.job_kind = crate::app::JobKind::Create;
            return;
        }

        let name = d.name.trim_end_matches(['.', ' ']).to_string();
        let mut plan = base_plan;
        plan.target = dir.join(format!("{name}{}", ext_with_dot(d.format)));
        if plan.target.exists() {
            // Replace the existing archive.
            let _ = std::fs::remove_file(&plan.target);
        }
        self.start_create(plan, d.inputs.clone());
    }

    // -------------------------------------------------------------------
    // Password
    // -------------------------------------------------------------------

    pub fn ui_password_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialogs.password.take() else {
            return;
        };
        let p = self.palette.clone();
        let mut keep = true;
        let mut ok = false;
        let ask_confirm = d.ask_confirm;
        let title = d.title.clone();
        let head = DialogHead::icon(Icon::Lock);
        let (closed, _) = dialog_with(ctx, "password", &title, head, &p, 440.0, |ui| {
            if !d.description.is_empty() {
                lead(ui, &p, &d.description);
                ui.add_space(2.0);
            }
            field(ui, &p, "Password", None, |ui| {
                let resp = password_input(ui, &p, &mut d.value, &mut d.show, f32::INFINITY, "Enter password");
                autofocus(ui, &resp);
            });
            if ask_confirm {
                field(ui, &p, "Confirm password", None, |ui| {
                    password_input(ui, &p, &mut d.confirm, &mut d.show, f32::INFINITY, "Type it again");
                });
            }
            if let Some(err) = &d.error {
                notice(ui, &p, Tone::Danger, err);
            }
            dialog_footer(ui, &p, |ui| {
                if primary_action(ui, &p, "OK") {
                    ok = true;
                }
                if ghost_button(ui, &p, "Cancel").clicked() {
                    keep = false;
                }
            });
        });
        if closed {
            keep = false;
        }
        if ok {
            if d.value.is_empty() {
                d.error = Some("Password is needed".into());
                self.dialogs.password = Some(d);
                return;
            }
            self.dialogs.password = Some(d.clone());
            self.apply_password(&d);
            // apply_password may close the dialog on success.
            return;
        }
        if keep {
            self.dialogs.password = Some(d);
        }
    }

    // -------------------------------------------------------------------
    // Duplicate files
    // -------------------------------------------------------------------

    pub fn ui_duplicate_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialogs.duplicate.take() else {
            return;
        };
        let p = self.palette.clone();
        let mut keep = true;
        let mut go = false;
        let head = DialogHead::icon(Icon::Info).tone(Tone::Warning);
        let (closed, _) = dialog_with(ctx, "dupe", "Files Already Exist", head, &p, 460.0, |ui| {
            lead(
                ui,
                &p,
                &format!(
                    "{} file(s) already exist in the destination folder. What should happen to them?",
                    d.conflicts
                ),
            );
            ui.add_space(2.0);
            for (policy, title, desc) in [
                (OverwritePolicy::Overwrite, "Overwrite", "Replace the existing files"),
                (OverwritePolicy::Skip, "Skip", "Keep the existing files untouched"),
                (
                    OverwritePolicy::Rename,
                    "Rename automatically",
                    "Keep both; the new files get a number",
                ),
            ] {
                if choice(ui, &p, d.policy == policy, title, Some(desc)).clicked() {
                    d.policy = policy;
                }
            }
            ui.add_space(2.0);
            super::check(ui, &mut d.apply_all, "Apply to all files");
            dialog_footer(ui, &p, |ui| {
                if primary_action(ui, &p, "Continue") {
                    go = true;
                }
                if ghost_button(ui, &p, "Cancel").clicked() {
                    keep = false;
                }
            });
        });
        if closed {
            keep = false;
        }
        if go {
            let mut plan = d.plan.clone();
            plan.overwrite = d.policy;
            self.begin_extract(plan, SubfolderMode::None);
        } else if keep {
            self.dialogs.duplicate = Some(d);
        }
    }

    // -------------------------------------------------------------------
    // Drop files
    // -------------------------------------------------------------------

    pub fn ui_drop_dialog(&mut self, ctx: &egui::Context) {
        let Some(d) = self.dialogs.drop.take() else {
            return;
        };
        let p = self.palette.clone();
        let mut keep = true;
        let mut ok = false;
        // The choice lives in egui memory so it survives between frames
        // (it used to be a local reset to "Open" every frame).
        let choice_id = egui::Id::new("sz_drop_choice");
        let mut pick: u8 = ctx.data(|m| m.get_temp(choice_id)).unwrap_or(0);
        let count = d.paths.len();
        let can_add = self.can_modify();
        if pick == 2 && !can_add {
            pick = 0;
        }
        let head = DialogHead::icon(Icon::Add);
        let (closed, _) = dialog_with(ctx, "drop", "Dropped Files", head, &p, 460.0, |ui| {
            lead(ui, &p, &format!("{count} item(s) dropped. What do you want to do?"));
            ui.add_space(2.0);
            if choice(ui, &p, pick == 0, "Open as archive", Some("Open the first dropped item")).clicked() {
                pick = 0;
            }
            if choice(ui, &p, pick == 1, "Create a new archive", Some("Compress the dropped items")).clicked() {
                pick = 1;
            }
            ui.add_enabled_ui(can_add, |ui| {
                let desc = if can_add {
                    "Add them to the archive that is open now"
                } else {
                    "Open a ZIP, 7z or TAR archive first"
                };
                if choice(ui, &p, pick == 2, "Add to the current archive", Some(desc)).clicked() {
                    pick = 2;
                }
            });
            dialog_footer(ui, &p, |ui| {
                if primary_action(ui, &p, "Continue") {
                    ok = true;
                }
                if ghost_button(ui, &p, "Cancel").clicked() {
                    keep = false;
                }
            });
        });
        ctx.data_mut(|m| m.insert_temp(choice_id, pick));
        if closed || !keep {
            ctx.data_mut(|m| m.remove::<u8>(choice_id));
            return;
        }
        if !ok {
            self.dialogs.drop = Some(d);
            return;
        }
        ctx.data_mut(|m| m.remove::<u8>(choice_id));
        match pick {
            0 => {
                if let Some(first) = d.paths.first() {
                    self.open_archive(first.clone());
                }
            }
            1 => self.open_create_dialog(d.paths.clone()),
            _ => self.add_files(d.paths.clone()),
        }
    }

    // -------------------------------------------------------------------
    // Rename
    // -------------------------------------------------------------------

    pub fn ui_rename_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialogs.rename.take() else {
            return;
        };
        let p = self.palette.clone();
        let mut keep = true;
        let mut ok = false;
        let from = d.from.clone();
        let head = DialogHead::icon(Icon::Edit).subtitle(&from);
        let (closed, _) = dialog_with(ctx, "rename", "Rename", head, &p, 440.0, |ui| {
            field(ui, &p, "New name", None, |ui| {
                let resp = text_input(ui, &p, &mut d.to, f32::INFINITY, "");
                autofocus(ui, &resp);
            });
            if let Some(err) = &d.error {
                notice(ui, &p, Tone::Danger, err);
            }
            dialog_footer(ui, &p, |ui| {
                if primary_action(ui, &p, "Rename") {
                    ok = true;
                }
                if ghost_button(ui, &p, "Cancel").clicked() {
                    keep = false;
                }
            });
        });
        if closed {
            keep = false;
        }
        if ok {
            if let Some(err) = self.perform_rename(d.from.clone(), d.to.clone()) {
                d.error = Some(err);
                self.dialogs.rename = Some(d);
            }
            return;
        }
        if keep {
            self.dialogs.rename = Some(d);
        }
    }

    // -------------------------------------------------------------------
    // Comment
    // -------------------------------------------------------------------

    pub fn ui_comment_dialog(&mut self, ctx: &egui::Context) {
        if !self.dialogs.comment {
            return;
        }
        let p = self.palette.clone();
        let mut keep = true;
        let mut save = false;
        let can = self.can_modify();
        let name = self.archive_file_name();
        let head = DialogHead::icon(Icon::Edit).subtitle(&name);
        let (closed, _) = dialog_with(ctx, "comment", "Archive Comment", head, &p, 560.0, |ui| {
            if !can {
                notice(ui, &p, Tone::Warning, "Only ZIP archives can store a comment.");
            }
            ui.add_enabled_ui(can, |ui| {
                text_area(ui, &p, &mut self.comment_text, 8, "No comment yet");
            });
            dialog_footer(ui, &p, |ui| {
                ui.add_enabled_ui(can, |ui| {
                    if primary_action(ui, &p, "Save") {
                        save = true;
                    }
                });
                if ghost_button(ui, &p, "Cancel").clicked() {
                    keep = false;
                }
            });
        });
        if closed || !keep {
            self.dialogs.comment = false;
        }
        if save {
            self.save_comment();
        }
    }

    fn archive_file_name(&self) -> String {
        self.archive
            .as_ref()
            .and_then(|i| i.path.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    }

    // -------------------------------------------------------------------
    // Find
    // -------------------------------------------------------------------

    pub fn ui_find_dialog(&mut self, ctx: &egui::Context) {
        if !self.dialogs.find {
            return;
        }
        let p = self.palette.clone();
        let mut keep = true;
        let mut extract = false;
        let mut reveal: Option<String> = None;
        let info = self.archive.clone();
        let total = info.as_ref().map(|i| i.entries.iter().filter(|e| !e.is_dir).count()).unwrap_or(0);
        let subtitle = format!("Search the {total} file name(s) in {}", self.archive_file_name());
        let head = DialogHead::icon(Icon::Search).subtitle(&subtitle);
        let mut matches: Vec<usize> = Vec::new();
        let (closed, _) = dialog_with(ctx, "find", "Find Files", head, &p, 600.0, |ui| {
            field(ui, &p, "File name contains", None, |ui| {
                ui.horizontal(|ui| {
                    let check_w = super::text_width(ui, "Match case", 13.5) + 34.0;
                    let w = ui.available_width() - check_w - 12.0;
                    let resp = text_input(ui, &p, &mut self.find.query, w, "e.g. report, .jpg, 2024");
                    autofocus(ui, &resp);
                    ui.add_space(4.0);
                    super::check(ui, &mut self.find.case_sensitive, "Match case");
                });
            });

            // Live results: recomputed every frame from the query.
            let query = self.find.query.trim().to_string();
            if let (Some(info), false) = (&info, query.is_empty()) {
                let q = if self.find.case_sensitive { query.clone() } else { query.to_lowercase() };
                matches = info
                    .entries
                    .iter()
                    .filter(|e| !e.is_dir)
                    .filter(|e| {
                        if self.find.case_sensitive {
                            e.name.contains(&q)
                        } else {
                            e.name.to_lowercase().contains(&q)
                        }
                    })
                    .map(|e| e.index)
                    .collect();
            }

            ui.add_space(2.0);
            let list_h = 260.0;
            egui::Frame::new()
                .fill(if p.dark { p.surface_sunken } else { p.surface_alt })
                .stroke(egui::Stroke::new(1.0_f32, p.border))
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::same(4))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if query.is_empty() || matches.is_empty() {
                        let (title, sub) = if info.is_none() {
                            ("No archive is open".to_string(), "Open an archive to search it.".to_string())
                        } else if query.is_empty() {
                            (
                                "Start typing to search".to_string(),
                                "Matching files appear here as you type.".to_string(),
                            )
                        } else {
                            (
                                format!("No files match \u{201c}{query}\u{201d}"),
                                if self.find.case_sensitive {
                                    "Check the spelling or turn off Match case.".to_string()
                                } else {
                                    "Check the spelling or try a shorter part of the name.".to_string()
                                },
                            )
                        };
                        find_empty_state(ui, &p, &title, &sub);
                        return;
                    }
                    let Some(info) = &info else { return };
                    egui::ScrollArea::vertical()
                        .max_height(list_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            for idx in matches.iter().take(500) {
                                let Some(e) = info.entries.iter().find(|e| e.index == *idx) else {
                                    continue;
                                };
                                if find_row(ui, &p, &e.name, e.size, self.selection.contains(&e.name)).clicked() {
                                    reveal = Some(e.name.clone());
                                }
                            }
                            if matches.len() > 500 {
                                ui.add_space(4.0);
                                hint(ui, &p, &format!("Showing the first 500 of {} matches.", matches.len()));
                            }
                        });
                });

            let n = matches.len();
            dialog_footer_split(
                ui,
                &p,
                |ui| {
                    let text = if query.is_empty() {
                        "Click a result to show it in the list".to_string()
                    } else {
                        format!("{n} of {total} file(s) match")
                    };
                    ui.label(RichText::new(text).size(12.0).color(p.text_faint));
                },
                |ui| {
                    ui.add_enabled_ui(n > 0, |ui| {
                        let label = if n > 0 { format!("Extract {n}…") } else { "Extract…".to_string() };
                        if primary_action(ui, &p, &label) {
                            extract = true;
                        }
                    });
                    if ghost_button(ui, &p, "Close").clicked() {
                        keep = false;
                    }
                },
            );
        });
        if let Some(name) = reveal {
            let parent = name.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default();
            self.navigate(parent);
            self.selection.clear();
            self.selection.insert(name);
        }
        if closed || !keep {
            self.dialogs.find = false;
            self.find.active = false;
            self.find.query.clear();
        }
        if extract {
            // Extract exactly the files that match.
            if let Some(info) = &info {
                self.selection = info
                    .entries
                    .iter()
                    .filter(|e| matches.contains(&e.index))
                    .map(|e| e.name.clone())
                    .collect();
            }
            self.dialogs.find = false;
            self.find.active = false;
            self.find.query.clear();
            self.open_extract_dialog(true);
        }
    }

    // -------------------------------------------------------------------
    // SFX settings
    // -------------------------------------------------------------------

    pub fn ui_sfx_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialogs.sfx.take() else {
            return;
        };
        let p = self.palette.clone();
        let mut keep = true;
        let mut save = false;
        let head = DialogHead::icon(Icon::Archive).subtitle("Used when you create a self-extracting .exe");
        let (closed, _) = dialog_with(ctx, "sfx", "Self-Extracting Archive", head, &p, 520.0, |ui| {
            field(ui, &p, "Window title", None, |ui| {
                text_input(ui, &p, &mut d.title, f32::INFINITY, "SuperZip SFX");
            });
            field(ui, &p, "Extract to", Some("Leave empty to let the user choose a folder."), |ui| {
                text_input(ui, &p, &mut d.target, f32::INFINITY, "e.g. %TEMP%\\MyApp");
            });
            field(ui, &p, "Run after extracting", None, |ui| {
                text_input(ui, &p, &mut d.run, f32::INFINITY, "e.g. setup.exe");
            });
            field(ui, &p, "Message", None, |ui| {
                text_area(ui, &p, &mut d.message, 3, "Shown before extraction starts");
            });
            super::check(ui, &mut d.autoclose, "Close the SFX window after extracting");
            dialog_footer(ui, &p, |ui| {
                if primary_action(ui, &p, "Save") {
                    save = true;
                }
                if ghost_button(ui, &p, "Cancel").clicked() {
                    keep = false;
                }
            });
        });
        if closed {
            keep = false;
        }
        if save {
            self.sfx_cfg = SfxMeta {
                title: d.title.clone(),
                run: d.run.clone(),
                target: d.target.clone(),
                autoclose: d.autoclose,
                message: d.message.clone(),
            };
            self.toast("SFX settings saved", false);
        } else if keep {
            self.dialogs.sfx = Some(d);
        }
    }

    // -------------------------------------------------------------------
    // About
    // -------------------------------------------------------------------

    pub fn ui_about_dialog(&mut self, ctx: &egui::Context) {
        if !self.dialogs.about {
            return;
        }
        let p = self.palette.clone();
        let mut keep = true;
        let mut copy = false;
        let mut open_cfg = false;
        let version_line = format!("{} {} ({})", crate::APP_NAME, crate::APP_VERSION, build_target());
        let (closed, _) = super::dialog(ctx, "about", "About", &p, 500.0, |ui| {
            // Identity
            ui.horizontal(|ui| {
                let tex = ui.ctx().data_mut(|d| {
                    d.get_temp::<egui::TextureHandle>(egui::Id::new("about_icon"))
                });
                let tex = tex.unwrap_or_else(|| {
                    let img = egui::ColorImage::from_rgba_unmultiplied([128, 128], &crate::theme::render_icon(128));
                    let t = ui.ctx().load_texture("about-icon", img, egui::TextureOptions::LINEAR);
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("about_icon"), t.clone()));
                    t
                });
                ui.add(egui::Image::new((tex.id(), Vec2::splat(64.0))));
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.add_space(6.0);
                    ui.label(RichText::new(crate::APP_NAME).size(21.0).strong().color(p.text));
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Version {}", crate::APP_VERSION))
                                .size(12.5)
                                .color(p.text_muted),
                        );
                        super::chip(ui, &p, &build_target());
                    });
                });
            });
            ui.add_space(2.0);
            lead(ui, &p, "A fast, native archive manager for Windows with a modern interface.");
            ui.add_space(2.0);
            card(ui, &p, |ui| {
                kv_row(ui, &p, "Opens", "ZIP, ZIPX, 7z, RAR, TAR, GZ, BZ2, XZ, ZST, LZH, CAB, ISO");
                kv_row(ui, &p, "Creates", "ZIP, ZIPX, 7z, TAR, TAR.GZ, TAR.BZ2, TAR.XZ, TAR.ZST");
                kv_row(ui, &p, "License", "GPL-3.0-or-later");
            });
            ui.add_space(2.0);
            super::section_label(ui, &p, "Highlights");
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                for f in [
                    "AES-256 & ZipCrypto",
                    "Split volumes",
                    "Self-extracting EXE",
                    "Edit archives in place",
                    "Password manager",
                    "Password recovery",
                    "ZIP repair",
                    "AMSI malware scan",
                    "Light & dark themes",
                ] {
                    super::chip(ui, &p, f);
                }
            });
            ui.add_space(2.0);
            hint(ui, &p, "Not supported: creating RAR archives, and opening ALZ, EGG or ZPAQ.");
            dialog_footer_split(
                ui,
                &p,
                |ui| {
                    if ghost_button(ui, &p, "Copy version info")
                        .on_hover_text(&version_line)
                        .clicked()
                    {
                        copy = true;
                    }
                    if ghost_button(ui, &p, "Settings folder")
                        .on_hover_text("Open the folder that holds settings and language files")
                        .clicked()
                    {
                        open_cfg = true;
                    }
                },
                |ui| {
                    if primary_action(ui, &p, "Close") {
                        keep = false;
                    }
                },
            );
        });
        if copy {
            ctx.copy_text(version_line);
            self.toast("Version info copied", false);
        }
        if open_cfg {
            let dir = crate::settings::Settings::config_dir();
            let _ = std::fs::create_dir_all(&dir);
            let _ = crate::app::open_in_explorer(&dir);
        }
        if closed || !keep {
            self.dialogs.about = false;
        }
    }
}

impl App {
    /// Help › Keyboard Shortcuts: built from `crate::shortcuts`, the same
    /// table the key handling uses.
    pub fn ui_shortcuts_dialog(&mut self, ctx: &egui::Context) {
        if !self.dialogs.shortcuts {
            return;
        }
        let p = self.palette.clone();
        let mut keep = true;
        let (closed, _) = super::dialog(ctx, "shortcuts", "Keyboard Shortcuts", &p, 560.0, |ui| {
            let row = |ui: &mut egui::Ui, keys: &str, what: &str| {
                ui.horizontal(|ui| {
                    ui.set_min_height(24.0);
                    ui.label(RichText::new(what).size(12.5).color(p.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        super::chip(ui, &p, keys);
                    });
                });
            };
            egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                super::section_label(ui, &p, "Anywhere");
                for s in crate::shortcuts::GLOBAL {
                    row(ui, s.keys, s.what);
                }
                ui.add_space(8.0);
                super::section_label(ui, &p, "File list");
                for (keys, what) in crate::shortcuts::LIST {
                    row(ui, keys, what);
                }
            });
            super::dialog_footer(ui, &p, |ui| {
                if primary_action(ui, &p, "Close") {
                    keep = false;
                }
            });
        });
        if closed || !keep {
            self.dialogs.shortcuts = false;
        }
    }
}

/// Compact empty state for the Find results box.
fn find_empty_state(ui: &mut egui::Ui, p: &crate::theme::Palette, title: &str, sub: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 116.0), egui::Sense::hover());
    let c = rect.center();
    let ring = egui::Rect::from_center_size(egui::pos2(c.x, c.y - 24.0), Vec2::splat(34.0));
    ui.painter().circle_filled(ring.center(), 17.0, super::anim::with_alpha(p.accent, if p.dark { 0.14 } else { 0.09 }));
    super::icons::paint(ui, ring.shrink(9.0), Icon::Search, p.accent, p.surface, 1.6);
    ui.painter().text(
        egui::pos2(c.x, c.y + 10.0),
        egui::Align2::CENTER_CENTER,
        super::ellipsize(ui, title, 13.5, rect.width() - 24.0),
        egui::FontId::proportional(13.5),
        p.text,
    );
    ui.painter().text(
        egui::pos2(c.x, c.y + 30.0),
        egui::Align2::CENTER_CENTER,
        sub,
        egui::FontId::proportional(12.0),
        p.text_faint,
    );
}

/// One Find result: type chip, file name, folder and size.
fn find_row(ui: &mut egui::Ui, p: &crate::theme::Palette, path: &str, size: u64, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), egui::Sense::click());
    let t = super::anim::hover_t(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let fill = if selected {
        p.selection
    } else {
        super::anim::with_alpha(p.hover, t)
    };
    ui.painter().rect_filled(rect, egui::CornerRadius::same(7), fill);
    let (folder, name) = match path.rsplit_once(['/', '\\']) {
        Some((f, n)) => (f, n),
        None => ("", path),
    };
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let chip = egui::Rect::from_center_size(egui::pos2(rect.min.x + 18.0, rect.center().y), Vec2::new(22.0, 16.0));
    super::paint_type_chip(ui, chip, &ext, false, p);
    let size_text = format_size(size);
    let size_w = super::text_width(ui, &size_text, 11.5) + 12.0;
    let x = rect.min.x + 38.0;
    let avail = rect.max.x - size_w - x - 8.0;
    let name_shown = super::ellipsize(ui, name, 13.0, avail * 0.65);
    let name_w = super::text_width(ui, &name_shown, 13.0);
    ui.painter().text(
        egui::pos2(x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        &name_shown,
        egui::FontId::proportional(13.0),
        p.text,
    );
    if !folder.is_empty() {
        ui.painter().text(
            egui::pos2(x + name_w + 8.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            super::ellipsize(ui, folder, 11.5, avail - name_w - 8.0),
            egui::FontId::proportional(11.5),
            p.text_faint,
        );
    }
    ui.painter().text(
        egui::pos2(rect.max.x - 10.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        size_text,
        egui::FontId::proportional(11.5),
        p.text_faint,
    );
    super::focus_ring(ui, &resp, rect);
    resp.on_hover_text(path)
}

impl App {
    /// Development helper behind `SUPERZIP_OPEN_DIALOG`: opens one dialog
    /// at startup so every dialog can be screenshotted without clicking.
    /// Names: extract, create, create-more, password, password-new, dupe,
    /// rename, rename-error, drop, confirm, confirm-close, settings[:tab], passman,
    /// passman-master, passman-edit, about, find, find:<query>, comment,
    /// sfx, recover, repair, progress.
    pub fn debug_open_dialog(&mut self, which: &str) {
        let (name, arg) = which.split_once(':').unwrap_or((which, ""));
        match name {
            "extract" => self.open_extract_dialog(false),
            "create" | "create-more" => {
                if self.dialogs.create.is_none() {
                    // Avoid the native picker in automated runs.
                    if let Some(parent) = self.archive.as_ref().and_then(|i| i.path.parent()) {
                        self.open_create_dialog(vec![parent.to_path_buf()]);
                    } else if let Ok(dir) = std::env::current_dir() {
                        self.open_create_dialog(vec![dir]);
                    }
                }
                if name == "create-more" {
                    if let Some(d) = self.dialogs.create.as_mut() {
                        d.advanced = true;
                    }
                }
            }
            "settings" => {
                self.dialogs.settings = true;
                self.settings_tab = arg.parse().unwrap_or(0);
            }
            "passman" | "passman-edit" => {
                self.open_passman();
                if let Some(d) = self.dialogs.passman.as_mut() {
                    if d.entries.is_empty() && name == "passman-edit" {
                        for (n, pw) in [("Work files", "hunter22"), ("", "s3cret-archive")] {
                            d.entries.push(crate::passman::PasswordEntry {
                                display: n.into(),
                                password: pw.into(),
                            });
                        }
                        d.edit_index = Some(0);
                        d.edit_password = "hunter22".into();
                        d.edit_display = "Work files".into();
                    }
                }
            }
            "passman-master" => {
                self.open_passman();
                if let Some(d) = self.dialogs.passman.as_mut() {
                    d.needs_master = true;
                    d.unlocked = false;
                    d.master_error = Some("Invalid master password".into());
                }
            }
            "about" => self.dialogs.about = true,
            "find" => {
                self.dialogs.find = true;
                self.find.active = true;
                self.find.query = arg.to_string();
            }
            "comment" => self.open_comment_dialog(),
            "sfx" => self.open_sfx_dialog(),
            "recover" => self.open_recover_dialog(),
            "repair" => self.open_repair_dialog(),
            "password" | "password-new" => {
                let new = name == "password-new";
                self.dialogs.password = Some(PasswordDlg {
                    title: if new { "Set Master Password" } else { "Enter Password" }.into(),
                    description: if new {
                        "Enter a master password for the password manager. At least 8 characters are recommended."
                    } else {
                        "This archive is encrypted. Enter the password to continue."
                    }
                    .into(),
                    value: String::new(),
                    confirm: String::new(),
                    show: false,
                    ask_confirm: new,
                    apply_all: false,
                    request: if new {
                        crate::app::PasswordRequest::MasterNew
                    } else {
                        crate::app::PasswordRequest::Extract
                    },
                    error: if arg.is_empty() { None } else { Some(arg.to_string()) },
                });
            }
            "dupe" => {
                self.dialogs.duplicate = Some(DuplicateDlg {
                    conflicts: 3,
                    policy: OverwritePolicy::Overwrite,
                    apply_all: true,
                    plan: ExtractPlan {
                        dest: std::env::temp_dir(),
                        all: true,
                        names: Default::default(),
                        overwrite: OverwritePolicy::Ask,
                        flat: false,
                        password: None,
                        delete_after: false,
                    },
                });
            }
            "rename" | "rename-error" => {
                self.dialogs.rename = Some(RenameDlg {
                    from: "docs/report-final.pdf".into(),
                    to: "report-final.pdf".into(),
                    error: (name == "rename-error")
                        .then(|| "A file with the same name already exists".into()),
                });
            }
            "drop" => {
                self.dialogs.drop = Some(DropDlg {
                    paths: vec![PathBuf::from("a.txt"), PathBuf::from("b.txt")],
                });
            }
            "confirm" => {
                self.confirm = Some(crate::app::Confirm {
                    title: "Delete Files".into(),
                    message: "Do you want to delete the 3 selected item(s) from the archive? This cannot be undone.".into(),
                    // Empty list: confirming in a test run deletes nothing.
                    action: crate::app::ConfirmAction::DeleteEntries(Vec::new()),
                });
            }
            "confirm-close" => {
                self.confirm = Some(crate::app::Confirm {
                    title: "Close Archive".into(),
                    message: "Do you want to close the current archive?".into(),
                    action: crate::app::ConfirmAction::CloseArchive,
                });
            }
            "progress" => {
                self.start_job(crate::app::JobKind::Repair, "Extracting", |job| {
                    job.set_totals(120, 480 * 1024 * 1024);
                    job.file_started("photos/2024/holiday/IMG_2041.jpg", 0);
                    for _ in 0..47 {
                        job.file_done();
                    }
                    job.add_bytes(205 * 1024 * 1024);
                    loop {
                        job.check()?;
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                });
            }
            _ => {}
        }
    }
}

fn level_name(level: u8) -> &'static str {
    match level {
        0 => "Store",
        1..=2 => "Fastest",
        3..=5 => "Normal",
        6..=8 => "High",
        _ => "Maximum",
    }
}

fn build_target() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

