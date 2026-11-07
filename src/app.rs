//! Application state and the top level update loop.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;

use crate::engine::{
    self, ArchiveInfo, CreatePlan, ExtractPlan, InputFile, Progress, ReadCtx, Stats,
};
use crate::format::Format;
use crate::model::{format_size, sort_entries, Entry, SortKey, SortSpec, Tree};
use crate::settings::{
    Accent, Density, ListViewMode, OverwritePolicy, Settings, SubfolderMode, ThemeMode, ToolbarSize,
};
use crate::theme::{self, Palette};
use crate::SzError;

// ---------------------------------------------------------------------------
// Dialog state
// ---------------------------------------------------------------------------

pub struct ExtractDlg {
    pub dest: String,
    pub all: bool,
    pub subfolder: SubfolderMode,
    pub overwrite: OverwritePolicy,
    pub delete_after: bool,
    pub remember: bool,
    pub password: String,
    pub show_password: bool,
    pub flat: bool,
    /// Number of entries to be extracted, for the summary line.
    pub count: usize,
    pub bytes: u64,
    pub exists_warning: bool,
}

pub struct CreateDlg {
    pub name: String,
    pub dest_dir: String,
    pub format: Format,
    pub level: u8,
    pub encryption: engine::EncKind,
    pub password: String,
    pub password2: String,
    pub show_password: bool,
    pub encrypt_names: bool,
    pub split: String,
    pub comment: String,
    pub advanced: bool,
    pub inputs: Vec<PathBuf>,
    pub add_paths: Vec<PathBuf>,
    pub each_name: bool,
    pub store_symlinks: bool,
    pub delete_src: bool,
    pub test_after: bool,
    pub total_files: usize,
    pub total_bytes: u64,
    pub sfx: bool,
}

#[derive(Clone)]
pub struct PasswordDlg {
    pub title: String,
    pub description: String,
    pub value: String,
    pub confirm: String,
    pub show: bool,
    pub ask_confirm: bool,
    pub apply_all: bool,
    pub request: PasswordRequest,
    pub error: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub enum PasswordRequest {
    /// Needed to open an archive.
    Open(PathBuf),
    /// Needed to extract.
    Extract,
    /// Master password for the password manager.
    Master,
    /// Set a new master password.
    MasterNew,
}

pub struct DuplicateDlg {
    pub conflicts: usize,
    pub policy: OverwritePolicy,
    pub apply_all: bool,
    pub plan: ExtractPlan,
}

pub struct DropDlg {
    pub paths: Vec<PathBuf>,
}

pub struct RenameDlg {
    pub from: String,
    pub to: String,
    pub error: Option<String>,
}

pub struct SfxDlg {
    pub title: String,
    pub run: String,
    pub target: String,
    pub autoclose: bool,
    pub message: String,
}

pub struct RecoverDlg {
    pub digits: bool,
    pub lower: bool,
    pub upper: bool,
    pub symbols: bool,
    pub space: bool,
    pub min_len: usize,
    pub max_len: usize,
    pub prefix: String,
    pub threads: usize,
    pub found: Option<String>,
    pub running: bool,
    pub progress: Option<Arc<Progress>>,
    pub slot: Option<Arc<std::sync::Mutex<Option<String>>>>,
}

pub struct RepairDlg {
    pub src: String,
    pub dest: String,
    pub result: Option<String>,
    pub running: bool,
    pub progress: Option<Arc<Progress>>,
}

pub struct PassmanDlg {
    pub entries: Vec<crate::passman::PasswordEntry>,
    pub needs_master: bool,
    pub master: String,
    pub master_error: Option<String>,
    pub unlocked: bool,
    pub edit_index: Option<usize>,
    pub edit_password: String,
    pub edit_display: String,
    pub show_values: bool,
    pub has_master: bool,
}

impl Default for PassmanDlg {
    fn default() -> Self {
        let (vault, needs) = crate::passman::Vault::load();
        Self {
            entries: vault.entries,
            needs_master: needs,
            master: String::new(),
            master_error: None,
            unlocked: !needs,
            edit_index: None,
            edit_password: String::new(),
            edit_display: String::new(),
            show_values: false,
            has_master: needs,
        }
    }
}

#[derive(Default)]
pub struct Dialogs {
    pub extract: Option<ExtractDlg>,
    pub create: Option<CreateDlg>,
    pub password: Option<PasswordDlg>,
    pub duplicate: Option<DuplicateDlg>,
    pub drop: Option<DropDlg>,
    pub rename: Option<RenameDlg>,
    pub sfx: Option<SfxDlg>,
    pub recover: Option<RecoverDlg>,
    pub repair: Option<RepairDlg>,
    pub passman: Option<PassmanDlg>,
    pub settings: bool,
    pub about: bool,
    pub comment: bool,
    pub find: bool,
}

// ---------------------------------------------------------------------------
// List rows
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub enum ListRow {
    Dir {
        path: String,
        name: String,
        size: u64,
        packed: u64,
        modified: Option<chrono::DateTime<chrono::Local>>,
    },
    File(usize),
    /// ".." entry
    Up,
}

impl ListRow {
    pub fn key(&self) -> String {
        match self {
            ListRow::Dir { path, .. } => path.clone(),
            ListRow::File(i) => {
                let _ = i;
                String::new()
            }
            ListRow::Up => "..".into(),
        }
    }
}

#[derive(Clone, Default)]
pub struct FindState {
    pub query: String,
    pub case_sensitive: bool,
    pub results: Vec<usize>,
    pub active: bool,
    pub selected: Option<usize>,
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

pub struct App {
    pub settings: Settings,
    pub palette: Palette,
    pub dark: bool,

    pub archive: Option<Arc<ArchiveInfo>>,
    pub tree: Option<Tree>,
    pub cwd: String,
    pub selection: HashSet<String>,
    pub last_clicked: Option<String>,
    pub selection_anchor: Option<usize>,
    pub last_clicked_row: Option<usize>,
    pub tree_expanded: HashSet<String>,
    pub sort: SortSpec,
    pub rows: Vec<ListRow>,
    pub rows_signature: String,

    pub job: Option<Arc<Progress>>,
    pub job_kind: JobKind,
    pub toast: Option<Toast>,
    pub dialogs: Dialogs,
    pub settings_tab: usize,

    pub filter: String,
    pub find: FindState,
    pub comment_text: String,
    pub codepage: String,

