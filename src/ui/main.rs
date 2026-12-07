//! Main window chrome: menu bar, toolbar, sidebar, file list, status bar.

use std::path::PathBuf;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke,
    Ui, Vec2,
};

use super::anim;
use super::{ellipsize, hover_fill, paint_grid_glyph, paint_type_chip};
use crate::app::{single_stem, summary_line, App, Lightbox, ListRow, PreviewState};
use crate::preview::{classify, Kind};
use crate::engine::text::CODEPAGES;
use crate::format::Format;
use crate::model::{format_crc, format_datetime, format_size, Entry, SortKey};
use crate::settings::{Accent, ListViewMode, ThemeMode, ToolbarSize};
use crate::{tk, tr, trf};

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
 super::dir_root(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.add_space(2.0);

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

                    ui.with_layout(crate::ui::end_to_start(Align::Center), |ui| {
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
                        let label = if self.dark { tr!("Switch to light theme") } else { tr!("Switch to dark theme") };
                        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
                        if resp
                            .on_hover_text(label)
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
                        gear.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr!("Settings")));
                        if gear.on_hover_text(tr!("Settings (F5)")).clicked() {
                            self.dialogs.settings = true;
                        }
                        // Quick filter
                        {
                            let mut filter = self.filter.clone();
                            let width = 190.0;
                            ui.add_sized(
                                Vec2::new(width, 24.0),
                                egui::TextEdit::singleline(&mut filter)
                                    .hint_text(tr!("Search files…"))
                                    .margin(egui::Margin::symmetric(8, 3)),
                            );
                            if filter != self.filter {
                                self.filter = filter;
                            }
                        }
                        ui.add_space(2.0);
                    });
                });
            })
});
    }

    fn menu_file(&mut self, ui: &mut Ui) {
        if super::mi(ui, "Open Archive…\tCtrl+O").clicked() {
            ui.close();
            self.open_archive_dialog();
        }
        super::submenu(ui, "Recent Files", |ui| {
            super::menu_enter(ui);
            if self.settings.recent.is_empty() {
                ui.label(RichText::new(tr!("No Recent Files")).color(self.palette.text_muted));
            } else {
                let recent = self.settings.recent.clone();
                for (i, r) in recent.iter().enumerate() {
                    let name = PathBuf::from(r)
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| r.clone());
                    if super::menu_row(ui, Some(super::icons::Icon::Archive), &format!("{name}\t{}", shorten_path(r, 46)), super::MenuMark::None, true)
                        .clicked()
                    {
                        ui.close();
                        self.open_archive(PathBuf::from(r));
                    }
                    let _ = i;
                }
                super::menu_sep(ui);
                if super::mi(ui, "Clear History").clicked() {
                    self.settings.clear_recent();
                    ui.close();
                }
            }
        });
        super::menu_sep(ui);
        if super::mi_enabled(ui, self.has_archive(), "Close Archive\tF4")
            .clicked()
        {
            ui.close();
            self.close_archive();
        }
        if super::mi(ui, "New Archive…\tCtrl+N").clicked() {
            ui.close();
            self.open_create_dialog(Vec::new());
        }
        if super::mi(ui, "New Window\tCtrl+Shift+N").clicked() {
            ui.close();
            self.open_new_window();
        }
        super::menu_sep(ui);
        if super::mi_enabled(ui, self.has_archive(), "Save As…")
            .clicked()
        {
            ui.close();
            self.save_as();
        }
        if super::mi_enabled(ui, self.can_modify(), "Delete Archive")
            .clicked()
        {
            ui.close();
            self.confirm = Some(crate::app::Confirm {
                title: tr!("Delete Archive").into(),
                message: tr!("The archive file will be deleted. Do you want to delete this file?")
                    .into(),
                action: crate::app::ConfirmAction::DeleteArchive,
            });
        }
        if super::mi_enabled(ui, self.has_archive(), "Open Archive Location")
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
        super::menu_sep(ui);
        if super::mi_enabled(ui, self.has_archive() && !self.busy(), "Test Archive\tCtrl+T")
            .clicked()
        {
            ui.close();
            self.test_archive();
        }
        if super::mi_enabled(ui, self.has_archive() && !self.busy(), "Antimalware Scan\tCtrl+I")
            .clicked()
        {
            ui.close();
            self.scan_archive();
        }
        super::menu_sep(ui);
        if super::mi_enabled(ui, self.can_extract(), "Extract File…\tCtrl+E")
            .clicked()
        {
            ui.close();
            self.open_extract_dialog(false);
        }
        super::menu_sep(ui);
        if super::mi(ui, "Exit\tAlt+F4").clicked() {
            ui.close();
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn menu_edit(&mut self, ui: &mut Ui) {
        if super::mi_enabled(ui, self.can_modify() && self.selection.len() == 1, "Rename File\tF2")
            .clicked()
        {
            ui.close();
            self.rename_selected();
        }
        if super::mi_enabled(ui, self.can_modify() && !self.busy(), "Add File…\tIns")
            .clicked()
        {
            ui.close();
            self.add_files_pressed();
        }
        if super::mi_enabled(ui, self.can_modify() && !self.selection.is_empty() && !self.busy(), "Delete File\tDel")
            .clicked()
        {
            ui.close();
            self.delete_selected();
        }
        super::menu_sep(ui);
        if super::mi_enabled(ui, self.can_modify(), "Archive Comment")
            .clicked()
        {
            ui.close();
            self.open_comment_editor();
        }
        super::menu_sep(ui);
        if super::mi(ui, "Select All\tCtrl+A").clicked() {
            ui.close();
            self.select_all();
        }
        if super::mi(ui, "Find Files…\tCtrl+F").clicked() {
            ui.close();
            self.dialogs.find = true;
            self.find.active = true;
        }
        if super::mi_enabled(ui, self.has_archive(), "Copy Path to Clipboard")
            .clicked()
        {
            ui.close();
            if let Some(info) = &self.archive {
                ui.ctx().copy_text(info.path.to_string_lossy().to_string());
            }
        }
    }

    fn menu_view(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        if super::mi_enabled(ui, self.has_archive(), "Start Screen\tF6")
            .clicked()
        {
            ui.close();
            self.close_archive();
        }
        let mut tree = self.settings.show_tree;
        if super::mi_check(ui, &mut tree, "TreeView Control\tF7").changed() {
            self.settings.show_tree = tree;
        }
        let mut comment = self.settings.show_comment_pane;
        if super::mi_check(ui, &mut comment, "Archive Comment").changed() {
            self.settings.show_comment_pane = comment;
        }
        let mut preview = self.settings.show_preview;
        if super::mi_check(ui, &mut preview, "Preview Pane\tSpace").changed() {
            self.settings.show_preview = preview;
        }
        let mut status = self.settings.show_status_bar;
        if super::mi_check(ui, &mut status, "Status Bar").changed() {
            self.settings.show_status_bar = status;
        }
        super::submenu(ui, "Toolbar", |ui| {
            super::menu_enter(ui);
            for size in [ToolbarSize::Large, ToolbarSize::Small, ToolbarSize::Hidden] {
                let selected = self.settings.show_toolbar == size;
                if super::mi_radio(ui, selected, size.label()).clicked() {
                    self.settings.show_toolbar = size;
                    ui.close();
                }
            }
        });
        super::submenu(ui, "File List", |ui| {
            super::menu_enter(ui);
            for view in ListViewMode::ALL {
                let selected = self.settings.list_view == view;
                if super::mi_radio(ui, selected, view.label()).clicked() {
                    self.settings.set_view(view);
                    ui.close();
                }
            }
        });
        super::submenu(ui, "Columns", |ui| {
            self.columns_menu(ui);
        });
        super::menu_sep(ui);
        let mut grid = self.settings.show_grid;
        if super::mi_check(ui, &mut grid, "Show gridlines").changed() {
            self.settings.show_grid = grid;
        }
        let mut full = self.settings.full_row_select;
        if super::mi_check(ui, &mut full, "Full row select").changed() {
            self.settings.full_row_select = full;
        }
        let mut one = self.settings.single_click_open;
        if super::mi_check(ui, &mut one, "Single-click to open an item").changed() {
            self.settings.single_click_open = one;
        }
        let mut dotdot = self.settings.show_dotdot;
        if super::mi_check(ui, &mut dotdot, "Show [..] folder in archive").changed() {
            self.settings.show_dotdot = dotdot;
            self.rows_signature.clear();
        }
        super::menu_sep(ui);
        super::submenu(ui, "Code Page", |ui| {
            super::menu_enter(ui);
            for (code, label) in CODEPAGES {
                let selected = self.codepage == *code;
                if super::mi_radio(ui, selected, *label).clicked() {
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
        if super::mi(ui, "Repair Archive…").clicked() {
            ui.close();
            self.open_repair_dialog();
        }
        if super::mi_enabled(ui, self.has_archive(), "Password Recovery…")
            .clicked()
        {
            ui.close();
            self.open_recover_dialog();
        }
        if super::mi(ui, "Password Manager…").clicked() {
            ui.close();
            self.open_passman();
        }
        super::menu_sep(ui);
        if super::mi(ui, "SFX Settings…").clicked() {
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
        if super::mi(ui, "Settings…\tF5").clicked() {
            ui.close();
            self.dialogs.settings = true;
        }
        super::submenu(ui, "Theme", |ui| {
            super::menu_enter(ui);
            for mode in [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark] {
                let selected = self.settings.theme_mode == mode;
                if super::mi_radio(ui, selected, mode.label()).clicked() {
                    self.set_theme(mode, ctx);
                    ui.close();
                }
            }
        });
        super::submenu(ui, "Accent Colour", |ui| {
            super::menu_enter(ui);
            for accent in Accent::ALL {
                let selected = self.settings.accent == *accent;
                let resp = super::mi_radio(ui, selected, accent.label());
                let rgb = if self.dark { accent.dark_rgb() } else { accent.light_rgb() };
                let sw = Rect::from_center_size(Pos2::new(resp.rect.min.x + 36.0, resp.rect.center().y), Vec2::splat(13.0));
                ui.painter().rect_filled(sw, CornerRadius::same(4), Color32::from_rgb(rgb.0, rgb.1, rgb.2));
                if resp.clicked() {
                    self.settings.accent = *accent;
                    self.apply_settings(ctx);
                    ui.close();
                }
            }
        });
        super::submenu(ui, "Language", |ui| {
            super::menu_enter(ui);
            for lang in crate::i18n::available() {
                let selected = self.settings.language.eq_ignore_ascii_case(&lang.name);
                if super::mi_radio(ui, selected, lang.label()).clicked() {
                    self.settings.language = lang.name.clone();
                    self.apply_settings(ui.ctx());
                    ui.close();
                }
            }
        });
        super::menu_sep(ui);
        let mut close_after = self.settings.close_progress_after_done;
        if super::mi_check(ui, &mut close_after, "Close the progress window automatically")
            .changed()
        {
            self.settings.close_progress_after_done = close_after;
        }
        let mut scan = self.settings.scan_before_extract;
        if super::mi_check(ui, &mut scan, "Check malware before extraction (AMSI)")
            .changed()
        {
            self.settings.scan_before_extract = scan;
        }
        if super::mi(ui, "Export Settings…").clicked() {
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
        if super::mi(ui, "About SuperZip\tF1").clicked() {
            ui.close();
            self.dialogs.about = true;
        }
        if super::mi(ui, "Open Config Folder").clicked() {
            ui.close();
            let dir = crate::settings::Settings::config_dir();
            let _ = std::fs::create_dir_all(&dir);
            let _ = crate::app::open_in_explorer(&dir);
        }
        if super::mi(ui, "Keyboard Shortcuts").clicked() {
            ui.close();
            self.dialogs.shortcuts = true;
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
 super::dir_root(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    use super::icons::Icon;
                    use super::tool_button;
                    if tool_button(ui, &p, Icon::Open, tr!("Open"), large).clicked() {
                        self.open_archive_dialog();
                    }
                    if tool_button(ui, &p, Icon::Extract, tr!("Extract"), large).clicked() {
                        self.open_extract_dialog(false);
                    }
                    if tool_button(ui, &p, Icon::New, tr!("New"), large).clicked() {
                        self.open_create_dialog(Vec::new());
                    }
                    let can_mod = self.can_modify();
                    let add = tool_button(ui, &p, Icon::Add, tr!("Add"), large);
                    if add.clicked() && can_mod {
                        self.add_files_pressed();
                    }
                    let del = tool_button(ui, &p, Icon::Delete, tr!("Delete"), large);
                    if del.clicked() && can_mod {
                        self.delete_selected();
                    }
                    let test = tool_button(ui, &p, Icon::Test, tr!("Test"), large);
                    if test.clicked() && self.has_archive() {
                        self.test_archive();
                    }
                    let find = tool_button(ui, &p, Icon::Find, tr!("Find"), large);
                    if find.clicked() {
                        self.dialogs.find = true;
                        self.find.active = true;
                    }
                    if tool_button(ui, &p, Icon::Columns, tr!("Columns"), large).clicked() {
                        // Cycle the most useful column sets.
                        let c = &mut self.settings.columns;
                        let all_on = c.method && c.crc && c.encryption;
                        c.method = !all_on;
                        c.crc = !all_on;
                        c.encryption = !all_on;
                    }
                    ui.with_layout(crate::ui::end_to_start(Align::Center), |ui| {
                        ui.add_space(2.0);
                        let refresh = super::icons::icon_button(
                            ui,
                            Icon::Refresh,
                            Vec2::new(30.0, 30.0),
                            p.text_muted,
                            p.bg,
                            p.hover,
                        );
                        refresh.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr!("Refresh")));
                        if refresh.on_hover_text(tr!("Refresh (Ctrl+R)")).clicked() {
                            self.reload_after_change();
                        }
                        ui.add_space(2.0);
                        self.view_dropdown(ui, &p);
                        self.sort_dropdown(ui, &p);
                    });
                });
            })
});
    }

    /// Explorer-style "View" dropdown: icon sizes, Details, and panes.
    fn view_dropdown(&mut self, ui: &mut Ui, p: &crate::theme::Palette) {
        let current = self.settings.list_view;
        let resp = super::dropdown_button(ui, p, view_icon(current), tr!("View"), "view_dd");
        egui::Popup::menu(&resp)
            .align(egui::RectAlign::BOTTOM_END)
            .gap(4.0)
            .show(|ui| {
                super::menu_enter(ui);
                for v in ListViewMode::ALL {
                    let label = format!("{}\t{}", v.label(), v.shortcut());
                    if super::menu_row(ui, Some(view_icon(v)), &label, super::MenuMark::Radio(current == v), true).clicked() {
                        self.settings.set_view(v);
                        ui.close();
                    }
                }
                super::menu_sep(ui);
                let mut preview = self.settings.show_preview;
                if super::menu_row(ui, Some(super::icons::Icon::PreviewPane), "Preview pane\tAlt+P", super::MenuMark::Check(preview), true).clicked() {
                    preview = !preview;
                    self.settings.show_preview = preview;
                }
                let tree = self.settings.show_tree;
                if super::menu_row(ui, Some(super::icons::Icon::DetailsPane), "Navigation pane\tF7", super::MenuMark::Check(tree), true).clicked() {
                    self.settings.show_tree = !tree;
                }
                let status = self.settings.show_status_bar;
                if super::menu_row(ui, Some(super::icons::Icon::Rows), "Status bar", super::MenuMark::Check(status), true).clicked() {
                    self.settings.show_status_bar = !status;
                }
                let thumbs = self.settings.show_thumbnails;
                if super::menu_row(ui, Some(super::icons::Icon::Picture), "Image thumbnails", super::MenuMark::Check(thumbs), true).clicked() {
                    self.settings.show_thumbnails = !thumbs;
                }
            });
    }

    /// "Sort" dropdown: key, direction, folders first.
    fn sort_dropdown(&mut self, ui: &mut Ui, p: &crate::theme::Palette) {
        let resp = super::dropdown_button(ui, p, super::icons::Icon::Sort, tr!("Sort"), "sort_dd");
        egui::Popup::menu(&resp)
            .align(egui::RectAlign::BOTTOM_END)
            .gap(4.0)
            .show(|ui| {
                super::menu_enter(ui);
                for key in [SortKey::Name, SortKey::Modified, SortKey::Kind, SortKey::Size, SortKey::Packed] {
                    let on = self.sort.key == key;
                    if super::menu_row(ui, None, key.label(), super::MenuMark::Radio(on), true).clicked() && !on {
                        self.set_sort(key);
                    }
                }
                super::menu_sep(ui);
                let asc = self.sort.ascending;
                if super::menu_row(ui, Some(super::icons::Icon::ArrowUp), "Ascending", super::MenuMark::Radio(asc), true).clicked() && !asc {
                    self.set_sort(self.sort.key);
                }
                if super::menu_row(ui, Some(super::icons::Icon::ChevronDown), "Descending", super::MenuMark::Radio(!asc), true).clicked() && asc {
                    self.set_sort(self.sort.key);
                }
                super::menu_sep(ui);
                let ff = self.sort.folders_first;
                if super::menu_row(ui, Some(super::icons::Icon::Folder), "Folders first", super::MenuMark::Check(ff), true).clicked() {
                    self.sort.folders_first = !ff;
                    self.settings.folders_first = !ff;
                    self.rows_signature.clear();
                }
            });
    }

    // -------------------------------------------------------------------
    // Sidebar
    // -------------------------------------------------------------------

    pub fn ui_sidebar(&mut self, ctx: &egui::Context) {
        let p = self.palette.clone();
        egui::SidePanel::new(
            if super::rtl() { egui::panel::Side::Right } else { egui::panel::Side::Left },
            "sidebar",
        )
            .resizable(true)
            .default_width(212.0)
            .width_range(150.0..=360.0)
            .frame(
                egui::Frame::new()
                    .fill(p.sidebar)
                    .inner_margin(egui::Margin::symmetric(8, 8)),
            )
            .show_animated(ctx, self.settings.show_tree, |ui| {
 super::dir_root(ui, |ui| {
                if !self.has_archive() {
                    self.sidebar_places(ui);
                    return;
                }
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("LOCATIONS")).size(10.0).color(p.text_faint).strong());
            ui.with_layout(crate::ui::end_to_start(Align::Center), |ui| {
                let collapse = super::icons::icon_button(
                    ui,
                    super::icons::Icon::Minus,
                    Vec2::new(20.0, 20.0),
                    p.text_muted,
                    p.sidebar,
                    p.hover,
                );
                if collapse.on_hover_text(tr!("Collapse all")).clicked() {
                    self.tree_expanded.clear();
                }
            });
        });
                ui.add_space(4.0);

                let comment = self
                    .archive
                    .as_ref()
                    .and_then(|a| a.comment.clone())
                    .filter(|c| !c.trim().is_empty());
                if let (true, Some(text)) = (self.settings.show_comment_pane, comment) {
                    let max_h = (ui.available_height() * 0.7).max(90.0);
                    egui::TopBottomPanel::bottom("sidebar_comment")
                        .resizable(true)
                        .default_height(170.0_f32.min(max_h))
                        .height_range(70.0..=max_h)
                        .frame(egui::Frame::new().fill(p.sidebar).inner_margin(egui::Margin { left: 0, right: 0, top: 10, bottom: 0 }))
                        .show_inside(ui, |ui| super::dir_root(ui, |ui| self.sidebar_comment(ui, &p, &text)));
                }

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
                            .unwrap_or_else(|| tr!("Archive").into());
                        // Reserve a slot under the rows for the selection pill,
                        // which glides between folders instead of jumping.
                        let slot = ui.painter().add(egui::Shape::Noop);
                        let origin = ui.cursor().min.y;
                        let mut sel_rect: Option<Rect> = None;
                        self.draw_tree_node(ui, &p, "", &root_label, 0, &tree, &mut clicks, &mut sel_rect);
                        if let Some(r) = sel_rect {
                            let id = egui::Id::new(("tree_sel", self.archive.as_ref().map(|a| a.path.clone())));
                            let y = anim::value_t(ui.ctx(), id, r.min.y - origin, anim::NORMAL);
                            let pill = Rect::from_min_size(Pos2::new(r.min.x, origin + y), r.size());
                            ui.painter().set(
                                slot,
                                egui::epaint::RectShape::filled(pill, CornerRadius::same(6), p.selection),
                            );
                        }
                    });
                if let Some(dir) = clicks {
                    self.navigate(dir);
                }
            })
});
    }

    /// One folder row inside the tree, recursing into expanded children.
    #[allow(clippy::too_many_arguments)]
    fn draw_tree_node(
        &mut self,
        ui: &mut Ui,
        p: &crate::theme::Palette,
        path: &str,
        label: &str,
        depth: usize,
        tree: &crate::model::Tree,
        clicks: &mut Option<String>,
        sel_rect: &mut Option<Rect>,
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
            *sel_rect = Some(rect);
        }
        hover_fill(ui, rect, resp.id.with("hov"), resp.hovered() && !selected, 6, p.hover);
        // Offset from the reading start of the row (mirrored for RTL).
        let dx = 4.0 + depth as f32 * 13.0;
        let at = |d: f32, w: f32| {
            super::mirror_rect(
                Rect::from_min_size(Pos2::new(rect.min.x + d, rect.center().y - 8.0), Vec2::new(w, 16.0)),
                rect,
            )
        };
        // Caret
        if has_children {
            let caret_rect = at(dx, 16.0);
            let caret_resp =
                ui.interact(caret_rect, egui::Id::new(("caret", path)), Sense::click());
            let ct = anim::hover_t(ui.ctx(), caret_resp.id.with("hov"), caret_resp.hovered());
            let open_t = anim::hover_t_with(ui.ctx(), caret_resp.id.with("open"), expanded, anim::NORMAL);
            let caret_color = anim::lerp_color(p.text_faint, p.accent, ct);
            // The chevron swings down as the folder opens.
            let (chevron, turn) = if super::rtl() {
                (super::icons::Icon::ChevronLeft, -1.0)
            } else {
                (super::icons::Icon::ChevronRight, 1.0)
            };
            super::icons::paint_rotated(
                ui.painter(),
                caret_rect.shrink(4.5),
                chevron,
                caret_color,
                turn * open_t * std::f32::consts::FRAC_PI_2,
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
        let glyph_rect = at(dx + 15.0, 16.0);
        if paint_shell_subject(&mut self.shell_icons, ui, glyph_rect, crate::shellicon::Subject::Folder).is_none() {
            super::paint_folder(ui, glyph_rect.shrink(1.0), p);
        }
        ui.painter().text(
            Pos2::new(super::x_start(rect, dx + 34.0), rect.center().y),
            super::mirror_align(Align2::LEFT_CENTER),
            ellipsize(ui, &name, 12.5, rect.width() - dx - 40.0),
            FontId::proportional(12.5),
            if selected { p.text } else { p.text_muted },
        );
        if resp.clicked() {
            *clicks = Some(path.to_string());
        }
        if expanded && has_children {
            if let Some(node) = tree.node(path) {
                // Children fade in when a folder is expanded.
                let t = anim::appear_t(ui.ctx(), egui::Id::new(("tree_open", path)), anim::NORMAL);
                let before = ui.opacity();
                ui.set_opacity(before * t);
                for sub in node.subdirs.clone() {
                    self.draw_tree_node(ui, p, &sub, "", depth + 1, tree, clicks, sel_rect);
                }
                ui.set_opacity(before);
            }
        }
    }

    fn sidebar_places(&mut self, ui: &mut Ui) {
        let p = self.palette.clone();
        ui.add_space(2.0);
        ui.label(RichText::new(tr!("QUICK ACCESS")).size(10.0).color(p.text_faint).strong());
        ui.add_space(6.0);
        let mut open: Option<PathBuf> = None;
        for (icon, label) in [
            (super::icons::Icon::Home, tk!("Home")),
            (super::icons::Icon::Desktop, tk!("Desktop")),
            (super::icons::Icon::Documents, tk!("Documents")),
            (super::icons::Icon::Downloads, tk!("Downloads")),
        ] {
            if self.place_row(ui, &p, icon, label) {
                open = home_subdir(label);
            }
        }
        if let Some(dir) = open {
            self.open_archive_dialog_in(Some(dir));
        }
        ui.add_space(14.0);
        ui.label(RichText::new(tr!("RECENT")).size(10.0).color(p.text_faint).strong());
        ui.add_space(4.0);
        let recent = self.settings.recent.clone();
        if recent.is_empty() {
            ui.label(
                RichText::new(tr!("No recent files"))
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
            let ht = hover_fill(ui, rect, resp.id.with("hov"), resp.hovered(), 6, p.hover);
            let ext = PathBuf::from(r)
                .extension()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let chip = super::mirror_rect(
                Rect::from_min_size(
                    Pos2::new(rect.min.x + 4.0 + anim::slide(2.0) * ht, rect.center().y - 8.0),
                    Vec2::new(16.0, 16.0),
                ),
                rect,
            );
            if paint_shell_subject(&mut self.shell_icons, ui, chip, crate::shellicon::Subject::Ext(ext.clone())).is_none() {
                paint_type_chip(ui, chip.shrink(1.0), &ext, false, &p);
            }
            ui.painter().text(
                Pos2::new(super::x_start(rect, 24.0), rect.center().y),
                super::mirror_align(Align2::LEFT_CENTER),
                ellipsize(ui, &name, 12.0, rect.width() - 30.0),
                FontId::proportional(12.0),
                anim::lerp_color(p.text_muted, p.text, ht),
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
        &mut self,
        ui: &mut Ui,
        p: &crate::theme::Palette,
        icon: super::icons::Icon,
        label: &str,
    ) -> bool {
        let (rect, resp) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), self.row_height() - 6.0),
            Sense::click(),
        );
        let ht = hover_fill(ui, rect, resp.id.with("hov"), resp.hovered(), 6, p.hover);
        let icon_rect = Rect::from_center_size(
            Pos2::new(super::x_start(rect, 17.0 + anim::slide(2.0) * ht), rect.center().y),
            Vec2::splat(16.0),
        );
        let shell = home_subdir(label)
            .map(|d| crate::shellicon::Subject::Path(d.to_string_lossy().into_owned()))
            .and_then(|s| paint_shell_subject(&mut self.shell_icons, ui, icon_rect, s))
            .is_some();
        if !shell {
            super::icons::paint(
                ui,
                icon_rect,
                icon,
                anim::lerp_color(p.text_muted, p.accent, ht),
                p.sidebar,
                1.3,
            );
        }
        ui.painter().text(
            Pos2::new(super::x_start(rect, 32.0), rect.center().y),
            super::mirror_align(Align2::LEFT_CENTER),
            crate::i18n::t(label),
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
 super::dir_root(ui, |ui| {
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
                // Opening runs in the background; past a short grace period
                // show a skeleton so slow archives don't look frozen.
                if let Some(pending) = &self.pending_open {
                    if pending.started.elapsed().as_millis() > 120 {
                        self.skeleton_list(ui);
                        return;
                    }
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
            })
});
    }

    fn start_screen(&mut self, ui: &mut Ui) {
        let p = self.palette.clone();
        let ctx = ui.ctx().clone();
        // Staggered entrance: logo, title, subtitle, buttons, drop zone, recent.
        let step = |i: usize| {
            anim::appear_delayed(&ctx, egui::Id::new("start_screen"), i as f32 * 0.06, anim::SLOW)
        };
        let base_opacity = ui.opacity();
        ui.add_space(ui.available_height() * 0.12);
        ui.vertical_centered(|ui| {
            let t = step(0);
            ui.set_opacity(base_opacity * t);
            let (slot, _) = ui.allocate_exact_size(Vec2::new(96.0, 96.0), Sense::hover());
            let scale = 0.82 + 0.18 * egui::emath::easing::back_out(t);
            let rect = Rect::from_center_size(slot.center(), slot.size() * scale);
            let glow = egui::epaint::Shadow {
                offset: [0, 8],
                blur: 30,
                spread: 0,
                color: p.accent_glow,
            };
            ui.painter().add(glow.as_shape(rect, CornerRadius::same(22)));
            ui.painter()
                .rect_filled(rect, CornerRadius::same(22), p.accent_soft);
            let inner = rect.shrink(26.0 * scale);
            ui.painter()
                .rect_filled(inner, CornerRadius::same(8), p.accent);
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                "SZ",
                FontId::proportional(26.0 * scale),
                p.accent_text,
            );
            ui.add_space(18.0);

            let t = step(1);
            ui.set_opacity(base_opacity * t);
            ui.add_space(anim::slide(8.0) * (1.0 - t));
            ui.label(
                RichText::new("SuperZip")
                    .size(26.0)
                    .strong()
                    .color(p.text),
            );
            ui.add_space(4.0);
            let t = step(2);
            ui.set_opacity(base_opacity * t);
            ui.label(
                RichText::new(
                    tr!("Zip, 7z, RAR, TAR, GZ, BZ2, XZ, ZST, LZH, CAB and ISO — one fast, native tool."),
                )
                .size(12.5)
                .color(p.text_muted),
            );
            ui.add_space(22.0);
            let t = step(3);
            ui.set_opacity(base_opacity * t);
            ui.add_space(anim::slide(8.0) * (1.0 - t));
            ui.horizontal(|ui| {
                let total = 200.0;
                ui.add_space((ui.available_width() - total) * 0.5);
                if super::primary_button(ui, &p, tr!("Open Archive")).clicked() {
                    self.open_archive_dialog();
                }
                ui.add_space(8.0);
                if super::ghost_button(ui, &p, tr!("New Archive")).clicked() {
                    self.open_create_dialog(Vec::new());
                }
            });
            ui.add_space(22.0);

            // Drop zone hint (static dashes; the drag overlay animates).
            let t = step(4);
            ui.set_opacity(base_opacity * t);
            let (zone, _) = ui.allocate_exact_size(Vec2::new(360.0, 64.0), Sense::hover());
            ui.painter()
                .rect_filled(zone, CornerRadius::same(12), p.accent_glow);
            super::dashed_rect(
                ui.painter(),
                zone,
                12.0,
                Stroke::new(1.2_f32, anim::with_alpha(p.accent, 0.55)),
                6.0,
                5.0,
                0.0,
            );
            super::icons::paint(
                ui,
                Rect::from_center_size(Pos2::new(zone.min.x + 34.0, zone.center().y), Vec2::splat(20.0)),
                super::icons::Icon::Extract,
                p.accent,
                p.surface,
                1.5,
            );
            ui.painter().text(
                Pos2::new(zone.min.x + 58.0, zone.center().y - 8.0),
                Align2::LEFT_CENTER,
                tr!("Drop files here"),
                FontId::proportional(13.0),
                p.text,
            );
            ui.painter().text(
                Pos2::new(zone.min.x + 58.0, zone.center().y + 9.0),
                Align2::LEFT_CENTER,
                tr!("Archives open instantly · anything else gets compressed"),
                FontId::proportional(11.0),
                p.text_faint,
            );
        });
        ui.set_opacity(base_opacity);

        if !self.settings.recent.is_empty() {
            ui.add_space(26.0);
            let p2 = p.clone();
            let recent = self.settings.recent.clone();
            let mut open = None;
            ui.vertical_centered(|ui| {
                let width = ui.available_width().min(560.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(width, 0.0),
                    crate::ui::top_down_start(),
                    |ui| {
                        let t = step(5);
                        ui.set_opacity(base_opacity * t);
                        super::section_label(ui, &p2, tr!("Recent files"));
                        ui.add_space(6.0);
                        for (i, r) in recent.iter().take(6).enumerate() {
                            let t = step(6 + i);
                            ui.set_opacity(base_opacity * t);
                            let path = PathBuf::from(r);
                            let name = path
                                .file_name()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_else(|| r.clone());
                            let (slot, resp) = ui.allocate_exact_size(
                                Vec2::new(width, 38.0),
                                Sense::click(),
                            );
                            let ht = anim::hover_t(ui.ctx(), resp.id.with("hov"), resp.hovered());
                            // Rows rise slightly into place and lift on hover.
                            let rect = slot.translate(Vec2::new(
                                anim::slide(3.0) * ht,
                                anim::slide(6.0) * (1.0 - t),
                            ));
                            if ht > 0.0 {
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(8),
                                    anim::with_alpha(p2.hover, ht),
                                );
                                ui.painter().rect_filled(
                                    Rect::from_min_size(
                                        Pos2::new(rect.min.x, rect.min.y + 9.0),
                                        Vec2::new(3.0, rect.height() - 18.0),
                                    ),
                                    CornerRadius::same(2),
                                    anim::with_alpha(p2.accent, ht),
                                );
                            }
                            paint_type_chip(
                                ui,
                                Rect::from_min_size(
                                    Pos2::new(rect.min.x + 12.0, rect.center().y - 10.0),
                                    Vec2::new(20.0, 20.0),
                                ),
                                &path
                                    .extension()
                                    .map(|s| s.to_string_lossy().to_string())
                                    .unwrap_or_default(),
                                false,
                                &p2,
                            );
                            ui.painter().text(
                                Pos2::new(rect.min.x + 42.0, rect.center().y),
                                Align2::LEFT_CENTER,
                                ellipsize(ui, &name, 12.5, width * 0.45),
                                FontId::proportional(12.5),
                                p2.text,
                            );
                            ui.painter().text(
                                Pos2::new(rect.max.x - 10.0, rect.center().y),
                                Align2::RIGHT_CENTER,
                                ellipsize(ui, r, 11.0, width * 0.42),
                                FontId::proportional(11.0),
                                anim::lerp_color(p2.text_faint, p2.text_muted, ht),
                            );
                            if resp.clicked() {
                                open = Some(path.clone());
                            }
                        }
                    },
                );
            });
            ui.set_opacity(base_opacity);
            if let Some(p) = open {
                self.open_archive(p);
            }
        }
    }

    /// Placeholder rows with a light sweep, shown while an archive opens.
    fn skeleton_list(&mut self, ui: &mut Ui) {
        let p = self.palette.clone();
        let t = anim::clock(ui.ctx());
        let appear = anim::appear_t(ui.ctx(), egui::Id::new("skeleton"), anim::NORMAL);
        ui.multiply_opacity(appear);
        let (bar, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::hover());
        ui.painter().rect_filled(bar, 0, p.header);
        let name = self
            .pending_open
            .as_ref()
            .and_then(|o| o.path.file_name().map(|s| s.to_string_lossy().to_string()))
            .unwrap_or_default();
        ui.painter().text(
            Pos2::new(bar.min.x + 16.0, bar.center().y),
            Align2::LEFT_CENTER,
            trf!("Opening {}…", name),
            FontId::proportional(12.0),
            p.text_muted,
        );
        let row_h = self.row_height() + 4.0;
        let block = if p.dark { p.surface_alt } else { p.surface_sunken };
        let sweep = Color32::from_white_alpha(if p.dark { 14 } else { 90 });
        for i in 0..14 {
            let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::hover());
            let fade = 1.0 - i as f32 / 16.0;
            let chip = Rect::from_min_size(
                Pos2::new(row.min.x + 14.0, row.center().y - 8.0),
                Vec2::splat(16.0),
            );
            // Vary the name widths so it reads like a real listing.
            let w = 120.0 + ((i * 37) % 9) as f32 * 22.0;
            let name_bar = Rect::from_min_size(
                Pos2::new(chip.max.x + 12.0, row.center().y - 5.0),
                Vec2::new(w, 10.0),
            );
            let size_bar = Rect::from_min_size(
                Pos2::new(row.max.x - 220.0, row.center().y - 5.0),
                Vec2::new(64.0, 10.0),
            );
            let date_bar = Rect::from_min_size(
                Pos2::new(row.max.x - 130.0, row.center().y - 5.0),
                Vec2::new(100.0, 10.0),
            );
            for r in [chip, name_bar, size_bar, date_bar] {
                ui.painter().rect_filled(r, CornerRadius::same(4), anim::with_alpha(block, fade));
            }
            let span = row.width() + 400.0;
            let x = row.min.x - 200.0 + (t * 0.7 - i as f32 * 0.03).rem_euclid(1.0) * span;
            super::gradient_band(
                &ui.painter().with_clip_rect(row),
                Rect::from_min_max(Pos2::new(x - 160.0, row.min.y), Pos2::new(x + 160.0, row.max.y)),
                anim::with_alpha(sweep, fade),
            );
        }
    }

    fn breadcrumb_bar(&mut self, ui: &mut Ui) {
        let p = self.palette.clone();
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(0), p.header);
        let mut target: Option<String> = None;
        // Back / Forward / Up, as in Explorer.
        let mut x = rect.min.x + 6.0;
        {
            use super::icons::Icon;
            let nav = [
                (Icon::Back, tr!("Back (Alt+Left)"), !self.history_back.is_empty(), 0u8),
                (Icon::Forward, tr!("Forward (Alt+Right)"), !self.history_forward.is_empty(), 1),
                (Icon::ArrowUp, tr!("Up (Alt+Up)"), !self.cwd.is_empty(), 2),
            ];
            for (icon, tip, enabled, which) in nav {
                // Laid out left to right, mirrored for RTL, where "back"
                // points right.
                let r = super::mirror_rect(Rect::from_center_size(Pos2::new(x + 14.0, rect.center().y), Vec2::splat(28.0)), rect);
                let icon = match (super::rtl(), icon) {
                    (true, Icon::Back) => Icon::Forward,
                    (true, Icon::Forward) => Icon::Back,
                    (_, i) => i,
                };
                let resp = ui.interact(r, egui::Id::new(("nav_btn", which)), if enabled { Sense::click() } else { Sense::hover() });
                let ht = hover_fill(ui, r.shrink(1.0), resp.id.with("hov"), enabled && resp.hovered(), 6, p.hover);
                let pt = anim::hover_t_with(ui.ctx(), resp.id.with("press"), resp.is_pointer_button_down_on(), 0.08);
                let et = anim::hover_t_with(ui.ctx(), resp.id.with("en"), enabled, anim::NORMAL);
                let color = anim::with_alpha(anim::lerp_color(p.text_muted, p.text, ht), 0.35 + 0.65 * et);
                super::icons::paint(ui, Rect::from_center_size(r.center(), Vec2::splat(14.0 - 1.5 * pt)), icon, color, p.header, 1.4);
                if resp.on_hover_text(tip).clicked() {
                    match which {
                        0 => self.history_step(true),
                        1 => self.history_step(false),
                        _ => self.go_up(),
                    }
                }
                x += 30.0;
            }
            x += 6.0;
        }
        let crumbs_rect = super::mirror_rect(
            Rect::from_min_max(Pos2::new(x, rect.min.y + 4.0), Pos2::new(rect.max.x - 200.0, rect.max.y - 4.0)),
            rect,
        );
        // Editable path: click the empty part of the bar (or Ctrl+L / Alt+D).
        let edit_id = egui::Id::new("path_edit");
        let editing: Option<String> = ui.ctx().data(|d| d.get_temp(edit_id));
        let bar = ui.interact(crumbs_rect, egui::Id::new("crumb_bar"), Sense::click());
        let hotkey = !ui.ctx().wants_keyboard_input()
            && ui.input_mut(|i| {
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::L) || i.consume_key(egui::Modifiers::ALT, egui::Key::D)
            });
        if editing.is_none() && (bar.clicked() || hotkey) {
            ui.ctx().data_mut(|d| d.insert_temp(edit_id, format!("/{}", self.cwd)));
            anim::restart(ui.ctx(), edit_id.with("in"));
        }
        if let Some(mut text) = ui.ctx().data(|d| d.get_temp::<String>(edit_id)) {
            let t = anim::appear_t(ui.ctx(), edit_id.with("in"), anim::FAST);
            let field = crumbs_rect.shrink2(Vec2::new(0.0, 1.0));
            ui.painter().rect_filled(field, CornerRadius::same(6), anim::with_alpha(p.surface_sunken, t));
            ui.painter().rect_stroke(field, CornerRadius::same(6), Stroke::new(1.0_f32, anim::with_alpha(p.accent, t)), egui::StrokeKind::Inside);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(field.shrink2(Vec2::new(8.0, 2.0))));
            let resp = child.add(
                egui::TextEdit::singleline(&mut text)
                    .frame(false)
                    .desired_width(field.width() - 16.0)
                    .font(FontId::proportional(12.5))
                    .vertical_align(Align::Center),
            );
            if !resp.has_focus() && !resp.lost_focus() {
                resp.request_focus();
            }
            let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
            if resp.lost_focus() || esc {
                ui.ctx().data_mut(|d| d.remove::<String>(edit_id));
                if enter && !esc {
                    let wanted = text.replace('\\', "/").trim_matches('/').to_string();
                    let exists = wanted.is_empty() || self.tree.as_ref().map(|t| t.node(&wanted).is_some()).unwrap_or(false);
                    if exists {
                        target = Some(wanted);
                    } else {
                        self.toast(&trf!("Folder not found in archive: {}", wanted), true);
                    }
                }
            } else {
                ui.ctx().data_mut(|d| d.insert_temp(edit_id, text));
            }
            if let Some(t) = target {
                self.navigate(t);
            }
            return;
        }
        if bar.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        let crumbs = self.breadcrumbs();
        let ui_child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(10.0, 4.0)))
                .layout(crate::ui::start_to_end(Align::Center)),
        );
        for (i, (path, label)) in crumbs.iter().enumerate() {
            let text = ellipsize(&ui_child, label, 12.0, 180.0);
            let w = text_width_cached(&ui_child, &text, 12.0) + 12.0;
            let chip = super::mirror_rect(Rect::from_min_size(Pos2::new(x, rect.min.y + 5.0), Vec2::new(w, 26.0)), rect);
            let resp = ui_child.interact(chip, egui::Id::new(("crumb", i)), Sense::click());
            let ht = hover_fill(&ui_child, chip, egui::Id::new(("crumb_hov", path)), resp.hovered(), 6, p.hover);
            // The newest segment slides in from the left.
            let at = anim::appear_t(ui_child.ctx(), egui::Id::new(("crumb_in", path)), anim::NORMAL);
            let last = i + 1 == crumbs.len();
            let base = if last { p.text } else { p.text_muted };
            ui_child.painter().text(
                chip.center() - Vec2::new(anim::slide(6.0) * (1.0 - at), 0.0),
                Align2::CENTER_CENTER,
                &text,
                FontId::proportional(12.0),
                anim::with_alpha(anim::lerp_color(base, p.text, ht), at),
            );
            if resp.clicked() {
                target = Some(path.clone());
            }
            x += w + 2.0;
            if i + 1 < crumbs.len() {
                let sep_x = if super::rtl() { rect.max.x - (x + 4.0 - rect.min.x) } else { x + 4.0 };
                ui_child.painter().text(
                    Pos2::new(sep_x, rect.center().y),
                    super::mirror_align(Align2::LEFT_CENTER),
                    if super::rtl() { "‹" } else { "›" },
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
            text = trf!(
                "{} folder(s), {} file(s) · {}",
                subs.0,
                subs.1,
                format_size(subs.2)
            );
            let _ = info;
        }
        ui.painter().text(
            Pos2::new(super::x_end(rect, 12.0), rect.center().y),
            super::mirror_align(Align2::RIGHT_CENTER),
            text,
            FontId::proportional(11.0),
            p.text_faint,
        );
    }

    fn column_header(&mut self, ui: &mut Ui) {
        let p = self.palette.clone();
        let cols = self.details_columns(ui.available_width());
        let (rect, hdr) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("details_header_rect"), rect));
        ui.painter().rect_filled(rect, 0, p.header);
        let mut sort_click: Option<SortKey> = None;
        let mut resize: Option<(&'static str, f32)> = None;
        let mut autofit: Option<Column> = None;
        for col in &cols {
            // Columns run from the reading start: mirrored for RTL.
            let cell = super::mirror_rect(
                Rect::from_min_size(Pos2::new(rect.min.x + col.x, rect.min.y), Vec2::new(col.width, rect.height())),
                rect,
            );
            let resp = ui.interact(cell, egui::Id::new(("hdr", col.key)), Sense::click());
            hover_fill(ui, cell.shrink2(Vec2::new(1.0, 3.0)), resp.id.with("hov"), resp.hovered(), 5, p.hover);
            let active = self.sort.key == col.key;
            // Every column is aligned to the reading start, header and cells alike.
            let pos = Pos2::new(super::x_start(cell, CELL_INSET), cell.center().y);
            let align = super::mirror_align(Align2::LEFT_CENTER);
            let label_rect = ui.painter().with_clip_rect(cell.shrink2(Vec2::new(2.0, 0.0)).intersect(ui.clip_rect())).text(
                pos,
                align,
                crate::i18n::t(col.label),
                FontId::proportional(11.5),
                if active { p.text } else { p.text_muted },
            );
            // Sort chevron flips smoothly between ascending and descending.
            let at = anim::hover_t_with(ui.ctx(), egui::Id::new(("hdr_sort", col.key)), active, anim::NORMAL);
            if at > 0.0 {
                let dir = anim::value_t(
                    ui.ctx(),
                    egui::Id::new("hdr_sort_dir"),
                    if self.sort.ascending { 1.0 } else { 0.0 },
                    anim::NORMAL,
                );
                let cx = if super::rtl() { label_rect.min.x - 9.0 } else { label_rect.max.x + 9.0 };
                super::icons::paint_rotated(
                    ui.painter(),
                    Rect::from_center_size(Pos2::new(cx, cell.center().y), Vec2::splat(9.0)),
                    super::icons::Icon::ChevronDown,
                    anim::with_alpha(p.accent, at),
                    dir * std::f32::consts::PI,
                );
            }
            if resp.clicked() {
                sort_click = Some(col.key);
            }
            let _ = resp.context_menu(|ui| self.columns_menu(ui));
        }
        // Dividers on the right edge of every column, registered after all
        // header cells so they sit on top and win clicks as well as drags.
        // Dragging one resizes that column and shifts the ones after it.
        for col in &cols {
            // Columns run from the reading start: mirrored for RTL.
            let cell = super::mirror_rect(
                Rect::from_min_size(Pos2::new(rect.min.x + col.x, rect.min.y), Vec2::new(col.width, rect.height())),
                rect,
            );
            // The divider sits on the column's reading end.
            let edge = super::x_end(cell, 0.0);
            let handle = Rect::from_center_size(Pos2::new(edge, cell.center().y), Vec2::new(9.0, cell.height()));
            let h = ui.interact(handle, egui::Id::new(("hdr_resize", col.key)), Sense::click_and_drag());
            let active = h.hovered() || h.dragged();
            let ht = anim::hover_t(ui.ctx(), h.id.with("hov"), active);
            ui.painter().rect_filled(
                Rect::from_center_size(
                    Pos2::new(edge, cell.center().y),
                    Vec2::new(1.0 + ht, cell.height() - 12.0 + 8.0 * ht),
                ),
                0,
                anim::lerp_color(anim::with_alpha(p.border, 0.8), p.accent, ht),
            );
            if active {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeColumn);
            }
            let start_id = egui::Id::new("hdr_resize_start");
            if h.drag_started() {
                ui.ctx().data_mut(|d| d.insert_temp(start_id, col.width));
            }
            if h.dragged() {
                // Follow the pointer exactly: width = start + total drag.
                let start = ui.ctx().data(|d| d.get_temp::<f32>(start_id)).unwrap_or(col.width);
                let moved = ui.input(|i| match (i.pointer.press_origin(), i.pointer.hover_pos()) {
                    (Some(a), Some(b)) => if super::rtl() { a.x - b.x } else { b.x - a.x },
                    _ => 0.0,
                });
                let min = if col.key == SortKey::Name { 80.0 } else { 36.0 };
                resize = Some((col.label, (start + moved).clamp(min, 1200.0)));
            }
            if h.double_clicked() {
                autofit = Some(col.clone());
            }
        }
        if let Some((label, w)) = resize {
            self.settings.columns.widths.insert(label.to_string(), w.round());
        }
        if let Some(col) = autofit {
            let w = self.autofit_width(ui, &col);
            self.settings.columns.widths.insert(col.label.to_string(), w);
        }
        let _ = hdr.context_menu(|ui| self.columns_menu(ui));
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

    /// (label, x offset, width) of each Details column for a list `width`.
    pub fn details_column_layout(&self, width: f32) -> Vec<(&'static str, f32, f32)> {
        self.details_columns(width).into_iter().map(|c| (c.label, c.x, c.width)).collect()
    }

    /// Column chooser (header right-click and View › Columns).
    fn columns_menu(&mut self, ui: &mut Ui) {
        super::menu_enter(ui);
        let c = &mut self.settings.columns;
        super::mi_check(ui, &mut c.original, "Original Size");
        super::mi_check(ui, &mut c.compressed, "Compressed Size");
        super::mi_check(ui, &mut c.kind, "File Type");
        super::mi_check(ui, &mut c.modified, "Date Modified");
        super::mi_check(ui, &mut c.method, "Compression Method");
        super::mi_check(ui, &mut c.encryption, "Encryption Method");
        super::mi_check(ui, &mut c.crc, "CRC");
        super::mi_check(ui, &mut c.attributes, "File Attributes");
        super::menu_sep(ui);
        if super::menu_row(ui, Some(super::icons::Icon::Columns), "Reset column widths", super::MenuMark::None, !c.widths.is_empty()).clicked() {
            c.widths.clear();
            ui.close();
        }
    }

    fn details_columns(&self, width: f32) -> Vec<Column> {
        let c = &self.settings.columns;
        let mut cols = Vec::new();
        let mut fixed = 26.0; // chip
        let mut specs: Vec<(SortKey, &'static str, f32)> = Vec::new();
        if c.original {
            specs.push((SortKey::Size, tk!("Original"), 82.0));
        }
        if c.compressed {
            specs.push((SortKey::Packed, tk!("Compressed"), 84.0));
        }
        if c.kind {
            specs.push((SortKey::Kind, tk!("Type"), 62.0));
        }
        if c.modified {
            specs.push((SortKey::Modified, tk!("Modified"), 122.0));
        }
        if c.method {
            specs.push((SortKey::Method, tk!("Method"), 92.0));
        }
        if c.encryption {
            specs.push((SortKey::Encryption, tk!("Encrypted"), 76.0));
        }
        if c.crc {
            specs.push((SortKey::Crc, "CRC", 74.0));
        }
        if c.attributes {
            specs.push((SortKey::Attributes, tk!("Attr"), 48.0));
        }
        for spec in specs.iter_mut() {
            if let Some(w) = c.widths.get(spec.1) {
                spec.2 = *w;
            }
        }
        for (_k, _l, w) in &specs {
            fixed += *w;
        }
        let name_w = c
            .widths
            .get("Name")
            .copied()
            .unwrap_or_else(|| (width - fixed - 12.0).max(120.0));
        cols.push(Column {
            key: SortKey::Name,
            label: tk!("Name"),
            x: 30.0,
            width: name_w,
        });
        let mut x = 30.0 + name_w;
        for (k, l, w) in specs {
            cols.push(Column {
                key: k,
                label: l,
                x,
                width: w,
            });
            x += w;
        }
        cols
    }

    fn file_list(&mut self, ui: &mut Ui) {
        let p = self.palette.clone();
        let row_h = self.row_height();
        self.handle_zoom(ui);
        let view = self.settings.list_view;
        // Fade the new layout in whenever the view changes.
        let before = ui.opacity();
        let fade = anim::appear_t(ui.ctx(), egui::Id::new(("view_in", view as u8)), anim::NORMAL);
        ui.set_opacity(before * fade);
        // Rows and tiles sit flush; their inset pills provide the separation.
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
            if view == ListViewMode::Details {
                self.list_details(ui, &p, row_h);
            } else {
                self.list_grid(ui, &p);
            }
        });
        ui.set_opacity(before);
    }

    /// Ctrl+wheel / pinch over the list grows or shrinks the icons and walks
    /// through the views like Explorer, keeping the item under the pointer.
    fn handle_zoom(&mut self, ui: &Ui) {
        let area = ui.available_rect_before_wrap();
        let Some(pos) = ui.input(|i| i.pointer.hover_pos()) else { return };
        if !area.contains(pos) || egui::Popup::is_any_open(ui.ctx()) {
            return;
        }
        let z = ui.input(|i| i.zoom_delta());
        if (z - 1.0).abs() < 1e-4 {
            return;
        }
        use crate::settings::{ICON_SIZE_MAX, ICON_SIZE_MIN};
        let old = self.settings.icon_size;
        // egui spreads one wheel notch over several frames, and a single
        // frame's share is too small to leave Details (16px) on its own.
        // Accumulate while in Details and step out once it adds up.
        let acc_id = egui::Id::new("details_zoom_acc");
        let mut target = if self.settings.list_view == ListViewMode::Details {
            let acc = ui.ctx().data(|d| d.get_temp::<f32>(acc_id)).unwrap_or(1.0) * z;
            if acc >= 1.12 {
                ui.ctx().data_mut(|d| d.remove::<f32>(acc_id));
                ListViewMode::SmallIcons.canonical_size()
            } else {
                ui.ctx().data_mut(|d| d.insert_temp(acc_id, acc.max(1.0)));
                ICON_SIZE_MIN
            }
        } else {
            (old * z).clamp(ICON_SIZE_MIN, ICON_SIZE_MAX)
        };
        if ListViewMode::from_size(target) == ListViewMode::Details {
            target = ICON_SIZE_MIN;
        }
        if (target - old).abs() < 0.01 {
            return;
        }
        self.settings.icon_size = target;
        self.settings.list_view = ListViewMode::from_size(target);
        if let Some(i) = self.list_layout.index_at(pos) {
            self.zoom_anchor = Some((i, pos.y - self.list_layout.rect.min.y));
        }
    }

    /// Animated icon size used for layout this frame.
    fn shown_icon_size(&mut self, ctx: &egui::Context) -> f32 {
        let target = self.settings.icon_size;
        let s = anim::value_t(ctx, egui::Id::new("icon_size_anim"), target, anim::NORMAL);
        if (s - target).abs() < 0.5 {
            // Hold the anchor one extra frame, then let the user scroll freely.
            if self.zoom_anchor.is_some() && ctx.input(|i| (i.zoom_delta() - 1.0).abs() < 1e-4) {
                self.zoom_anchor = None;
            }
        }
        s
    }

    /// Scroll offset that keeps the zoom anchor under the pointer.
    fn anchored_offset(&self, pitch: f32, per_row: usize, cell_top_frac: f32) -> Option<f32> {
        let (i, y) = self.zoom_anchor?;
        let line = (i / per_row.max(1)) as f32;
        Some((line * pitch + pitch * cell_top_frac - y).max(0.0))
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
        let mut drag_row: Option<usize> = None;
        let mut menu_row: Option<usize> = None;
        let pitch = row_h + ui.spacing().item_spacing.y;
        let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]).scroll_source(egui::scroll_area::ScrollSource { drag: false, ..egui::scroll_area::ScrollSource::ALL });
        if let Some(y) = take_marquee_scroll(ui) {
            area = area.vertical_scroll_offset(y);
        } else if let Some(y) = self.anchored_offset(pitch, 1, 0.5) {
            area = area.vertical_scroll_offset(y);
            self.zoom_anchor = None;
        } else if let Some(y) = self.take_scroll_target(pitch, 1) {
            area = area.vertical_scroll_offset(y);
        }
        let bg = self.list_background(ui);
        let out = area
            .show_rows(ui, row_h, total, |ui, range| {
                for i in range {
                    let (rect, resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), row_h),
                        Sense::click_and_drag(),
                    );
                    let key = self.row_key(i);
                    let selected = key.as_ref().map(|k| self.selection.contains(k)).unwrap_or(false);
                    let zebra = self.settings.show_grid && i % 2 == 1;
                    let (rect, before) = self.row_enter(ui, rect, i);
                    self.paint_row_bg(ui, rect, p, resp.id, selected, resp.hovered(), zebra);
                    self.paint_cursor(ui, rect, p, key.as_deref());
                    self.paint_row_content(ui, rect, p, i, &cols);
                    ui.set_opacity(before);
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
                    if drag_out_trigger(ui, &resp) {
                        drag_row = Some(i);
                    }
                    if resp.secondary_clicked() {
                        menu_row = Some(i);
                    }
                    let resp = resp.on_hover_ui(|ui| self.infotip(ui, i));
                    let ctx_menu = resp.context_menu(|ui| {
                        self.row_context_menu(ui, i);
                    });
                    let _ = ctx_menu;
                }
            });
        self.record_viewport(out.state.offset.y, out.inner_rect.height(), pitch, 1);
        self.list_layout = crate::app::ListLayout {
            rect: out.inner_rect,
            offset: out.state.offset.y,
            pitch,
            per_row: 1,
            inset: 0.0,
            cell_w: out.inner_rect.width(),
            total,
        };
        self.marquee_update(ui, &bg);

        for (i, shift, ctrl) in clicks {
            self.select_row(i, shift, ctrl);
        }
        if let Some(i) = double {
            self.activate_row(i);
        }
        self.drag_out_step(ui, drag_row);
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

    /// Icon views (Small → Extra large). Small icons are compact
    /// icon-and-name cells flowing across; bigger sizes are tiles with the
    /// icon on top and up to two lines of name below.
    fn list_grid(&mut self, ui: &mut Ui, p: &crate::theme::Palette) {
        let total = self.rows.len();
        if total == 0 {
            self.empty_folder(ui);
            return;
        }
        let s = self.shown_icon_size(ui.ctx());
        let compact = self.settings.list_view == ListViewMode::SmallIcons;
        let width = ui.available_width();
        let cell = grid_cell(s, compact, width);
        let inset = 6.0;
        let gap = ui.spacing().item_spacing.x;
        let per_row = ((width - inset * 2.0 + gap) / (cell.x + gap)).floor().max(1.0) as usize;
        let lines = total.div_ceil(per_row);
        let mut clicks = Vec::new();
        let mut double = None;
        let mut drag_row: Option<usize> = None;
        let pitch = cell.y + ui.spacing().item_spacing.y;
        let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]).scroll_source(egui::scroll_area::ScrollSource { drag: false, ..egui::scroll_area::ScrollSource::ALL });
        if let Some(y) = take_marquee_scroll(ui) {
            area = area.vertical_scroll_offset(y);
        } else if let Some(y) = self.anchored_offset(pitch, per_row, 0.5) {
            area = area.vertical_scroll_offset(y);
        } else if let Some(y) = self.take_scroll_target(pitch, per_row) {
            area = area.vertical_scroll_offset(y);
        }
        let bg = self.list_background(ui);
        let thumbs_on = self.settings.show_thumbnails && s >= 40.0;
        let out = area.show_rows(ui, cell.y, lines, |ui, range| {
            for line in range {
                ui.horizontal(|ui| {
                    ui.add_space(inset);
                    for col in 0..per_row {
                        let i = line * per_row + col;
                        if i >= total {
                            break;
                        }
                        let (rect, resp) = ui.allocate_exact_size(cell, Sense::click_and_drag());
                        let rect = rect.shrink(1.0);
                        let key = self.row_key(i);
                        let selected = key.as_ref().map(|k| self.selection.contains(k)).unwrap_or(false);
                        let (rect, before) = self.row_enter(ui, rect, i);
                        let (name, is_dir, ext) = self.row_identity(i);
                        let is_up = matches!(self.rows.get(i), Some(ListRow::Up));
                        if compact {
                            self.paint_row_bg(ui, rect, p, resp.id, selected, resp.hovered(), false);
                            self.paint_cursor(ui, rect, p, key.as_deref());
                            let icon = Rect::from_min_size(
                                Pos2::new(rect.min.x + 10.0, rect.center().y - s * 0.5),
                                Vec2::splat(s),
                            );
                            self.paint_entry_icon(ui, icon, &ext, is_dir, is_up, key.as_ref(), false, p);
                            let font = (12.0 + (s - 16.0) * 0.05).clamp(12.0, 13.0);
                            ui.painter().text(
                                Pos2::new(icon.max.x + 8.0, rect.center().y),
                                Align2::LEFT_CENTER,
                                ellipsize(ui, &name, font, rect.max.x - icon.max.x - 16.0),
                                FontId::proportional(font),
                                p.text,
                            );
                        } else {
                            self.paint_tile_bg(ui, rect, p, resp.id, selected, resp.hovered());
                            self.paint_cursor(ui, rect, p, key.as_deref());
                            let icon = Rect::from_center_size(
                                Pos2::new(rect.center().x, rect.min.y + 6.0 + s * 0.5),
                                Vec2::splat(s),
                            );
                            let bottom =
                                self.paint_entry_icon(ui, icon, &ext, is_dir, is_up, key.as_ref(), thumbs_on, p);
                            let font = if s >= 96.0 { 12.5 } else { 12.0 };
                            let text_rect = Rect::from_min_max(
                                Pos2::new(rect.min.x + 4.0, bottom.max(icon.max.y - 2.0) + 4.0),
                                Pos2::new(rect.max.x - 4.0, rect.max.y - 2.0),
                            );
                            paint_wrapped_name(ui, &name, font, text_rect, p.text);
                        }
                        ui.set_opacity(before);
                        if resp.clicked() {
                            let mods = ui.input(|inp| (inp.modifiers.shift, inp.modifiers.ctrl || inp.modifiers.command));
                            clicks.push((i, mods.0, mods.1));
                        }
                        if resp.double_clicked() {
                            double = Some(i);
                        }
                        if drag_out_trigger(ui, &resp) {
                            drag_row = Some(i);
                        }
                        let resp = resp.on_hover_ui(|ui| self.infotip(ui, i));
                        let _ = resp.context_menu(|ui| self.row_context_menu(ui, i));
                    }
                });
            }
        });
        self.record_viewport(out.state.offset.y, out.inner_rect.height(), pitch, per_row);
        self.list_layout = crate::app::ListLayout {
            rect: out.inner_rect,
            offset: out.state.offset.y,
            pitch,
            per_row,
            inset,
            cell_w: cell.x + gap,
            total,
        };
        self.marquee_update(ui, &bg);
        for (i, shift, ctrl) in clicks {
            self.select_row(i, shift, ctrl);
        }
        if let Some(i) = double {
            self.activate_row(i);
        }
        self.drag_out_step(ui, drag_row);
    }

    /// Background of the file list: clicks on empty space clear the
    /// selection, drags draw a selection rectangle, right-click opens the
    /// folder menu. Registered before the rows so rows win where they are.
    fn list_background(&mut self, ui: &mut Ui) -> egui::Response {
        let rect = ui.available_rect_before_wrap();
        ui.interact(rect, egui::Id::new("list_bg"), Sense::click_and_drag())
    }

    fn marquee_update(&mut self, ui: &Ui, bg: &egui::Response) {
        let id = egui::Id::new("marquee");
        let lay = self.list_layout;
        let to_content = |p: Pos2| Pos2::new(p.x, p.y - lay.rect.min.y + lay.offset);
        let to_screen = |p: Pos2| Pos2::new(p.x, p.y + lay.rect.min.y - lay.offset);
        let mods = ui.input(|i| i.modifiers);
        let additive = mods.ctrl || mods.command || mods.shift;
        if bg.drag_started() {
            if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
                let base: Vec<String> = if additive { self.selection.iter().cloned().collect() } else { Vec::new() };
                ui.ctx().data_mut(|d| d.insert_temp(id, (to_content(origin), base)));
            }
        }
        let state: Option<(Pos2, Vec<String>)> = ui.ctx().data(|d| d.get_temp(id));
        let dragging = state.is_some() && bg.dragged();
        if let (true, Some((start, base))) = (dragging, &state) {
            if let Some(cur) = ui.input(|i| i.pointer.hover_pos()) {
                let r = Rect::from_two_pos(to_screen(*start), cur);
                self.selection.clear();
                self.selection.extend(base.iter().cloned());
                let mut last = None;
                for i in 0..lay.total {
                    if lay.item_rect(i).shrink(3.0).intersects(r) {
                        if let Some(k) = self.row_key(i) {
                            last = Some(k.clone());
                            self.selection.insert(k);
                        }
                    }
                }
                if let Some(k) = last {
                    self.cursor_key = Some(k);
                }
                ui.ctx().data_mut(|d| d.insert_temp(id.with("rect"), r.intersect(lay.rect)));
                // Auto-scroll while the pointer is near or past an edge.
                let edge = 28.0;
                let dy = if cur.y > lay.rect.max.y - edge {
                    (cur.y - (lay.rect.max.y - edge)).min(60.0)
                } else if cur.y < lay.rect.min.y + edge {
                    -((lay.rect.min.y + edge) - cur.y).min(60.0)
                } else {
                    0.0
                };
                if dy != 0.0 {
                    let y = (lay.offset + dy * 0.4).max(0.0);
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("marquee_scroll"), y));
                    ui.ctx().request_repaint();
                }
            }
        }
        if state.is_some() && !bg.dragged() {
            ui.ctx().data_mut(|d| d.remove::<(Pos2, Vec<String>)>(id));
        }
        // The rectangle fades out after release instead of vanishing.
        let vis = anim::hover_t(ui.ctx(), id.with("vis"), dragging);
        if vis > 0.0 {
            if let Some(r) = ui.ctx().data(|d| d.get_temp::<Rect>(id.with("rect"))) {
                let p = &self.palette;
                let painter = ui.painter().with_clip_rect(lay.rect);
                painter.rect_filled(r, CornerRadius::same(3), anim::with_alpha(p.accent, 0.14 * vis));
                painter.rect_stroke(r, CornerRadius::same(3), Stroke::new(1.0_f32, anim::with_alpha(p.accent, 0.8 * vis)), egui::StrokeKind::Inside);
            }
        }
        if bg.clicked() && !additive {
            self.selection.clear();
        }
        let _ = bg.context_menu(|ui| self.background_menu(ui));
    }

    /// Right-click on empty space in the list.
    fn background_menu(&mut self, ui: &mut Ui) {
        super::menu_enter(ui);
        super::submenu(ui, "View", |ui| {
            super::menu_enter(ui);
            let current = self.settings.list_view;
            for v in ListViewMode::ALL {
                let label = format!("{}\t{}", v.label(), v.shortcut());
                if super::menu_row(ui, Some(view_icon(v)), &label, super::MenuMark::Radio(current == v), true).clicked() {
                    self.settings.set_view(v);
                    ui.close();
                }
            }
        });
        super::submenu(ui, "Sort by", |ui| {
            super::menu_enter(ui);
            for key in [SortKey::Name, SortKey::Modified, SortKey::Kind, SortKey::Size, SortKey::Packed] {
                let on = self.sort.key == key;
                if super::mi_radio(ui, on, key.label()).clicked() {
                    self.set_sort(key);
                    ui.close();
                }
            }
        });
        super::menu_sep(ui);
        if super::mi(ui, "Refresh\tCtrl+R").clicked() {
            ui.close();
            self.reload_after_change();
        }
        if super::mi(ui, "Select All\tCtrl+A").clicked() {
            ui.close();
            self.select_all();
        }
        super::menu_sep(ui);
        if super::mi_enabled(ui, self.can_modify(), "Add Files…\tIns").clicked() {
            ui.close();
            self.add_files_pressed();
        }
        if super::mi_enabled(ui, self.can_extract(), "Extract All…\tCtrl+E").clicked() {
            ui.close();
            self.open_extract_dialog(false);
        }
    }

    /// Hover card for a row (Explorer's infotip).
    fn infotip(&self, ui: &mut Ui, i: usize) {
        let p = &self.palette;
        let (name, is_dir, ext) = self.row_identity(i);
        ui.set_max_width(320.0);
        ui.label(RichText::new(&name).strong().size(12.5).color(p.text));
        let line = |ui: &mut Ui, k: &str, v: String| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(k).size(11.5).color(p.text_faint));
                ui.label(RichText::new(v).size(11.5).color(p.text_muted));
            });
        };
        match self.rows.get(i) {
            Some(ListRow::Dir { size, .. }) => {
                line(ui, tr!("Type"), tr!("File folder").into());
                if *size > 0 {
                    line(ui, tr!("Size"), format_size(*size));
                }
            }
            Some(ListRow::File(idx)) => {
                let entry = self.archive.as_ref().and_then(|a| a.entries.iter().find(|e| e.index == *idx));
                if let Some(e) = entry {
                    let kind = if ext.is_empty() { tr!("File").to_string() } else { trf!("{} file", ext.to_uppercase()) };
                    line(ui, tr!("Type"), kind);
                    line(ui, tr!("Size"), format_size(e.size));
                    if e.size > 0 {
                        let ratio = e.packed as f64 / e.size as f64 * 100.0;
                        line(ui, tr!("Packed"), trf!("{} ({}%)", format_size(e.packed), format!("{ratio:.0}")));
                    }
                    if e.modified.is_some() {
                        line(ui, tr!("Modified"), format_datetime(&e.modified));
                    }
                    if e.encrypted {
                        line(ui, tr!("Encrypted"), tr!("Yes").into());
                    }
                }
            }
            _ => {}
        }
        let _ = is_dir;
    }

    /// Hover tint + selection ring for grid tiles.
    fn paint_tile_bg(
        &self,
        ui: &Ui,
        rect: Rect,
        p: &crate::theme::Palette,
        id: egui::Id,
        selected: bool,
        hovered: bool,
    ) {
        let ht = anim::hover_t(ui.ctx(), id.with("hov"), hovered && !selected);
        let st = anim::hover_t_with(ui.ctx(), id.with("sel"), selected, anim::NORMAL);
        let radius = CornerRadius::same(8);
        if ht > 0.0 {
            ui.painter().rect_filled(rect, radius, anim::with_alpha(p.hover, ht));
        }
        if st > 0.0 {
            ui.painter().rect_filled(rect, radius, anim::with_alpha(p.selection, st));
            ui.painter().rect_stroke(
                rect,
                radius,
                Stroke::new(1.0_f32, anim::with_alpha(p.accent, st * 0.8)),
                egui::StrokeKind::Inside,
            );
        }
    }

    /// Paint the icon (or thumbnail) for a row into the square `rect`.
    /// Returns the bottom edge of what was drawn so captions can follow it.
    #[allow(clippy::too_many_arguments)]
    fn paint_entry_icon(
        &mut self,
        ui: &Ui,
        rect: Rect,
        ext: &str,
        is_dir: bool,
        is_up: bool,
        key: Option<&String>,
        thumbs: bool,
        p: &crate::theme::Palette,
    ) -> f32 {
        if is_up {
            super::icons::paint(ui, rect.shrink(rect.width() * 0.15), super::icons::Icon::ArrowUp, p.text_muted, p.surface, 1.4);
            return rect.max.y;
        }
        if thumbs && !is_dir && classify(ext) == Kind::Image {
            if let Some(k) = key {
                if let Some((tex, [w, h])) = self.thumb(k) {
                    // Fit the picture in the icon box, keeping its aspect.
                    let aspect = w as f32 / h.max(1) as f32;
                    let size = if aspect >= 1.0 {
                        Vec2::new(rect.width(), rect.width() / aspect)
                    } else {
                        Vec2::new(rect.height() * aspect, rect.height())
                    };
                    // Sit on the icon box's baseline like Explorer.
                    let r = Rect::from_min_size(
                        Pos2::new(rect.center().x - size.x * 0.5, rect.max.y - size.y),
                        size,
                    );
                    let fade = anim::appear_t(ui.ctx(), egui::Id::new(("thumb_in", k)), anim::NORMAL);
                    let radius = CornerRadius::same(4);
                    ui.painter().add(
                        egui::epaint::Shadow {
                            offset: [0, 2],
                            blur: 8,
                            spread: 0,
                            color: anim::with_alpha(p.shadow, 0.6 * fade),
                        }
                        .as_shape(r, radius),
                    );
                    egui::Image::new((tex, size))
                        .corner_radius(radius)
                        .tint(Color32::WHITE.gamma_multiply(fade))
                        .paint_at(ui, r);
                    ui.painter().rect_stroke(
                        r,
                        radius,
                        Stroke::new(1.0_f32, anim::with_alpha(p.border, fade)),
                        egui::StrokeKind::Inside,
                    );
                    return r.max.y;
                }
            }
        }
        if let Some(bottom) = self.paint_shell_icon(ui, rect, ext, is_dir) {
            return bottom;
        }
        if rect.width() < 32.0 {
            paint_type_chip(ui, rect, ext, is_dir, p);
            rect.max.y
        } else {
            paint_grid_glyph(ui, rect, ext, is_dir, p)
        }
    }

    /// Real Explorer icon for this type, once loaded. Placeholder until then.
    fn paint_shell_icon(&mut self, ui: &Ui, rect: Rect, ext: &str, is_dir: bool) -> Option<f32> {
        use crate::shellicon::Subject;
        let subject = if is_dir { Subject::Folder } else { Subject::Ext(ext.to_lowercase()) };
        paint_shell_subject(&mut self.shell_icons, ui, rect, subject)
    }

    /// Drag the selection out of SuperZip. A drag that starts on a row
    /// outside the selection selects that row first and starts two frames
    /// later, so the new selection is painted before the modal drag runs.
    fn drag_out_step(&mut self, ui: &Ui, drag_row: Option<usize>) {
        let pending_id = egui::Id::new("dragout_pending");
        // Frames left before the deferred drag starts: one to paint the new
        // selection, one to present it.
        if let Some(left) = ui.ctx().data(|d| d.get_temp::<u8>(pending_id)) {
            if !ui.input(|i| i.pointer.primary_down()) {
                ui.ctx().data_mut(|d| d.remove::<u8>(pending_id));
            } else if left > 1 {
                ui.ctx().data_mut(|d| d.insert_temp(pending_id, left - 1));
                ui.ctx().request_repaint();
            } else {
                ui.ctx().data_mut(|d| d.remove::<u8>(pending_id));
                self.start_drag_out();
            }
            return;
        }
        let Some(i) = drag_row else { return };
        let Some(key) = self.row_key(i) else { return };
        if self.selection.contains(&key) {
            self.start_drag_out();
            return;
        }
        self.select_row(i, false, false);
        ui.ctx().data_mut(|d| d.insert_temp(pending_id, 2u8));
        ui.ctx().request_repaint();
    }

    fn empty_folder(&mut self, ui: &mut Ui) {
        let p = self.palette.clone();
        if !self.filter.trim().is_empty() || (self.find.active && !self.find.query.trim().is_empty()) {
            super::empty_state(ui, &p, tr!("No matches"), tr!("Try a different search term."));
        } else {
            super::empty_state(ui, &p, tr!("This folder is empty"), tr!("Drag files here to add them."));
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

    /// Thin outline on the keyboard cursor row when it isn't obvious from
    /// the selection (multi-select, or cursor moved with Ctrl).
    fn paint_cursor(&self, ui: &Ui, rect: Rect, p: &crate::theme::Palette, key: Option<&str>) {
        let Some(k) = key else { return };
        if self.cursor_key.as_deref() != Some(k) {
            return;
        }
        if self.selection.len() == 1 && self.selection.contains(k) {
            return;
        }
        ui.painter().rect_stroke(
            rect.shrink2(Vec2::new(4.0, 1.0)),
            CornerRadius::same(6),
            Stroke::new(1.0_f32, anim::with_alpha(p.accent, 0.7)),
            egui::StrokeKind::Inside,
        );
    }

    /// Scroll offset that brings `scroll_to_key` into view, if one is pending.
    fn take_scroll_target(&mut self, pitch: f32, per_row: usize) -> Option<f32> {
        let key = self.scroll_to_key.take()?;
        let i = self
            .row_table()
            .iter()
            .position(|(k, _, _)| k.as_deref() == Some(key.as_str()))?;
        let line = i / per_row.max(1);
        let (offset, height, _, _) = self.list_viewport;
        let top = line as f32 * pitch;
        let bottom = top + pitch;
        if top < offset {
            Some(top)
        } else if height > 0.0 && bottom > offset + height {
            Some(bottom - height)
        } else {
            None
        }
    }

    fn record_viewport(&mut self, offset: f32, height: f32, pitch: f32, per_row: usize) {
        let page = ((height / pitch.max(1.0)).floor() as usize).max(1);
        self.list_viewport = (offset, height, page, per_row.max(1));
    }

    /// Keyboard and mouse-button navigation for the file list.
    pub fn handle_list_keys(&mut self, ctx: &egui::Context) {
        use egui::{Key, Modifiers};
        // Explorer view shortcuts work everywhere outside text fields.
        if !ctx.wants_keyboard_input() && self.dialogs.open_count() == 0 {
            let cs = Modifiers::COMMAND | Modifiers::SHIFT;
            let picked = ctx.input_mut(|i| {
                [
                    (Key::Num1, ListViewMode::ExtraLargeIcons),
                    (Key::Num2, ListViewMode::LargeIcons),
                    (Key::Num3, ListViewMode::MediumIcons),
                    (Key::Num4, ListViewMode::SmallIcons),
                    (Key::Num6, ListViewMode::Details),
                ]
                .into_iter()
                .find(|(k, _)| i.consume_key(cs, *k))
                .map(|(_, v)| v)
            });
            if let Some(v) = picked {
                self.settings.set_view(v);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::P)) {
                self.settings.show_preview = !self.settings.show_preview;
            }
        }
        if !self.has_archive()
            || self.dialogs.open_count() > 0
            || self.confirm.is_some()
            || self.lightbox.is_some()
            || self.job.is_some()
        {
            return;
        }
        // Mouse back / forward buttons work wherever the pointer is.
        let (mouse_back, mouse_fwd) = ctx.input(|i| {
            (
                i.pointer.button_pressed(egui::PointerButton::Extra1),
                i.pointer.button_pressed(egui::PointerButton::Extra2),
            )
        });
        if mouse_back {
            self.history_step(true);
        }
        if mouse_fwd {
            self.history_step(false);
        }
        if ctx.wants_keyboard_input() {
            return;
        }

        #[derive(PartialEq)]
        enum Act {
            Move(isize),
            Home,
            End,
            Enter,
            OpenExternal,
            Up,
            Back,
            Forward,
            TogglePreview,
            SelectAll,
            Type(String),
        }
        let grid = self.settings.list_view != ListViewMode::Details;
        let (_, _, page, cols) = self.list_viewport;
        let cols = if grid { cols.max(1) as isize } else { 1 };
        let mut acts: Vec<Act> = Vec::new();
        let mut shift = false;
        ctx.input_mut(|i| {
            shift = i.modifiers.shift;
            let alt = i.modifiers.alt;
            if alt && i.consume_key(Modifiers::ALT, Key::ArrowLeft) {
                acts.push(Act::Back);
            }
            if alt && i.consume_key(Modifiers::ALT, Key::ArrowRight) {
                acts.push(Act::Forward);
            }
            if alt && i.consume_key(Modifiers::ALT, Key::ArrowUp) {
                acts.push(Act::Up);
            }
            if alt {
                return;
            }
            if i.consume_key(Modifiers::COMMAND, Key::A) {
                acts.push(Act::SelectAll);
            }
            if i.consume_key(Modifiers::COMMAND, Key::Enter) {
                acts.push(Act::OpenExternal);
            }
            if i.modifiers.command {
                return;
            }
            let moves = [
                (Key::ArrowDown, cols),
                (Key::ArrowUp, -cols),
                (Key::PageDown, page as isize * cols),
                (Key::PageUp, -(page as isize) * cols),
            ];
            for (key, d) in moves {
                if i.consume_key(Modifiers::NONE, key) {
                    acts.push(Act::Move(d));
                }
            }
            if grid {
                if i.consume_key(Modifiers::NONE, Key::ArrowRight) {
                    acts.push(Act::Move(1));
                }
                if i.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                    acts.push(Act::Move(-1));
                }
            }
            if i.consume_key(Modifiers::NONE, Key::Home) {
                acts.push(Act::Home);
            }
            if i.consume_key(Modifiers::NONE, Key::End) {
                acts.push(Act::End);
            }
            if i.modifiers.shift && i.consume_key(Modifiers::SHIFT, Key::Enter) {
                acts.push(Act::OpenExternal);
            } else if i.consume_key(Modifiers::NONE, Key::Enter) {
                acts.push(Act::Enter);
            }
            if i.consume_key(Modifiers::NONE, Key::Backspace) {
                acts.push(Act::Up);
            }
            if i.consume_key(Modifiers::NONE, Key::Space) {
                acts.push(Act::TogglePreview);
            }
            for ev in &i.events {
                if let egui::Event::Text(t) = ev {
                    if !t.trim().is_empty() {
                        acts.push(Act::Type(t.clone()));
                    }
                }
            }
        });
        if acts.is_empty() {
            return;
        }

        let table = self.row_table();
        let total = table.len();
        let cursor = self
            .cursor_key
            .as_ref()
            .and_then(|k| table.iter().position(|(rk, _, _)| rk.as_ref() == Some(k)));
        for act in acts {
            match act {
                Act::Move(_) | Act::Home | Act::End if total > 0 => {
                    let target = match act {
                        Act::Home => 0,
                        Act::End => total - 1,
                        Act::Move(d) => match cursor {
                            Some(c) => (c as isize + d).clamp(0, total as isize - 1) as usize,
                            None if d < 0 => total - 1,
                            None => 0,
                        },
                        _ => unreachable!(),
                    };
                    // Skip the ".." row, which has no key.
                    let target = if table[target].0.is_none() && total > 1 {
                        if target == 0 { 1 } else { target - 1 }
                    } else {
                        target
                    };
                    let Some(key) = table[target].0.clone() else { continue };
                    if shift {
                        let anchor = self.selection_anchor.unwrap_or(cursor.unwrap_or(target));
                        let (a, b) = if anchor <= target { (anchor, target) } else { (target, anchor) };
                        self.selection.clear();
                        for (k, _, _) in &table[a..=b] {
                            if let Some(k) = k {
                                self.selection.insert(k.clone());
                            }
                        }
                        self.cursor_key = Some(key.clone());
                        self.scroll_to_key = Some(key);
                    } else {
                        self.selection_anchor = Some(target);
                        self.focus_key(key);
                    }
                    return;
                }
                Act::Enter => {
                    match cursor {
                        Some(c) => self.activate_row(c),
                        None if self.selection.len() == 1 => {
                            if let Some(c) = table.iter().position(|(k, _, _)| {
                                k.as_ref().map(|k| self.selection.contains(k)).unwrap_or(false)
                            }) {
                                self.activate_row(c);
                            }
                        }
                        _ => {}
                    }
                    return;
                }
                Act::OpenExternal => {
                    if let Some(k) = self.single_selection() {
                        if !k.ends_with('/') {
                            self.open_entry_external(&k);
                        }
                    }
                }
                Act::Up => self.go_up(),
                Act::Back => self.history_step(true),
                Act::Forward => self.history_step(false),
                Act::TogglePreview => self.settings.show_preview = !self.settings.show_preview,
                Act::SelectAll => self.select_all(),
                Act::Type(t) => {
                    // Type-ahead: keep typing within ~1s to refine the match;
                    // repeating one letter cycles through names starting with it.
                    let now = std::time::Instant::now();
                    if now.duration_since(self.typeahead.1).as_millis() > 1000 {
                        self.typeahead.0.clear();
                    }
                    self.typeahead.1 = now;
                    self.typeahead.0.push_str(&t.to_lowercase());
                    let needle = self.typeahead.0.clone();
                    let mut chars = needle.chars();
                    let first = chars.next();
                    let cycling = first.is_some() && chars.all(|c| Some(c) == first);
                    let (needle, start) = if cycling && needle.chars().count() > 1 {
                        (first.unwrap().to_string(), cursor.map(|c| c + 1).unwrap_or(0))
                    } else {
                        (needle, cursor.unwrap_or(0))
                    };
                    let hit = (0..total)
                        .map(|o| (start + o) % total.max(1))
                        .find(|&i| table[i].0.is_some() && table[i].1.to_lowercase().starts_with(&needle));
                    if let Some(i) = hit {
                        self.selection_anchor = Some(i);
                        if let Some(k) = table[i].0.clone() {
                            self.focus_key(k);
                        }
                    }
                    return;
                }
                _ => {}
            }
        }
    }

    /// Staggered entrance after the listed folder changes. Returns the
    /// (possibly shifted) rect to paint into and the opacity to restore.
    fn row_enter(&self, ui: &mut Ui, rect: Rect, i: usize) -> (Rect, f32) {
        let before = ui.opacity();
        let delay = (i.min(24)) as f32 * 0.012;
        let t = anim::appear_delayed(
            ui.ctx(),
            egui::Id::new(("rows_enter", self.list_epoch)),
            delay,
            anim::NORMAL,
        );
        ui.set_opacity(before * t);
        (rect.translate(Vec2::new(0.0, anim::slide(6.0) * (1.0 - t))), before)
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_row_bg(
        &self,
        ui: &Ui,
        rect: Rect,
        p: &crate::theme::Palette,
        id: egui::Id,
        selected: bool,
        hovered: bool,
        zebra: bool,
    ) {
        if zebra {
            ui.painter().rect_filled(rect, 0, p.surface_alt);
        }
        // Inset pill so rows read as rounded "cards" rather than stripes.
        let pill = rect.shrink2(Vec2::new(4.0, 1.0));
        hover_fill(ui, pill, id.with("hov"), hovered && !selected, 6, p.hover);
        let st = anim::hover_t_with(ui.ctx(), id.with("sel"), selected, anim::NORMAL);
        if st > 0.0 {
            ui.painter()
                .rect_filled(pill, CornerRadius::same(6), anim::with_alpha(p.selection, st));
            let bar_h = (pill.height() - 10.0).max(4.0) * (0.4 + 0.6 * st);
            ui.painter().rect_filled(
                Rect::from_center_size(
                    Pos2::new(pill.min.x + 2.5, pill.center().y),
                    Vec2::new(3.0, bar_h),
                ),
                CornerRadius::same(2),
                anim::with_alpha(p.accent, st),
            );
        }
    }

    fn paint_row_content(
        &mut self,
        ui: &Ui,
        rect: Rect,
        p: &crate::theme::Palette,
        i: usize,
        cols: &[Column],
    ) {
        let (name, is_dir, ext) = self.row_identity(i);
        // Type icon (Explorer's own, chip while it loads).
        let chip = super::mirror_rect(
            Rect::from_min_size(Pos2::new(rect.min.x + 8.0, rect.center().y - 8.0), Vec2::new(16.0, 16.0)),
            rect,
        );
        let is_up = matches!(self.rows.get(i), Some(ListRow::Up));
        if !is_up {
            self.paint_entry_icon(ui, chip, &ext, is_dir, false, None, false, p);
        }
        if is_up {
            super::icons::paint(
                ui,
                chip,
                super::icons::Icon::ArrowUp,
                p.text_faint,
                p.surface,
                1.4,
            );
        }
        for col in cols {
            // Columns run from the reading start: mirrored for RTL.
            let cell = super::mirror_rect(
                Rect::from_min_size(Pos2::new(rect.min.x + col.x, rect.min.y), Vec2::new(col.width, rect.height())),
                rect,
            );
            let (text, color) = if is_up && col.key != SortKey::Name {
                (String::new(), p.text_faint)
            } else if col.key == SortKey::Name {
                (ellipsize(ui, &name, 12.5, col.width - CELL_INSET - 6.0), p.text)
            } else {
                self.cell_text(i, col.key, p)
            };
            if text.is_empty() {
                continue;
            }
            let (pos, align) = (
                Pos2::new(super::x_start(cell, CELL_INSET), cell.center().y),
                super::mirror_align(Align2::LEFT_CENTER),
            );
            // Narrow columns clip their text instead of spilling over.
            ui.painter().with_clip_rect(cell.shrink2(Vec2::new(1.0, 0.0)).intersect(ui.clip_rect())).text(
                pos,
                align,
                &text,
                FontId::proportional(if col.key == SortKey::Name { 12.5 } else { 11.5 }),
                color,
            );
        }
    }

    /// Text and colour of one Details cell (not Name, which is the row's
    /// name ellipsized to fit).
    fn cell_text(&self, i: usize, key: SortKey, p: &crate::theme::Palette) -> (String, Color32) {
        let Some(row) = self.rows.get(i) else { return (String::new(), p.text_faint) };
        let entry: Option<&Entry> = match row {
            ListRow::File(idx) => self.archive.as_ref().and_then(|a| a.entries.iter().find(|e| e.index == *idx)),
            _ => None,
        };
        match key {
            SortKey::Name => (self.row_identity(i).0, p.text),
            SortKey::Size => match row {
                ListRow::Dir { size, .. } => (if *size > 0 { format_size(*size) } else { String::new() }, p.text_muted),
                _ => (entry.map(|e| format_size(e.size)).unwrap_or_default(), p.text_muted),
            },
            SortKey::Packed => (
                entry
                    .map(|e| if e.is_dir || e.packed == 0 { String::new() } else { format_size(e.packed) })
                    .unwrap_or_default(),
                p.text_muted,
            ),
            SortKey::Encryption => {
                let encrypted = entry.map(|e| e.encrypted).unwrap_or(false);
                (
                    entry
                        .and_then(|e| e.enc_method.clone())
                        .unwrap_or_else(|| if encrypted { "AES".to_string() } else { String::new() }),
                    if encrypted { p.warning } else { p.text_faint },
                )
            }
            SortKey::Kind => (entry.map(|e| e.kind_label()).unwrap_or(tr!("Folder").into()), p.text_faint),
            SortKey::Modified => (
                match row {
                    ListRow::Dir { modified, .. } => format_datetime(modified),
                    _ => format_datetime(&entry.and_then(|e| e.modified)),
                },
                p.text_faint,
            ),
            SortKey::Method => (entry.map(|e| e.method.clone()).unwrap_or_default(), p.text_faint),
            SortKey::Crc => (format_crc(entry.and_then(|e| e.crc)), p.text_faint),
            SortKey::Attributes => (entry.map(|e| e.attributes_text()).unwrap_or_default(), p.text_faint),
        }
    }

    /// Width that fits the header and the widest cell of a column
    /// (Explorer's double-click-on-divider). Scans at most 5000 rows.
    fn autofit_width(&self, ui: &Ui, col: &Column) -> f32 {
        let p = &self.palette;
        let (size, pad) = if col.key == SortKey::Name { (12.5, 14.0) } else { (11.5, 18.0) };
        let mut w = text_width_cached(ui, crate::i18n::t(col.label), 11.5) + 24.0;
        for i in 0..self.rows.len().min(5000) {
            if matches!(self.rows.get(i), Some(ListRow::Up)) && col.key != SortKey::Name {
                continue;
            }
            let (text, _) = self.cell_text(i, col.key, p);
            if !text.is_empty() {
                w = w.max(super::text_width(ui, &text, size) + pad);
            }
        }
        w.ceil()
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
        self.cursor_key = self.row_key(i);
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
                if let Some(k) = self.row_key(i) {
                    self.activate_file(&k);
                }
            }
            None => {}
        }
    }

    fn row_context_menu(&mut self, ui: &mut Ui, i: usize) {
        super::menu_enter(ui);
        let key = self.row_key(i);
        let is_dir = matches!(self.rows.get(i), Some(ListRow::Dir { .. }) | Some(ListRow::Up));
        if let Some(k) = &key {
            if !self.selection.contains(k) {
                self.selection.clear();
                self.selection.insert(k.clone());
            }
        }
        let kind = key
            .as_deref()
            .filter(|_| !is_dir)
            .map(|k| classify(&k.rsplit('.').next().unwrap_or("").to_ascii_lowercase()));
        if is_dir {
            if super::mi(ui, "Open\tEnter").clicked() {
                ui.close();
                self.activate_row(i);
            }
        } else {
            if super::mi(ui, "Preview\tSpace").clicked() {
                ui.close();
                self.settings.show_preview = true;
            }
            if kind == Some(Kind::Image) && super::mi(ui, "View Full Size").clicked() {
                ui.close();
                self.settings.show_preview = true;
                self.lightbox = Some(Lightbox::default());
            }
            if kind == Some(Kind::Archive) && super::mi(ui, "Open Archive Inside").clicked() {
                ui.close();
                if let Some(k) = &key {
                    self.open_nested(k);
                }
            }
            if super::mi(ui, "Open with Default App\tCtrl+Enter").clicked() {
                ui.close();
                if let Some(k) = &key {
                    self.open_entry_external(k);
                }
            }
        }
        super::menu_sep(ui);
        if super::mi(ui, "Extract Selected…").clicked() {
            ui.close();
            self.open_extract_dialog(false);
        }
        if super::mi(ui, "Extract to Folder…").clicked() {
            ui.close();
            self.extract_here(false);
        }
        super::menu_sep(ui);
        let can_mod = self.can_modify();
        if super::mi_enabled(ui, can_mod, "Rename…\tF2")
            .clicked()
        {
            ui.close();
            self.rename_selected();
        }
        if super::mi_enabled(ui, can_mod, "Add File…\tIns")
            .clicked()
        {
            ui.close();
            self.add_files_pressed();
        }
        if super::mi_enabled(ui, can_mod, "Delete\tDel")
            .clicked()
        {
            ui.close();
            self.delete_selected();
        }
        super::menu_sep(ui);
        if super::mi(ui, "Select All\tCtrl+A").clicked() {
            ui.close();
            self.select_all();
        }
        if super::mi(ui, "Copy Name").clicked() {
            ui.close();
            let names: Vec<String> = self
                .selection
                .iter()
                .map(|k| k.trim_end_matches('/').rsplit('/').next().unwrap_or(k).to_string())
                .collect();
            ui.ctx().copy_text(names.join("\n"));
        }
        if super::mi(ui, "Copy Path in Archive").clicked() {
            ui.close();
            let mut paths: Vec<String> = self
                .selection
                .iter()
                .map(|k| k.trim_end_matches('/').to_string())
                .collect();
            paths.sort();
            ui.ctx().copy_text(paths.join("\n"));
        }
        let _ = is_dir;
    }

    /// Archive comment at the bottom of the navigation pane: resizable,
    /// scrollable, selectable, with Copy and Edit.
    fn sidebar_comment(&mut self, ui: &mut Ui, p: &crate::theme::Palette, text: &str) {
        let t = anim::appear_t(ui.ctx(), egui::Id::new("sidebar_comment_in"), anim::NORMAL);
        ui.set_opacity(t);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("COMMENT")).size(10.0).color(p.text_faint).strong());
            ui.with_layout(crate::ui::end_to_start(Align::Center), |ui| {
                if self.can_modify() {
                    let edit = super::icons::icon_button(ui, super::icons::Icon::Edit, Vec2::splat(22.0), p.text_muted, p.sidebar, p.hover);
                    if edit.on_hover_text(tr!("Edit comment")).clicked() {
                        self.open_comment_editor();
                    }
                }
                let copy = super::icons::icon_button(ui, super::icons::Icon::Copy, Vec2::splat(22.0), p.text_muted, p.sidebar, p.hover);
                if copy.on_hover_text(tr!("Copy comment")).clicked() {
                    ui.ctx().copy_text(text.to_string());
                    self.toast(tr!("Comment copied"), false);
                }
            });
        });
        ui.add_space(4.0);
        egui::Frame::new()
            .fill(p.surface_alt)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .id_salt("sidebar_comment_scroll")
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(text).size(11.5).color(p.text_muted))
                                .wrap()
                                .selectable(true),
                        );
                    });
            });
    }

    /// Load the current comment into the editor and open it.
    pub fn open_comment_editor(&mut self) {
        self.comment_text = self
            .archive
            .as_ref()
            .and_then(|a| a.comment.clone())
            .unwrap_or_default();
        self.dialogs.comment = true;
    }

    // -------------------------------------------------------------------
    // Preview panel
    // -------------------------------------------------------------------

    pub fn ui_preview_panel(&mut self, ctx: &egui::Context) {
        let p = self.palette.clone();
        let mut action = PvAction::None;
        egui::SidePanel::new(
            if super::rtl() { egui::panel::Side::Left } else { egui::panel::Side::Right },
            "preview",
        )
            .resizable(true)
            .default_width(320.0)
            .width_range(220.0..=760.0)
            .frame(egui::Frame::new().fill(p.surface_alt).inner_margin(egui::Margin::same(0)))
            .show_animated(ctx, self.settings.show_preview, |ui| {
 super::dir_root(ui, |ui| {
                // ---- header ----------------------------------------------------
                let (head, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::hover());
                let name = self.preview.as_ref().map(|pv| pv.name.clone());
                let title = name
                    .as_deref()
                    .map(|n| n.trim_end_matches('/').rsplit('/').next().unwrap_or(n).to_string())
                    .unwrap_or_else(|| tr!("Preview").into());
                let close = Rect::from_center_size(Pos2::new(super::x_end(head, 20.0), head.center().y), Vec2::splat(26.0));
                let close_resp = ui.interact(close, egui::Id::new("pv_close"), Sense::click());
                let ct = hover_fill(ui, close, close_resp.id.with("hov"), close_resp.hovered(), 6, p.hover);
                super::icons::paint(ui, close.shrink(7.0), super::icons::Icon::Close, anim::lerp_color(p.text_muted, p.text, ct), p.surface_alt, 1.4);
                if close_resp.on_hover_text(tr!("Close preview (Space)")).clicked() {
                    action = PvAction::Close;
                }
                // Offsets from the reading start (mirrored for RTL).
                let mut x = head.min.x + 14.0;
                if let Some(n) = &name {
                    let ext = n.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                    let chip = super::mirror_rect(Rect::from_min_size(Pos2::new(x, head.center().y - 9.0), Vec2::splat(18.0)), head);
                    let is_dir = n.ends_with('/');
                    self.paint_entry_icon(ui, chip, &ext, is_dir, false, None, false, &p);
                    x += 26.0;
                }
                let title_w = head.width() - (x - head.min.x) - 40.0;
                let title_resp = ui.interact(
                    super::mirror_rect(
                        Rect::from_min_size(Pos2::new(x, head.min.y), Vec2::new(title_w + 4.0, head.height())),
                        head,
                    ),
                    egui::Id::new("pv_title"),
                    Sense::hover(),
                );
                ui.painter().text(
                    Pos2::new(super::x_start(head, x - head.min.x), head.center().y),
                    super::mirror_align(Align2::LEFT_CENTER),
                    ellipsize(ui, &title, 13.0, title_w - 4.0),
                    FontId::proportional(13.0),
                    p.text,
                );
                if let Some(n) = &name {
                    title_resp.on_hover_text(n);
                }
                super::hline(ui, &p);

                let Some(prev) = &self.preview else {
                    ui.add_space(ui.available_height() * 0.3);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(tr!("Nothing selected")).size(13.0).color(p.text_muted));
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(tr!("Select a file, or double-click it"))
                                .size(11.5)
                                .color(p.text_faint),
                        );
                    });
                    return;
                };
                let name = prev.name.clone();

                // ---- details pinned at the bottom ------------------------------
                egui::TopBottomPanel::bottom("pv_details")
                    .frame(egui::Frame::new().fill(p.surface_alt).inner_margin(egui::Margin::symmetric(14, 10)))
                    .show_separator_line(true)
                    .show_inside(ui, |ui| {
 super::dir_root(ui, |ui| {
                        self.preview_details(ui, &p, &name, &mut action);
                    })
});

                // ---- content -------------------------------------------------------
                egui::CentralPanel::default()
                    .frame(egui::Frame::new().inner_margin(egui::Margin::same(12)))
                    .show_inside(ui, |ui| {
 super::dir_root(ui, |ui| {
                        let fade = anim::appear_t(ui.ctx(), egui::Id::new(("pv_in", &name)), anim::NORMAL);
                        ui.multiply_opacity(fade);
                        self.preview_content(ui, &p, &name, &mut action);
                    })
});
            })
});

        match action {
            PvAction::None => {}
            PvAction::Close => self.settings.show_preview = false,
            PvAction::Lightbox => self.lightbox = Some(Lightbox::default()),
            PvAction::OpenExternal(n) => self.open_entry_external(&n),
            PvAction::OpenNested(n) => self.open_nested(&n),
            PvAction::Navigate(dir) => self.navigate(dir),
            PvAction::Extract => self.open_extract_dialog(false),
            PvAction::OpenLink(url) => {
                let from = self.preview.as_ref().map(|pv| pv.name.clone()).unwrap_or_default();
                self.open_link(&url, &from);
            }
        }
    }

    fn preview_content(&mut self, ui: &mut Ui, p: &crate::theme::Palette, name: &str, action: &mut PvAction) {
        let Some(prev) = &self.preview else { return };
        let kind = prev.kind;
        let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        match &prev.state {
            PreviewState::Loading => {
                ui.add_space(ui.available_height() * 0.35);
                ui.vertical_centered(|ui| {
                    ui.add(egui::Spinner::new().size(22.0).color(p.accent));
                    ui.add_space(8.0);
                    ui.label(RichText::new(tr!("Loading preview…")).size(11.5).color(p.text_faint));
                });
            }
            PreviewState::Folder => {
                let dir = name.trim_end_matches('/').to_string();
                let stats = self
                    .tree
                    .as_ref()
                    .and_then(|t| t.node(&dir))
                    .map(|n| (n.subdirs.len(), n.files.len(), n.total_size));
                ui.add_space(ui.available_height() * 0.2);
                ui.vertical_centered(|ui| {
                    let (g, _) = ui.allocate_exact_size(Vec2::splat(96.0), Sense::hover());
                    paint_grid_glyph(ui, g, "", true, p);
                    if let Some((d, f, size)) = stats {
                        ui.label(
                            RichText::new(trf!("{} folder(s), {} file(s)", d, f))
                                .size(12.5)
                                .color(p.text),
                        );
                        ui.label(RichText::new(format_size(size)).size(11.5).color(p.text_muted));
                    }
                    ui.add_space(10.0);
                    if super::ghost_button(ui, p, tr!("Open folder")).clicked() {
                        *action = PvAction::Navigate(dir.clone());
                    }
                });
            }
            PreviewState::Image { texture, size } => {
                let avail = ui.available_rect_before_wrap();
                let caption_h = 22.0;
                let box_ = Rect::from_min_max(avail.min, Pos2::new(avail.max.x, avail.max.y - caption_h));
                let [w, h] = *size;
                let tex_size = texture.size_vec2();
                let aspect = tex_size.x / tex_size.y.max(1.0);
                // Never upscale small images past 2x; they get blurry.
                let max = Vec2::new(w as f32 * 2.0, h as f32 * 2.0).min(box_.size());
                let fit = if max.x / aspect <= max.y {
                    Vec2::new(max.x, max.x / aspect)
                } else {
                    Vec2::new(max.y * aspect, max.y)
                };
                let r = Rect::from_center_size(box_.center(), fit);
                paint_checkerboard(ui, r, p);
                let resp = ui.interact(r, egui::Id::new("pv_image"), Sense::click());
                ui.painter().image(
                    texture.id(),
                    r,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ZoomIn);
                }
                if resp.on_hover_text(tr!("Click to view full size")).clicked() {
                    *action = PvAction::Lightbox;
                }
                ui.painter().text(
                    Pos2::new(avail.center().x, avail.max.y - caption_h * 0.5),
                    Align2::CENTER_CENTER,
                    format!("{w} × {h} · {}", ext.to_uppercase()),
                    FontId::proportional(11.0),
                    p.text_faint,
                );
                ui.allocate_rect(avail, Sense::hover());
            }
            PreviewState::Text {
                text,
                starts,
                max_len,
                lines,
                encoding,
                truncated,
                links,
                markdown,
            } => {
                let mut copy = false;
                let mut wrap = self.text_wrap;
                let mut source = self.markdown_source;
                let rendered = markdown.is_some() && !source;
                // ---- toolbar: info on the left, controls on the right ----------
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.with_layout(crate::ui::end_to_start(Align::Center), |ui| {
                        if super::pane_icon_button(ui, p, super::icons::Icon::Copy, tr!("Copy all text"), true) {
                            copy = true;
                        }
                        if !rendered && super::pill_toggle(ui, p, tr!("Wrap"), wrap, tr!("Wrap long lines")) {
                            wrap = !wrap;
                        }
                        if markdown.is_some() {
                            let mut show_rendered = !source;
                            if super::segmented_small(ui, p, &mut show_rendered, &[(true, tr!("Preview")), (false, tr!("Source"))]) {
                                source = !show_rendered;
                            }
                        }
                        ui.with_layout(crate::ui::start_to_end(Align::Center), |ui| {
                            let lang = crate::preview::language(&ext).unwrap_or(tr!("Text"));
                            let info = if *truncated {
                                trf!("{} · {} lines · {} · first 2 MB", lang, lines, encoding)
                            } else {
                                trf!("{} · {} lines · {}", lang, lines, encoding)
                            };
                            ui.add(egui::Label::new(RichText::new(info).size(11.0).color(p.text_faint)).truncate());
                        });
                    });
                });
                ui.add_space(6.0);
                let frame = egui::Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(if rendered { egui::Margin::symmetric(14, 10) } else { egui::Margin::same(6) });
                let mut clicked: Option<String> = None;
                frame.show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    let font = FontId::monospace(12.0);
                    if let (Some(doc), false) = (markdown, source) {
                        egui::ScrollArea::vertical()
                            .id_salt(("md_view", name))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                // Keep content clear of the overlay scroll bar.
                                egui::Frame::new()
                                    .inner_margin(egui::Margin { right: 10, ..Default::default() })
                                    .show(ui, |ui| {
                                        clicked = super::markdown::show(ui, p, doc);
                                    });
                            });
                    } else if wrap {
                        egui::ScrollArea::vertical()
                            .id_salt(("text_wrap", name))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                // Wrapped layout is not virtualised; cap the size.
                                let shown = if text.len() > 256 * 1024 {
                                    let mut cut = 256 * 1024;
                                    while !text.is_char_boundary(cut) {
                                        cut -= 1;
                                    }
                                    &text[..cut]
                                } else {
                                    text.as_str()
                                };
                                let n = links.partition_point(|r| r.end <= shown.len());
                                let (job, l) = super::markdown::text_job(shown, 0, &links[..n], &font, p.text, p);
                                clicked = super::markdown::linked_label(ui, job, &l, true);
                            });
                    } else {
                        let row_h = ui.fonts_mut(|f| f.row_height(&font));
                        let char_w = super::text_width_mono(ui, 12.0);
                        let digits = starts.len().to_string().len() as f32;
                        let gutter = digits * char_w + 14.0;
                        let content_w = gutter + *max_len as f32 * char_w + 16.0;
                        // `show_rows` sizes rows with the item spacing in effect
                        // when it is called, so zero it here (not inside the
                        // closure) or the last rows of the view stay blank.
                        ui.spacing_mut().item_spacing.y = 0.0;
                        egui::ScrollArea::both()
                            .id_salt(("text_rows", name))
                            .auto_shrink([false, false])
                            .show_rows(ui, row_h, starts.len(), |ui, range| {
                                for li in range {
                                    let start = starts[li];
                                    let end = starts.get(li + 1).map(|e| e.saturating_sub(1)).unwrap_or(text.len());
                                    let line = text.get(start..end.max(start)).unwrap_or("");
                                    let first = links.partition_point(|r| r.end <= start);
                                    let last = first + links[first..].partition_point(|r| r.start < end);
                                    let line_links = &links[first..last];
                                    let sense = if line_links.is_empty() { Sense::hover() } else { Sense::click() };
                                    let (rect, resp) = ui.allocate_exact_size(
                                        Vec2::new(content_w.max(ui.available_width()), row_h),
                                        sense,
                                    );
                                    ui.painter().text(
                                        Pos2::new(rect.min.x + gutter - 10.0, rect.center().y),
                                        Align2::RIGHT_CENTER,
                                        (li + 1).to_string(),
                                        font.clone(),
                                        p.text_faint,
                                    );
                                    let x = rect.min.x + gutter;
                                    if line_links.is_empty() {
                                        ui.painter().text(
                                            Pos2::new(x, rect.center().y),
                                            Align2::LEFT_CENTER,
                                            line,
                                            font.clone(),
                                            p.text,
                                        );
                                    } else {
                                        let (job, l) = super::markdown::text_job(line, start, line_links, &font, p.text, p);
                                        let galley = ui.painter().layout_job(job);
                                        let origin = Pos2::new(x, rect.center().y - galley.size().y * 0.5);
                                        if let Some(u) = super::markdown::link_hit(ui, &resp, &galley, origin, &l) {
                                            clicked = Some(u);
                                        }
                                        ui.painter().galley(origin, galley, p.text);
                                    }
                                }
                            });
                    }
                });
                if let Some(url) = clicked {
                    *action = PvAction::OpenLink(url);
                }
                if copy {
                    ui.ctx().copy_text(text.clone());
                }
                self.text_wrap = wrap;
                self.markdown_source = source;
            }
            PreviewState::Hex { bytes, total } => {
                let info = if (bytes.len() as u64) < *total {
                    trf!("Binary · {} · first {}", format_size(*total), format_size(bytes.len() as u64))
                } else {
                    trf!("Binary · {}", format_size(*total))
                };
                ui.label(RichText::new(info).size(11.0).color(p.text_faint));
                ui.add_space(4.0);
                egui::Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_min_size(ui.available_size());
                        let font = FontId::monospace(11.5);
                        let row_h = ui.fonts_mut(|f| f.row_height(&font));
                        let char_w = super::text_width_mono(ui, 11.5);
                        let rows = bytes.len().div_ceil(16);
                        egui::ScrollArea::both()
                            .auto_shrink([false, false])
                            .show_rows(ui, row_h, rows, |ui, range| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                for r in range {
                                    let chunk = &bytes[r * 16..((r + 1) * 16).min(bytes.len())];
                                    let (rect, _) = ui.allocate_exact_size(
                                        Vec2::new((76.0 * char_w).max(ui.available_width()), row_h),
                                        Sense::hover(),
                                    );
                                    let hex: String = chunk.iter().map(|b| format!("{b:02X} ")).collect();
                                    let ascii: String = chunk
                                        .iter()
                                        .map(|&b| if (0x20..0x7F).contains(&b) { b as char } else { '·' })
                                        .collect();
                                    let y = rect.center().y;
                                    ui.painter().text(Pos2::new(rect.min.x, y), Align2::LEFT_CENTER, format!("{:08X}", r * 16), font.clone(), p.text_faint);
                                    ui.painter().text(Pos2::new(rect.min.x + 10.0 * char_w, y), Align2::LEFT_CENTER, hex, font.clone(), p.text);
                                    ui.painter().text(Pos2::new(rect.min.x + 59.0 * char_w, y), Align2::LEFT_CENTER, ascii, font.clone(), p.text_muted);
                                }
                            });
                    });
            }
            PreviewState::Audio => {
                self.audio_player_ui(ui, p, name);
            }
            PreviewState::External | PreviewState::TooLarge | PreviewState::Error(_) => {
                let (headline, sub, primary): (&str, String, Option<(&str, PvAction)>) = match (&prev.state, kind) {
                    (PreviewState::Error(e), _) => (tr!("Can't preview this file"), e.clone(), Some((tr!("Open with default app"), PvAction::OpenExternal(name.to_string())))),
                    (PreviewState::TooLarge, _) => (tr!("Too large to preview"), tr!("Open it in its own app instead.").into(), Some((tr!("Open with default app"), PvAction::OpenExternal(name.to_string())))),
                    (_, Kind::Video) => (tr!("Video"), tr!("Plays in your default video player.").into(), Some((tr!("▶  Play video"), PvAction::OpenExternal(name.to_string())))),
                    (_, Kind::Archive) => (tr!("Archive inside an archive"), tr!("Open it right here in SuperZip.").into(), Some((tr!("Open archive"), PvAction::OpenNested(name.to_string())))),
                    _ => (tr!("Document"), tr!("Opens in the app associated with it.").into(), Some((tr!("Open with default app"), PvAction::OpenExternal(name.to_string())))),
                };
                ui.add_space(ui.available_height() * 0.2);
                ui.vertical_centered(|ui| {
                    let (g, _) = ui.allocate_exact_size(Vec2::splat(96.0), Sense::hover());
                    if kind == Kind::Video {
                        ui.painter().rect_filled(g.shrink(6.0), CornerRadius::same(18), p.accent_soft);
                        paint_play_icon(ui.painter(), g.center(), 18.0, p.accent);
                    } else {
                        paint_grid_glyph(ui, g, &ext, false, p);
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new(headline).size(13.5).strong().color(p.text));
                    ui.add_space(2.0);
                    ui.label(RichText::new(sub).size(11.5).color(if matches!(prev.state, PreviewState::Error(_)) { p.danger } else { p.text_muted }));
                    ui.add_space(12.0);
                    if let Some((label, act)) = primary {
                        if super::primary_button(ui, p, label).clicked() {
                            *action = act;
                        }
                    }
                });
            }
        }
    }

    fn audio_player_ui(&mut self, ui: &mut Ui, p: &crate::theme::Palette, name: &str) {
        if let Some(err) = &self.audio.error {
            ui.colored_label(p.danger, RichText::new(err).size(11.5));
            return;
        }
        let playing = self.audio.is_playing();
        let pos = self.audio.position();
        let dur = self.audio.duration;
        ui.add_space(ui.available_height() * 0.12);
        ui.vertical_centered(|ui| {
            // Album-art style tile with a gently pulsing ring while playing.
            let (tile, _) = ui.allocate_exact_size(Vec2::splat(132.0), Sense::hover());
            if playing {
                let k = anim::pulse(ui.ctx(), 1.2);
                ui.painter().rect_stroke(
                    tile.expand(2.0 + 3.0 * k),
                    CornerRadius::same(30),
                    Stroke::new(2.0_f32, anim::with_alpha(p.accent, 0.35 * (1.0 - k))),
                    egui::StrokeKind::Outside,
                );
            }
            ui.painter().rect_filled(tile, CornerRadius::same(28), p.accent_soft);
            ui.painter().text(tile.center(), Align2::CENTER_CENTER, "♪", FontId::proportional(56.0), p.accent);
            ui.add_space(12.0);
            let title = name.rsplit('/').next().unwrap_or(name);
            ui.label(RichText::new(ellipsize(ui, title, 13.0, ui.available_width() - 20.0)).size(13.0).strong().color(p.text));
            ui.add_space(14.0);

            // Seek bar.
            let w = (ui.available_width() - 24.0).max(120.0);
            let (bar, resp) = ui.allocate_exact_size(Vec2::new(w, 16.0), Sense::click_and_drag());
            let track = Rect::from_center_size(bar.center(), Vec2::new(bar.width(), 4.0));
            let total = dur.map(|d| d.as_secs_f32()).unwrap_or(0.0);
            let mut frac = if total > 0.0 { (pos.as_secs_f32() / total).clamp(0.0, 1.0) } else { 0.0 };
            if let (Some(ptr), true) = (resp.interact_pointer_pos(), total > 0.0) {
                frac = ((ptr.x - bar.min.x) / bar.width()).clamp(0.0, 1.0);
                if resp.drag_stopped() || resp.clicked() {
                    self.audio.seek(std::time::Duration::from_secs_f32(frac * total));
                }
            }
            ui.painter().rect_filled(track, CornerRadius::same(2), p.border);
            ui.painter().rect_filled(
                Rect::from_min_size(track.min, Vec2::new(track.width() * frac, track.height())),
                CornerRadius::same(2),
                p.accent,
            );
            let knob_t = anim::hover_t(ui.ctx(), resp.id.with("knob"), resp.hovered() || resp.dragged());
            ui.painter().circle_filled(
                Pos2::new(track.min.x + track.width() * frac, track.center().y),
                4.0 + 2.5 * knob_t,
                p.accent,
            );
            ui.horizontal(|ui| {
                ui.set_width(w);
                ui.label(RichText::new(crate::audio::format_time(pos)).size(10.5).color(p.text_faint));
                ui.with_layout(crate::ui::end_to_start(Align::Center), |ui| {
                    let d = dur.map(crate::audio::format_time).unwrap_or_else(|| "--:--".into());
                    ui.label(RichText::new(d).size(10.5).color(p.text_faint));
                });
            });
            ui.add_space(10.0);

            // Play / pause.
            let (btn, bresp) = ui.allocate_exact_size(Vec2::splat(52.0), Sense::click());
            let bt = anim::hover_t(ui.ctx(), bresp.id.with("hov"), bresp.hovered());
            let r = 24.0 + 2.0 * bt - if bresp.is_pointer_button_down_on() { 2.0 } else { 0.0 };
            ui.painter().circle_filled(btn.center(), r, anim::lerp_color(p.accent, p.accent_hover, bt));
            if playing {
                for dx in [-5.0, 5.0] {
                    ui.painter().rect_filled(
                        Rect::from_center_size(btn.center() + Vec2::new(dx, 0.0), Vec2::new(5.0, 18.0)),
                        CornerRadius::same(1),
                        p.accent_text,
                    );
                }
            } else {
                paint_play_icon(ui.painter(), btn.center() + Vec2::new(2.0, 0.0), 10.0, p.accent_text);
            }
            if bresp.on_hover_text(if playing { tr!("Pause") } else { tr!("Play") }).clicked() {
                self.audio.toggle();
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space((ui.available_width() - 146.0).max(0.0) * 0.5);
                // Speaker: click to mute / unmute (remembers the level).
                let muted = self.audio.volume <= 0.001;
                let icon = if muted { super::icons::Icon::Mute } else { super::icons::Icon::Volume };
                let tip = if muted { tr!("Unmute") } else { tr!("Mute") };
                let sp = super::icons::icon_button(ui, icon, Vec2::splat(28.0), p.text_muted, p.surface_alt, p.hover);
                if sp.on_hover_text(tip).clicked() {
                    let saved_id = egui::Id::new("volume_before_mute");
                    if muted {
                        let back = ui.ctx().data(|d| d.get_temp::<f32>(saved_id)).unwrap_or(0.8).max(0.05);
                        self.audio.set_volume(back);
                    } else {
                        ui.ctx().data_mut(|d| d.insert_temp(saved_id, self.audio.volume));
                        self.audio.set_volume(0.0);
                    }
                }
                let mut v = self.audio.volume;
                if volume_bar(ui, p, &mut v) {
                    self.audio.set_volume(v);
                }
            });
        });
        if playing {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    fn preview_details(&mut self, ui: &mut Ui, p: &crate::theme::Palette, name: &str, action: &mut PvAction) {
        let Some(info) = &self.archive else { return };
        let Some(e) = info.find(name) else {
            return;
        };
        let id = egui::Id::new("pv_details_open");
        let mut open = ui.ctx().data_mut(|d| *d.get_persisted_mut_or_insert_with(id, || false));
        if super::expand_button(ui, p, tr!("Details"), open) {
            open = !open;
            ui.ctx().data_mut(|d| d.insert_persisted(id, open));
        }
        if open {
            ui.add_space(2.0);
            if !e.is_dir {
                super::kv_line(ui, p, tr!("Size"), &format_size(e.size));
                super::kv_line(ui, p, tr!("Compressed"), &format!("{} ({})", format_size(e.packed), crate::model::format_ratio(e.packed, e.size)));
                super::kv_line(ui, p, tr!("Method"), &e.method);
            }
            if e.encrypted {
                super::kv_line(ui, p, tr!("Encryption"), e.enc_method.as_deref().unwrap_or(tr!("Yes")));
            }
            if e.crc.is_some() {
                super::kv_line(ui, p, tr!("CRC"), &format_crc(e.crc));
            }
            super::kv_line(ui, p, tr!("Modified"), &format_datetime(&e.modified));
            super::kv_line(ui, p, tr!("Type"), &e.kind_label());
            if !e.attributes_text().is_empty() {
                super::kv_line(ui, p, tr!("Attributes"), &e.attributes_text());
            }
        }
        if !e.is_dir {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if super::ghost_button(ui, p, tr!("Open")).on_hover_text(tr!("Open with the default app (Ctrl+Enter)")).clicked() {
                    *action = PvAction::OpenExternal(name.to_string());
                }
                if super::ghost_button(ui, p, tr!("Extract…")).clicked() {
                    *action = PvAction::Extract;
                }
            });
        }
    }

    /// Full-window image viewer: scroll to zoom, drag to pan, ←/→ for the
    /// neighbouring images, double-click for 100 %, Esc to close.
    pub fn ui_lightbox(&mut self, ctx: &egui::Context) {
        let Some(mut lb) = self.lightbox else { return };
        let appear = anim::appear_t(ctx, egui::Id::new("lightbox"), anim::NORMAL);
        let screen = ctx.content_rect();

        // Neighbouring images in the current folder.
        let table = self.row_table();
        let images: Vec<String> = table
            .iter()
            .filter(|(k, n, dir)| {
                k.is_some() && !dir && classify(&n.rsplit('.').next().unwrap_or("").to_ascii_lowercase()) == Kind::Image
            })
            .filter_map(|(k, _, _)| k.clone())
            .collect();
        let current = self.preview.as_ref().map(|pv| pv.name.clone()).unwrap_or_default();
        let idx = images.iter().position(|n| *n == current);

        let mut close = false;
        let mut step: isize = 0;
        ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) {
                close = true;
            }
            if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight)
                || i.consume_key(egui::Modifiers::NONE, egui::Key::Space)
            {
                step = 1;
            }
            if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) {
                step = -1;
            }
            if i.consume_key(egui::Modifiers::NONE, egui::Key::Num0) {
                lb = Lightbox::default();
            }
        });

        egui::Area::new(egui::Id::new("lightbox_area"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let painter = ui.painter().clone();
                painter.rect_filled(screen, 0, Color32::from_black_alpha((235.0 * appear) as u8));
                let resp = ui.allocate_rect(screen, Sense::click_and_drag());
                let stage = screen.shrink2(Vec2::new(70.0, 64.0));

                match self.preview.as_ref().map(|pv| &pv.state) {
                    Some(PreviewState::Image { texture, size }) => {
                        let orig = Vec2::new(size[0] as f32, size[1] as f32);
                        let fit = (stage.width() / orig.x).min(stage.height() / orig.y).min(1.0);
                        let scale = if lb.zoom > 0.0 { lb.zoom } else { fit };
                        // Wheel zoom around the pointer.
                        let scroll = ui.input(|i| i.smooth_scroll_delta.y + i.zoom_delta().ln() * 300.0);
                        if scroll.abs() > 0.1 && resp.hovered() {
                            let new = (scale * (1.0 + scroll * 0.002)).clamp(0.05, 32.0);
                            if let Some(ptr) = resp.hover_pos() {
                                let from_center = ptr - stage.center() - lb.pan;
                                lb.pan -= from_center * (new / scale - 1.0);
                            }
                            lb.zoom = new;
                        }
                        if resp.dragged() {
                            lb.pan += resp.drag_delta();
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                        }
                        if resp.double_clicked() {
                            lb = if lb.zoom == 0.0 && fit < 1.0 {
                                Lightbox { zoom: 1.0, pan: Vec2::ZERO }
                            } else {
                                Lightbox::default()
                            };
                        }
                        let scale = if lb.zoom > 0.0 { lb.zoom } else { fit };
                        let pop = 0.96 + 0.04 * appear;
                        let r = Rect::from_center_size(stage.center() + lb.pan, orig * scale * pop);
                        painter.with_clip_rect(screen).image(
                            texture.id(),
                            r,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE.gamma_multiply(appear),
                        );
                        if resp.clicked() && !r.contains(resp.interact_pointer_pos().unwrap_or(r.center())) {
                            close = true;
                        }
                        // Caption.
                        let mut caption = format!("{} × {} · {:.0}%", size[0], size[1], scale * 100.0);
                        if let Some(i) = idx {
                            caption = format!("{} / {} · {caption}", i + 1, images.len());
                        }
                        painter.text(
                            Pos2::new(screen.center().x, screen.max.y - 28.0),
                            Align2::CENTER_CENTER,
                            caption,
                            FontId::proportional(12.0),
                            Color32::from_white_alpha((170.0 * appear) as u8),
                        );
                    }
                    Some(PreviewState::Loading) | None => {
                        let a = egui::Spinner::new().size(28.0).color(Color32::WHITE);
                        ui.put(Rect::from_center_size(screen.center(), Vec2::splat(32.0)), a);
                    }
                    Some(_) => close = true,
                }

                // Title.
                let title = current.rsplit('/').next().unwrap_or(&current).to_string();
                painter.text(
                    Pos2::new(screen.min.x + 24.0, screen.min.y + 30.0),
                    Align2::LEFT_CENTER,
                    title,
                    FontId::proportional(14.0),
                    Color32::from_white_alpha((230.0 * appear) as u8),
                );
                // Close button.
                let xr = Rect::from_center_size(Pos2::new(screen.max.x - 30.0, screen.min.y + 30.0), Vec2::splat(34.0));
                let xresp = ui.interact(xr, egui::Id::new("lb_close"), Sense::click());
                let xt = anim::hover_t(ui.ctx(), xresp.id.with("hov"), xresp.hovered());
                painter.circle_filled(xr.center(), 17.0, Color32::from_white_alpha((20.0 + 30.0 * xt) as u8));
                super::icons::paint(ui, xr.shrink(10.0), super::icons::Icon::Close, Color32::WHITE, Color32::BLACK, 1.6);
                if xresp.on_hover_text(tr!("Close (Esc)")).clicked() {
                    close = true;
                }
                // Previous / next.
                if images.len() > 1 {
                    for (dir, x) in [(-1isize, screen.min.x + 34.0), (1, screen.max.x - 34.0)] {
                        let r = Rect::from_center_size(Pos2::new(x, screen.center().y), Vec2::new(44.0, 72.0));
                        let br = ui.interact(r, egui::Id::new(("lb_nav", dir)), Sense::click());
                        let t = anim::hover_t(ui.ctx(), br.id.with("hov"), br.hovered());
                        painter.rect_filled(r, CornerRadius::same(10), Color32::from_white_alpha((12.0 + 28.0 * t) as u8));
                        super::icons::paint(
                            ui,
                            Rect::from_center_size(r.center(), Vec2::splat(20.0)),
                            if dir < 0 { super::icons::Icon::ChevronLeft } else { super::icons::Icon::ChevronRight },
                            Color32::from_white_alpha((150.0 + 100.0 * t) as u8),
                            Color32::BLACK,
                            2.0,
                        );
                        if br.clicked() {
                            step = dir;
                        }
                    }
                }
            });

        if step != 0 && !images.is_empty() {
            let i = idx.unwrap_or(0) as isize;
            let n = images.len() as isize;
            let next = images[((i + step) % n + n) as usize % images.len()].clone();
            self.focus_key(next);
            lb = Lightbox::default();
        }
        self.lightbox = if close { None } else { Some(lb) };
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
 super::dir_root(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    let summary = if let Some(o) = &self.pending_open {
                        ui.add(egui::Spinner::new().size(12.0).color(p.accent));
                        trf!(
                            "Opening {}…",
                            o.path
                                .file_name()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_default()
                        )
                    } else {
                        match (&self.archive, &self.tree) {
                            (Some(info), Some(tree)) => summary_line(info, tree),
                            _ => tr!("Ready").to_string(),
                        }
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
                    ui.with_layout(crate::ui::end_to_start(Align::Center), |ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new(400.0, 22.0),
                            crate::ui::end_to_start(Align::Center),
                            |ui| {
                                // Explorer's quick view toggles, bottom right.
                                ui.spacing_mut().item_spacing.x = 2.0;
                                for (mode, label) in [
                                    (ListViewMode::LargeIcons, tr!("Large icons")),
                                    (ListViewMode::Details, tr!("Details")),
                                ] {
                                    let active = self.settings.list_view == mode;
                                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(24.0, 22.0), Sense::click());
                                    let ht = hover_fill(ui, rect, resp.id.with("hov"), resp.hovered() && !active, 5, p.hover);
                                    let at = anim::hover_t_with(ui.ctx(), resp.id.with("act"), active, anim::NORMAL);
                                    if at > 0.0 {
                                        ui.painter().rect_filled(
                                            rect.shrink(3.0 * (1.0 - at)),
                                            CornerRadius::same(5),
                                            anim::with_alpha(p.accent_soft, at),
                                        );
                                    }
                                    let color = anim::lerp_color(anim::lerp_color(p.text_muted, p.text, ht), p.accent, at);
                                    super::icons::paint(ui, rect.shrink2(Vec2::new(5.0, 4.0)), view_icon(mode), color, p.header, 1.3);
                                    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, active, label));
                                    if resp.on_hover_text(label).clicked() {
                                        self.settings.set_view(mode);
                                    }
                                }
                                ui.add_space(8.0);
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if let Some(info) = self.archive.as_ref() {
                                    if info.volumes.len() > 1 {
                                        ui.label(
                                            RichText::new(trf!(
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
                                            RichText::new(trf!(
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
            })
});
    }

    // -------------------------------------------------------------------
    // Overlays
    // -------------------------------------------------------------------

    pub fn ui_toast(&mut self, ctx: &egui::Context) {
        let now = std::time::Instant::now();
        self.toasts.retain(|t| now < t.until);
        if self.toasts.is_empty() {
            return;
        }
        let p = self.palette.clone();
        let mut y = if self.settings.show_status_bar { -42.0 } else { -16.0 };
        let mut dismiss = None;
        let mut animating = false;
        // Newest at the bottom, older ones stacked above.
        for toast in self.toasts.iter().rev() {
            let age = now.duration_since(toast.born).as_secs_f32();
            let left = toast.until.saturating_duration_since(now).as_secs_f32();
            let life = toast.until.duration_since(toast.born).as_secs_f32().max(0.1);
            let enter = if anim::enabled() {
                egui::emath::easing::cubic_out((age / anim::NORMAL).min(1.0))
            } else {
                1.0
            };
            let exit = if anim::enabled() { (left / 0.25).min(1.0) } else { 1.0 };
            animating |= enter < 1.0 || exit < 1.0;
            let alpha = enter * exit;
            let offset = y + anim::slide(18.0) * (1.0 - enter) + anim::slide(8.0) * (1.0 - exit);
            let accent = if toast.error { p.danger } else { p.success };
            let area = egui::Area::new(egui::Id::new(("toast", toast.id)))
                .order(egui::Order::Foreground)
                .anchor(Align2::CENTER_BOTTOM, [0.0, offset])
                .interactable(true)
                .show(ctx, |ui| {
                    ui.multiply_opacity(alpha);
                    let frame = egui::Frame::new()
                        .fill(p.surface)
                        .stroke(Stroke::new(1.0_f32, p.border_strong))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(egui::Margin { left: 12, right: 16, top: 10, bottom: 12 })
                        .shadow(egui::epaint::Shadow {
                            offset: [0, 8],
                            blur: 24,
                            spread: 0,
                            color: p.shadow,
                        })
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (icon, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                                if toast.error {
                                    let grow = egui::emath::easing::back_out((age / 0.3).min(1.0));
                                    ui.painter().circle_filled(icon.center(), 9.0 * grow, accent);
                                    ui.painter().text(
                                        icon.center(),
                                        Align2::CENTER_CENTER,
                                        "!",
                                        FontId::proportional(12.0),
                                        Color32::WHITE,
                                    );
                                } else {
                                    let check_t = if anim::enabled() { (age / 0.45).min(1.0) } else { 1.0 };
                                    animating |= check_t < 1.0;
                                    super::paint_check_badge(
                                        ui.painter(),
                                        icon.center(),
                                        9.0,
                                        check_t,
                                        accent,
                                        Color32::WHITE,
                                    );
                                }
                                ui.add_space(4.0);
                                ui.add(
                                    egui::Label::new(RichText::new(&toast.text).size(12.0).color(p.text))
                                        .wrap_mode(egui::TextWrapMode::Wrap),
                                );
                            });
                        });
                    // Countdown line along the bottom edge.
                    let r = frame.response.rect;
                    let frac = (left / life).clamp(0.0, 1.0);
                    let line = Rect::from_min_size(
                        Pos2::new(r.min.x + 10.0, r.max.y - 3.0),
                        Vec2::new((r.width() - 20.0) * frac, 2.0),
                    );
                    ui.painter()
                        .rect_filled(line, CornerRadius::same(1), anim::with_alpha(accent, 0.6));
                    frame.response
                });
            if area.inner.interact(Sense::click()).clicked() {
                dismiss = Some(toast.id);
            }
            y -= area.response.rect.height() + 8.0;
        }
        if let Some(id) = dismiss {
            self.toasts.retain(|t| t.id != id);
        }
        // The countdown line moves continuously; 30 fps is plenty for it.
        ctx.request_repaint_after(std::time::Duration::from_millis(if animating { 0 } else { 33 }));
    }

    /// Full-window drop target shown while files are dragged over SuperZip.
    pub fn ui_drop_overlay(&mut self, ctx: &egui::Context) {
        let show = self.drag_hover && self.job.is_none();
        let t = anim::hover_t_with(ctx, egui::Id::new("drop_overlay"), show, anim::NORMAL);
        if t <= 0.0 {
            return;
        }
        let p = self.palette.clone();
        let hovered: Vec<PathBuf> = ctx.input(|i| {
            i.raw.hovered_files.iter().filter_map(|f| f.path.clone()).collect()
        });
        let single_archive = hovered.len() == 1
            && Format::detect(&hovered[0]) != Format::Unsupported
            && hovered[0].is_file();
        let (title, subtitle, icon) = if single_archive {
            let name = hovered[0]
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            (trf!("Open {}", name), tr!("Release to browse the archive").to_string(), super::icons::Icon::Open)
        } else if hovered.is_empty() {
            (tr!("Drop files here").to_string(), tr!("Archives open, other files are compressed").to_string(), super::icons::Icon::Extract)
        } else {
            let n = hovered.len();
            let title = if n == 1 { tr!("Compress 1 item").to_string() } else { trf!("Compress {} items", n) };
            let sub = if self.has_archive() && self.can_modify() {
                tr!("Release to compress or add to the open archive").to_string()
            } else {
                tr!("Release to create a new archive").to_string()
            };
            (title, sub, super::icons::Icon::New)
        };

        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::new("drop_overlay_area"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .interactable(false)
            .show(ctx, |ui| {
                let painter = ui.painter();
                painter.rect_filled(screen, 0, anim::with_alpha(p.bg, 0.82 * t));
                let zone = screen.shrink(22.0 + anim::slide(10.0) * (1.0 - t));
                painter.rect_filled(zone, CornerRadius::same(18), anim::with_alpha(p.accent_glow, t));
                // Marching dashes and a breathing stroke while hovering.
                let breath = anim::pulse(ctx, 1.8);
                let march = anim::clock(ctx) * 24.0;
                super::dashed_rect(
                    painter,
                    zone,
                    18.0,
                    Stroke::new(
                        1.6 + breath * 0.8,
                        anim::with_alpha(anim::lerp_color(p.accent_soft, p.accent, 0.55 + 0.45 * breath), t),
                    ),
                    10.0,
                    7.0,
                    march,
                );
                let bob = (anim::clock(ctx) * 2.6).sin() * anim::slide(4.0);
                let c = zone.center();
                let badge = Rect::from_center_size(Pos2::new(c.x, c.y - 34.0 + bob), Vec2::splat(76.0));
                painter.rect_filled(badge, CornerRadius::same(22), anim::with_alpha(p.accent_soft, t));
                super::icons::paint(
                    ui,
                    badge.shrink(22.0),
                    icon,
                    anim::with_alpha(p.accent, t),
                    p.bg,
                    2.0,
                );
                painter.text(
                    Pos2::new(c.x, c.y + 28.0),
                    Align2::CENTER_CENTER,
                    ellipsize(ui, &title, 20.0, zone.width() - 80.0),
                    FontId::proportional(20.0),
                    anim::with_alpha(p.text, t),
                );
                painter.text(
                    Pos2::new(c.x, c.y + 54.0),
                    Align2::CENTER_CENTER,
                    subtitle,
                    FontId::proportional(12.5),
                    anim::with_alpha(p.text_muted, t),
                );
            });
    }

    pub fn ui_confirm(&mut self, ctx: &egui::Context) {
        let Some(confirm) = self.confirm.take() else { return };
        let p = self.palette.clone();
        let mut keep = true;
        let mut confirmed = false;
        use crate::app::ConfirmAction as CA;
        // Destructive actions get a red button and no Enter shortcut.
        let (verb, danger, icon) = match &confirm.action {
            CA::DeleteArchive | CA::DeleteEntries(_) => (tr!("Delete"), true, super::icons::Icon::Delete),
            CA::ResetSettings => (tr!("Reset"), true, super::icons::Icon::Refresh),
            CA::CloseArchive => (tr!("Close Archive"), false, super::icons::Icon::Archive),
            CA::Quit => (tr!("Quit"), false, super::icons::Icon::Info),
        };
        let head = super::DialogHead::icon(icon).tone(if danger {
            super::Tone::Danger
        } else {
            super::Tone::Accent
        });
        let (closed, _) = super::dialog_with(ctx, "confirm", &confirm.title, head, &p, 420.0, |ui| {
            ui.add(egui::Label::new(RichText::new(&confirm.message).size(13.0).color(p.text)).wrap());
            super::dialog_footer(ui, &p, |ui| {
                let yes = if danger {
                    super::danger_button(ui, &p, verb).clicked()
                } else {
                    super::primary_action(ui, &p, verb)
                };
                if yes {
                    confirmed = true;
                }
                if super::ghost_button(ui, &p, tr!("Cancel")).clicked() {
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
                        self.toast(tr!("The archive file has been deleted"), false);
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
        let Some(progress) = self.job.clone() else {
            self.ui_job_finished(ctx);
            return;
        };
        let p = self.palette.clone();
        let raw_fraction = progress.fraction();
        let current = progress
            .current
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let title = progress
            .title
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| tr!("Working").into());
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
        let bytes_total = progress
            .bytes_total
            .load(std::sync::atomic::Ordering::Relaxed);
        let paused = progress.paused.load(std::sync::atomic::Ordering::Relaxed);
        let indeterminate = bytes_total == 0 && files_total == 0;
        // Glide toward the real value instead of stepping.
        let fraction = anim::value_t(ctx, egui::Id::new("progress_fraction"), raw_fraction, 0.35);
        let icon = match self.job_kind {
            crate::app::JobKind::Extract => super::icons::Icon::Extract,
            crate::app::JobKind::Create | crate::app::JobKind::Update => super::icons::Icon::Archive,
            crate::app::JobKind::Test | crate::app::JobKind::Repair => super::icons::Icon::Test,
            crate::app::JobKind::Recover => super::icons::Icon::Lock,
            crate::app::JobKind::None => super::icons::Icon::Refresh,
        };
        let status = if paused {
            tr!("Paused").to_string()
        } else if indeterminate {
            tr!("Working…").to_string()
        } else if raw_fraction > 0.02 && elapsed > 1.0 {
            let left = elapsed * (1.0 - raw_fraction as f64) / raw_fraction as f64;
            trf!("About {} left", format_duration(left))
        } else {
            trf!("{}s elapsed", format!("{:.1}", elapsed))
        };
        let head = super::DialogHead::icon(icon).subtitle(&status).no_close().pass_through();
        super::dialog_with(ctx, "progress", &title, head, &p, 480.0, |ui| {
            // File being processed + big percentage on the right.
            ui.horizontal(|ui| {
                let pct = if indeterminate {
                    String::new()
                } else {
                    format!("{:.0}%", raw_fraction * 100.0)
                };
                let pct_w = super::text_width(ui, &pct, 20.0);
                let name = if current.is_empty() { tr!("Preparing…") } else { current.as_str() };
                ui.label(
                    RichText::new(ellipsize(ui, name, 12.5, ui.available_width() - pct_w - 16.0))
                        .size(12.5)
                        .color(p.text_muted),
                );
                ui.with_layout(crate::ui::end_to_start(Align::Center), |ui| {
                    ui.label(RichText::new(pct).size(20.0).strong().color(p.text));
                });
            });
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 8.0), Sense::hover());
            super::paint_progress_anim(ui, rect, fraction, &p, !paused, indeterminate);
            let speed = if elapsed > 0.25 { bytes_done as f64 / elapsed } else { 0.0 };
            let mut detail = if bytes_total > 0 {
                trf!("{} of {} files · {} of {}", files_done, files_total, format_size(bytes_done), format_size(bytes_total))
            } else {
                trf!("{} of {} files · {}", files_done, files_total, format_size(bytes_done))
            };
            if speed > 0.0 && !paused {
                detail.push_str(&format!(" · {}/s", format_size(speed as u64)));
            }
            ui.label(RichText::new(detail).size(12.0).color(p.text_faint));
            super::dialog_footer(ui, &p, |ui| {
                if super::danger_button(ui, &p, tr!("Stop")).clicked() {
                    progress.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                let label = if paused { tr!("Resume") } else { tr!("Pause") };
                if super::ghost_button(ui, &p, label).clicked() {
                    progress.paused.store(!paused, std::sync::atomic::Ordering::SeqCst);
                }
            });
        });
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }

    /// Brief "done" card with an animated check after a job succeeds.
    fn ui_job_finished(&mut self, ctx: &egui::Context) {
        const HOLD: f32 = 0.75;
        const FADE: f32 = 0.25;
        let Some(fin) = &self.job_finish else { return };
        let age = fin.at.elapsed().as_secs_f32();
        if !anim::enabled() || age > HOLD + FADE {
            self.job_finish = None;
            return;
        }
        ctx.request_repaint();
        let p = self.palette.clone();
        let title = fin.title.clone();
        let alpha = 1.0 - ((age - HOLD) / FADE).clamp(0.0, 1.0);
        egui::Area::new(egui::Id::new("progress_dim_done"))
            .order(egui::Order::Middle)
            .anchor(Align2::LEFT_TOP, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.painter().rect_filled(
                    ctx.content_rect(),
                    0,
                    anim::with_alpha(
                        if p.dark {
                            Color32::from_black_alpha(140)
                        } else {
                            Color32::from_black_alpha(60)
                        },
                        alpha,
                    ),
                );
            });
        egui::Area::new(egui::Id::new("progress_done"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, [0.0, -anim::slide(8.0) * (1.0 - alpha)])
            .show(ctx, |ui| {
                ui.multiply_opacity(alpha);
                egui::Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.border_strong))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(egui::Margin::symmetric(28, 20))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 14],
                        blur: 40,
                        spread: 0,
                        color: p.shadow,
                    })
                    .show(ui, |ui| {
                        ui.set_min_width(220.0);
                        ui.vertical_centered(|ui| {
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(52.0), Sense::hover());
                            super::paint_check_badge(
                                ui.painter(),
                                r.center(),
                                24.0,
                                (age / 0.5).min(1.0),
                                p.success,
                                Color32::WHITE,
                            );
                            ui.add_space(10.0);
                            ui.label(RichText::new(tr!("Done")).size(15.0).strong().color(p.text));
                            ui.label(RichText::new(title).size(11.5).color(p.text_muted));
                        });
                    });
            });
    }
}

