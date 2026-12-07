//! Settings dialog.

use eframe::egui::{self, RichText, Stroke, Ui, Vec2};

use super::icons::Icon;
use super::{
    anim, combo, dialog_footer_split, dialog_with, ghost_button, group, hint, primary_action,
    segmented, text_input, DialogHead,
};
use crate::app::App;
use crate::settings::{
    Accent, Density, ListViewMode, OverwritePolicy, Settings, ThemeMode, ToolbarSize,
};
use crate::theme::Palette;
use crate::{tk, tr, trf};

const TABS: &[(&str, Icon)] = &[
    (tk!("General"), Icon::Gear),
    (tk!("Appearance"), Icon::Sun),
    (tk!("Extraction"), Icon::Extract),
    (tk!("Compression"), Icon::Archive),
    (tk!("View"), Icon::Rows),
    (tk!("Advanced"), Icon::Info),
    (tk!("Language"), Icon::Documents),
];

/// Preferred height of the scrolling content area; fixed so switching tabs
/// never makes the dialog jump. Shrinks to fit small windows (header,
/// footer and margins take about 200 px), so the dialog never needs a
/// second, outer scroll bar.
fn content_height(ctx: &egui::Context) -> f32 {
    (ctx.content_rect().height() - 250.0).clamp(140.0, 430.0)
}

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
        let content_h = content_height(ctx);

        let head = DialogHead::icon(Icon::Gear).subtitle(tr!("Changes apply immediately"));
        let (closed, _) = dialog_with(ctx, "settings", tr!("Settings"), head, &p, 780.0, |ui| {
            ui.horizontal_top(|ui| {
                // ---- navigation (on the reading-start side) ----
                ui.allocate_ui_with_layout(Vec2::new(168.0, content_h), crate::ui::top_down_start(), |ui| {
                    ui.set_width(168.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (i, (name, icon)) in TABS.iter().enumerate() {
                        if nav_item(ui, &p, crate::i18n::t(name), *icon, i == tab).clicked() {
                            tab = i;
                        }
                    }
                });
                ui.add_space(4.0);
                let (sep, _) = ui.allocate_exact_size(Vec2::new(1.0, content_h), egui::Sense::hover());
                ui.painter().rect_filled(sep, 0, p.border);
                ui.add_space(8.0);

                // ---- content ----
                ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), content_h), crate::ui::top_down_start(), |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_height(content_h);
                    egui::ScrollArea::vertical()
                        .id_salt(("settings_tab", tab))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.add_space(2.0);
                            ui.label(RichText::new(crate::i18n::t(TABS[tab].0)).size(17.0).strong().color(p.text));
                            ui.add_space(2.0);
                            ui.spacing_mut().item_spacing.y = 8.0;
                            // Leave room for the scroll bar.
                            ui.set_width((ui.available_width() - 14.0).max(0.0));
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
                            ui.add_space(6.0);
                        });
                });
            });
            dialog_footer_split(
                ui,
                &p,
                |ui| {
                    if ghost_button(ui, &p, tr!("Reset to defaults…")).clicked() {
                        reset = true;
                    }
                },
                |ui| {
                    if primary_action(ui, &p, tr!("Done")) {
                        keep = false;
                    }
                },
            );
        });

        self.settings_tab = tab;
        if changed {
            self.apply_settings(ctx);
        }
        if reset {
            self.confirm = Some(crate::app::Confirm {
                title: tr!("Reset Settings").into(),
                message: tr!("Do you want to reset all settings to their defaults?").into(),
                action: crate::app::ConfirmAction::ResetSettings,
            });
        }
        if closed || !keep {
            self.dialogs.settings = false;
            self.settings.save();
        }
    }
}

