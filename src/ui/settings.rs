//! Settings dialog.

use eframe::egui::{self, RichText, Stroke, Ui, Vec2};

use super::{dialog, dialog_footer, ghost_button, hline, primary_button, section_label};
use crate::app::App;
use crate::settings::{
    Accent, Density, ListViewMode, OverwritePolicy, ThemeMode, ToolbarSize,
};

const TABS: &[&str] = &[
    "General",
    "Appearance",
    "Extraction",
    "Compression",
    "View",
    "Advanced",
    "Language",
];

impl App {
    pub fn ui_settings_dialog(&mut self, ctx: &egui::Context) {
        if !self.dialogs.settings {
            return;
        }
        let p = self.palette.clone();
        let mut keep = true;
        let mut changed = false;
        let mut reset = false;
        let mut tab = self.settings_tab.min(TABS.len() - 1);

        let (closed, _) = dialog(ctx, "settings", "Settings", &p, 760.0, |ui| {
            ui.horizontal(|ui| {
                // ---- left navigation ----
                ui.vertical(|ui| {
                    ui.set_width(148.0);
                    for (i, name) in TABS.iter().enumerate() {
                        let selected = i == tab;
                        let (rect, resp) = ui.allocate_exact_size(
                            Vec2::new(140.0, 30.0),
                            egui::Sense::click(),
                        );
                        if selected {
                            ui.painter().rect_filled(
                                rect,
                                egui::CornerRadius::same(7),
                                p.accent_soft,
                            );
                        } else if resp.hovered() {
                            ui.painter().rect_filled(
                                rect,
                                egui::CornerRadius::same(7),
                                p.hover,
                            );
                        }
                        ui.painter().text(
                            egui::Pos2::new(rect.min.x + 12.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            *name,
                            egui::FontId::proportional(12.5),
                            if selected { p.accent } else { p.text_muted },
                        );
                        if resp.clicked() {
                            tab = i;
                        }
                    }
                });
                ui.add_space(12.0);
                let (sep, _) =
                    ui.allocate_exact_size(Vec2::new(1.0, 420.0), egui::Sense::hover());
                ui.painter().rect_filled(sep, 0, p.border);
                ui.add_space(12.0);

                // ---- content ----
                ui.vertical(|ui| {
                    ui.set_width(548.0);
                    ui.set_height(420.0);
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let s = &mut self.settings;
                            match tab {
                                0 => general_tab(ui, &p, s, &mut changed),
                                1 => appearance_tab(ui, &p, s, &mut changed),
                                2 => extraction_tab(ui, &p, s, &mut changed),
                                3 => compression_tab(ui, &p, s, &mut changed),
                                4 => view_tab(ui, &p, s, &mut changed),
                                5 => advanced_tab(ui, &p, s, &mut changed),
                                _ => language_tab(ui, &p, s, &mut changed),
                            }
                        });
                });
            });
            dialog_footer(ui, &p, |ui| {
                if ghost_button(ui, &p, "Reset").clicked() {
                    reset = true;
                }
                ui.add_space(8.0);
                if primary_button(ui, &p, "Close").clicked() {
                    keep = false;
                }
            });
        });

        self.settings_tab = tab;
        if changed {
            self.apply_settings(ctx);
        }
        if reset {
            self.confirm = Some(crate::app::Confirm {
                title: "Reset Settings".into(),
                message: "Do you want to reset all settings to their defaults?".into(),
                action: crate::app::ConfirmAction::ResetSettings,
            });
        }
        if closed || !keep {
            self.dialogs.settings = false;
            self.settings.save();
        }
    }
}

fn heading(ui: &mut Ui, p: &crate::theme::Palette, text: &str) {
    ui.add_space(6.0);
    section_label(ui, p, text);
    ui.add_space(2.0);
}

fn note(ui: &mut Ui, p: &crate::theme::Palette, text: &str) {
    ui.label(RichText::new(text).size(10.5).color(p.text_faint));
}