/// Actions the preview pane asks for, applied after drawing.
enum PvAction {
    None,
    Close,
    Lightbox,
    OpenExternal(String),
    OpenNested(String),
    Navigate(String),
    Extract,
    /// A link in a text or Markdown preview.
    OpenLink(String),
}

/// Light/dark checks behind images so transparency is visible.
fn paint_checkerboard(ui: &Ui, rect: Rect, p: &crate::theme::Palette) {
    let (a, b) = if p.dark {
        (Color32::from_gray(44), Color32::from_gray(56))
    } else {
        (Color32::from_gray(236), Color32::from_gray(250))
    };
    ui.painter().rect_filled(rect, 0, a);
    let sq = 8.0;
    let painter = ui.painter().with_clip_rect(rect);
    let cols = (rect.width() / sq).ceil() as i32;
    let rows = (rect.height() / sq).ceil() as i32;
    if cols * rows > 40_000 {
        return;
    }
    for y in 0..rows {
        for x in 0..cols {
            if (x + y) % 2 == 0 {
                painter.rect_filled(
                    Rect::from_min_size(rect.min + Vec2::new(x as f32 * sq, y as f32 * sq), Vec2::splat(sq)),
                    0,
                    b,
                );
            }
        }
    }
}

/// Right-pointing play triangle centred on `c`.
fn paint_play_icon(painter: &egui::Painter, c: Pos2, r: f32, color: Color32) {
    painter.add(egui::Shape::convex_polygon(
        vec![
            c + Vec2::new(-r * 0.7, -r),
            c + Vec2::new(r, 0.0),
            c + Vec2::new(-r * 0.7, r),
        ],
        color,
        Stroke::NONE,
    ));
}