/// Sidebar entry: icon + label, animated hover, accent bar when selected.
fn nav_item(ui: &mut Ui, p: &Palette, name: &str, icon: Icon, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, name));
    let h = anim::hover_t(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let s = anim::hover_t(ui.ctx(), resp.id.with("sel"), selected);
    let fill = anim::lerp_color(anim::with_alpha(p.hover, h), p.accent_soft, s);
    ui.painter().rect_filled(rect, egui::CornerRadius::same(8), fill);
    if s > 0.0 {
        let bar = egui::Rect::from_min_size(
            egui::pos2(rect.min.x + 1.0, rect.center().y - 8.0 * s),
            Vec2::new(3.0, 16.0 * s),
        );
        ui.painter().rect_filled(bar, egui::CornerRadius::same(2), p.accent);
    }
    let fg = anim::lerp_color(anim::lerp_color(p.text_muted, p.text, h), p.accent, s);
    let ir = egui::Rect::from_center_size(egui::pos2(rect.min.x + 22.0, rect.center().y), Vec2::splat(16.0));
    super::icons::paint(ui, ir, icon, fg, p.surface, 1.4);
    ui.painter().text(
        egui::pos2(rect.min.x + 40.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        name,
        egui::FontId::proportional(13.0),
        fg,
    );
    super::focus_ring(ui, &resp, rect);
    resp
}

/// One labelled setting: label on the left, the control right-aligned.
fn row(ui: &mut Ui, p: &Palette, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);
        ui.label(RichText::new(label).size(13.0).color(p.text));
        ui.with_layout(crate::ui::end_to_start(egui::Align::Center), add);
    });
}

fn general_tab(ui: &mut Ui, p: &Palette, s: &mut Settings, changed: &mut bool) {
    group(ui, p, tr!("Startup"), |ui| {
        *changed |= super::check(ui, &mut s.show_start_screen, tr!("Show the start screen when SuperZip starts"))
            .changed();
        *changed |= super::check(ui, &mut s.exit_with_esc, tr!("Esc closes the window")).changed();
        *changed |= super::check(ui, &mut s.confirm_delete, tr!("Ask before deleting files")).changed();
        *changed |= super::check(ui, &mut s.remember_extract_settings, tr!("Remember extraction settings"))
            .changed();
    });
    group(ui, p, tr!("Window"), |ui| {
        *changed |= super::check(ui, &mut s.show_full_path_in_title, tr!("Show the full path in the title bar"))
            .changed();
        *changed |= super::check(ui, &mut s.auto_expand_tree, tr!("Expand the folder tree automatically"))
            .changed();
        *changed |= super::check(ui, &mut s.use_long_paths, tr!("Handle paths longer than 260 characters"))
            .changed();
    });
    group(ui, p, tr!("Temporary files"), |ui| {
        *changed |= super::check(ui, &mut s.use_temp_dir, tr!("Use a custom temporary folder"))
            .changed();
        if s.use_temp_dir && super::path_input(ui, p, &mut s.temp_dir, "C:\\Temp\\SuperZip") {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                s.temp_dir = dir.to_string_lossy().to_string();
                *changed = true;
            }
        }
    });
    group(ui, p, tr!("Security"), |ui| {
        *changed |= super::check(ui, &mut s.scan_before_extract, tr!("Scan for malware before extracting (AMSI)"))
            .changed();
        *changed |= super::check(ui, 
                &mut s.ask_before_open_executable,
                tr!("Ask before running a program from an archive"),
            )
            .changed();
        hint(ui, p, tr!("AMSI needs Windows 10 or 11 with an antivirus engine installed."));
    });
}