fn general_tab(ui: &mut Ui, p: &crate::theme::Palette, s: &mut crate::settings::Settings, changed: &mut bool) {
    heading(ui, p, "Startup");
    *changed |= ui
        .checkbox(&mut s.show_start_screen, "Show the start screen when SuperZip starts")
        .changed();
    *changed |= ui
        .checkbox(&mut s.exit_with_esc, "ESC key to exit window")
        .changed();
    *changed |= ui
        .checkbox(&mut s.confirm_delete, "Ask before deleting files")
        .changed();
    *changed |= ui
        .checkbox(&mut s.remember_extract_settings, "Remember extraction settings")
        .changed();
    heading(ui, p, "Window");
    *changed |= ui
        .checkbox(&mut s.show_full_path_in_title, "Display the full path in the title bar")
        .changed();
    *changed |= ui
        .checkbox(&mut s.auto_expand_tree, "Expand the folder tree automatically")
        .changed();
    *changed |= ui
        .checkbox(&mut s.use_long_paths, "Handle long path names exceeding 260 characters")
        .changed();
    heading(ui, p, "Temporary files");
    *changed |= ui
        .checkbox(&mut s.use_temp_dir, "Use a custom temporary folder")
        .changed();
    if s.use_temp_dir {
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut s.temp_dir)
                    .desired_width(360.0)
                    .hint_text("C:\\Temp\\SuperZip"),
            );
            if ghost_button(ui, p, "Browse…").clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    s.temp_dir = dir.to_string_lossy().to_string();
                }
            }
        });
    }
    heading(ui, p, "Security");
    *changed |= ui
        .checkbox(&mut s.scan_before_extract, "Check malware before extraction (AMSI)")
        .changed();
    *changed |= ui
        .checkbox(
            &mut s.ask_before_open_executable,
            "Ask before running an executable from an archive",
        )
        .changed();
    note(
        ui,
        p,
        "AMSI is only available on Windows 10 and 11 with an installed antimalware engine.",
    );
}