    pub preview: Option<Preview>,
    pub pending_drop: Vec<PathBuf>,
    pub status_text: String,
    pub title_cache: String,
    pub passman_master: Option<String>,
    pub sfx_cfg: engine::SfxMeta,
    pub started: Instant,
    pub last_save: Instant,
    pub confirm: Option<Confirm>,
    pub open_after: Option<PathBuf>,
    pub show_tree: bool,
    pub minimize_next: bool,
    pub stats_info: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    None,
    Extract,
    Create,
    Test,
    Update,
    Recover,
    Repair,
}

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub until: Instant,
}

pub struct Confirm {
    pub title: String,
    pub message: String,
    pub action: ConfirmAction,
}

#[derive(Clone)]
pub enum ConfirmAction {
    DeleteArchive,
    CloseArchive,
    DeleteEntries(Vec<String>),
    ResetSettings,
    Quit,
}

pub struct Preview {
    pub name: String,
    pub texture: Option<egui::TextureHandle>,
    pub size: [usize; 2],
    pub error: Option<String>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let settings = Settings::load();
        theme::install_fonts(&cc.egui_ctx, &settings);
        let dark = match settings.theme_mode {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => !crate::platform::system_prefers_light(),
        };
        let palette = theme::palette(dark, settings.accent);
        theme::apply(&cc.egui_ctx, &settings, dark);
        crate::platform::apply_title_bar(dark, Some(palette.surface_rgb()));
        let mut app = Self {
            sort: settings.sort_spec(),
            codepage: settings.default_codepage.clone(),
            palette,
            dark,
            settings,
            archive: None,
            tree: None,
            cwd: String::new(),
            selection: HashSet::new(),
            last_clicked: None,
            selection_anchor: None,
            last_clicked_row: None,
            tree_expanded: HashSet::new(),
            rows: Vec::new(),
            rows_signature: String::new(),
            job: None,
            job_kind: JobKind::None,
            toast: None,
            dialogs: Dialogs::default(),
            settings_tab: 0,
            filter: String::new(),
            find: FindState::default(),
            comment_text: String::new(),
            preview: None,
            pending_drop: Vec::new(),
            status_text: String::new(),
            title_cache: String::new(),
            passman_master: None,
            sfx_cfg: engine::SfxMeta::default(),
            started: Instant::now(),
            last_save: Instant::now(),
            confirm: None,
            open_after: None,
            show_tree: true,
            minimize_next: false,
            stats_info: None,
        };
        // Command line: open the first path argument (tolerate quotes added by
        // shells and drag & drop).
        let args: Vec<String> = std::env::args().skip(1).collect();
        if std::env::var("SUPERZIP_DEBUG_ARGS").is_ok() {
            let _ = std::fs::write(
                std::env::temp_dir().join("superzip-args.txt"),
                format!("{args:?}"),
            );
        }
        for a in &args {
            let cleaned = a.trim_matches('"').trim_matches('\'');
            if cleaned.is_empty() || cleaned.starts_with('-') || cleaned.starts_with('/') {
                continue;
            }
            let p = PathBuf::from(cleaned);
            if p.is_dir() {
                // Dropping a folder means "compress this".
                app.open_create_dialog(vec![p]);
                break;
            }
            if p.exists() {
                app.open_archive(p);
                break;
            }
        }
        // Development helper: open a dialog immediately (used for screenshots).
        if let Ok(which) = std::env::var("SUPERZIP_OPEN_DIALOG") {
            match which.as_str() {
                "extract" => app.open_extract_dialog(false),
                "create" => {
                    if app.dialogs.create.is_none() {
                        // Avoid the native picker in automated runs.
                        if let Some(info) = app.archive.as_ref() {
                            if let Some(parent) = info.path.parent() {
                                app.open_create_dialog(vec![parent.to_path_buf()]);
                            }
                        }
                    }
                }
                "settings" => app.dialogs.settings = true,
                "passman" => app.open_passman(),
                "about" => app.dialogs.about = true,
                "find" => {
                    app.dialogs.find = true;
                    app.find.active = true;
                }
                "comment" => app.open_comment_dialog(),
                "sfx" => app.open_sfx_dialog(),
                "recover" => app.open_recover_dialog(),
                "repair" => app.open_repair_dialog(),
                _ => {}
            }
        }
        app
    }

    // -------------------------------------------------------------------
    // Job plumbing
    // -------------------------------------------------------------------