fn appearance_tab(ui: &mut Ui, p: &Palette, s: &mut Settings, changed: &mut bool) {
    group(ui, p, tr!("Theme"), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            for mode in [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark] {
                if theme_tile(ui, p, mode, s.theme_mode == mode).clicked() && s.theme_mode != mode {
                    s.theme_mode = mode;
                    *changed = true;
                }
            }
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("Accent colour")).size(13.0).color(p.text));
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.x = 8.0;
            for accent in Accent::ALL {
                let selected = s.accent == *accent;
                let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::click());
                let rgb = if p.dark { accent.dark_rgb() } else { accent.light_rgb() };
                let col = egui::Color32::from_rgb(rgb.0, rgb.1, rgb.2);
                let h = anim::hover_t(ui.ctx(), resp.id.with("hov"), resp.hovered());
                ui.painter().circle_filled(rect.center(), 10.0 + h, col);
                if selected {
                    ui.painter().circle_stroke(rect.center(), 12.5, Stroke::new(2.0_f32, p.text));
                    ui.painter().circle_filled(rect.center(), 3.0, super::readable_on(col));
                }
                super::focus_ring(ui, &resp, rect);
                if resp.on_hover_text(crate::i18n::t(accent.label())).clicked() {
                    s.accent = *accent;
                    *changed = true;
                }
            }
        });
    });
    group(ui, p, tr!("Text and density"), |ui| {
        row(ui, p, tr!("Font size"), |ui| {
            *changed |= super::slider(ui, p, &mut s.font_scale, 0.85..=1.35, 0.05, 260.0, 44.0, |v| {
                format!("{:.0}%", v * 100.0)
            });
        });
        row(ui, p, tr!("Row density"), |ui| {
            *changed |= segmented(
                ui,
                p,
                &mut s.density,
                &[(Density::Comfortable, crate::i18n::t(Density::Comfortable.label())), (Density::Compact, crate::i18n::t(Density::Compact.label()))],
            );
        });
        *changed |= super::check(ui, &mut s.use_system_font, tr!("Use the system UI font")).changed();
        hint(ui, p, tr!("Font changes apply the next time SuperZip starts."));
    });
    group(ui, p, tr!("Motion"), |ui| {
        row(ui, p, tr!("Animations"), |ui| {
            let opts: Vec<(crate::settings::Motion, &str)> =
                crate::settings::Motion::ALL.iter().map(|m| (*m, crate::i18n::t(m.label()))).collect();
            *changed |= segmented(ui, p, &mut s.motion, &opts);
        });
        hint(ui, p, tr!("Reduced keeps fades but removes movement. Off makes every change instant."));
    });
}

/// Theme picker tile with a miniature window preview.
fn theme_tile(ui: &mut Ui, p: &Palette, mode: ThemeMode, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(120.0, 84.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, selected, crate::i18n::t(mode.label())));
    let h = anim::hover_t(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let s = anim::hover_t(ui.ctx(), resp.id.with("sel"), selected);
    let r = egui::CornerRadius::same(10);
    ui.painter().rect_filled(rect, r, anim::lerp_color(p.surface, p.accent_glow, s));
    ui.painter().rect_stroke(
        rect,
        r,
        Stroke::new(1.0 + s, anim::lerp_color(anim::lerp_color(p.border, p.border_strong, h), p.accent, s)),
        egui::StrokeKind::Inside,
    );
    let preview = egui::Rect::from_min_size(rect.min + Vec2::new(12.0, 10.0), Vec2::new(rect.width() - 24.0, 44.0));
    let light = (egui::Color32::from_rgb(246, 247, 249), egui::Color32::from_rgb(255, 255, 255), egui::Color32::from_rgb(205, 211, 220));
    let dark = (egui::Color32::from_rgb(15, 17, 21), egui::Color32::from_rgb(30, 34, 41), egui::Color32::from_rgb(58, 65, 78));
    let draw = |area: egui::Rect, c: (egui::Color32, egui::Color32, egui::Color32), corners: egui::CornerRadius| {
        ui.painter().rect_filled(area, corners, c.0);
        let card = egui::Rect::from_min_size(area.min + Vec2::new(8.0, 9.0), Vec2::new(area.width() - 16.0, 26.0));
        ui.painter().rect_filled(card, egui::CornerRadius::same(3), c.1);
        ui.painter().rect_filled(
            egui::Rect::from_min_size(card.min + Vec2::new(6.0, 7.0), Vec2::new((card.width() - 12.0).min(40.0), 3.0)),
            egui::CornerRadius::same(2),
            c.2,
        );
        ui.painter().rect_filled(
            egui::Rect::from_min_size(card.min + Vec2::new(6.0, 15.0), Vec2::new((card.width() - 12.0).min(26.0), 3.0)),
            egui::CornerRadius::same(2),
            c.2,
        );
    };
    match mode {
        ThemeMode::Light => draw(preview, light, egui::CornerRadius::same(6)),
        ThemeMode::Dark => draw(preview, dark, egui::CornerRadius::same(6)),
        ThemeMode::System => {
            let (l, d) = preview.split_left_right_at_fraction(0.5);
            draw(l, light, egui::CornerRadius { nw: 6, sw: 6, ne: 0, se: 0 });
            draw(d, dark, egui::CornerRadius { nw: 0, sw: 0, ne: 6, se: 6 });
        }
    }
    ui.painter().rect_stroke(preview, egui::CornerRadius::same(6), Stroke::new(1.0_f32, p.border), egui::StrokeKind::Inside);
    ui.painter().text(
        egui::pos2(rect.center().x, rect.max.y - 14.0),
        egui::Align2::CENTER_CENTER,
        crate::i18n::t(mode.label()),
        egui::FontId::proportional(12.0),
        anim::lerp_color(p.text_muted, p.text, s.max(h)),
    );
    super::focus_ring(ui, &resp, rect);
    resp
}