fn appearance_tab(ui: &mut Ui, p: &crate::theme::Palette, s: &mut crate::settings::Settings, changed: &mut bool) {
    heading(ui, p, "Theme");
    ui.horizontal(|ui| {
        for mode in [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark] {
            let selected = s.theme_mode == mode;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(96.0, 62.0), egui::Sense::click());
            let fill = if selected { p.accent_soft } else { p.surface_alt };
            ui.painter()
                .rect_filled(rect, egui::CornerRadius::same(8), fill);
            ui.painter().rect_stroke(
                rect,
                egui::CornerRadius::same(8),
                Stroke::new(if selected { 1.5 } else { 1.0_f32 }, if selected { p.accent } else { p.border }),
                egui::StrokeKind::Inside,
            );
            // Mini preview
            let preview = egui::Rect::from_min_size(
                egui::Pos2::new(rect.min.x + 12.0, rect.min.y + 10.0),
                Vec2::new(72.0, 26.0),
            );
            let (bg, fg) = match mode {
                ThemeMode::Light => (
                    egui::Color32::from_rgb(246, 247, 249),
                    egui::Color32::from_rgb(30, 34, 41),
                ),
                ThemeMode::Dark => (
                    egui::Color32::from_rgb(23, 26, 32),
                    egui::Color32::from_rgb(230, 232, 236),
                ),
                ThemeMode::System => {
                    let half = preview.width() / 2.0;
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(
                            preview.min,
                            Vec2::new(half, preview.height()),
                        ),
                        egui::CornerRadius::same(4),
                        egui::Color32::from_rgb(246, 247, 249),
                    );
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(
                            egui::Pos2::new(preview.min.x + half, preview.min.y),
                            Vec2::new(half, preview.height()),
                        ),
                        egui::CornerRadius::same(4),
                        egui::Color32::from_rgb(23, 26, 32),
                    );
                    (egui::Color32::TRANSPARENT, p.text)
                }
            };
            if mode != ThemeMode::System {
                ui.painter()
                    .rect_filled(preview, egui::CornerRadius::same(4), bg);
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(
                        egui::Pos2::new(preview.min.x + 6.0, preview.min.y + 8.0),
                        Vec2::new(40.0, 3.0),
                    ),
                    egui::CornerRadius::same(2),
                    fg,
                );
            }
            ui.painter().text(
                egui::Pos2::new(rect.center().x, rect.max.y - 12.0),
                egui::Align2::CENTER_CENTER,
                mode.label(),
                egui::FontId::proportional(11.0),
                if selected { p.accent } else { p.text_muted },
            );
            if resp.clicked() {
                s.theme_mode = mode;
                *changed = true;
            }
        }
    });
    ui.add_space(10.0);
    heading(ui, p, "Accent colour");
    ui.horizontal(|ui| {
        for accent in Accent::ALL {
            let selected = s.accent == *accent;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(28.0, 28.0), egui::Sense::click());
            let rgb = if s.theme_mode == ThemeMode::Dark {
                accent.dark_rgb()
            } else {
                accent.light_rgb()
            };
            ui.painter().rect_filled(
                rect,
                egui::CornerRadius::same(8),
                egui::Color32::from_rgb(rgb.0, rgb.1, rgb.2),
            );
            if selected {
                ui.painter().rect_stroke(
                    rect.expand(2.0),
                    egui::CornerRadius::same(10),
                    Stroke::new(2.0_f32, p.text),
                    egui::StrokeKind::Outside,
                );
            }
            if resp.on_hover_text(accent.label()).clicked() {
                s.accent = *accent;
                *changed = true;
            }
        }
    });
    ui.add_space(10.0);
    heading(ui, p, "Text and density");
    ui.horizontal(|ui| {
        ui.label("Font scale");
        if ui
            .add(egui::Slider::new(&mut s.font_scale, 0.85..=1.35).step_by(0.05))
            .changed()
        {
            *changed = true;
        }
    });
    ui.horizontal(|ui| {
        ui.label("Row density");
        for d in [Density::Comfortable, Density::Compact] {
            if ui.radio(s.density == d, d.label()).clicked() {
                s.density = d;
                *changed = true;
            }
        }
    });
    *changed |= ui
        .checkbox(&mut s.use_system_font, "Use the system UI font")
        .changed();
    note(ui, p, "Changes to the font apply the next time SuperZip starts.");
}

fn extraction_tab(ui: &mut Ui, p: &crate::theme::Palette, s: &mut crate::settings::Settings, changed: &mut bool) {
    heading(ui, p, "Behaviour");
    *changed |= ui
        .checkbox(&mut s.smart_single_root, "\"Extract Here (Smart)\" creates a folder when there is no single root")
        .changed();
    *changed |= ui
        .checkbox(&mut s.open_folder_after_extract, "Open the folder after extracting")
        .changed();
    *changed |= ui
        .checkbox(
            &mut s.close_progress_after_done,
            "Close the progress window automatically",
        )
        .changed();
    *changed |= ui
        .checkbox(&mut s.parallel_extract, "Use parallel extraction if possible")
        .changed();
    *changed |= ui
        .checkbox(&mut s.tgz_as_solid, "Open TGZ / TBZ files as one archive")
        .changed();
    *changed |= ui
        .checkbox(
            &mut s.delete_to_recycle,
            "Move files to the Recycle Bin when deleting",
        )
        .changed();
    heading(ui, p, "Default code page");
    egui::ComboBox::from_id_salt("cp")
        .selected_text(
            crate::engine::text::CODEPAGES
                .iter()
                .find(|(c, _)| *c == s.default_codepage)
                .map(|(_, l)| *l)
                .unwrap_or("Auto-detect"),
        )
        .width(280.0)
        .show_ui(ui, |ui| {
            for (code, label) in crate::engine::text::CODEPAGES {
                if ui
                    .selectable_value(&mut s.default_codepage, code.to_string(), *label)
                    .clicked()
                {
                    *changed = true;
                }
            }
        });
    *changed |= ui
        .checkbox(
            &mut s.auto_detect_codepage,
            "Detect the code page automatically",
        )
        .changed();
    heading(ui, p, "Existing files");
    egui::ComboBox::from_id_salt("ow2")
        .selected_text(s.last_overwrite.label())
        .width(220.0)
        .show_ui(ui, |ui| {
            for policy in [
                OverwritePolicy::Ask,
                OverwritePolicy::Overwrite,
                OverwritePolicy::Skip,
                OverwritePolicy::Rename,
            ] {
                if ui
                    .selectable_value(&mut s.last_overwrite, policy, policy.label())
                    .clicked()
                {
                    *changed = true;
                }
            }
        });
}

