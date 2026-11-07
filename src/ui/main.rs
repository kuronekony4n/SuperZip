//! Main window chrome: menu bar, toolbar, sidebar, file list, status bar.

use std::path::PathBuf;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke,
    Ui, Vec2,
};

use super::{ellipsize, paint_grid_glyph, paint_type_chip};
use crate::app::{single_stem, summary_line, App, ListRow};
use crate::engine::text::CODEPAGES;
use crate::format::Format;
use crate::model::{format_crc, format_datetime, format_size, Entry, SortKey};
use crate::settings::{Accent, ListViewMode, ThemeMode, ToolbarSize};

impl App {
    // -------------------------------------------------------------------
    // Menu bar
    // -------------------------------------------------------------------

    pub fn ui_menu_bar(&mut self, ctx: &egui::Context) {
        let p = self.palette.clone();
        egui::TopBottomPanel::top("menubar")
            .exact_height(38.0)
            .frame(
                egui::Frame::new()
                    .fill(p.surface)
                    .inner_margin(egui::Margin::symmetric(8, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    // Brand mark
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(24.0, 24.0), Sense::hover());
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(6), p.accent);
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        "SZ",
                        FontId::proportional(10.0),
                        p.accent_text,
                    );
                    ui.add_space(10.0);

                    super::menu_button(ui, &p, "File", |ui| {
                        self.menu_file(ui);
                    });
                    super::menu_button(ui, &p, "Edit", |ui| {
                        self.menu_edit(ui);
                    });
                    super::menu_button(ui, &p, "View", |ui| {
                        self.menu_view(ui, ctx);
                    });
                    super::menu_button(ui, &p, "Tools", |ui| {
                        self.menu_tools(ui);
                    });
                    super::menu_button(ui, &p, "Options", |ui| {
                        self.menu_options(ui, ctx);
                    });
                    super::menu_button(ui, &p, "Help", |ui| {
                        self.menu_help(ui);
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(4.0);
                        // Theme toggle
                        let theme_icon = if self.dark {
                            super::icons::Icon::Sun
                        } else {
                            super::icons::Icon::Moon
                        };
                        let resp = super::icons::icon_button(
                            ui,
                            theme_icon,
                            Vec2::new(26.0, 26.0),
                            p.text_muted,
                            p.surface,
                            p.hover,
                        );
                        if resp
                            .on_hover_text("Toggle light / dark theme")
                            .clicked()
                        {
                            let next = if self.dark {
                                ThemeMode::Light
                            } else {
                                ThemeMode::Dark
                            };
                            self.set_theme(next, ctx);
                        }
                        let gear = super::icons::icon_button(
                            ui,
                            super::icons::Icon::Gear,
                            Vec2::new(26.0, 26.0),
                            p.text_muted,
                            p.surface,
                            p.hover,
                        );
                        if gear.on_hover_text("Settings (F5)").clicked() {
                            self.dialogs.settings = true;
                        }
                        // Quick filter
                        {
                            let mut filter = self.filter.clone();
                            let width = 190.0;
                            ui.add_sized(
                                Vec2::new(width, 24.0),
                                egui::TextEdit::singleline(&mut filter)
                                    .hint_text("Search files…")
                                    .margin(egui::Margin::symmetric(8, 3)),
                            );
                            if filter != self.filter {
                                self.filter = filter;
                            }
                        }
                        ui.add_space(2.0);
                    });
                });
            });
    }

    fn menu_file(&mut self, ui: &mut Ui) {
        if ui.button("Open Archive…\tCtrl+O").clicked() {
            ui.close();
            self.open_archive_dialog();
        }
        ui.menu_button("Recent Files", |ui| {
            if self.settings.recent.is_empty() {
                ui.label(RichText::new("No Recent Files").color(self.palette.text_muted));
            } else {
                let recent = self.settings.recent.clone();
                for (i, r) in recent.iter().enumerate() {
                    let name = PathBuf::from(r)
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| r.clone());
                    if ui
                        .button(format!("{name}    {}", shorten_path(r, 46)))
                        .clicked()
                    {
                        ui.close();
                        self.open_archive(PathBuf::from(r));
                    }
                    let _ = i;
                }
                ui.separator();
                if ui.button("Clear History").clicked() {
                    self.settings.clear_recent();
                    ui.close();
                }
            }
        });
        ui.separator();
        if ui
            .add_enabled(
                self.has_archive(),
                egui::Button::new("Close Archive\tF4"),
            )
            .clicked()
        {
            ui.close();
            self.close_archive();
        }
        if ui.button("New Archive…\tCtrl+N").clicked() {
            ui.close();
            self.open_create_dialog(Vec::new());
        }
        if ui.button("New Window\tCtrl+Shift+N").clicked() {
            ui.close();
            if let Ok(exe) = std::env::current_exe() {
                let _ = std::process::Command::new(exe).spawn();
            }
        }
        ui.separator();
        if ui
            .add_enabled(self.has_archive(), egui::Button::new("Save As…"))
            .clicked()
        {
            ui.close();
            self.save_as();
        }
        if ui
            .add_enabled(self.can_modify(), egui::Button::new("Delete Archive"))
            .clicked()
        {
            ui.close();
            self.confirm = Some(crate::app::Confirm {
                title: "Delete Archive".into(),
                message: "The archive file will be deleted. Do you want to delete this file?"
                    .into(),
                action: crate::app::ConfirmAction::DeleteArchive,
            });
        }
        if ui
            .add_enabled(self.has_archive(), egui::Button::new("Open Archive Location"))
            .clicked()
        {
            ui.close();
            if let Some(info) = &self.archive {
                let dir = info.path.parent().map(|p| p.to_path_buf());
                if let Some(dir) = dir {
                    let _ = crate::app::open_in_explorer(&dir);
                }
            }
        }
        ui.separator();
        if ui
            .add_enabled(
                self.has_archive() && !self.busy(),
                egui::Button::new("Test Archive\tCtrl+T"),
            )
            .clicked()
        {
            ui.close();
            self.test_archive();
        }
        if ui
            .add_enabled(
                self.has_archive() && !self.busy(),
                egui::Button::new("Antimalware Scan\tCtrl+I"),
            )
            .clicked()
        {
            ui.close();
            if let Some(info) = &self.archive {
                let verdict = crate::amsi::scan_file(&info.path);
                let msg = format!("{}: {}", verdict.label(), info.path.display());
                self.toast(&msg, verdict == crate::amsi::ScanVerdict::Detected);
            }
        }
        ui.separator();
        if ui
            .add_enabled(self.can_extract(), egui::Button::new("Extract File…\tCtrl+E"))
            .clicked()
        {
            ui.close();
            self.open_extract_dialog(false);
        }
        ui.separator();
        if ui.button("Exit\tAlt+F4").clicked() {
            ui.close();
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn menu_edit(&mut self, ui: &mut Ui) {
        if ui
            .add_enabled(
                self.can_modify() && self.selection.len() == 1,
                egui::Button::new("Rename File\tF2"),
            )
            .clicked()
        {
            ui.close();
            self.rename_selected();
        }
        if ui
            .add_enabled(
                self.can_modify() && !self.busy(),
                egui::Button::new("Add File…\tIns"),
            )
            .clicked()
        {
            ui.close();
            self.add_files_pressed();
        }
        if ui
            .add_enabled(
                self.can_modify() && !self.selection.is_empty() && !self.busy(),
                egui::Button::new("Delete File\tDel"),
            )
            .clicked()
        {
            ui.close();
            self.delete_selected();
        }
        ui.separator();
        if ui
            .add_enabled(self.can_modify(), egui::Button::new("Archive Comment"))
            .clicked()
        {
            ui.close();
            self.comment_text = self
                .archive
                .as_ref()
                .and_then(|a| a.comment.clone())
                .unwrap_or_default();
            self.dialogs.comment = true;
        }
        ui.separator();
        if ui.button("Select All\tCtrl+A").clicked() {
            ui.close();
            self.select_all();
        }
        if ui.button("Find Files…\tCtrl+F").clicked() {
            ui.close();
            self.dialogs.find = true;
            self.find.active = true;
        }
        if ui
            .add_enabled(self.has_archive(), egui::Button::new("Copy Path to Clipboard"))
            .clicked()
        {
            ui.close();
            if let Some(info) = &self.archive {
                ui.ctx().copy_text(info.path.to_string_lossy().to_string());
            }
        }
    }

    fn menu_view(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        if ui
            .add_enabled(self.has_archive(), egui::Button::new("Start Screen\tF6"))
            .clicked()
        {
            ui.close();
            self.close_archive();
        }
        let mut tree = self.settings.show_tree;
        if ui.checkbox(&mut tree, "TreeView Control\tF7").changed() {
            self.settings.show_tree = tree;
        }
        let mut comment = self.settings.show_comment;
        if ui.checkbox(&mut comment, "Archive Comment\tF8").changed() {
            self.settings.show_comment = comment;
            if comment {
                self.comment_text = self
                    .archive
                    .as_ref()
                    .and_then(|a| a.comment.clone())
                    .unwrap_or_default();
            }
        }
        let mut preview = self.settings.show_preview;
        if ui.checkbox(&mut preview, "Image Preview").changed() {
            self.settings.show_preview = preview;
        }
        let mut status = self.settings.show_status_bar;
        if ui.checkbox(&mut status, "Status Bar").changed() {
            self.settings.show_status_bar = status;
        }
        ui.menu_button("Toolbar", |ui| {
            for size in [ToolbarSize::Large, ToolbarSize::Small, ToolbarSize::Hidden] {
                let selected = self.settings.show_toolbar == size;
                if ui.radio(selected, size.label()).clicked() {
                    self.settings.show_toolbar = size;
                    ui.close();
                }
            }
        });
        ui.menu_button("File List", |ui| {
            for view in [
                ListViewMode::Details,
                ListViewMode::List,
                ListViewMode::Icons,
                ListViewMode::LargeIcons,
            ] {
                let selected = self.settings.list_view == view;
                if ui.radio(selected, view.label()).clicked() {
                    self.settings.list_view = view;
                    ui.close();
                }
            }
        });
        ui.menu_button("Columns", |ui| {
            let c = &mut self.settings.columns;
            ui.checkbox(&mut c.compressed, "Compressed Size");
            ui.checkbox(&mut c.original, "Original Size");
            ui.checkbox(&mut c.kind, "File Type");
            ui.checkbox(&mut c.modified, "Date Modified");
            ui.checkbox(&mut c.method, "Compression Method");
            ui.checkbox(&mut c.encryption, "Encryption Method");
            ui.checkbox(&mut c.crc, "CRC");
            ui.checkbox(&mut c.attributes, "File Attributes");
            ui.checkbox(&mut c.comment, "File Comment");
            ui.checkbox(&mut c.folder_path, "Path");
        });
        ui.separator();
        let mut grid = self.settings.show_grid;
        if ui.checkbox(&mut grid, "Show gridlines").changed() {
            self.settings.show_grid = grid;
        }
        let mut full = self.settings.full_row_select;
        if ui.checkbox(&mut full, "Full row select").changed() {
            self.settings.full_row_select = full;
        }
        let mut one = self.settings.single_click_open;
        if ui.checkbox(&mut one, "Single-click to open an item").changed() {
            self.settings.single_click_open = one;
        }
        let mut dotdot = self.settings.show_dotdot;
        if ui.checkbox(&mut dotdot, "Show [..] folder in archive").changed() {
            self.settings.show_dotdot = dotdot;
            self.rows_signature.clear();
        }
        ui.separator();
        ui.menu_button("Code Page", |ui| {
            for (code, label) in CODEPAGES {
                let selected = self.codepage == *code;
                if ui.radio(selected, *label).clicked() {
                    self.codepage = (*code).to_string();
                    ui.close();
                    if let Some(info) = &self.archive {
                        let path = info.path.clone();
                        let pwd = info.ctx.password.clone();
                        let ctx2 = crate::engine::ReadCtx {
                            password: pwd,
                            encoding: crate::engine::text::encoding_for(&self.codepage),
                            auto_detect: self.settings.auto_detect_codepage,
                            ignore_crc: false,
                        };
                        match crate::engine::open(&path, &ctx2) {
                            Ok(fresh) => {
                                self.archive = Some(std::sync::Arc::new(fresh));
                                self.refresh_tree();
                            }
                            Err(e) => self.toast(&e.to_string(), true),
                        }
                    }
                }
            }
        });
        let _ = ctx;
    }

    fn menu_tools(&mut self, ui: &mut Ui) {
        if ui.button("Repair Archive…").clicked() {
            ui.close();
            self.open_repair_dialog();
        }
        if ui
            .add_enabled(
                self.has_archive(),
                egui::Button::new("Password Recovery…"),
            )
            .clicked()
        {
            ui.close();
            self.open_recover_dialog();
        }
        if ui.button("Password Manager…").clicked() {
            ui.close();
            self.open_passman();
        }
        ui.separator();
        if ui.button("SFX Settings…").clicked() {
            ui.close();
            self.open_sfx_dialog();
        }
    }

    pub fn open_repair_dialog(&mut self) {
        self.dialogs.repair = Some(crate::app::RepairDlg {
            src: self
                .archive
                .as_ref()
                .map(|a| a.path.to_string_lossy().to_string())
                .unwrap_or_default(),
            dest: String::new(),
            result: None,
            running: false,
            progress: None,
        });
    }

    pub fn open_recover_dialog(&mut self) {
        self.dialogs.recover = Some(crate::app::RecoverDlg {
            digits: true,
            lower: true,
            upper: false,
            symbols: false,
            space: false,
            min_len: 1,
            max_len: 4,
            prefix: String::new(),
            threads: 0,
            found: None,
            running: false,
            progress: None,
            slot: None,
        });
    }

    pub fn open_sfx_dialog(&mut self) {
        self.dialogs.sfx = Some(crate::app::SfxDlg {
            title: String::new(),
            run: String::new(),
            target: String::new(),
            autoclose: true,
            message: String::new(),
        });
    }

    pub fn open_comment_dialog(&mut self) {
        self.dialogs.comment = true;
    }

    fn menu_options(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        if ui.button("Settings…\tF5").clicked() {
            ui.close();
            self.dialogs.settings = true;
        }
        ui.menu_button("Theme", |ui| {
            for mode in [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark] {
                let selected = self.settings.theme_mode == mode;
                if ui.radio(selected, mode.label()).clicked() {
                    self.set_theme(mode, ctx);
                    ui.close();
                }
            }
        });
        ui.menu_button("Accent Colour", |ui| {
            for accent in Accent::ALL {
                let selected = self.settings.accent == *accent;
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::new(14.0, 14.0), Sense::hover());
                    let rgb = if self.dark {
                        accent.dark_rgb()
                    } else {
                        accent.light_rgb()
                    };
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(4),
                        Color32::from_rgb(rgb.0, rgb.1, rgb.2),
                    );
                    if ui.radio(selected, accent.label()).clicked() {
                        self.settings.accent = *accent;
                        self.apply_settings(ctx);
                        ui.close();
                    }
                });
            }
        });
        ui.menu_button("Language", |ui| {
            let langs = crate::i18n::available();
            for lang in langs {
                let selected = self.settings.language == lang;
                if ui.radio(selected, &lang).clicked() {
                    self.settings.language = lang.clone();
                    self.settings.save();
                    self.toast("Restart SuperZip to apply the language", false);
                    ui.close();
                }
            }
        });
        ui.separator();
        let mut close_after = self.settings.close_progress_after_done;
        if ui
            .checkbox(&mut close_after, "Close the progress window automatically")
            .changed()
        {
            self.settings.close_progress_after_done = close_after;
        }
        let mut scan = self.settings.scan_before_extract;
        if ui
            .checkbox(&mut scan, "Check malware before extraction (AMSI)")
            .changed()
        {
            self.settings.scan_before_extract = scan;
        }
        if ui.button("Export Settings…").clicked() {
            ui.close();
            if let Some(path) = rfd::FileDialog::new()
                .set_file_name("superzip-settings.json")
                .save_file()
            {
                if let Ok(text) = serde_json::to_string_pretty(&self.settings) {
                    let _ = std::fs::write(path, text);
                }
            }
        }
    }

    fn menu_help(&mut self, ui: &mut Ui) {
        if ui.button("About SuperZip\tF1").clicked() {
            ui.close();
            self.dialogs.about = true;
        }
        if ui.button("Open Config Folder").clicked() {
            ui.close();
            let dir = crate::settings::Settings::config_dir();
            let _ = std::fs::create_dir_all(&dir);
            let _ = crate::app::open_in_explorer(&dir);
        }
        if ui.button("Keyboard Shortcuts").clicked() {
            ui.close();
            self.dialogs.about = true;
        }
    }

    // -------------------------------------------------------------------
    // Toolbar
    // -------------------------------------------------------------------

    pub fn ui_toolbar(&mut self, ctx: &egui::Context) {
        if self.settings.show_toolbar == ToolbarSize::Hidden {
            return;
        }
        let p = self.palette.clone();
        let large = self.settings.show_toolbar == ToolbarSize::Large;
        let height = if large { 60.0 } else { 38.0 };
        egui::TopBottomPanel::top("toolbar")
            .exact_height(height)
            .frame(
                egui::Frame::new()
                    .fill(p.bg)
                    .inner_margin(egui::Margin::symmetric(8, if large { 4 } else { 4 })),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    use super::icons::Icon;
                    use super::tool_button;
                    if tool_button(ui, &p, Icon::Open, "Open", large).clicked() {
                        self.open_archive_dialog();
                    }
                    if tool_button(ui, &p, Icon::Extract, "Extract", large).clicked() {
                        self.open_extract_dialog(false);
                    }
                    if tool_button(ui, &p, Icon::New, "New", large).clicked() {
                        self.open_create_dialog(Vec::new());
                    }
                    let can_mod = self.can_modify();
                    let add = tool_button(ui, &p, Icon::Add, "Add", large);
                    if add.clicked() && can_mod {
                        self.add_files_pressed();
                    }
                    let del = tool_button(ui, &p, Icon::Delete, "Delete", large);
                    if del.clicked() && can_mod {
                        self.delete_selected();
                    }
                    let test = tool_button(ui, &p, Icon::Test, "Test", large);
                    if test.clicked() && self.has_archive() {
                        self.test_archive();
                    }
                    let find = tool_button(ui, &p, Icon::Find, "Find", large);
                    if find.clicked() {
                        self.dialogs.find = true;
                        self.find.active = true;
                    }
                    if tool_button(ui, &p, Icon::Columns, "Columns", large).clicked() {
                        // Cycle the most useful column sets.
                        let c = &mut self.settings.columns;
                        let all_on = c.method && c.crc && c.encryption;
                        c.method = !all_on;
                        c.crc = !all_on;
                        c.encryption = !all_on;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // Explicit width keeps the layout from collapsing when the
                        // panel is narrow.
                        ui.allocate_ui_with_layout(
                            Vec2::new(230.0, 28.0),
                            Layout::right_to_left(Align::Center),
                            |ui| {
                                use super::icons::Icon;
                                let refresh = super::icons::icon_button(
                                    ui,
                                    Icon::Refresh,
                                    Vec2::new(28.0, 28.0),
                                    p.text_muted,
                                    p.bg,
                                    p.hover,
                                );
                                if refresh.on_hover_text("Refresh").clicked() {
                                    self.reload_after_change();
                                }
                                ui.add_space(4.0);
                                let views = [
                                    (ListViewMode::Details, Icon::Columns),
                                    (ListViewMode::List, Icon::Rows),
                                    (ListViewMode::Icons, Icon::Grid),
                                    (ListViewMode::LargeIcons, Icon::Archive),
                                ];
                                for (mode, icon) in views.iter().rev() {
                                    let active = self.settings.list_view == *mode;
                                    let color =
                                        if active { p.accent } else { p.text_muted };
                                    let (rect, resp) = ui.allocate_exact_size(
                                        Vec2::new(30.0, 28.0),
                                        Sense::click(),
                                    );
                                    if active {
                                        ui.painter().rect_filled(
                                            rect,
                                            CornerRadius::same(6),
                                            p.accent_soft,
                                        );
                                    } else if resp.hovered() {
                                        ui.painter().rect_filled(
                                            rect,
                                            CornerRadius::same(6),
                                            p.hover,
                                        );
                                    }
                                    super::icons::paint(
                                        ui,
                                        rect.shrink(7.0),
                                        *icon,
                                        color,
                                        p.bg,
                                        1.4,
                                    );
                                    if resp.on_hover_text(mode.label()).clicked() {
                                        self.settings.list_view = *mode;
                                    }
                                }
                            },
                        );
                    });
                });
            });
    }

    // -------------------------------------------------------------------
    // Sidebar
    // -------------------------------------------------------------------

    pub fn ui_sidebar(&mut self, ctx: &egui::Context) {
        if !self.settings.show_tree {
            return;
        }
        let p = self.palette.clone();
        egui::SidePanel::left("sidebar")
            .resizable(true)
            .default_width(212.0)
            .width_range(150.0..=360.0)
            .frame(
                egui::Frame::new()
                    .fill(p.sidebar)
                    .inner_margin(egui::Margin::symmetric(8, 8)),
            )
            .show(ctx, |ui| {
                if !self.has_archive() {
                    self.sidebar_places(ui);
                    return;
                }
        ui.horizontal(|ui| {
            ui.label(RichText::new("LOCATIONS").size(10.0).color(p.text_faint).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let collapse = super::icons::icon_button(
                    ui,
                    super::icons::Icon::Minus,
                    Vec2::new(20.0, 20.0),
                    p.text_muted,
                    p.sidebar,
                    p.hover,
                );
                if collapse.on_hover_text("Collapse all").clicked() {
                    self.tree_expanded.clear();
                }
            });
        });
                ui.add_space(4.0);

                let tree = self.tree.clone();
                let Some(tree) = tree else { return };
                let mut clicks: Option<String> = None;
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let root_label = self
                            .archive
                            .as_ref()
                            .map(|a| single_stem(&a.path))
                            .unwrap_or_else(|| "Archive".into());
                        self.draw_tree_node(ui, &p, "", &root_label, 0, &tree, &mut clicks);
                    });
                if let Some(dir) = clicks {
                    self.navigate(dir);
                }
            });
    }

    /// One folder row inside the tree, recursing into expanded children.
    fn draw_tree_node(
        &mut self,
        ui: &mut Ui,
        p: &crate::theme::Palette,
        path: &str,
        label: &str,
        depth: usize,
        tree: &crate::model::Tree,
        clicks: &mut Option<String>,
    ) {
        let name = if label.is_empty() {
            path.rsplit('/').next().unwrap_or(path).to_string()
        } else {
            label.to_string()
        };
        let has_children = tree
            .node(path)
            .map(|n| !n.subdirs.is_empty())
            .unwrap_or(false);
        let expanded = self.tree_expanded.contains(path);
        let selected = self.cwd == path;
        let row_h = self.row_height() - 4.0;
        let full = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(full, row_h), Sense::click());
        if selected {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(6), p.selection);
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(6), p.hover);
        }
        let x = rect.min.x + 4.0 + depth as f32 * 13.0;
        // Caret
        if has_children {
            let caret_rect = Rect::from_min_size(
                Pos2::new(x, rect.center().y - 8.0),
                Vec2::new(16.0, 16.0),
            );
            let caret_resp =
                ui.interact(caret_rect, egui::Id::new(("caret", path)), Sense::click());
            super::icons::paint(
                ui,
                caret_rect.shrink(4.0),
                if expanded {
                    super::icons::Icon::ChevronDown
                } else {
                    super::icons::Icon::ChevronRight
                },
                if caret_resp.hovered() { p.accent } else { p.text_faint },
                p.sidebar,
                1.3,
            );
            if caret_resp.clicked() {
                if expanded {
                    self.tree_expanded.remove(path);
                } else {
                    self.tree_expanded.insert(path.to_string());
                }
                return;
            }
        }
        // Folder glyph
        let glyph_rect = Rect::from_min_size(
            Pos2::new(x + 16.0, rect.center().y - 7.0),
            Vec2::new(14.0, 14.0),
        );
        paint_type_chip(ui, glyph_rect, "", true, p);
        ui.painter().text(
            Pos2::new(x + 34.0, rect.center().y),
            Align2::LEFT_CENTER,
            ellipsize(ui, &name, 12.5, rect.width() - x - 40.0),
            FontId::proportional(12.5),
            if selected { p.text } else { p.text_muted },
        );
        if resp.clicked() {
            *clicks = Some(path.to_string());
        }
        if expanded && has_children {
            if let Some(node) = tree.node(path) {
                for sub in node.subdirs.clone() {
                    self.draw_tree_node(ui, p, &sub, "", depth + 1, tree, clicks);
                }
            }
        }
    }

    fn sidebar_places(&mut self, ui: &mut Ui) {
        let p = self.palette.clone();
        ui.add_space(2.0);
        ui.label(RichText::new("QUICK ACCESS").size(10.0).color(p.text_faint).strong());
        ui.add_space(6.0);
        let mut open: Option<PathBuf> = None;
        for (icon, label) in [
            (super::icons::Icon::Home, "Home"),
            (super::icons::Icon::Desktop, "Desktop"),
            (super::icons::Icon::Documents, "Documents"),
            (super::icons::Icon::Downloads, "Downloads"),
        ] {
            if self.place_row(ui, &p, icon, label) {
                open = home_subdir(label);
            }
        }
        if let Some(dir) = open {
            if let Ok(files) = std::fs::read_dir(&dir) {
                let mut first_archive = None;
                for f in files.flatten() {
                    let path = f.path();
                    if path.is_file() && Format::detect(&path) != Format::Unsupported {
                        first_archive = Some(path);
                        break;
                    }
                }
                if let Some(p) = first_archive {
                    self.open_archive(p);
                } else {
                    let _ = crate::app::open_in_explorer(&dir);
                }
            }
        }
        ui.add_space(14.0);
        ui.label(RichText::new("RECENT").size(10.0).color(p.text_faint).strong());
        ui.add_space(4.0);
        let recent = self.settings.recent.clone();
        if recent.is_empty() {
            ui.label(
                RichText::new("No recent files")
                    .size(11.5)
                    .color(p.text_faint),
            );
        }
        let mut to_open = None;
        for r in recent.iter().take(10) {
            let name = PathBuf::from(r)
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| r.clone());
            let (rect, resp) = ui.allocate_exact_size(
                Vec2::new(ui.available_width(), self.row_height() - 6.0),
                Sense::click(),
            );
            if resp.hovered() {
                ui.painter().rect_filled(rect, CornerRadius::same(6), p.hover);
            }
            paint_type_chip(
                ui,
                Rect::from_min_size(
                    Pos2::new(rect.min.x + 4.0, rect.center().y - 7.0),
                    Vec2::new(14.0, 14.0),
                ),
                &PathBuf::from(r)
                    .extension()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default(),
                false,
                &p,
            );
            ui.painter().text(
                Pos2::new(rect.min.x + 24.0, rect.center().y),
                Align2::LEFT_CENTER,
                ellipsize(ui, &name, 12.0, rect.width() - 30.0),
                FontId::proportional(12.0),
                p.text_muted,
            );
            if resp.clicked() {
                to_open = Some(PathBuf::from(r));
            }
        }
        if let Some(p) = to_open {
            self.open_archive(p);
        }
    }

    fn place_row(
        &self,
        ui: &mut Ui,
        p: &crate::theme::Palette,
        icon: super::icons::Icon,
        label: &str,
    ) -> bool {
        let (rect, resp) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), self.row_height() - 6.0),
            Sense::click(),
        );
        if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(6), p.hover);
        }
        let icon_rect = Rect::from_center_size(
            Pos2::new(rect.min.x + 17.0, rect.center().y),
            Vec2::splat(14.0),
        );
        super::icons::paint(
            ui,
            icon_rect,
            icon,
            if resp.hovered() { p.accent } else { p.text_muted },
            p.sidebar,
            1.3,
        );
        ui.painter().text(
            Pos2::new(rect.min.x + 32.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(12.5),
            p.text,
        );
        resp.clicked()
    }

    // -------------------------------------------------------------------
    // Central area
    // -------------------------------------------------------------------

    pub fn ui_central(&mut self, ctx: &egui::Context) {
        let p = self.palette.clone();
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(p.surface)
                    .inner_margin(egui::Margin::same(0)),
            )
            .show(ctx, |ui| {
                if std::env::var("SUPERZIP_DEBUG_RECTS").is_ok() {
                    let info = format!(
                        "central max={:?} min={:?} avail={:?} cursor={:?}\n",
                        ui.max_rect().max,
                        ui.max_rect().min,
                        ui.available_size(),
                        ui.next_widget_position()
                    );
                    let _ = std::fs::write(
                        std::env::temp_dir().join("superzip-rects.txt"),
                        info,
                    );
                }
                if !self.has_archive() {
                    self.start_screen(ui);
                    return;
                }
                self.breadcrumb_bar(ui);
                if self.settings.list_view == ListViewMode::Details {
                    self.column_header(ui);
                }
                self.file_list(ui);
                if self.settings.show_comment {
                    self.comment_panel(ui);
                }
            });
    }

    fn start_screen(&mut self, ui: &mut Ui) {
        let p = self.palette.clone();
        ui.add_space(ui.available_height() * 0.14);
        ui.vertical_centered(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(96.0, 96.0), Sense::hover());
            ui.painter()
                .rect_filled(rect, CornerRadius::same(22), p.accent_soft);
            let inner = rect.shrink(26.0);
            ui.painter()
                .rect_filled(inner, CornerRadius::same(8), p.accent);
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                "SZ",
                FontId::proportional(26.0),
                p.accent_text,
            );
            ui.add_space(18.0);
            ui.label(
                RichText::new("SuperZip")
                    .size(26.0)
                    .strong()
                    .color(p.text),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Zip, 7z, RAR, TAR, GZ, BZ2, XZ, ZST, LZH, CAB and ISO — one fast, native tool.",
                )
                .size(12.5)
                .color(p.text_muted),
            );
            ui.add_space(22.0);
            ui.horizontal(|ui| {
                let total = 200.0;
                ui.add_space((ui.available_width() - total) * 0.5);
                if super::primary_button(ui, &p, "Open Archive").clicked() {
                    self.open_archive_dialog();
                }
                ui.add_space(8.0);
                if super::ghost_button(ui, &p, "New Archive").clicked() {
                    self.open_create_dialog(Vec::new());
                }
            });
            ui.add_space(28.0);
            ui.label(
                RichText::new("or drop files and archives onto this window")
                    .size(11.5)
                    .color(p.text_faint),
            );
        });

        if !self.settings.recent.is_empty() {
            ui.add_space(24.0);
            let p2 = p.clone();
            ui.horizontal(|ui| {
                ui.add_space(40.0);
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width() - 80.0);
                    super::section_label(ui, &p2, "Recent files");
                    ui.add_space(6.0);
                    let recent = self.settings.recent.clone();
                    let mut open = None;
                    for r in recent.iter().take(6) {
                        let path = PathBuf::from(r);
                        let name = path
                            .file_name()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_else(|| r.clone());
                        let (rect, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width().min(520.0), 30.0),
                            Sense::click(),
                        );
                        if resp.hovered() {
                            ui.painter()
                                .rect_filled(rect, CornerRadius::same(7), p2.hover);
                        }
                        paint_type_chip(
                            ui,
                            Rect::from_min_size(
                                Pos2::new(rect.min.x + 6.0, rect.center().y - 8.0),
                                Vec2::new(16.0, 16.0),
                            ),
                            &path
                                .extension()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_default(),
                            false,
                            &p2,
                        );
                        ui.painter().text(
                            Pos2::new(rect.min.x + 30.0, rect.center().y),
                            Align2::LEFT_CENTER,
                            &name,
                            FontId::proportional(12.5),
                            p2.text,
                        );
                        ui.painter().text(
                            Pos2::new(rect.max.x - 8.0, rect.center().y),
                            Align2::RIGHT_CENTER,
                            ellipsize(ui, r, 11.0, 240.0),
                            FontId::proportional(11.0),
                            p2.text_faint,
                        );
                        if resp.clicked() {
                            open = Some(path.clone());
                        }
                    }
                    if let Some(p) = open {
                        self.open_archive(p);
                    }
                });
            });
        }
    }

    fn breadcrumb_bar(&mut self, ui: &mut Ui) {
        let p = self.palette.clone();
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(0), p.header);
        let mut target: Option<String> = None;
        let mut x = rect.min.x + 10.0;
        let crumbs = self.breadcrumbs();
        let ui_child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(10.0, 4.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        for (i, (path, label)) in crumbs.iter().enumerate() {
            let text = ellipsize(&ui_child, label, 12.0, 180.0);
            let w = text_width_cached(&ui_child, &text, 12.0) + 12.0;
            let chip = Rect::from_min_size(
                Pos2::new(x, rect.min.y + 5.0),
                Vec2::new(w, 26.0),
            );
            let resp = ui_child.interact(chip, egui::Id::new(("crumb", i)), Sense::click());
            if resp.hovered() {
                ui_child
                    .painter()
                    .rect_filled(chip, CornerRadius::same(6), p.hover);
            }
            ui_child.painter().text(
                chip.center(),
                Align2::CENTER_CENTER,
                &text,
                FontId::proportional(12.0),
                if i + 1 == crumbs.len() { p.text } else { p.text_muted },
            );
            if resp.clicked() {
                target = Some(path.clone());
            }
            x += w + 2.0;
            if i + 1 < crumbs.len() {
                ui_child.painter().text(
                    Pos2::new(x + 4.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    "›",
                    FontId::proportional(12.0),
                    p.text_faint,
                );
                x += 12.0;
            }
        }
        if let Some(t) = target {
            self.navigate(t);
        }
        // Right side summary
        let mut text = String::new();
        if let Some(info) = &self.archive {
            let subs = self
                .tree
                .as_ref()
                .and_then(|t| t.node(&self.cwd))
                .map(|n| (n.subdirs.len(), n.files.len(), n.total_size))
                .unwrap_or((0, 0, 0));
            text = format!(
                "{} folder(s), {} file(s) · {}",
                subs.0,
                subs.1,
                format_size(subs.2)
            );
            let _ = info;
        }
        ui.painter().text(
            Pos2::new(rect.max.x - 12.0, rect.center().y),
            Align2::RIGHT_CENTER,
            text,
            FontId::proportional(11.0),
            p.text_faint,
        );
    }

    fn column_header(&mut self, ui: &mut Ui) {
        let p = self.palette.clone();
        let cols = self.details_columns(ui.available_width());
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
        ui.painter().rect_filled(rect, 0, p.header);
        let mut sort_click: Option<SortKey> = None;
        for col in &cols {
            let cell = Rect::from_min_size(
                Pos2::new(rect.min.x + col.x, rect.min.y),
                Vec2::new(col.width, rect.height()),
            );
            let resp = ui.interact(cell, egui::Id::new(("hdr", col.key)), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(cell, 0, p.hover);
            }
            let active = self.sort.key == col.key;
            let arrow = if active {
                if self.sort.ascending {
                    "↑"
                } else {
                    "↓"
                }
            } else {
                ""
            };
            let label = if col.numeric {
                format!("{arrow} {}", col.label)
            } else {
                format!("{} {}", col.label, arrow)
            };
            let align = if col.numeric {
                Align2::RIGHT_CENTER
            } else {
                Align2::LEFT_CENTER
            };
            let pos = if col.numeric {
                Pos2::new(cell.max.x - 8.0, cell.center().y)
            } else {
                Pos2::new(cell.min.x + 6.0, cell.center().y)
            };
            ui.painter().text(
                pos,
                align,
                label.trim(),
                FontId::proportional(11.0),
                if active { p.text } else { p.text_faint },
            );
            if resp.clicked() {
                sort_click = Some(col.key);
            }
        }
        if let Some(k) = sort_click {
            self.set_sort(k);
        }
        // Bottom border
        ui.painter().rect_filled(
            Rect::from_min_size(
                Pos2::new(rect.min.x, rect.max.y - 1.0),
                Vec2::new(rect.width(), 1.0),
            ),
            0,
            p.border,
        );
    }

    fn details_columns(&self, width: f32) -> Vec<Column> {
        let c = &self.settings.columns;
        let mut cols = Vec::new();
        let mut fixed = 26.0; // chip
        let mut specs: Vec<(SortKey, &'static str, f32, bool)> = Vec::new();
        specs.push((SortKey::Size, "Original", 82.0, true));
        specs.push((SortKey::Packed, "Compressed", 84.0, true));
        if c.kind {
            specs.push((SortKey::Kind, "Type", 62.0, false));
        }
        specs.push((SortKey::Modified, "Modified", 112.0, false));
        if c.method {
            specs.push((SortKey::Method, "Method", 92.0, false));
        }
        if c.encryption {
            specs.push((SortKey::Encryption, "Encrypted", 76.0, false));
        }
        if c.crc {
            specs.push((SortKey::Crc, "CRC", 74.0, true));
        }
        if c.attributes {
            specs.push((SortKey::Attributes, "Attr", 48.0, false));
        }
        for (_k, _l, w, _numeric) in &specs {
            fixed += *w;
        }
        let name_w = (width - fixed - 12.0).max(120.0);
        cols.push(Column {
            key: SortKey::Name,
            label: "Name",
            x: 30.0,
            width: name_w,
            numeric: false,
        });
        let mut x = 30.0 + name_w;
        for (k, l, w, numeric) in specs {
            cols.push(Column {
                key: k,
                label: l,
                x,
                width: w,
                numeric,
            });
            x += w;
        }
        cols
    }

    fn file_list(&mut self, ui: &mut Ui) {
        let p = self.palette.clone();
        let row_h = self.row_height();
        match self.settings.list_view {
            ListViewMode::Details => self.list_details(ui, &p, row_h),
            ListViewMode::List => self.list_plain(ui, &p, row_h),
            ListViewMode::Icons | ListViewMode::LargeIcons => self.list_icons(ui, &p),
        }
    }

    fn list_details(&mut self, ui: &mut Ui, p: &crate::theme::Palette, row_h: f32) {
        let cols = self.details_columns(ui.available_width());
        let total = self.rows.len();
        if total == 0 {
            self.empty_folder(ui);
            return;
        }
        let mut clicks: Vec<(usize, bool, bool)> = Vec::new();
        let mut double: Option<usize> = None;
        let mut menu_row: Option<usize> = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, row_h, total, |ui, range| {
                for i in range {
                    let (rect, resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), row_h),
                        Sense::click(),
                    );
                    let key = self.row_key(i);
                    let selected = key.as_ref().map(|k| self.selection.contains(k)).unwrap_or(false);
                    let zebra = self.settings.show_grid && i % 2 == 1;
                    self.paint_row_bg(ui, rect, p, selected, resp.hovered(), zebra);
                    self.paint_row_content(ui, rect, p, i, &cols);
                    if self.settings.show_grid {
                        ui.painter().rect_filled(
                            Rect::from_min_size(
                                Pos2::new(rect.min.x, rect.max.y - 1.0),
                                Vec2::new(rect.width(), 1.0),
                            ),
                            0,
                            p.border,
                        );
                    }
                    if resp.clicked() {
                        let mods = ui.input(|inp| (inp.modifiers.shift, inp.modifiers.ctrl || inp.modifiers.command));
                        clicks.push((i, mods.0, mods.1));
                    }
                    if resp.double_clicked() {
                        double = Some(i);
                    }
                    if resp.secondary_clicked() {
                        menu_row = Some(i);
                    }
                    let ctx_menu = resp.context_menu(|ui| {
                        self.row_context_menu(ui, i);
                    });
                    let _ = ctx_menu;
                }
            });

        for (i, shift, ctrl) in clicks {
            self.select_row(i, shift, ctrl);
        }
        if let Some(i) = double {
            self.activate_row(i);
        }
        if let Some(i) = menu_row {
            if !self.selection.is_empty() {
                let key = self.row_key(i);
                if let Some(k) = key {
                    if !self.selection.contains(&k) {
                        self.selection.clear();
                        self.selection.insert(k);
                    }
                }
            }
        }
        if self.settings.single_click_open {
            if let Some(i) = self.last_clicked_row {
                let _ = i;
            }
        }
    }

    fn list_plain(&mut self, ui: &mut Ui, p: &crate::theme::Palette, row_h: f32) {
        let total = self.rows.len();
        if total == 0 {
            self.empty_folder(ui);
            return;
        }
        let mut clicks = Vec::new();
        let mut double = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, row_h, total, |ui, range| {
                for i in range {
                    let (rect, resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), row_h),
                        Sense::click(),
                    );
                    let key = self.row_key(i);
                    let selected = key.as_ref().map(|k| self.selection.contains(k)).unwrap_or(false);
                    self.paint_row_bg(ui, rect, p, selected, resp.hovered(), false);
                    let (name, is_dir, ext) = self.row_identity(i);
                    let chip = Rect::from_min_size(
                        Pos2::new(rect.min.x + 8.0, rect.center().y - 8.0),
                        Vec2::new(16.0, 16.0),
                    );
                    paint_type_chip(ui, chip, &ext, is_dir, p);
                    ui.painter().text(
                        Pos2::new(chip.max.x + 8.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        ellipsize(ui, &name, 12.5, rect.width() - 60.0),
                        FontId::proportional(12.5),
                        p.text,
                    );
                    if resp.clicked() {
                        let mods = ui.input(|inp| (inp.modifiers.shift, inp.modifiers.ctrl));
                        clicks.push((i, mods.0, mods.1));
                    }
                    if resp.double_clicked() {
                        double = Some(i);
                    }
                    let _ = resp.context_menu(|ui| self.row_context_menu(ui, i));
                }
            });
        for (i, shift, ctrl) in clicks {
            self.select_row(i, shift, ctrl);
        }
        if let Some(i) = double {
            self.activate_row(i);
        }
    }

    fn list_icons(&mut self, ui: &mut Ui, p: &crate::theme::Palette) {
        let large = self.settings.list_view == ListViewMode::LargeIcons;
        let cell = if large { Vec2::new(132.0, 128.0) } else { Vec2::new(104.0, 100.0) };
        let total = self.rows.len();
        if total == 0 {
            self.empty_folder(ui);
            return;
        }
        let width = ui.available_width();
        let per_row = ((width - 8.0) / cell.x).floor().max(1.0) as usize;
        let rows = total.div_ceil(per_row);
        let mut clicks = Vec::new();
        let mut double = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, cell.y, rows, |ui, range| {
                for row in range {
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        for col in 0..per_row {
                            let i = row * per_row + col;
                            if i >= total {
                                break;
                            }
                            let (rect, resp) =
                                ui.allocate_exact_size(cell - Vec2::new(6.0, 4.0), Sense::click());
                            let key = self.row_key(i);
                            let selected = key
                                .as_ref()
                                .map(|k| self.selection.contains(k))
                                .unwrap_or(false);
                            if selected || resp.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(8),
                                    if selected { p.selection } else { p.hover },
                                );
                            }
                            let (name, is_dir, ext) = self.row_identity(i);
                            let glyph_size = if large { 54.0 } else { 40.0 };
                            let g = Rect::from_center_size(
                                Pos2::new(rect.center().x, rect.min.y + 16.0 + glyph_size * 0.5),
                                Vec2::new(glyph_size, glyph_size),
                            );
                            paint_grid_glyph(ui, g, &ext, is_dir, p);
                            let label = ellipsize(ui, &name, 11.5, rect.width() - 8.0);
                            ui.painter().text(
                                Pos2::new(rect.center().x, g.max.y + 14.0),
                                Align2::CENTER_CENTER,
                                label,
                                FontId::proportional(11.5),
                                p.text,
                            );
                            if resp.clicked() {
                                let mods =
                                    ui.input(|inp| (inp.modifiers.shift, inp.modifiers.ctrl));
                                clicks.push((i, mods.0, mods.1));
                            }
                            if resp.double_clicked() {
                                double = Some(i);
                            }
                            let _ = resp.context_menu(|ui| self.row_context_menu(ui, i));
                        }
                    });
                }
            });
        for (i, shift, ctrl) in clicks {
            self.select_row(i, shift, ctrl);
        }
        if let Some(i) = double {
            self.activate_row(i);
        }
    }

    fn empty_folder(&mut self, ui: &mut Ui) {
        let p = self.palette.clone();
        if !self.filter.trim().is_empty() || (self.find.active && !self.find.query.trim().is_empty()) {
            super::empty_state(ui, &p, "No matches", "Try a different search term.");
        } else {
            super::empty_state(ui, &p, "This folder is empty", "Drag files here to add them.");
        }
    }

    fn row_identity(&self, i: usize) -> (String, bool, String) {
        let Some(row) = self.rows.get(i) else {
            return (String::new(), false, String::new());
        };
        match row {
            ListRow::Dir { name, .. } => (name.clone(), true, String::new()),
            ListRow::File(idx) => {
                if let Some(info) = &self.archive {
                    if let Some(e) = info.entries.iter().find(|e| e.index == *idx) {
                        return (e.base_name().to_string(), e.is_dir, e.ext());
                    }
                }
                (String::new(), false, String::new())
            }
            ListRow::Up => ("..".into(), true, String::new()),
        }
    }

    fn paint_row_bg(
        &self,
        ui: &Ui,
        rect: Rect,
        p: &crate::theme::Palette,
        selected: bool,
        hovered: bool,
        zebra: bool,
    ) {
        if selected {
            ui.painter().rect_filled(rect, 0, p.selection);
            ui.painter().rect_filled(
                Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height())),
                0,
                p.accent,
            );
        } else if hovered {
            ui.painter().rect_filled(rect, 0, p.hover);
        } else if zebra {
            ui.painter().rect_filled(rect, 0, p.surface_alt);
        }
    }

    fn paint_row_content(
        &self,
        ui: &Ui,
        rect: Rect,
        p: &crate::theme::Palette,
        i: usize,
        cols: &[Column],
    ) {
        let row = &self.rows[i];
        let info = self.archive.as_ref();
        let (name, is_dir, _ext) = self.row_identity(i);
        // chip
        let chip = Rect::from_min_size(
            Pos2::new(rect.min.x + 8.0, rect.center().y - 8.0),
            Vec2::new(16.0, 16.0),
        );
        let entry: Option<&Entry> = match row {
            ListRow::File(idx) => info.and_then(|a| a.entries.iter().find(|e| e.index == *idx)),
            _ => None,
        };
        let ext = entry.map(|e| e.ext()).unwrap_or_default();
        if matches!(row, ListRow::Up) {
            super::icons::paint(
                ui,
                chip,
                super::icons::Icon::ArrowUp,
                p.text_faint,
                p.surface,
                1.4,
            );
        } else {
            paint_type_chip(ui, chip, &ext, is_dir, p);
        }
        let is_up = matches!(row, ListRow::Up);
        for col in cols {
            let cell = Rect::from_min_size(
                Pos2::new(rect.min.x + col.x, rect.min.y),
                Vec2::new(col.width, rect.height()),
            );
            let (text, color) = if is_up && col.key != SortKey::Name {
                (String::new(), p.text_faint)
            } else {
                match col.key {
                SortKey::Name => {
                    let label = ellipsize(ui, &name, 12.5, col.width - 10.0);
                    (label, p.text)
                }
                SortKey::Size => match row {
                    ListRow::Dir { size, .. } => (
                        if *size > 0 {
                            format_size(*size)
                        } else {
                            String::new()
                        },
                        p.text_muted,
                    ),
                    _ => (
                        entry.map(|e| format_size(e.size)).unwrap_or_default(),
                        p.text_muted,
                    ),
                },
                SortKey::Packed => (
                    entry
                        .map(|e| {
                            if e.is_dir || e.packed == 0 {
                                String::new()
                            } else {
                                format_size(e.packed)
                            }
                        })
                        .unwrap_or_default(),
                    p.text_muted,
                ),
                SortKey::Encryption => (
                    entry
                        .and_then(|e| e.enc_method.clone())
                        .unwrap_or_else(|| {
                            if entry.map(|e| e.encrypted).unwrap_or(false) {
                                "AES".to_string()
                            } else {
                                String::new()
                            }
                        }),
                    if entry.map(|e| e.encrypted).unwrap_or(false) {
                        p.warning
                    } else {
                        p.text_faint
                    },
                ),
                SortKey::Kind => (entry.map(|e| e.kind_label()).unwrap_or("Folder".into()), p.text_faint),
                SortKey::Modified => (
                    match row {
                        ListRow::Dir { modified, .. } => format_datetime(modified),
                        _ => format_datetime(&entry.and_then(|e| e.modified)),
                    },
                    p.text_faint,
                ),
                SortKey::Method => (entry.map(|e| e.method.clone()).unwrap_or_default(), p.text_faint),
                SortKey::Crc => (format_crc(entry.and_then(|e| e.crc)), p.text_faint),
                SortKey::Attributes => (
                    entry.map(|e| e.attributes_text()).unwrap_or_default(),
                    p.text_faint,
                ),
                }
            };
            let pos = if col.numeric {
                Pos2::new(cell.max.x - 8.0, cell.center().y)
            } else {
                Pos2::new(cell.min.x + 2.0, cell.center().y)
            };
            if !text.is_empty() {
                ui.painter().text(
                    pos,
                    if col.numeric {
                        Align2::RIGHT_CENTER
                    } else {
                        Align2::LEFT_CENTER
                    },
                    &text,
                    FontId::proportional(if col.key == SortKey::Name { 12.5 } else { 11.5 }),
                    color,
                );
            }
        }
    }

    fn select_row(&mut self, i: usize, shift: bool, ctrl: bool) {
        let Some(key) = self.row_key(i) else { return };
        if shift {
            if let Some(anchor) = self.selection_anchor {
                let (a, b) = if anchor <= i { (anchor, i) } else { (i, anchor) };
                for idx in a..=b {
                    if let Some(k) = self.row_key(idx) {
                        self.selection.insert(k);
                    }
                }
            } else {
                self.selection.insert(key);
                self.selection_anchor = Some(i);
            }
        } else if ctrl {
            if !self.selection.remove(&key) {
                self.selection.insert(key);
            }
            self.selection_anchor = Some(i);
        } else {
            self.selection.clear();
            self.selection.insert(key);
            self.selection_anchor = Some(i);
        }
        self.last_clicked_row = Some(i);
        if self.settings.single_click_open {
            // handled on double click anyway
        }
    }

    fn activate_row(&mut self, i: usize) {
        let row = self.rows.get(i).cloned();
        match row {
            Some(ListRow::Dir { path, .. }) => self.navigate(path),
            Some(ListRow::Up) => self.go_up(),
            Some(ListRow::File(_)) => {
                self.open_selected();
            }
            None => {}
        }
    }

    fn row_context_menu(&mut self, ui: &mut Ui, i: usize) {
        let key = self.row_key(i);
        let is_dir = matches!(self.rows.get(i), Some(ListRow::Dir { .. }) | Some(ListRow::Up));
        if let Some(k) = &key {
            if !self.selection.contains(k) {
                self.selection.clear();
                self.selection.insert(k.clone());
            }
        }
        if ui.button("Open\tEnter").clicked() {
            ui.close();
            self.activate_row(i);
        }
        if ui.button("Extract Selected…").clicked() {
            ui.close();
            self.open_extract_dialog(false);
        }
        if ui.button("Extract to Folder…").clicked() {
            ui.close();
            self.extract_here(false);
        }
        ui.separator();
        let can_mod = self.can_modify();
        if ui
            .add_enabled(can_mod, egui::Button::new("Rename…\tF2"))
            .clicked()
        {
            ui.close();
            self.rename_selected();
        }
        if ui
            .add_enabled(can_mod, egui::Button::new("Add File…\tIns"))
            .clicked()
        {
            ui.close();
            self.add_files_pressed();
        }
        if ui
            .add_enabled(can_mod, egui::Button::new("Delete\tDel"))
            .clicked()
        {
            ui.close();
            self.delete_selected();
        }
        ui.separator();
        if ui.button("Select All\tCtrl+A").clicked() {
            ui.close();
            self.select_all();
        }
        if ui.button("Copy Name").clicked() {
            ui.close();
            if let Some(k) = key {
                ui.ctx().copy_text(k);
            }
        }
        let _ = is_dir;
    }

    fn comment_panel(&mut self, ui: &mut Ui) {
        let p = self.palette.clone();
        ui.add_space(2.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
        ui.painter().rect_filled(rect, 0, p.border);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            super::section_label(ui, &p, "Archive comment");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(10.0);
                if super::ghost_button(ui, &p, "Edit").clicked() {
                    self.dialogs.comment = true;
                }
            });
        });
        let text = self
            .archive
            .as_ref()
            .and_then(|a| a.comment.clone())
            .unwrap_or_else(|| "No comment".into());
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.label(RichText::new(text).size(11.5).color(p.text_muted));
        });
        ui.add_space(6.0);
    }

    // -------------------------------------------------------------------
    // Preview panel
    // -------------------------------------------------------------------

    pub fn ui_preview_panel(&mut self, ctx: &egui::Context) {
        let p = self.palette.clone();
        egui::SidePanel::right("preview")
            .resizable(true)
            .default_width(280.0)
            .width_range(200.0..=520.0)
            .frame(
                egui::Frame::new()
                    .fill(p.surface_alt)
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ctx, |ui| {
                super::section_label(ui, &p, "Preview");
                ui.add_space(8.0);
                let Some(prev) = &self.preview else {
                    ui.label(
                        RichText::new("Select a file to preview it")
                            .size(11.5)
                            .color(p.text_faint),
                    );
                    return;
                };
                ui.label(
                    RichText::new(&prev.name)
                        .size(11.5)
                        .color(p.text_muted),
                );
                ui.add_space(8.0);
                let avail = ui.available_size();
                if let Some(tex) = &prev.texture {
                    let [w, h] = prev.size;
                    let ratio = w as f32 / h.max(1) as f32;
                    let mut size = Vec2::new(avail.x, avail.x / ratio);
                    if size.y > avail.y - 40.0 {
                        size = Vec2::new((avail.y - 40.0) * ratio, avail.y - 40.0);
                    }
                    ui.centered_and_justified(|ui| {
                        ui.add(egui::Image::new((tex.id(), size)));
                    });
                } else if let Some(err) = &prev.error {
                    ui.colored_label(p.danger, RichText::new(err).size(11.5));
                } else {
                    // File info block
                    if let Some(info) = &self.archive {
                        if let Some(e) = info.find(&prev.name) {
                            super::kv_line(ui, &p, "Size", &format_size(e.size));
                            super::kv_line(ui, &p, "Compressed", &format_size(e.packed));
                            super::kv_line(
                                ui,
                                &p,
                                "Ratio",
                                &crate::model::format_ratio(e.packed, e.size),
                            );
                            super::kv_line(ui, &p, "Method", &e.method);
                            if e.encrypted {
                                super::kv_line(
                                    ui,
                                    &p,
                                    "Encryption",
                                    e.enc_method.as_deref().unwrap_or("Yes"),
                                );
                            }
                            super::kv_line(ui, &p, "CRC", &format_crc(e.crc));
                            super::kv_line(ui, &p, "Modified", &format_datetime(&e.modified));
                            super::kv_line(ui, &p, "Type", &e.kind_label());
                            if !e.attributes_text().is_empty() {
                                super::kv_line(ui, &p, "Attributes", &e.attributes_text());
                            }
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("No preview available for this file type")
                                    .size(11.0)
                                    .color(p.text_faint),
                            );
                        }
                    }
                }
            });
    }

    // -------------------------------------------------------------------
    // Status bar
    // -------------------------------------------------------------------

    pub fn ui_status_bar(&mut self, ctx: &egui::Context) {
        if !self.settings.show_status_bar {
            return;
        }
        let p = self.palette.clone();
        egui::TopBottomPanel::bottom("statusbar")
            .exact_height(28.0)
            .frame(
                egui::Frame::new()
                    .fill(p.header)
                    .inner_margin(egui::Margin::symmetric(10, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let summary = match (&self.archive, &self.tree) {
                        (Some(info), Some(tree)) => summary_line(info, tree),
                        _ => "Ready".to_string(),
                    };
                    ui.label(RichText::new(summary).size(11.0).color(p.text_muted));
                    let sel = self.selection_summary();
                    if !sel.is_empty() {
                        ui.label(RichText::new("·").size(11.0).color(p.text_faint));
                        ui.label(RichText::new(sel).size(11.0).color(p.accent));
                    }
                    if !self.status_text.is_empty() {
                        ui.label(RichText::new("·").size(11.0).color(p.text_faint));
                        ui.label(
                            RichText::new(&self.status_text)
                                .size(11.0)
                                .color(p.danger),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new(340.0, 22.0),
                            Layout::right_to_left(Align::Center),
                            |ui| {
                                if let Some(info) = self.archive.as_ref() {
                                    if info.volumes.len() > 1 {
                                        ui.label(
                                            RichText::new(format!(
                                                "{} volumes",
                                                info.volumes.len()
                                            ))
                                            .size(10.0)
                                            .color(p.warning),
                                        );
                                    }
                                    let free = crate::engine::free_space(&info.path);
                                    if let Some(free) = free {
                                        ui.label(
                                            RichText::new(format!(
                                                "Free: {}",
                                                format_size(free)
                                            ))
                                            .size(10.0)
                                            .color(p.text_faint),
                                        );
                                    }
                                }
                                if let Some(fmt) = self.archive_format() {
                                    ui.label(
                                        RichText::new(fmt.display_name())
                                            .size(10.0)
                                            .color(p.text_faint),
                                    );
                                }
                            },
                        );
                    });
                });
            });
    }

    // -------------------------------------------------------------------
    // Overlays
    // -------------------------------------------------------------------

    pub fn ui_toast(&mut self, ctx: &egui::Context) {
        let Some(toast) = &self.toast else { return };
        if std::time::Instant::now() > toast.until {
            self.toast = None;
            return;
        }
        let p = self.palette.clone();
        let error = toast.error;
        let text = toast.text.clone();
        egui::Area::new(egui::Id::new("toast"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, [0.0, -46.0])
            .show(ctx, |ui| {
                let bg = if error { p.danger } else { p.surface };
                egui::Frame::new()
                    .fill(bg)
                    .stroke(Stroke::new(1.0_f32, if error { p.danger } else { p.border_strong }))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(14, 9))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(&text)
                                .size(12.0)
                                .color(if error { Color32::WHITE } else { p.text }),
                        );
                    });
            });
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }

    pub fn ui_confirm(&mut self, ctx: &egui::Context) {
        let Some(confirm) = self.confirm.take() else { return };
        let p = self.palette.clone();
        let mut keep = true;
        let mut confirmed = false;
        let (closed, _) = super::dialog(ctx, "confirm", &confirm.title, &p, 420.0, |ui| {
            ui.label(RichText::new(&confirm.message).size(12.5).color(p.text));
            super::dialog_footer(ui, &p, |ui| {
                if super::primary_button(ui, &p, "Yes").clicked() {
                    confirmed = true;
                }
                ui.add_space(6.0);
                if super::ghost_button(ui, &p, "No").clicked() {
                    keep = false;
                }
            });
        });
        if closed {
            keep = false;
        }
        if confirmed {
            match confirm.action.clone() {
                crate::app::ConfirmAction::DeleteArchive => {
                    if let Some(info) = &self.archive {
                        let path = info.path.clone();
                        let volumes = info.volumes.clone();
                        let _ = std::fs::remove_file(&path);
                        for v in volumes {
                            if v != path {
                                let _ = std::fs::remove_file(v);
                            }
                        }
                        self.close_archive();
                        self.toast("The archive file has been deleted", false);
                    }
                }
                crate::app::ConfirmAction::CloseArchive => self.close_archive(),
                crate::app::ConfirmAction::DeleteEntries(names) => self.perform_delete(names),
                crate::app::ConfirmAction::ResetSettings => {
                    self.settings = crate::settings::Settings::default();
                    self.apply_settings(ctx);
                }
                crate::app::ConfirmAction::Quit => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close)
                }
            }
        } else if keep {
            self.confirm = Some(confirm);
        }
    }

    pub fn ui_progress_overlay(&mut self, ctx: &egui::Context) {
        let Some(progress) = &self.job else { return };
        let p = self.palette.clone();
        let fraction = progress.fraction();
        let current = progress
            .current
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let title = progress
            .title
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "Working".into());
        let elapsed = progress.elapsed();
        let files_done = progress
            .files_done
            .load(std::sync::atomic::Ordering::Relaxed);
        let files_total = progress
            .files_total
            .load(std::sync::atomic::Ordering::Relaxed);
        let bytes_done = progress
            .bytes_done
            .load(std::sync::atomic::Ordering::Relaxed);
        let paused = progress.paused.load(std::sync::atomic::Ordering::Relaxed);

        egui::Area::new(egui::Id::new("progress_dim"))
            .order(egui::Order::Middle)
            .anchor(Align2::LEFT_TOP, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.painter().rect_filled(
                    ctx.content_rect(),
                    0,
                    if p.dark {
                        Color32::from_black_alpha(140)
                    } else {
                        Color32::from_black_alpha(60)
                    },
                );
            });
        egui::Window::new("progress")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(460.0)
            .min_width(460.0)
            .frame(
                egui::Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.border_strong))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ctx, |ui| {
                ui.set_width(440.0);
                ui.label(RichText::new(title).size(15.0).strong().color(p.text));
                ui.add_space(10.0);
                ui.label(
                    RichText::new(ellipsize(ui, &current, 11.5, 430.0))
                        .size(11.5)
                        .color(p.text_muted),
                );
                ui.add_space(8.0);
                let (rect, _) = ui
                    .allocate_exact_size(Vec2::new(ui.available_width(), 8.0), Sense::hover());
                super::paint_progress(ui, rect, fraction, &p);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{:.0}%", fraction * 100.0))
                            .size(12.0)
                            .strong()
                            .color(p.accent),
                    );
                    ui.label(
                        RichText::new(format!(
                            "{} / {} files · {} · {:.1}s",
                            files_done,
                            files_total,
                            format_size(bytes_done),
                            elapsed
                        ))
                        .size(11.0)
                        .color(p.text_faint),
                    );
                });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let stop = super::danger_button(ui, &p, "Stop");
                        if stop.clicked() {
                            progress
                                .cancel
                                .store(true, std::sync::atomic::Ordering::SeqCst);
                        }
                        ui.add_space(8.0);
                        let label = if paused { "Resume" } else { "Pause" };
                        if super::ghost_button(ui, &p, label).clicked() {
                            let now = paused;
                            progress
                                .paused
                                .store(!now, std::sync::atomic::Ordering::SeqCst);
                        }
                    });
                });
            });
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
}

#[derive(Clone)]
struct Column {
    key: SortKey,
    label: &'static str,
    x: f32,
    width: f32,
    numeric: bool,
}

fn text_width_cached(ui: &Ui, text: &str, size: f32) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(size), Color32::WHITE)
        .size()
        .x
}

fn shorten_path(path: &str, max: usize) -> String {
    if path.chars().count() <= max {
        return path.to_string();
    }
    let tail: String = path
        .chars()
        .rev()
        .take(max.saturating_sub(3))
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    format!("…{tail}")
}

fn home_subdir(label: &str) -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))?;
    let p = match label {
        "Desktop" => crate::app::desktop_dir().unwrap_or_else(|| home.join("Desktop")),
        "Documents" => home.join("Documents"),
        "Downloads" => home.join("Downloads"),
        _ => home.clone(),
    };
    if p.exists() {
        Some(p)
    } else {
        Some(home)
    }
}