    pub fn start_job<F>(&mut self, kind: JobKind, title: &str, f: F)
    where
        F: FnOnce(crate::engine::Job) -> Result<Stats, SzError> + Send + 'static,
    {
        if self.job.is_some() {
            self.toast("Another operation is still running", true);
            return;
        }
        self.job = Some(crate::jobs::spawn(title, f));
        self.job_kind = kind;
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    fn poll_job(&mut self, ctx: &egui::Context) {
        let Some(progress) = self.job.clone() else {
            return;
        };
        if !progress.finished.load(std::sync::atomic::Ordering::SeqCst) {
            ctx.request_repaint_after(Duration::from_millis(80));
            return;
        }
        let outcome = progress.take_result();
        let kind = self.job_kind;
        self.job = None;
        self.job_kind = JobKind::None;
        match outcome {
            Some(Ok(stats)) => {
                let msg = match kind {
                    JobKind::Extract => format!("Extraction completed. {}", stats.summary()),
                    JobKind::Create => format!("Archiving completed. {}", stats.summary()),
                    JobKind::Test => {
                        if stats.warnings.is_empty() {
                            "No errors found during the test operation.".to_string()
                        } else {
                            format!("Test finished with {} warning(s)", stats.warnings.len())
                        }
                    }
                    JobKind::Update => format!("Archive updated. {}", stats.summary()),
                    JobKind::Recover => "Password recovery finished".to_string(),
                    JobKind::Repair => format!("Repair completed. {}", stats.summary()),
                    JobKind::None => stats.summary(),
                };
                self.toast(&msg, false);
                if !stats.warnings.is_empty() {
                    self.status_text = stats.warnings.join(" | ");
                }
                if kind == JobKind::Extract {
                    if let Some(dir) = self.open_after.take() {
                        let _ = open_in_explorer(&dir);
                    }
                }
                if kind == JobKind::Create || kind == JobKind::Update {
                    self.reload_after_change();
                }
                if kind == JobKind::Recover {
                    if let Some(d) = self.dialogs.recover.as_mut() {
                        d.running = false;
                    }
                }
                if kind == JobKind::Repair {
                    if let Some(d) = self.dialogs.repair.as_mut() {
                        d.running = false;
                        d.result = Some("Repair completed successfully".into());
                    }
                    self.reload_after_change();
                }
            }
            Some(Err(e)) => {
                if e == "Cancelled" {
                    self.toast("Cancelled", false);
                } else {
                    self.toast(&e, true);
                    if e.contains("assword") {
                        // Ask for the password and let the user retry.
                        let path = self
                            .archive
                            .as_ref()
                            .map(|a| a.path.clone())
                            .unwrap_or_default();
                        self.ask_password(PasswordRequest::Open(path), "Enter Password", &e);
                    }
                }
                if kind == JobKind::Recover {
                    if let Some(d) = self.dialogs.recover.as_mut() {
                        d.running = false;
                    }
                }
                if kind == JobKind::Repair {
                    if let Some(d) = self.dialogs.repair.as_mut() {
                        d.running = false;
                        d.result = Some(e);
                    }
                }
            }
            None => {}
        }
    }

    pub fn toast(&mut self, msg: &str, error: bool) {
        self.toast = Some(Toast {
            text: msg.to_string(),
            error,
            until: Instant::now() + Duration::from_secs(if error { 8 } else { 5 }),
        });
    }

    // -------------------------------------------------------------------
    // Opening / closing
    // -------------------------------------------------------------------

    pub fn open_archive(&mut self, path: PathBuf) {
        if self.busy() {
            self.toast("Please wait for the current operation", true);
            return;
        }
        let password = self.archive_password_for(&path);
        let ctx = ReadCtx {
            password,
            encoding: crate::engine::text::encoding_for(&self.codepage),
            auto_detect: self.settings.auto_detect_codepage,
            ignore_crc: false,
        };
        match engine::open(&path, &ctx) {
            Ok(info) => {
                if std::env::var("SUPERZIP_DEBUG_ARGS").is_ok() {
                    let _ = std::fs::write(
                        std::env::temp_dir().join("superzip-open.txt"),
                        format!("ok entries={} format={:?}", info.entries.len(), info.format),
                    );
                }
                if info.entries.iter().any(|e| e.encrypted) && info.format == Format::SevenZ {
                    // Header readable, data encrypted: ask for the password now.
                }
                self.settings.push_recent(&path);
                self.archive = Some(Arc::new(info));
                self.cwd.clear();
                self.selection.clear();
                self.filter.clear();
                self.find = FindState::default();
                self.preview = None;
                self.comment_text = String::new();
                self.refresh_tree();
                self.status_text.clear();
                self.settings.last_extract_dir = path
                    .parent()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default();
                let title = format!(
                    "{} — {}",
                    path.file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default(),
                    crate::APP_NAME
                );
                let _ = title;
                self.maybe_save();
            }
            Err(e) => {
                let msg = e.to_string();
                if std::env::var("SUPERZIP_DEBUG_ARGS").is_ok() {
                    let _ = std::fs::write(
                        std::env::temp_dir().join("superzip-open.txt"),
                        format!("err {msg}"),
                    );
                }
                if msg.to_lowercase().contains("password") {
                    self.ask_password(PasswordRequest::Open(path), "Enter Password", &msg);
                } else {
                    self.toast(&msg, true);
                }
            }
        }
    }

    fn archive_password_for(&self, _path: &Path) -> Option<String> {
        None
    }

    pub fn close_archive(&mut self) {
        self.archive = None;
        self.tree = None;
        self.rows.clear();
        self.rows_signature.clear();
        self.selection.clear();
        self.preview = None;
        self.cwd.clear();
        self.filter.clear();
        self.find = FindState::default();
        self.title_cache = crate::APP_NAME.to_string();
    }

    pub fn reload_after_change(&mut self) {
        if let Some(info) = &self.archive {
            let path = info.path.clone();
            let password = info.ctx.password.clone();
            let ctx = ReadCtx {
                password,
                encoding: info.ctx.encoding,
                auto_detect: info.ctx.auto_detect,
                ignore_crc: false,
            };
            match engine::open(&path, &ctx) {
                Ok(fresh) => {
                    self.archive = Some(Arc::new(fresh));
                    self.refresh_tree();
                    self.selection.retain(|s| {
                        self.archive
                            .as_ref()
                            .map(|a| a.entries.iter().any(|e| &e.name == s))
                            .unwrap_or(false)
                    });
                }
                Err(e) => self.toast(&e.to_string(), true),
            }
        }
    }

    pub fn refresh_tree(&mut self) {
        self.rows_signature.clear();
        if let Some(info) = &self.archive {
            self.tree = Some(Tree::build(&info.entries, info.solid));
            if self.settings.auto_expand_tree {
                if let Some(t) = &self.tree {
                    if let Some(node) = t.node("") {
                        if node.subdirs.len() == 1 && node.files.is_empty() {
                            self.cwd = node.subdirs[0].clone();
                        }
                    }
                }
            }
            // Expand the root and every ancestor of the current folder.
            self.tree_expanded.insert(String::new());
            let mut acc = String::new();
            for part in self.cwd.split('/').filter(|p| !p.is_empty()) {
                if !acc.is_empty() {
                    acc.push('/');
                }
                acc.push_str(part);
                self.tree_expanded.insert(acc.clone());
            }
        }
    }

    // -------------------------------------------------------------------
    // Navigation
    // -------------------------------------------------------------------

    pub fn navigate(&mut self, dir: String) {
        self.cwd = dir;
        self.selection.clear();
        self.preview = None;
        self.rows_signature.clear();
    }

    pub fn go_up(&mut self) {
        if self.cwd.is_empty() {
            return;
        }
        let parent = match self.cwd.rfind('/') {
            Some(p) => self.cwd[..p].to_string(),
            None => String::new(),
        };
        self.navigate(parent);
    }

    pub fn breadcrumbs(&self) -> Vec<(String, String)> {
        let root = self
            .archive
            .as_ref()
            .map(|a| single_stem(&a.path))
            .unwrap_or_else(|| "Archive".to_string());
        let mut out = vec![("".to_string(), root)];
        if self.cwd.is_empty() {
            return out;
        }
        let mut acc = String::new();
        for part in self.cwd.split('/') {
            if part.is_empty() {
                continue;
            }
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(part);
            out.push((acc.clone(), part.to_string()));
        }
        out
    }

    /// Visible rows for the current folder, applying the quick filter.
    pub fn compute_rows(&mut self) {
        let sig = format!(
            "{}|{:?}|{}|{}|{}|{}|{}",
            self.cwd,
            self.sort,
            self.filter,
            self.find.query,
            self.find.active,
            self.settings.show_dotdot,
            self.archive.as_ref().map(|a| a.entries.len()).unwrap_or(0)
        );
        if sig == self.rows_signature && !self.rows.is_empty() {
            return;
        }
        self.rows_signature = sig;
        let Some(info) = &self.archive else {
            self.rows.clear();
            return;
        };
        let Some(tree) = &self.tree else {
            self.rows.clear();
            return;
        };

        // Search results take over the list when a query is active.
        let query = if self.find.active {
            self.find.query.clone()
        } else {
            self.filter.clone()
        };
        if !query.trim().is_empty() {
            let q = if self.find.case_sensitive {
                query.trim().to_string()
            } else {
                query.trim().to_lowercase()
            };
            let mut hits: Vec<usize> = info
                .entries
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
                .collect();
            hits = sort_entries(&info.entries, &hits, self.sort);
            self.find.results = hits.clone();
            self.rows = hits.into_iter().map(ListRow::File).collect();
            return;
        }

        let mut rows = Vec::new();
        if !self.cwd.is_empty() && self.settings.show_dotdot {
            rows.push(ListRow::Up);
        }
        let node = tree.node(&self.cwd).cloned().unwrap_or_default();
        let mut subdirs: Vec<(String, String, u64, u64, Option<chrono::DateTime<chrono::Local>>)> =
            Vec::new();
        for sub in &node.subdirs {
            let name = sub.rsplit('/').next().unwrap_or(sub).to_string();
            let (size, packed) = tree
                .node(sub)
                .map(|n| (n.total_size, n.total_packed))
                .unwrap_or((0, 0));
            let modified = info
                .entries
                .iter()
                .find(|e| e.name == *sub || e.name == format!("{sub}/"))
                .and_then(|e| e.modified);
            subdirs.push((sub.clone(), name, size, packed, modified));
        }
        subdirs.sort_by(|a, b| crate::model::natural_cmp(&a.1, &b.1));
        if !self.sort.ascending {
            subdirs.reverse();
        }
        let mut files: Vec<usize> = node.files.clone();
        files = sort_entries(&info.entries, &files, SortSpec {
            folders_first: false,
            ..self.sort
        });
        if self.sort.folders_first {
            for (path, name, size, packed, modified) in subdirs {
                rows.push(ListRow::Dir {
                    path,
                    name,
                    size: if self.settings.show_folder_size { size } else { 0 },
                    packed,
                    modified,
                });
            }
            rows.extend(files.into_iter().map(ListRow::File));
        } else {
            rows.extend(files.into_iter().map(ListRow::File));
            for (path, name, size, packed, modified) in subdirs {
                rows.push(ListRow::Dir {
                    path,
                    name,
                    size,
                    packed,
                    modified,
                });
            }
        }
        self.rows = rows;
    }

    pub fn row_key(&self, idx: usize) -> Option<String> {
        let Some(row) = self.rows.get(idx) else {
            return None;
        };
        match row {
            ListRow::Dir { path, .. } => Some(format!("{path}/")),
            ListRow::File(i) => self
                .archive
                .as_ref()
                .and_then(|a| a.entries.iter().find(|e| e.index == *i))
                .map(|e| e.name.clone()),
            ListRow::Up => None,
        }
    }

    pub fn selected_entries(&self) -> Vec<Entry> {
        let Some(info) = &self.archive else {
            return Vec::new();
        };
        info.entries
            .iter()
            .filter(|e| self.selection.contains(&e.name))
            .cloned()
            .collect()
    }

    pub fn selection_summary(&self) -> String {
        let sel = self.selected_entries();
        if sel.is_empty() {
            return String::new();
        }
        let files = sel.iter().filter(|e| !e.is_dir).count();
        let dirs = sel.len() - files;
        let bytes: u64 = sel.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
        let mut s = match (files, dirs) {
            (f, 0) => format!("{f} file(s)"),
            (0, d) => format!("{d} folder(s)"),
            (f, d) => format!("{f} file(s), {d} folder(s)"),
        };
        if files > 0 {
            s.push_str(&format!(" — {}", format_size(bytes)));
        }
        s
    }

    // -------------------------------------------------------------------
    // Actions
    // -------------------------------------------------------------------

    pub fn can_extract(&self) -> bool {
        self.archive.is_some()
    }

    pub fn open_archive_dialog(&mut self) {
        let mut dlg = rfd::FileDialog::new().set_title("Open Archive");
        for (ext, desc) in crate::format::KNOWN_EXTENSIONS {
            dlg = dlg.add_filter(*desc, &[*ext]);
        }
        dlg = dlg.add_filter("All files", &["*"]);
        if let Some(dir) = self.last_dir() {
            dlg = dlg.set_directory(dir);
        }
        if let Some(p) = dlg.pick_file() {
            self.open_archive(p);
        }
    }

    fn last_dir(&self) -> Option<PathBuf> {
        if let Some(info) = &self.archive {
            return info.path.parent().map(|p| p.to_path_buf());
        }
        self.settings
            .recent
            .first()
            .map(PathBuf::from)
            .and_then(|p| p.parent().map(|x| x.to_path_buf()))
    }

    /// Extract all to a folder next to the archive.
    pub fn extract_here(&mut self, smart: bool) {
        let Some(info) = self.archive.clone() else {
            return;
        };
        let parent = info
            .path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        let (dest, sub) = if smart && self.smart_needs_folder(&info) {
            (
                parent.join(single_stem(&info.path)),
                SubfolderMode::None,
            )
        } else {
            (parent, SubfolderMode::None)
        };
        let plan = ExtractPlan {
            dest,
            all: true,
            names: HashSet::new(),
            overwrite: OverwritePolicy::Overwrite,
            flat: false,
            password: info.ctx.password.clone(),
            delete_after: false,
        };
        self.begin_extract(plan, sub);
    }

    fn smart_needs_folder(&self, info: &ArchiveInfo) -> bool {
        if !self.settings.smart_single_root {
            return false;
        }
        let mut roots: HashSet<&str> = HashSet::new();
        for e in &info.entries {
            let r = e.name.split('/').next().unwrap_or("");
            if !r.is_empty() {
                roots.insert(r);
            }
        }
        // Only one root *folder* (not a single file) can be extracted as is.
        roots.len() != 1
            || !info
                .entries
                .first()
                .map(|e| e.name.contains('/') || e.is_dir)
                .unwrap_or(false)
    }

    pub fn extract_to_subfolder(&mut self) {
        let Some(info) = self.archive.clone() else {
            return;
        };
        let parent = info
            .path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        let plan = ExtractPlan {
            dest: parent,
            all: true,
            names: HashSet::new(),
            overwrite: OverwritePolicy::Overwrite,
            flat: false,
            password: info.ctx.password.clone(),
            delete_after: false,
        };
        self.begin_extract(plan, SubfolderMode::ArchiveName);
    }

    pub fn extract_to_desktop(&mut self) {
        let Some(info) = self.archive.clone() else {
            return;
        };
        let Some(desk) = desktop_dir() else {
            self.toast("Cannot locate the Desktop folder", true);
            return;
        };
        let plan = ExtractPlan {
            dest: desk,
            all: true,
            names: HashSet::new(),
            overwrite: OverwritePolicy::Overwrite,
            flat: false,
            password: info.ctx.password.clone(),
            delete_after: false,
        };
        self.begin_extract(plan, SubfolderMode::None);
    }

    pub fn begin_extract(&mut self, mut plan: ExtractPlan, subfolder: SubfolderMode) {
        let Some(info) = self.archive.clone() else {
            return;
        };
        if let SubfolderMode::ArchiveName = subfolder {
            plan.dest = plan.dest.join(single_stem(&info.path));
        }
        if plan.names.is_empty() && !plan.all {
            self.toast("No file selected", true);
            return;
        }
        // Password check.
        let needs_password = info.entries.iter().any(|e| e.encrypted)
            && plan
                .password
                .as_deref()
                .map(|p| p.is_empty())
                .unwrap_or(true);
        if needs_password {
            self.ask_password(PasswordRequest::Extract, "Enter Password", "The archive is encrypted");
            return;
        }
        if self.settings.scan_before_extract {
            let verdict = crate::amsi::scan_file(&info.path);
            if verdict == crate::amsi::ScanVerdict::Detected {
                self.toast("Malware has been detected in the archive. Extraction cancelled.", true);
                return;
            }
        }
        // Duplicate detection uses the "ask" policy through a dialog.
        if plan.overwrite == OverwritePolicy::Ask {
            let conflicts = engine::find_conflicts(&info, &plan);
            if !conflicts.is_empty() {
                self.dialogs.duplicate = Some(DuplicateDlg {
                    conflicts: conflicts.len(),
                    policy: OverwritePolicy::Overwrite,
                    apply_all: true,
                    plan,
                });
                return;
            }
        }
        let delete_after = plan.delete_after;
        let dest = plan.dest.clone();
        let info2 = info.clone();
        self.start_job(JobKind::Extract, "Extracting", move |job| {
            engine::extract(&info2, &plan, &job)
        });
        if delete_after {
            self.settings.last_extract_dir = dest.to_string_lossy().to_string();
        }
        if self.settings.open_folder_after_extract {
            self.open_after = Some(dest.clone());
        }
    }

    pub fn extract_selected_dialog(&mut self) {
        let sel: Vec<String> = self.selection.iter().cloned().collect();
        if sel.is_empty() {
            self.toast("No file selected", true);
            return;
        }
        self.open_extract_dialog(true);
    }

    pub fn open_extract_dialog(&mut self, selected_only: bool) {
        let Some(info) = self.archive.clone() else {
            return;
        };
        let names: HashSet<String> = if selected_only {
            self.selection.iter().cloned().collect()
        } else {
            HashSet::new()
        };
        let count = if selected_only {
            names.len()
        } else {
            info.entries.len()
        };
        let bytes: u64 = info
            .entries
            .iter()
            .filter(|e| !selected_only || names.contains(&e.name))
            .map(|e| e.size)
            .sum();
        let start = if !self.settings.last_extract_dir.is_empty() {
            PathBuf::from(&self.settings.last_extract_dir)
        } else {
            info.path
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("."))
        };
        self.dialogs.extract = Some(ExtractDlg {
            dest: start.to_string_lossy().to_string(),
            all: !selected_only,
            subfolder: self.settings.last_subfolder,
            overwrite: if self.settings.last_overwrite == OverwritePolicy::Ask {
                OverwritePolicy::Overwrite
            } else {
                self.settings.last_overwrite
            },
            delete_after: false,
            remember: self.settings.remember_extract_settings,
            password: String::new(),
            show_password: false,
            flat: false,
            count,
            bytes,
            exists_warning: false,
        });
    }