fn compression_tab(ui: &mut Ui, p: &crate::theme::Palette, s: &mut crate::settings::Settings, changed: &mut bool) {
    heading(ui, p, "Defaults");
    ui.horizontal(|ui| {
        ui.label("Compression level");
        if ui
            .add(egui::Slider::new(&mut s.compression_level, 0..=9))
            .changed()
        {
            *changed = true;
        }
    });
    *changed |= ui
        .checkbox(&mut s.test_after_compress, "Test the archive after compression")
        .changed();
    *changed |= ui
        .checkbox(&mut s.delete_src_after_compress, "Delete the source files after archiving")
        .changed();
    heading(ui, p, "ZIP options");
    *changed |= ui
        .checkbox(&mut s.use_utf8_names, "Use Unicode file names in ZIP files (UTF-8)")
        .changed();
    *changed |= ui
        .checkbox(
            &mut s.force_zip64,
            "Always use the ZIP64 format (not recommended)",
        )
        .changed();
    heading(ui, p, "Exclusions");
    *changed |= ui
        .checkbox(&mut s.exclude_junk, "Exclude junk files such as Thumbs.db")
        .changed();
    if s.exclude_junk {
        ui.add(
            egui::TextEdit::singleline(&mut s.exclude_filter)
                .hint_text("Thumbs.db;.DS_Store;*.tmp")
                .desired_width(420.0),
        );
        note(ui, p, "Separate patterns with ';'. Wildcards * and ? are supported.");
    }
}

fn view_tab(ui: &mut Ui, p: &crate::theme::Palette, s: &mut crate::settings::Settings, changed: &mut bool) {
    heading(ui, p, "File list");
    ui.horizontal(|ui| {
        for view in [
            ListViewMode::Details,
            ListViewMode::List,
            ListViewMode::Icons,
            ListViewMode::LargeIcons,
        ] {
            if ui.radio(s.list_view == view, view.label()).clicked() {
                s.list_view = view;
                *changed = true;
            }
        }
    });
    *changed |= ui.checkbox(&mut s.show_grid, "Show gridlines in details view").changed();
    *changed |= ui.checkbox(&mut s.full_row_select, "Full row select").changed();
    *changed |= ui
        .checkbox(&mut s.single_click_open, "Single-click to open an item")
        .changed();
    *changed |= ui
        .checkbox(&mut s.show_dotdot, "Show [..] folder in archive")
        .changed();
    *changed |= ui
        .checkbox(&mut s.show_folder_size, "Show folder compressed / original size")
        .changed();
    heading(ui, p, "Columns");
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            *changed |= ui.checkbox(&mut s.columns.compressed, "Compressed size").changed();
            *changed |= ui.checkbox(&mut s.columns.original, "Original size").changed();
            *changed |= ui.checkbox(&mut s.columns.kind, "File type").changed();
            *changed |= ui.checkbox(&mut s.columns.modified, "Date modified").changed();
            *changed |= ui.checkbox(&mut s.columns.method, "Compression method").changed();
        });
        ui.add_space(24.0);
        ui.vertical(|ui| {
            *changed |= ui.checkbox(&mut s.columns.encryption, "Encryption method").changed();
            *changed |= ui.checkbox(&mut s.columns.crc, "CRC").changed();
            *changed |= ui.checkbox(&mut s.columns.attributes, "File attributes").changed();
            *changed |= ui.checkbox(&mut s.columns.comment, "File comment").changed();
            *changed |= ui.checkbox(&mut s.columns.folder_path, "Path").changed();
        });
    });
    heading(ui, p, "Panels");
    *changed |= ui.checkbox(&mut s.show_tree, "Folder tree").changed();
    *changed |= ui.checkbox(&mut s.show_preview, "Image preview").changed();
    *changed |= ui.checkbox(&mut s.show_comment, "Archive comment").changed();
    *changed |= ui.checkbox(&mut s.show_status_bar, "Status bar").changed();
    ui.horizontal(|ui| {
        ui.label("Toolbar");
        for size in [ToolbarSize::Large, ToolbarSize::Small, ToolbarSize::Hidden] {
            if ui.radio(s.show_toolbar == size, size.label()).clicked() {
                s.show_toolbar = size;
                *changed = true;
            }
        }
    });
    hline(ui, p);
    heading(ui, p, "Preview");
    *changed |= ui
        .checkbox(&mut s.localize_filenames, "Localise file type names")
        .changed();
}