fn format_duration(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    if s >= 3600 {
        format!("{}h {:02}m", s / 3600, (s % 3600) / 60)
    } else if s >= 60 {
        format!("{}m {:02}s", s / 60, s % 60)
    } else {
        format!("{s}s")
    }
}

#[derive(Clone)]
struct Column {
    key: SortKey,
    label: &'static str,
    x: f32,
    width: f32,
}

/// Left padding of text inside a Details cell (header and rows share it).
const CELL_INSET: f32 = 6.0;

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

/// True once per press when a row is dragged far enough to start a drag-out.
/// Holding the button still never counts, unlike egui's own drag start.
fn drag_out_trigger(ui: &Ui, resp: &egui::Response) -> bool {
    let fired_id = egui::Id::new("dragout_fired");
    let (down, moved) = ui.input(|i| {
        let moved = match (i.pointer.press_origin(), i.pointer.latest_pos()) {
            (Some(a), Some(b)) => a.distance(b) >= 6.0,
            _ => false,
        };
        (i.pointer.primary_down(), moved)
    });
    let fired = ui.ctx().data(|d| d.get_temp::<bool>(fired_id)).unwrap_or(false);
    if !down {
        if fired {
            ui.ctx().data_mut(|d| d.remove::<bool>(fired_id));
        }
        return false;
    }
    if fired || !moved || !resp.dragged_by(egui::PointerButton::Primary) {
        return false;
    }
    ui.ctx().data_mut(|d| d.insert_temp(fired_id, true));
    true
}