    pub fn open_create_dialog(&mut self, inputs: Vec<PathBuf>) {
        let inputs = if inputs.is_empty() {
            // Ask for files.
            let mut d = rfd::FileDialog::new().set_title("Add Files to Archive");
            if let Some(dir) = self.last_dir() {
                d = d.set_directory(dir);
            }
            match d.pick_files() {
                Some(f) => f,
                None => return,
            }
        } else {
            inputs
        };
        let (files, bytes) = self.measure(&inputs);
        let base = inputs
            .first()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "archive".into());
        let dir = inputs
            .first()
            .and_then(|p| p.parent())
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let format = self
            .settings
            .last_format
            .parse::<Format>()
            .unwrap_or(Format::Zip);
        self.dialogs.create = Some(CreateDlg {
            name: base,
            dest_dir: dir,
            format,
            level: self.settings.compression_level,
            encryption: engine::EncKind::None,
            password: String::new(),
            password2: String::new(),
            show_password: false,
            encrypt_names: false,
            split: String::new(),
            comment: String::new(),
            advanced: false,
            inputs,
            add_paths: Vec::new(),
            each_name: false,
            store_symlinks: true,
            delete_src: false,
            test_after: self.settings.test_after_compress,
            total_files: files,
            total_bytes: bytes,
            sfx: false,
        });
    }

    pub fn measure(&self, inputs: &[PathBuf]) -> (usize, u64) {
        let mut files = 0;
        let mut bytes = 0;
        for p in inputs {
            if p.is_dir() {
                for e in walkdir::WalkDir::new(p).into_iter().flatten() {
                    if e.file_type().is_file() {
                        files += 1;
                        bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
                    }
                }
            } else {
                files += 1;
                bytes += std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
            }
        }
        (files, bytes)
    }

    pub fn start_create(&mut self, plan: CreatePlan, inputs: Vec<PathBuf>) -> bool {
        let exclude = self.settings.excluded_patterns();
        let files: Vec<InputFile> = match engine::build_inputs(&inputs, &exclude) {
            Ok(f) => f,
            Err(e) => {
                self.toast(&e.to_string(), true);
                return false;
            }
        };
        if files.is_empty() {
            self.toast("There are no files to archive", true);
            return false;
        }
        let p = plan.clone();
        self.start_job(JobKind::Create, "Archiving", move |job| {
            engine::create(&p, &files, &job)
        });
        true
    }

    pub fn test_archive(&mut self) {
        let Some(info) = self.archive.clone() else {
            return;
        };
        self.start_job(JobKind::Test, "Testing archive", move |job| {
            engine::test(&info, &job)
        });
    }

    pub fn save_as(&mut self) {
        let Some(info) = self.archive.clone() else {
            return;
        };
        let name = info
            .path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "archive".into());
        if let Some(target) = rfd::FileDialog::new()
            .set_title("Save As")
            .set_file_name(name)
            .save_file()
        {
            if target == info.path {
                return;
            }
            match std::fs::copy(&info.path, &target) {
                Ok(_) => {
                    self.toast("The archive has been saved", false);
                    self.open_archive(target);
                }
                Err(e) => self.toast(&format!("Cannot save this file: {e}"), true),
            }
        }
    }

    pub fn delete_selected(&mut self) {
        let sel: Vec<String> = self.selection.iter().cloned().collect();
        if sel.is_empty() {
            return;
        }
        if !self.can_modify() {
            self.toast("This archive cannot be modified", true);
            return;
        }
        if self.settings.confirm_delete {
            self.confirm = Some(Confirm {
                title: "Delete".into(),
                message: format!("Do you want to delete the selected {} item(s)?", sel.len()),
                action: ConfirmAction::DeleteEntries(sel),
            });
        } else {
            self.perform_delete(sel);
        }
    }

    pub fn perform_delete(&mut self, names: Vec<String>) {
        let Some(info) = self.archive.clone() else {
            return;
        };
        self.start_job(JobKind::Update, "Deleting", move |job| {
            engine::delete_entries(&info, &names, &job)
        });
    }

    pub fn can_modify(&self) -> bool {
        self.archive
            .as_ref()
            .map(|i| engine::can_modify(i))
            .unwrap_or(false)
    }

    pub fn rename_selected(&mut self) {
        let Some(name) = self.single_selection() else {
            self.toast("Select one file to rename", true);
            return;
        };
        if !self.can_modify() {
            self.toast("This archive cannot be modified", true);
            return;
        }
        let base = name.rsplit('/').next().unwrap_or(&name).to_string();
        self.dialogs.rename = Some(RenameDlg {
            from: name,
            to: base,
            error: None,
        });
    }

    pub fn perform_rename(&mut self, from: String, to: String) -> Option<String> {
        if to.trim().is_empty() {
            return Some("The filename is incorrect".into());
        }
        if to.contains(['/', '\\', '<', '>', ':', '"', '|', '?', '*']) {
            return Some("Cannot use the file name with ? : \\ / * < > | \"".into());
        }
        let Some(info) = self.archive.clone() else {
            return Some("No archive is open".into());
        };
        // Keep the parent folder when renaming inside a tree.
        let target = match from.rfind('/') {
            Some(p) => format!("{}/{}", &from[..p], to),
            None => to,
        };
        if let Some(existing) = info.find(&target) {
            if existing.name != from {
                return Some("The same file name already exists".into());
            }
        }
        self.start_job(JobKind::Update, "Renaming", move |job| {
            engine::rename_entry(&info, &from, &target, &job)
        });
        None
    }

    pub fn single_selection(&self) -> Option<String> {
        if self.selection.len() == 1 {
            self.selection.iter().next().cloned()
        } else {
            None
        }
    }

    pub fn add_files_pressed(&mut self) {
        if !self.can_modify() {
            self.toast("This archive cannot be modified", true);
            return;
        }
        let mut d = rfd::FileDialog::new().set_title("Add Files to Archive");
        if let Some(info) = &self.archive {
            if let Some(p) = info.path.parent() {
                d = d.set_directory(p);
            }
        }
        if let Some(files) = d.pick_files() {
            self.add_files(files);
        }
    }

    pub fn add_files(&mut self, files: Vec<PathBuf>) {
        let Some(info) = self.archive.clone() else {
            return;
        };
        let mut plan = CreatePlan::default();
        plan.format = info.format;
        plan.target = info.path.clone();
        let pwd = info.ctx.password.clone();
        plan.password = pwd;
        self.start_job(JobKind::Update, "Adding files", move |job| {
            engine::add_files(&info, &files, &plan, &job)
        });
    }

    pub fn save_comment(&mut self) {
        let Some(info) = self.archive.clone() else {
            return;
        };
        let text = self.comment_text.clone();
        match engine::set_comment(&info, &text) {
            Ok(()) => {
                self.toast("The comment has been saved", false);
                self.reload_after_change();
            }
            Err(e) => self.toast(&e.to_string(), true),
        }
    }

    pub fn ask_password(&mut self, request: PasswordRequest, title: &str, desc: &str) {
        self.dialogs.password = Some(PasswordDlg {
            title: title.to_string(),
            description: desc.to_string(),
            value: String::new(),
            confirm: String::new(),
            show: false,
            ask_confirm: false,
            apply_all: false,
            request,
            error: None,
        });
    }

    pub fn apply_password(&mut self, dlg: &PasswordDlg) {
        match &dlg.request {
            PasswordRequest::Open(path) => {
                let path = path.clone();
                let ctx = ReadCtx {
                    password: Some(dlg.value.clone()),
                    encoding: crate::engine::text::encoding_for(&self.codepage),
                    auto_detect: self.settings.auto_detect_codepage,
                    ignore_crc: false,
                };
                match engine::open(&path, &ctx) {
                    Ok(info) => {
                        self.settings.push_recent(&path);
                        self.archive = Some(Arc::new(info));
                        self.cwd.clear();
                        self.selection.clear();
                        self.refresh_tree();
                        self.dialogs.password = None;
                    }
                    Err(e) => {
                        if let Some(d) = self.dialogs.password.as_mut() {
                            d.error = Some(e.to_string());
                        }
                    }
                }
            }
            PasswordRequest::Extract => {
                self.dialogs.password = None;
                if let Some(info) = self.archive.clone() {
                    let mut plan = ExtractPlan::all_to(
                        info.path
                            .parent()
                            .map(|p| p.to_path_buf())
                            .unwrap_or_default(),
                    );
                    plan.password = Some(dlg.value.clone());
                    plan.overwrite = OverwritePolicy::Overwrite;
                    let info2 = info.clone();
                    self.start_job(JobKind::Extract, "Extracting", move |job| {
                        engine::extract(&info2, &plan, &job)
                    });
                }
            }
            PasswordRequest::Master => {
                match crate::passman::Vault::unlock(&dlg.value) {
                    Some(v) => {
                        if let Some(p) = self.dialogs.passman.as_mut() {
                            p.entries = v.entries;
                            p.unlocked = true;
                            p.needs_master = false;
                        }
                        self.passman_master = Some(dlg.value.clone());
                        self.dialogs.password = None;
                        self.dialogs.passman = Some(PassmanDlg {
                            has_master: true,
                            ..Default::default()
                        });
                        if let Some(p) = self.dialogs.passman.as_mut() {
                            p.unlocked = true;
                            p.needs_master = false;
                        }
                    }
                    None => {
                        if let Some(d) = self.dialogs.password.as_mut() {
                            d.error = Some("Invalid master password".into());
                        }
                    }
                }
            }
            PasswordRequest::MasterNew => {
                if dlg.value != dlg.confirm {
                    if let Some(d) = self.dialogs.password.as_mut() {
                        d.error = Some("Passwords do not match".into());
                    }
                    return;
                }
                self.passman_master = Some(dlg.value.clone());
                if let Some(p) = self.dialogs.passman.as_mut() {
                    p.needs_master = false;
                    p.has_master = true;
                }
                self.save_passman();
                self.dialogs.password = None;
            }
        }
    }

    pub fn save_passman(&mut self) {
        let Some(dlg) = &self.dialogs.passman else {
            return;
        };
        let vault = crate::passman::Vault {
            entries: dlg.entries.clone(),
            encrypted: self.passman_master.is_some(),
        };
        vault.save(self.passman_master.as_deref());
    }

    // -------------------------------------------------------------------
    // Settings
    // -------------------------------------------------------------------

    pub fn apply_settings(&mut self, ctx: &egui::Context) {
        self.sort = self.settings.sort_spec();
        self.dark = match self.settings.theme_mode {
            ThemeMode::System => !crate::platform::system_prefers_light(),
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
        };
        self.palette = theme::palette(self.dark, self.settings.accent);
        theme::apply(ctx, &self.settings, self.dark);
        crate::platform::apply_title_bar(self.dark, Some(self.palette.surface_rgb()));
        self.compute_rows();
        self.maybe_save();
    }

    pub fn maybe_save(&mut self) {
        if self.last_save.elapsed() > Duration::from_millis(600) {
            self.settings.sort_key = self.sort.key;
            self.settings.sort_ascending = self.sort.ascending;
            self.settings.folders_first = self.sort.folders_first;
            self.settings.save();
            self.last_save = Instant::now();
        }
    }

    // -------------------------------------------------------------------
    // Preview
    // -------------------------------------------------------------------

    pub fn update_preview(&mut self, ctx: &egui::Context) {
        if !self.settings.show_preview {
            self.preview = None;
            return;
        }
        let Some(name) = self.single_selection() else {
            self.preview = None;
            return;
        };
        if self.preview.as_ref().map(|p| p.name == name).unwrap_or(false) {
            return;
        }
        let Some(info) = &self.archive else { return };
        let Some(entry) = info.find(&name) else { return };
        if entry.is_dir {
            self.preview = Some(Preview {
                name,
                texture: None,
                size: [0, 0],
                error: None,
            });
            return;
        }
        let ext = entry.ext();
        let is_image = matches!(
            ext.as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "ico"
        );
        if !is_image {
            self.preview = Some(Preview {
                name,
                texture: None,
                size: [0, 0],
                error: None,
            });
            return;
        }
        if entry.size > 64 * 1024 * 1024 {
            self.preview = Some(Preview {
                name,
                texture: None,
                size: [0, 0],
                error: Some("The image is too large to preview".into()),
            });
            return;
        }
        match engine::read_entry(info, &name) {
            Ok(bytes) => match image::load_from_memory(&bytes) {
                Ok(img) => {
                    let rgba = img.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    let color = egui::ColorImage::from_rgba_unmultiplied(
                        [w as usize, h as usize],
                        rgba.as_raw(),
                    );
                    let tex = ctx.load_texture(
                        format!("preview:{name}"),
                        color,
                        egui::TextureOptions::LINEAR,
                    );
                    self.preview = Some(Preview {
                        name,
                        texture: Some(tex),
                        size: [w as usize, h as usize],
                        error: None,
                    });
                }
                Err(e) => {
                    self.preview = Some(Preview {
                        name,
                        texture: None,
                        size: [0, 0],
                        error: Some(e.to_string()),
                    })
                }
            },
            Err(e) => {
                self.preview = Some(Preview {
                    name,
                    texture: None,
                    size: [0, 0],
                    error: Some(e.to_string()),
                })
            }
        }
    }

    // -------------------------------------------------------------------
    // Suggested actions
    // -------------------------------------------------------------------

    pub fn open_selected(&mut self) {
        let keys: Vec<String> = self.selection.iter().cloned().collect();
        if keys.is_empty() {
            return;
        }
        for key in keys {
            if let Some(info) = &self.archive {
                if let Some(e) = info.find(&key) {
                    if e.is_dir {
                        let dir = if e.name.ends_with('/') {
                            e.name.trim_end_matches('/').to_string()
                        } else {
                            e.name.clone()
                        };
                        self.navigate(dir);
                        return;
                    }
                    // Extract to the temp folder and launch it.
                    match engine::read_entry(info, &key) {
                        Ok(bytes) => {
                            let dir = self.settings.temp_path();
                            let _ = std::fs::create_dir_all(&dir);
                            let out = dir.join(e.base_name());
                            if std::fs::write(&out, bytes).is_ok() {
                                if self.settings.ask_before_open_executable
                                    && matches!(
                                        e.ext().as_str(),
                                        "exe" | "bat" | "cmd" | "com" | "msi" | "ps1" | "vbs"
                                    )
                                {
                                    self.toast(
                                        "This is an executable file and was extracted, not run",
                                        false,
                                    );
                                    let _ = open_in_explorer(&out);
                                } else {
                                    let _ = std::process::Command::new(&out).spawn();
                                }
                            }
                        }
                        Err(err) => self.toast(&err.to_string(), true),
                    }
                }
            }
        }
    }

    pub fn drop_entries(&mut self, paths: &[PathBuf]) {
        if self.busy() {
            return;
        }
        // Dropping onto the window: open the archive when it is an archive.
        let first = &paths[0];
        if paths.len() == 1 && Format::detect(first) != Format::Unsupported && first.is_file() {
            self.open_archive(first.clone());
        } else {
            self.dialogs.drop = Some(DropDlg {
                paths: paths.to_vec(),
            });
        }
    }
}