fn extraction_tab(ui: &mut Ui, p: &Palette, s: &mut Settings, changed: &mut bool) {
    group(ui, p, tr!("Behaviour"), |ui| {
        *changed |= super::check(ui, 
                &mut s.smart_single_root,
                tr!("\u{201c}Extract Here (Smart)\u{201d} makes a folder unless there is a single root"),
            )
            .changed();
        *changed |= super::check(ui, &mut s.open_folder_after_extract, tr!("Open the folder after extracting"))
            .changed();
        *changed |= super::check(ui, &mut s.close_progress_after_done, tr!("Close the progress window when done"))
            .changed();
        *changed |= super::check(ui, &mut s.parallel_extract, tr!("Extract in parallel when possible"))
            .changed();
        *changed |= super::check(ui, &mut s.tgz_as_solid, tr!("Open TGZ / TBZ files as one archive"))
            .changed();
        *changed |= super::check(ui, &mut s.delete_to_recycle, tr!("Move deleted files to the Recycle Bin"))
            .changed();
    });
    group(ui, p, tr!("File names"), |ui| {
        row(ui, p, tr!("Default code page"), |ui| {
            let current = crate::engine::text::CODEPAGES
                .iter()
                .find(|(c, _)| *c == s.default_codepage)
                .map(|(_, l)| crate::i18n::t(l))
                .unwrap_or(tr!("Auto-detect"));
            combo(ui, p, "cp", current, 260.0, |ui| {
                for (code, label) in crate::engine::text::CODEPAGES {
                    if ui
                        .selectable_value(&mut s.default_codepage, code.to_string(), crate::i18n::t(label))
                        .clicked()
                    {
                        *changed = true;
                    }
                }
            });
        });
        *changed |= super::check(ui, &mut s.auto_detect_codepage, tr!("Detect the code page automatically"))
            .changed();
    });
    group(ui, p, tr!("Existing files"), |ui| {
        row(ui, p, tr!("When a file already exists"), |ui| {
            combo(ui, p, "ow2", crate::i18n::t(s.last_overwrite.label()), 220.0, |ui| {
                for policy in [
                    OverwritePolicy::Ask,
                    OverwritePolicy::Overwrite,
                    OverwritePolicy::Skip,
                    OverwritePolicy::Rename,
                ] {
                    if ui
                        .selectable_value(&mut s.last_overwrite, policy, crate::i18n::t(policy.label()))
                        .clicked()
                    {
                        *changed = true;
                    }
                }
            });
        });
    });
}

fn compression_tab(ui: &mut Ui, p: &Palette, s: &mut Settings, changed: &mut bool) {
    group(ui, p, tr!("Defaults"), |ui| {
        row(ui, p, tr!("Compression level"), |ui| {
            *changed |= super::slider(ui, p, &mut s.compression_level, 0..=9, 1.0, 260.0, 44.0, |v| {
                format!("{v:.0}")
            });
        });
        *changed |= super::check(ui, &mut s.test_after_compress, tr!("Test the archive after compression"))
            .changed();
        *changed |= super::check(ui, &mut s.delete_src_after_compress, tr!("Delete the source files after archiving"))
            .changed();
    });
    group(ui, p, tr!("ZIP options"), |ui| {
        *changed |= super::check(ui, &mut s.use_utf8_names, tr!("Store file names as Unicode (UTF-8)"))
            .changed();
        *changed |= super::check(ui, &mut s.force_zip64, tr!("Always use the ZIP64 format (not recommended)"))
            .changed();
    });
    group(ui, p, tr!("Exclusions"), |ui| {
        *changed |= super::check(ui, &mut s.exclude_junk, tr!("Leave out junk files such as Thumbs.db"))
            .changed();
        if s.exclude_junk {
            *changed |= text_input(ui, p, &mut s.exclude_filter, f32::INFINITY, "Thumbs.db;.DS_Store;*.tmp").changed();
            hint(ui, p, tr!("Separate patterns with ';'. Wildcards * and ? are supported."));
        }
    });
}