/// Cell size for the icon views at icon edge `s`.
fn grid_cell(s: f32, compact: bool, width: f32) -> Vec2 {
    if compact {
        Vec2::new((200.0 + s * 2.0).min(width - 12.0).max(160.0), (s + 10.0).max(26.0))
    } else {
        Vec2::new((s + 36.0).max(84.0), s + 50.0)
    }
}

/// Centered file name, wrapped to at most two lines (Explorer style).
fn paint_wrapped_name(ui: &Ui, name: &str, size: f32, rect: Rect, color: Color32) {
    let mut job = egui::text::LayoutJob::simple(name.to_owned(), FontId::proportional(size), color, rect.width());
    job.wrap.max_rows = 2;
    job.wrap.break_anywhere = true;
    job.halign = Align::Center;
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let pos = Pos2::new(rect.center().x, rect.min.y);
    ui.painter().galley(pos, galley, color);
}

/// Draw a shell icon centred on the bottom of `rect` (as Explorer aligns
/// icons). Returns the bottom of the visible artwork, or `None` while the
/// icon is still loading.
pub fn paint_shell_subject(
    icons: &mut crate::shellicon::ShellIcons,
    ui: &Ui,
    rect: Rect,
    subject: crate::shellicon::Subject,
) -> Option<f32> {
    let ppp = ui.ctx().pixels_per_point();
    let edge = rect.width().min(rect.height());
    let (tex, native, bottom) = icons.get(subject.clone(), edge * ppp)?;
    // Never upscale small artwork past its native size (it would blur).
    let draw = edge.min(native / ppp * if native >= 200.0 { 1.0 } else { 1.25 }).max(edge.min(16.0));
    let r = Rect::from_min_size(
        Pos2::new(rect.center().x - draw * 0.5, rect.max.y - draw),
        Vec2::splat(draw),
    );
    let fade = anim::appear_t(ui.ctx(), egui::Id::new(("shell_icon_in", format!("{subject:?}"))), anim::FAST);
    egui::Image::new((tex, r.size()))
        .tint(Color32::WHITE.gamma_multiply(fade))
        .paint_at(ui, r);
    Some(r.min.y + r.height() * bottom)
}