// ---------------------------------------------------------------------------
// eframe integration
// ---------------------------------------------------------------------------

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_job(ctx);

        // ---- global keyboard ----
        let want_keys = !ctx.wants_keyboard_input();
        let mut action: Option<u8> = None;
        ctx.input(|i| {
            if i.key_pressed(egui::Key::Escape) && self.settings.exit_with_esc && !want_keys {
                action = Some(1);
            }
            let ctrl = i.modifiers.ctrl;
            let shift = i.modifiers.shift;
            if want_keys {
                return;
            }
            if ctrl && i.key_pressed(egui::Key::O) {
                action = Some(2);
            }
            if ctrl && i.key_pressed(egui::Key::N) {
                action = Some(3);
            }
            if ctrl && i.key_pressed(egui::Key::E) {
                action = Some(4);
            }
            if ctrl && i.key_pressed(egui::Key::T) && !shift {
                action = Some(5);
            }
            if i.key_pressed(egui::Key::F4) {
                action = Some(6);
            }
            if i.key_pressed(egui::Key::F5) {
                action = Some(7);
            }
            if i.key_pressed(egui::Key::F2) {
                action = Some(8);
            }
            if i.key_pressed(egui::Key::Delete) && !ctrl {
                action = Some(9);
            }
            if i.key_pressed(egui::Key::Insert) && !ctrl {
                action = Some(10);
            }
            if ctrl && i.key_pressed(egui::Key::F) {
                action = Some(11);
            }
            if i.key_pressed(egui::Key::Backspace) && !want_keys {
                action = Some(12);
            }
            if i.key_pressed(egui::Key::F1) {
                action = Some(13);
            }
            if i.key_pressed(egui::Key::F7) {
                action = Some(14);
            }
            if i.key_pressed(egui::Key::Enter) && !want_keys {
                action = Some(15);
            }
        });

        // ---- drag and drop ----
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if !dropped.is_empty() {
            let paths: Vec<PathBuf> = dropped
                .into_iter()
                .filter_map(|f| f.path)
                .collect();
            if !paths.is_empty() {
                self.drop_entries(&paths);
            }
        }

        self.compute_rows();
        self.update_preview(ctx);

        // ---- panels ----
        self.ui_menu_bar(ctx);
        self.ui_toolbar(ctx);
        self.ui_status_bar(ctx);
        self.ui_sidebar(ctx);
        if self.settings.show_preview {
            self.ui_preview_panel(ctx);
        }
        self.ui_central(ctx);

        // ---- dialogs ----
        self.ui_settings_dialog(ctx);
        self.ui_extract_dialog(ctx);
        self.ui_create_dialog(ctx);
        self.ui_password_dialog(ctx);
        self.ui_duplicate_dialog(ctx);
        self.ui_rename_dialog(ctx);
        self.ui_drop_dialog(ctx);
        self.ui_passman_dialog(ctx);
        self.ui_recover_dialog(ctx);
        self.ui_repair_dialog(ctx);
        self.ui_about_dialog(ctx);
        self.ui_comment_dialog(ctx);
        self.ui_find_dialog(ctx);
        self.ui_sfx_dialog(ctx);
        self.ui_confirm(ctx);
        self.ui_toast(ctx);
        self.ui_progress_overlay(ctx);

        // ---- deferred actions ----
        match action {
            Some(1) => {
                if self.dialogs.open_count() > 0 {
                    self.close_top_dialog();
                } else if self.settings.exit_with_esc {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            Some(2) => self.open_archive_dialog(),
            Some(3) => {
                let inputs = Vec::new();
                self.open_create_dialog(inputs);
            }
            Some(4) => self.open_extract_dialog(false),
            Some(5) => self.test_archive(),
            Some(6) => self.close_archive(),
            Some(7) => self.dialogs.settings = true,
            Some(8) => self.rename_selected(),
            Some(9) => self.delete_selected(),
            Some(10) => self.add_files_pressed(),
            Some(11) => {
                self.dialogs.find = true;
                self.find.active = true;
            }
            Some(12) => self.go_up(),
            Some(13) => self.dialogs.about = true,
            Some(14) => self.settings.show_tree = !self.settings.show_tree,
            Some(15) => self.open_selected(),
            _ => {}
        }

        // ---- window title ----
        let want = if let Some(info) = &self.archive {
            if self.settings.show_full_path_in_title {
                format!("{} — {}", info.path.display(), crate::APP_NAME)
            } else {
                format!(
                    "{} — {}",
                    info.path
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default(),
                    crate::APP_NAME
                )
            }
        } else {
            crate::APP_NAME.to_string()
        };
        if want != self.title_cache {
            self.title_cache = want.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(want));
        }

        // ---- settings persistence ----
        if self.last_save.elapsed() > Duration::from_secs(20) {
            self.settings.save();
            self.last_save = Instant::now();
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.settings.save();
        }
        ctx.request_repaint_after(Duration::from_millis(250));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.settings.sort_key = self.sort.key;
        self.settings.sort_ascending = self.sort.ascending;
        self.settings.folders_first = self.sort.folders_first;
        self.settings.save();
    }
}