fn advanced_tab(ui: &mut Ui, p: &crate::theme::Palette, s: &mut crate::settings::Settings, changed: &mut bool) {
    heading(ui, p, "Aliases");
    note(
        ui,
        p,
        "Additional single file compressors are recognised by their magic bytes.",
    );
    heading(ui, p, "Interface");
    *changed |= ui
        .checkbox(&mut s.minimize_to_tray, "Minimize to the system tray")
        .changed();
    *changed |= ui
        .checkbox(&mut s.low_priority, "Run compressions with low priority")
        .changed();
    heading(ui, p, "Performance");
    *changed |= ui
        .checkbox(&mut s.preallocate, "Pre-allocate disk space for output files")
        .changed();
    heading(ui, p, "Storage");
    ui.horizontal(|ui| {
        ui.label("Recent files");
        if ui
            .add(egui::Slider::new(&mut s.recent_limit, 0..=30))
            .changed()
        {
            *changed = true;
        }
    });
    if ui.button("Clear the recent files list").clicked() {
        s.recent.clear();
        *changed = true;
    }
    ui.add_space(8.0);
    ui.label(
        RichText::new(format!(
            "Configuration folder: {}",
            crate::settings::Settings::config_dir().display()
        ))
        .size(10.5)
        .color(p.text_faint),
    );
    ui.horizontal(|ui| {
        if ghost_button(ui, p, "Open").clicked() {
            let dir = crate::settings::Settings::config_dir();
            let _ = std::fs::create_dir_all(&dir);
            let _ = crate::app::open_in_explorer(&dir);
        }
        if ghost_button(ui, p, "Save now").clicked() {
            s.save();
        }
    });
}

fn language_tab(ui: &mut Ui, p: &crate::theme::Palette, s: &mut crate::settings::Settings, changed: &mut bool) {
    heading(ui, p, "Language");
    let langs = crate::i18n::available();
    for lang in &langs {
        if ui.radio(s.language == *lang, lang).clicked() {
            s.language = lang.clone();
            *changed = true;
        }
    }
    ui.add_space(8.0);
    note(
        ui,
        p,
        "Translation files use the Bandizip .lang format and live in the langs folder inside the configuration directory.",
    );
    if ghost_button(ui, p, "Open the langs folder").clicked() {
        let dir = crate::settings::Settings::config_dir().join("langs");
        let _ = std::fs::create_dir_all(&dir);
        let _ = crate::app::open_in_explorer(&dir);
    }
    ui.add_space(6.0);
    note(ui, p, "Restart SuperZip to apply a new language.");
}