fn view_tab(ui: &mut Ui, p: &Palette, s: &mut Settings, changed: &mut bool) {
    group(ui, p, tr!("File list"), |ui| {
        row(ui, p, tr!("Layout"), |ui| {
            let opts: Vec<(ListViewMode, &str)> = vec![
                (ListViewMode::Details, tr!("Details")),
                (ListViewMode::SmallIcons, tr!("Small")),
                (ListViewMode::MediumIcons, tr!("Medium")),
                (ListViewMode::LargeIcons, tr!("Large")),
                (ListViewMode::ExtraLargeIcons, tr!("Extra large")),
            ];
            if segmented(ui, p, &mut s.list_view, &opts) {
                s.icon_size = s.list_view.canonical_size();
                *changed = true;
            }
        });
        row(ui, p, tr!("Double-clicking a file"), |ui| {
            use crate::settings::DoubleClick;
            *changed |= segmented(
                ui,
                p,
                &mut s.double_click,
                &[(DoubleClick::Preview, crate::i18n::t(DoubleClick::Preview.label())), (DoubleClick::Open, crate::i18n::t(DoubleClick::Open.label()))],
            );
        });
        *changed |= super::check(ui, &mut s.show_grid, tr!("Show gridlines in details view")).changed();
        *changed |= super::check(ui, &mut s.full_row_select, tr!("Select the full row")).changed();
        *changed |= super::check(ui, &mut s.single_click_open, tr!("Single-click to open an item")).changed();
        *changed |= super::check(ui, &mut s.show_dotdot, tr!("Show the [..] parent folder")).changed();
        *changed |= super::check(ui, &mut s.show_folder_size, tr!("Show folder sizes"))
            .changed();
        *changed |= super::check(ui, &mut s.show_thumbnails, tr!("Show image thumbnails in icon views"))
            .changed();
    });
    group(ui, p, tr!("Columns"), |ui| {
        let (mut c1, mut c2) = (false, false);
        super::two_columns(
            ui,
            |ui| {
                c1 |= super::check(ui, &mut s.columns.compressed, tr!("Compressed size")).changed();
                c1 |= super::check(ui, &mut s.columns.original, tr!("Original size")).changed();
                c1 |= super::check(ui, &mut s.columns.kind, tr!("File type")).changed();
                c1 |= super::check(ui, &mut s.columns.modified, tr!("Date modified")).changed();
                c1 |= super::check(ui, &mut s.columns.method, tr!("Compression method")).changed();
            },
            |ui| {
                c2 |= super::check(ui, &mut s.columns.encryption, tr!("Encryption method")).changed();
                c2 |= super::check(ui, &mut s.columns.crc, tr!("CRC")).changed();
                c2 |= super::check(ui, &mut s.columns.attributes, tr!("File attributes")).changed();
                c2 |= super::check(ui, &mut s.columns.comment, tr!("File comment")).changed();
                c2 |= super::check(ui, &mut s.columns.folder_path, tr!("Path")).changed();
            },
        );
        *changed |= c1 | c2;
    });
    group(ui, p, tr!("Panels"), |ui| {
        row(ui, p, tr!("Toolbar"), |ui| {
            let opts: Vec<(ToolbarSize, &str)> = [ToolbarSize::Large, ToolbarSize::Small, ToolbarSize::Hidden]
                .into_iter()
                .map(|v| (v, crate::i18n::t(v.label())))
                .collect();
            *changed |= segmented(ui, p, &mut s.show_toolbar, &opts);
        });
        let (mut c1, mut c2) = (false, false);
        super::two_columns(
            ui,
            |ui| {
                c1 |= super::check(ui, &mut s.show_tree, tr!("Folder tree")).changed();
                c1 |= super::check(ui, &mut s.show_preview, tr!("Preview pane")).changed();
            },
            |ui| {
                c2 |= super::check(ui, &mut s.show_comment_pane, tr!("Archive comment")).changed();
                c2 |= super::check(ui, &mut s.show_status_bar, tr!("Status bar")).changed();
            },
        );
        *changed |= c1 | c2;
        *changed |= super::check(ui, &mut s.localize_filenames, tr!("Use localised file type names"))
            .changed();
    });
}