impl Dialogs {
    pub fn open_count(&self) -> usize {
        let mut n = 0;
        if self.extract.is_some() {
            n += 1;
        }
        if self.create.is_some() {
            n += 1;
        }
        if self.password.is_some() {
            n += 1;
        }
        if self.duplicate.is_some() {
            n += 1;
        }
        if self.drop.is_some() {
            n += 1;
        }
        if self.rename.is_some() {
            n += 1;
        }
        if self.settings {
            n += 1;
        }
        if self.about {
            n += 1;
        }
        if self.comment {
            n += 1;
        }
        if self.find {
            n += 1;
        }
        if self.passman.is_some() {
            n += 1;
        }
        if self.recover.is_some() {
            n += 1;
        }
        if self.repair.is_some() {
            n += 1;
        }
        if self.sfx.is_some() {
            n += 1;
        }
        n
    }
}

impl App {
    pub fn close_top_dialog(&mut self) {
        let d = &mut self.dialogs;
        if d.password.is_some() {
            d.password = None;
        } else if d.duplicate.is_some() {
            d.duplicate = None;
        } else if d.drop.is_some() {
            d.drop = None;
        } else if d.rename.is_some() {
            d.rename = None;
        } else if d.sfx.is_some() {
            d.sfx = None;
        } else if d.extract.is_some() {
            d.extract = None;
        } else if d.create.is_some() {
            d.create = None;
        } else if d.settings {
            d.settings = false;
        } else if d.about {
            d.about = false;
        } else if d.comment {
            d.comment = false;
        } else if d.find {
            d.find = false;
            self.find.active = false;
            self.find.query.clear();
        } else if d.passman.is_some() {
            d.passman = None;
        } else if d.recover.is_some() {
            d.recover = None;
        } else if d.repair.is_some() {
            d.repair = None;
        }
    }
}

