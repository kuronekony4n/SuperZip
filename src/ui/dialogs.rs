//! Application dialogs (extract, create, password, duplicates, about, ...).

use std::path::PathBuf;

use eframe::egui::{self, RichText, Stroke, Vec2};

use super::{dialog, dialog_footer, ghost_button, primary_button, section_label};
use crate::app::{
    App, CreateDlg, DropDlg, DuplicateDlg, PasswordDlg, RenameDlg, SfxDlg,
};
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

        let (closed, _) = dialog(ctx, "extract", "Extract", &p, 580.0, |ui| {
            section_label(ui, &p, "Destination path");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut d.dest)
                        .desired_width(440.0)
                        .margin(egui::Margin::symmetric(8, 5)),
                );
                if ghost_button(ui, &p, "Browse…").clicked() {
                    browse = true;
                }
            });
            ui.add_space(10.0);
            section_label(ui, &p, "Extract");
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let total = info.as_ref().map(|i| i.entries.len()).unwrap_or(0);
                if ui.radio(!d.all, format!("Selected files ({})", d.count)).clicked() {
                    d.all = false;
                }
                if ui.radio(d.all, format!("All files ({total})")).clicked() {
                    d.all = true;
                    d.count = total;
                }
            });
            ui.add_space(8.0);
            let mut sub = d.subfolder == SubfolderMode::ArchiveName;
            if ui
                .checkbox(&mut sub, "Extract to \"Archive-Name\" folder under the selected folder")
                .changed()
            {
                d.subfolder = if sub {
                    SubfolderMode::ArchiveName
                } else {
                    SubfolderMode::None
                };
            }
            let mut flat = d.flat;
            if ui
                .checkbox(&mut flat, "Extract files without directory names")
                .changed()
            {
                d.flat = flat;
            }
            ui.add_space(4.0);
            ui.checkbox(&mut d.delete_after, "Delete the archive after extracting");
            ui.checkbox(&mut remember, "Remember these settings");
            ui.add_space(10.0);
            section_label(ui, &p, "Existing files");
            egui::ComboBox::from_id_salt("overwrite")
                .selected_text(d.overwrite.label())
                .width(240.0)
                .show_ui(ui, |ui| {
                    for policy in [
                        OverwritePolicy::Overwrite,
                        OverwritePolicy::Skip,
                        OverwritePolicy::Rename,
                        OverwritePolicy::Ask,
                    ] {
                        ui.selectable_value(&mut d.overwrite, policy, policy.label());
                    }
                });
            if has_encrypted {
                ui.add_space(10.0);
                section_label(ui, &p, "Password");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut d.password)
                            .password(!d.show_password)
                            .hint_text("Password")
                            .desired_width(260.0)
                            .margin(egui::Margin::symmetric(8, 5)),
                    );
                    ui.checkbox(&mut d.show_password, "Show");
                });
            }
            ui.add_space(10.0);
            let summary = format!(
                "{} item(s) · {}",
                if d.all {
                    info.as_ref().map(|i| i.entries.len()).unwrap_or(0)
                } else {
                    d.count
                },
                format_size(d.bytes)
            );
            ui.label(RichText::new(summary).size(11.0).color(p.text_faint));

            dialog_footer(ui, &p, |ui| {
                if primary_button(ui, &p, "Extract").clicked() {
                    start = true;
                }
                ui.add_space(8.0);
                if ghost_button(ui, &p, "Cancel").clicked() {
                    keep = false;
                }
            });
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

        let (closed, _) = dialog(ctx, "create", "New Archive", &p, 640.0, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    section_label(ui, &p, "File name");
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut d.name)
                                .desired_width(300.0)
                                .margin(egui::Margin::symmetric(8, 5)),
                        );
                        ui.label(
                            RichText::new(ext_with_dot(d.format))
                                .size(12.0)
                                .color(p.text_faint),
                        );
                    });
                });
                ui.add_space(16.0);
                ui.vertical(|ui| {
                    section_label(ui, &p, "Archive format");
                    ui.add_space(4.0);
                    egui::ComboBox::from_id_salt("format")
                        .selected_text(d.format.display_name())
                        .width(160.0)
                        .show_ui(ui, |ui| {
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
            ui.add_space(10.0);
            section_label(ui, &p, "Target folder");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut d.dest_dir)
                        .desired_width(460.0)
                        .margin(egui::Margin::symmetric(8, 5)),
                );
                if ghost_button(ui, &p, "Browse…").clicked() {
                    browse_dir = true;
                }
            });
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    section_label(ui, &p, "Compression level");
                    ui.add_space(2.0);
                    ui.add(
                        egui::Slider::new(&mut d.level, 0..=9)
                            .custom_formatter(|n, _| level_name(n as u8).to_string())
                            .show_value(true),
                    );
                });
                ui.add_space(20.0);
                ui.vertical(|ui| {
                    section_label(ui, &p, "Split to volumes");
                    ui.add_space(2.0);
                    let split_val = crate::settings::parse_size(&d.split).unwrap_or(0);
                    let current = if split_val == 0 {
                        "No split"
                    } else {
                        SPLIT_CHOICES
                            .iter()
                            .find(|(_, v)| *v == split_val)
                            .map(|(l, _)| *l)
                            .unwrap_or("Custom…")
                    };
                    egui::ComboBox::from_id_salt("split")
                        .selected_text(current)
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            for (label, size) in SPLIT_CHOICES {
                                if ui.selectable_label(false, *label).clicked() {
                                    d.split = if *size == 0 {
                                        String::new()
                                    } else {
                                        format!("{}MB", size / (1024 * 1024))
                                    };
                                }
                            }
                        });
                    ui.add(
                        egui::TextEdit::singleline(&mut d.split)
                            .hint_text("e.g. 100MB")
                            .desired_width(120.0)
                            .margin(egui::Margin::symmetric(8, 4)),
                    );
                });
            });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let can_encrypt = matches!(
                    d.format,
                    Format::Zip | Format::ZipX | Format::SevenZ
                );
                ui.vertical(|ui| {
                    section_label(ui, &p, "Encryption");
                    ui.add_space(2.0);
                    ui.add_enabled_ui(can_encrypt, |ui| {
                        egui::ComboBox::from_id_salt("enc")
                            .selected_text(d.encryption.label())
                            .width(200.0)
                            .show_ui(ui, |ui| {
                                for kind in [
                                    EncKind::None,
                                    EncKind::ZipCrypto,
                                    EncKind::Aes256,
                                    EncKind::Aes128,
                                ] {
                                    if kind == EncKind::Aes128
                                        && d.format == Format::SevenZ
                                    {
                                        continue;
                                    }
                                    ui.selectable_value(&mut d.encryption, kind, kind.label());
                                }
                            });
                    });
                });
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    section_label(ui, &p, "Password");
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.add_enabled(
                            d.encryption != EncKind::None,
                            egui::TextEdit::singleline(&mut d.password)
                                .password(!d.show_password)
                                .desired_width(170.0)
                                .margin(egui::Margin::symmetric(8, 5)),
                        );
                        ui.add_enabled(
                            d.encryption != EncKind::None,
                            egui::TextEdit::singleline(&mut d.password2)
                                .password(!d.show_password)
                                .hint_text("Repeat")
                                .desired_width(170.0)
                                .margin(egui::Margin::symmetric(8, 5)),
                        );
                        ui.checkbox(&mut d.show_password, "");
                    });
                    if d.format == Format::SevenZ {
                        ui.checkbox(&mut d.encrypt_names, "Encrypt file names");
                    }
                });
            });

            ui.add_space(10.0);
            let label = if d.advanced {
                "Fewer options"
            } else {
                "More options"
            };
            if super::expand_button(ui, &p, label, d.advanced) {
                d.advanced = !d.advanced;
            }
            if d.advanced {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut d.test_after, "Test the archive after compression");
                    ui.add_space(10.0);
                    ui.checkbox(&mut d.delete_src, "Delete files after archiving");
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut d.store_symlinks, "Store symbolic links");
                    ui.add_space(10.0);
                    let mut each = d.each_name;
                    if ui
                        .checkbox(&mut each, "Compress to each file/folder name")
                        .changed()
                    {
                        d.each_name = each;
                    }
                });
                ui.horizontal(|ui| {
                    let mut sfx = d.sfx;
                    let can_sfx = matches!(d.format, Format::Zip | Format::ZipX);
                    if ui
                        .add_enabled(
                            can_sfx,
                            egui::Checkbox::new(&mut sfx, "Create a self-extracting .exe"),
                        )
                        .changed()
                    {
                        d.sfx = sfx;
                    }
                    if can_sfx && ghost_button(ui, &p, "SFX Settings…").clicked() {
                        open_sfx = true;
                    }
                });
                ui.add_space(4.0);
                section_label(ui, &p, "Comment");
                ui.add(
                    egui::TextEdit::multiline(&mut d.comment)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .margin(egui::Margin::symmetric(8, 5)),
                );
            }

            ui.add_space(10.0);
            let (rect, _) = ui.allocate_exact_size(
                Vec2::new(ui.available_width(), 1.0),
                egui::Sense::hover(),
            );
            ui.painter().rect_filled(rect, 0, p.border);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{} file(s) · {}",
                        d.total_files,
                        format_size(d.total_bytes)
                    ))
                    .size(11.5)
                    .color(p.text_muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ghost_button(ui, &p, "Add Files…").clicked() {
                        add_files = true;
                    }
                });
            });

            dialog_footer(ui, &p, |ui| {
                if primary_button(ui, &p, "Start").clicked() {
                    start = true;
                }
                ui.add_space(8.0);
                if ghost_button(ui, &p, "Cancel").clicked() {
                    keep = false;
                }
            });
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
        let (closed, _) = dialog(ctx, "password", &d.title.clone(), &p, 440.0, |ui| {
            ui.label(RichText::new(&d.description).size(12.0).color(p.text_muted));
            ui.add_space(10.0);
            section_label(ui, &p, "Password");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut d.value)
                        .password(!d.show)
                        .desired_width(300.0)
                        .hint_text("Enter password")
                        .margin(egui::Margin::symmetric(8, 6)),
                );
                ui.checkbox(&mut d.show, "Show");
            });
            if ask_confirm {
                ui.add_space(6.0);
                section_label(ui, &p, "Confirm");
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::singleline(&mut d.confirm)
                        .password(!d.show)
                        .desired_width(300.0)
                        .margin(egui::Margin::symmetric(8, 6)),
                );
            }
            if let Some(err) = &d.error {
                ui.add_space(8.0);
                ui.label(RichText::new(err).size(11.5).color(p.danger));
            }
            dialog_footer(ui, &p, |ui| {
                if primary_button(ui, &p, "OK").clicked() {
                    ok = true;
                }
                ui.add_space(8.0);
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
        let (closed, _) = dialog(ctx, "dupe", "Duplicated Files", &p, 460.0, |ui| {
            ui.label(
                RichText::new(format!(
                    "{} file(s) already exist in the destination folder.",
                    d.conflicts
                ))
                .size(12.5)
                .color(p.text),
            );
            ui.add_space(10.0);
            section_label(ui, &p, "Choose the option below");
            ui.add_space(4.0);
            ui.radio_value(&mut d.policy, OverwritePolicy::Overwrite, "Overwrite");
            ui.radio_value(&mut d.policy, OverwritePolicy::Skip, "Skip");
            ui.radio_value(&mut d.policy, OverwritePolicy::Rename, "Rename automatically");
            ui.add_space(6.0);
            ui.checkbox(&mut d.apply_all, "Apply to all files");
            dialog_footer(ui, &p, |ui| {
                if primary_button(ui, &p, "Continue").clicked() {
                    go = true;
                }
                ui.add_space(8.0);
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
        let mut choice = 0u8;
        let count = d.paths.len();
        let (closed, _) = dialog(ctx, "drop", "Select Archive Option", &p, 440.0, |ui| {
            ui.label(
                RichText::new(format!("{count} item(s) dropped. Select the option below:"))
                    .size(12.0)
                    .color(p.text_muted),
            );
            ui.add_space(10.0);
            ui.radio_value(&mut choice, 0, "Open Archive");
            ui.radio_value(&mut choice, 1, "New Archive");
            let can_add = self.can_modify();
            ui.add_enabled_ui(can_add, |ui| {
                ui.radio_value(&mut choice, 2, "Add File(s) to Current Archive");
            });
            dialog_footer(ui, &p, |ui| {
                if primary_button(ui, &p, "OK").clicked() {
                    keep = false;
                }
            });
            let _ = keep;
        });
        if closed {
            return;
        }
        match choice {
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
        let (closed, _) = dialog(ctx, "rename", "Rename File", &p, 420.0, |ui| {
            ui.label(
                RichText::new(&d.from)
                    .size(11.5)
                    .color(p.text_faint),
            );
            ui.add_space(8.0);
            let resp = ui.add(
                egui::TextEdit::singleline(&mut d.to)
                    .desired_width(360.0)
                    .margin(egui::Margin::symmetric(8, 6)),
            );
            if !resp.has_focus() {
                resp.request_focus();
            }
            if let Some(err) = &d.error {
                ui.add_space(6.0);
                ui.label(RichText::new(err).size(11.5).color(p.danger));
            }
            dialog_footer(ui, &p, |ui| {
                if primary_button(ui, &p, "Rename").clicked() {
                    ok = true;
                }
                ui.add_space(8.0);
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
        let (closed, _) = dialog(ctx, "comment", "Archive Comment", &p, 560.0, |ui| {
            ui.label(
                RichText::new("Add or edit the comment stored in this archive.")
                    .size(11.5)
                    .color(p.text_muted),
            );
            ui.add_space(8.0);
            ui.add_enabled(
                can,
                egui::TextEdit::multiline(&mut self.comment_text)
                    .desired_rows(8)
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(8, 6)),
            );
            if !can {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Only ZIP archives can store a comment.")
                        .size(11.0)
                        .color(p.warning),
                );
            }
            dialog_footer(ui, &p, |ui| {
                if ui
                    .add_enabled(can, egui::Button::new("Save"))
                    .clicked()
                {
                    save = true;
                }
                ui.add_space(8.0);
                if ghost_button(ui, &p, "Close").clicked() {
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
        let (closed, _) = dialog(ctx, "find", "Find Files", &p, 600.0, |ui| {
            ui.horizontal(|ui| {
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.find.query)
                        .hint_text("Find what:")
                        .desired_width(380.0)
                        .margin(egui::Margin::symmetric(8, 6)),
                );
                if !resp.has_focus() {
                    resp.request_focus();
                }
                ui.checkbox(&mut self.find.case_sensitive, "Match case");
            });
            ui.add_space(6.0);
            let query = self.find.query.trim().to_string();
            let matches: Vec<usize> = if query.is_empty() {
                Vec::new()
            } else {
                match &self.archive {
                    Some(info) => {
                        let q = if self.find.case_sensitive {
                            query.clone()
                        } else {
                            query.to_lowercase()
                        };
                        info.entries
                            .iter()
                            .filter(|e| {
                                let hay = if self.find.case_sensitive {
                                    e.name.clone()
                                } else {
                                    e.name.to_lowercase()
                                };
                                hay.contains(&q)
                            })
                            .map(|e| e.index)
                            .collect()
                    }
                    None => Vec::new(),
                }
            };
            ui.label(
                RichText::new(format!("{} match(es)", matches.len()))
                    .size(11.0)
                    .color(p.text_faint),
            );
            ui.add_space(4.0);
            let mut reveal: Option<String> = None;
            egui::ScrollArea::vertical()
                .max_height(300.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let info = self.archive.clone();
                    let Some(info) = info else { return };
                    for idx in matches.iter().take(500) {
                        if let Some(e) = info.entries.iter().find(|e| e.index == *idx) {
                            let (rect, resp) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 22.0),
                                egui::Sense::click(),
                            );
                            if resp.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    egui::CornerRadius::same(5),
                                    p.hover,
                                );
                            }
                            ui.painter().text(
                                egui::Pos2::new(rect.min.x + 6.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                &e.name,
                                egui::FontId::proportional(11.5),
                                p.text,
                            );
                            ui.painter().text(
                                egui::Pos2::new(rect.max.x - 6.0, rect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                format_size(e.size),
                                egui::FontId::proportional(10.5),
                                p.text_faint,
                            );
                            if resp.clicked() {
                                reveal = Some(e.name.clone());
                            }
                        }
                    }
                });
            if let Some(name) = reveal {
                let parent = name.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default();
                self.navigate(parent);
                self.selection.clear();
                self.selection.insert(name);
            }
            dialog_footer(ui, &p, |ui| {
                if ui
                    .add_enabled(!self.selection.is_empty(), egui::Button::new("Extract"))
                    .clicked()
                {
                    extract = true;
                }
                ui.add_space(8.0);
                if ghost_button(ui, &p, "Close").clicked() {
                    keep = false;
                }
            });
        });
        if closed || !keep {
            self.dialogs.find = false;
            self.find.active = false;
            self.find.query.clear();
        }
        if extract {
            self.dialogs.find = false;
            self.find.active = false;
            let name = self.find.query.clone();
            let _ = name;
            self.open_extract_dialog(false);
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
        let (closed, _) = dialog(ctx, "sfx", "SFX (Self Extracting Archive) Settings", &p, 520.0, |ui| {
            section_label(ui, &p, "SFX Title");
            ui.add(
                egui::TextEdit::singleline(&mut d.title)
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(8, 5)),
            );
            ui.add_space(8.0);
            section_label(ui, &p, "Path to extract");
            ui.add(
                egui::TextEdit::singleline(&mut d.target)
                    .hint_text("Leave empty to ask the user")
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(8, 5)),
            );
            ui.add_space(8.0);
            section_label(ui, &p, "Run after extracting");
            ui.add(
                egui::TextEdit::singleline(&mut d.run)
                    .hint_text("e.g. setup.exe")
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(8, 5)),
            );
            ui.add_space(8.0);
            section_label(ui, &p, "SFX Message");
            ui.add(
                egui::TextEdit::multiline(&mut d.message)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(8, 5)),
            );
            ui.add_space(6.0);
            ui.checkbox(&mut d.autoclose, "Close the SFX window after extracting");
            dialog_footer(ui, &p, |ui| {
                if primary_button(ui, &p, "Save Settings").clicked() {
                    save = true;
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
        let (closed, _) = dialog(ctx, "about", "About SuperZip", &p, 520.0, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(Vec2::new(56.0, 56.0), egui::Sense::hover());
                ui.painter()
                    .rect_filled(rect, egui::CornerRadius::same(14), p.accent_soft);
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "SZ",
                    egui::FontId::proportional(20.0),
                    p.accent,
                );
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(crate::APP_NAME)
                            .size(19.0)
                            .strong()
                            .color(p.text),
                    );
                    ui.label(
                        RichText::new(format!("Version {} · {}", crate::APP_VERSION, build_target()))
                            .size(11.5)
                            .color(p.text_muted),
                    );
                });
            });
            ui.add_space(12.0);
            ui.label(
                RichText::new(
                    "A fast, native archive manager with a modern interface. \
                     Reads ZIP, ZIPX, 7z, RAR, TAR, GZ, BZ2, XZ, ZST, LZH, CAB and ISO; \
                     writes ZIP, ZIPX, 7z and the whole TAR family.",
                )
                .size(11.5)
                .color(p.text_muted),
            );
            ui.add_space(12.0);
            section_label(ui, &p, "Implemented features");
            ui.add_space(6.0);
            let features = [
                "ZIP / ZIPX / 7z creation",
                "AES-256 & ZipCrypto",
                "Split volumes",
                "Self-extracting EXE",
                "Archive editing",
                "Password manager",
                "Password recovery",
                "ZIP repair",
                "AMSI malware scan",
                "Dark & light themes",
            ];
            ui.horizontal_wrapped(|ui| {
                for f in features {
                    egui::Frame::new()
                        .fill(p.surface_alt)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(egui::CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.label(RichText::new(f).size(10.5).color(p.text_muted));
                        });
                }
            });
            ui.add_space(10.0);
            ui.label(
                RichText::new(
                    "RAR creation and ALZ/EGG/ZPAQ reading are not implemented; \
                     the proprietary formats are read through their public decoders where available.",
                )
                .size(10.5)
                .color(p.text_faint),
            );
            dialog_footer(ui, &p, |ui| {
                if primary_button(ui, &p, "Close").clicked() {
                    keep = false;
                }
            });
        });
        if closed || !keep {
            self.dialogs.about = false;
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

#[allow(dead_code)]
fn unused(_p: PasswordDlg, _d: DuplicateDlg, _d2: DropDlg, _r: RenameDlg, _c: CreateDlg) {}