/// Toolbar/menu icon for a file-list view.
fn view_icon(v: ListViewMode) -> super::icons::Icon {
    use super::icons::Icon;
    match v {
        ListViewMode::Details => Icon::ViewDetails,
        ListViewMode::SmallIcons => Icon::ViewSmall,
        ListViewMode::MediumIcons => Icon::ViewMedium,
        ListViewMode::LargeIcons => Icon::ViewLarge,
        ListViewMode::ExtraLargeIcons => Icon::ViewXL,
    }
}

/// Pending scroll offset from marquee auto-scroll, if any.
fn take_marquee_scroll(ui: &Ui) -> Option<f32> {
    ui.ctx().data_mut(|d| d.remove_temp::<f32>(egui::Id::new("marquee_scroll")))
}

/// Volume control for the audio preview: a visible track with the level
/// filled in accent, a knob that grows on hover, drag/click to set, and
/// the mouse wheel to nudge. Returns true when the level changed.
fn volume_bar(ui: &mut Ui, p: &crate::theme::Palette, v: &mut f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(110.0, 24.0), Sense::click_and_drag());
    let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width() - 12.0, 4.0));
    let mut changed = false;
    if resp.is_pointer_button_down_on() || resp.dragged() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let nv = ((pos.x - track.min.x) / track.width()).clamp(0.0, 1.0);
            if (nv - *v).abs() > f32::EPSILON {
                *v = nv;
                changed = true;
            }
        }
    }
    if resp.hovered() {
        let wheel = ui.input(|i| i.raw_scroll_delta.y);
        if wheel != 0.0 {
            *v = (*v + wheel.signum() * 0.05).clamp(0.0, 1.0);
            changed = true;
        }
    }
    let active = resp.hovered() || resp.dragged();
    let ht = anim::hover_t(ui.ctx(), resp.id.with("hov"), active);
    let shown = anim::value_t(ui.ctx(), resp.id.with("val"), *v, anim::FAST);
    let painter = ui.painter();
    painter.rect_filled(track, CornerRadius::same(2), p.border_strong);
    let fill = Rect::from_min_max(track.min, Pos2::new(track.min.x + track.width() * shown, track.max.y));
    painter.rect_filled(fill, CornerRadius::same(2), p.accent);
    let knob = Pos2::new(fill.max.x, track.center().y);
    painter.circle_filled(knob, 5.0 + 1.5 * ht, p.accent);
    painter.circle_stroke(knob, 5.0 + 1.5 * ht, Stroke::new(2.0_f32, p.surface_alt));
    if active {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.widget_info(|| egui::WidgetInfo::slider(true, *v as f64, tr!("Volume")));
    let _ = resp.on_hover_text(trf!("Volume {}%", (*v * 100.0).round() as i32));
    changed
}