// ---------------------------------------------------------------------------
// Small OS helpers
// ---------------------------------------------------------------------------

pub fn single_stem(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "archive".into());
    // Strip a known archive extension ("a.tar.gz" -> "a").
    let mut stem = name;
    for _ in 0..2 {
        if let Some(dot) = stem.rfind('.') {
            let ext = stem[dot + 1..].to_ascii_lowercase();
            if matches!(
                ext.as_str(),
                "zip" | "zipx" | "7z" | "rar" | "tar" | "tgz" | "tbz" | "tbz2" | "gz" | "bz2"
                    | "xz" | "txz" | "zst" | "tzst" | "lzh" | "lha" | "cab" | "iso" | "alz"
                    | "egg" | "zpaq" | "001" | "exe"
            ) {
                stem.truncate(dot);
                continue;
            }
        }
        break;
    }
    stem
}

pub fn desktop_dir() -> Option<PathBuf> {
    if let Some(p) = dirs_desktop() {
        return Some(p);
    }
    let home = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))?;
    let d = home.join("Desktop");
    if d.exists() {
        Some(d)
    } else {
        None
    }
}

fn dirs_desktop() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        // Read the known folder through the shell API.
        use windows_sys::Win32::UI::Shell::{SHGetFolderPathW, CSIDL_DESKTOPDIRECTORY};
        let mut buf = [0u16; 260];
        let hr = unsafe { SHGetFolderPathW(std::ptr::null_mut(), CSIDL_DESKTOPDIRECTORY as i32, std::ptr::null_mut(), 0, buf.as_mut_ptr()) };
        if hr >= 0 {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
            return Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])));
        }
        None
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn open_in_explorer(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer").arg(path).spawn()?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open").arg(path).spawn()?;
        Ok(())
    }
}