fn advanced_tab(ui: &mut Ui, p: &Palette, s: &mut Settings, changed: &mut bool) {
    group(ui, p, tr!("Interface"), |ui| {
        *changed |= super::check(ui, &mut s.minimize_to_tray, tr!("Minimise to the system tray"))
            .changed();
        *changed |= super::check(ui, &mut s.low_priority, tr!("Run compression at low priority"))
            .changed();
    });
    group(ui, p, tr!("Performance"), |ui| {
        *changed |= super::check(ui, &mut s.preallocate, tr!("Pre-allocate disk space for output files"))
            .changed();
        hint(ui, p, tr!("Extra single-file compressors are recognised by their magic bytes."));
    });
    group(ui, p, tr!("Recent files"), |ui| {
        row(ui, p, tr!("Remember up to"), |ui| {
            *changed |= super::slider(ui, p, &mut s.recent_limit, 0..=30, 1.0, 260.0, 44.0, |v| {
                format!("{v:.0}")
            });
        });
        ui.horizontal(|ui| {
            let n = s.recent.len();
            ui.add_enabled_ui(n > 0, |ui| {
                if ghost_button(ui, p, tr!("Clear the list")).clicked() {
                    s.recent.clear();
                    *changed = true;
                }
            });
            hint(ui, p, &trf!("{} file(s) in the list", n));
        });
    });
    group(ui, p, tr!("Configuration folder"), |ui| {
        ui.add(
            egui::Label::new(
                RichText::new(Settings::config_dir().display().to_string())
                    .size(12.0)
                    .monospace()
                    .color(p.text_muted),
            )
            .wrap(),
        );
        ui.horizontal(|ui| {
            if ghost_button(ui, p, tr!("Open folder")).clicked() {
                let dir = Settings::config_dir();
                let _ = std::fs::create_dir_all(&dir);
                let _ = crate::app::open_in_explorer(&dir);
            }
            if ghost_button(ui, p, tr!("Save now")).clicked() {
                s.save();
            }
        });
    });
}

fn language_tab(ui: &mut Ui, p: &Palette, s: &mut Settings, changed: &mut bool) {
    group(ui, p, tr!("Interface language"), |ui| {
        for lang in crate::i18n::available() {
            let selected = s.language.eq_ignore_ascii_case(&lang.name);
            let desc = if lang.bundled { None } else { Some(tr!("From the langs folder")) };
            if super::choice(ui, p, selected, &lang.label(), desc).clicked() && !selected {
                s.language = lang.name.clone();
                *changed = true;
            }
        }
        hint(ui, p, tr!("The new language applies right away."));
    });
    group(ui, p, tr!("Translations"), |ui| {
        hint(
            ui,
            p,
            tr!("Translation files use the .lang format. Put new or corrected ones in the langs folder inside the configuration folder; a file there replaces the built-in translation of the same name. Start from the English.lang template, which lists every interface string."),
        );
        ui.horizontal(|ui| {
            if ghost_button(ui, p, tr!("Open the langs folder")).clicked() {
                let dir = crate::i18n::user_dir();
                let _ = std::fs::create_dir_all(&dir);
                let _ = crate::app::open_in_explorer(&dir);
            }
            if ghost_button(ui, p, tr!("Save the English.lang template")).clicked() {
                let dir = crate::i18n::user_dir();
                let _ = std::fs::create_dir_all(&dir);
                let path = dir.join("English.lang");
                if std::fs::write(&path, crate::i18n::template()).is_ok() {
                    let _ = crate::app::open_in_explorer(&dir);
                }
            }
        });
    });
}