/// Minimal text input dialog (used for rename).
#[allow(dead_code)]
fn rfd_input_dialog(title: &str, label: &str, value: &str) -> Option<String> {
    let _ = (title, label, value);
    None
}

impl App {
    pub fn palette(&self) -> &Palette {
        &self.palette
    }
    pub fn accent(&self) -> egui::Color32 {
        self.palette.accent
    }
    pub fn row_height(&self) -> f32 {
        self.settings.density.row_height()
    }
    pub fn toolbar_visible(&self) -> bool {
        self.settings.show_toolbar != ToolbarSize::Hidden
    }
    pub fn set_theme(&mut self, mode: ThemeMode, ctx: &egui::Context) {
        self.settings.theme_mode = mode;
        self.apply_settings(ctx);
    }
    pub fn cycle_accent(&mut self, ctx: &egui::Context) {
        let all = Accent::ALL;
        let idx = all.iter().position(|a| *a == self.settings.accent).unwrap_or(0);
        self.settings.accent = all[(idx + 1) % all.len()];
        self.apply_settings(ctx);
    }
    pub fn density(&self) -> Density {
        self.settings.density
    }
    pub fn view_mode(&self) -> ListViewMode {
        self.settings.list_view
    }
    pub fn set_sort(&mut self, key: SortKey) {
        if self.sort.key == key {
            self.sort.ascending = !self.sort.ascending;
        } else {
            self.sort.key = key;
            self.sort.ascending = true;
        }
        self.settings.sort_key = self.sort.key;
        self.settings.sort_ascending = self.sort.ascending;
    }
    pub fn stats(&self) -> Option<&Tree> {
        self.tree.as_ref()
    }
    pub fn archive_format(&self) -> Option<Format> {
        self.archive.as_ref().map(|a| a.format)
    }
    pub fn has_archive(&self) -> bool {
        self.archive.is_some()
    }
    pub fn select_all(&mut self) {
        self.selection.clear();
        for row in &self.rows {
            match row {
                ListRow::File(i) => {
                    if let Some(info) = &self.archive {
                        if let Some(e) = info.entries.iter().find(|e| e.index == *i) {
                            self.selection.insert(e.name.clone());
                        }
                    }
                }
                ListRow::Dir { path, .. } => {
                    self.selection.insert(format!("{path}/"));
                }
                ListRow::Up => {}
            }
        }
    }
}

/// Format the archive summary line shown in the status bar.
pub fn summary_line(info: &ArchiveInfo, tree: &Tree) -> String {
    let mut s = format!(
        "{} file(s), {} folder(s) — {} in {} ({})",
        tree.file_count,
        tree.folder_count,
        format_size(tree.total_size),
        format_size(tree.total_packed),
        crate::model::format_ratio(tree.total_packed, tree.total_size)
    );
    if tree.encrypted_count > 0 {
        s.push_str(&format!(" — {} encrypted", tree.encrypted_count));
    }
    if tree.solid {
        s.push_str(" — solid");
    }
    let _ = info;
    s
}

#[allow(dead_code)]
fn unused_map(_m: HashMap<String, u8>) {}
