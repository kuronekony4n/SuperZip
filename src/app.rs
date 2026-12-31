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
use crate::{tr, trf, tk};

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
    pub method: engine::Method,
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

#[derive(Clone)]
pub enum PasswordRequest {
    /// Needed to open an archive.
    Open(PathBuf),
    /// Needed to read files in the open archive; then do this.
    Unlock(AfterUnlock),
    /// Master password for the password manager.
    Master,
    /// Set a new master password.
    MasterNew,
}

/// What was waiting for the password of the open archive.
#[derive(Clone)]
pub enum AfterUnlock {
    /// Show the preview that failed without it.
    Nothing,
    Extract(ExtractPlan),
    Test,
    /// Open an entry with its default app, or as an archive.
    OpenEntry(String, TempUse),
}

/// What to do with an entry unpacked to the temp folder.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TempUse {
    External,
    Nested,
}

/// Files that failed while the rest of a job went on.
pub struct ProblemsDlg {
    pub title: String,
    pub description: String,
    pub lines: Vec<String>,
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
    pub problems: Option<ProblemsDlg>,
    pub drop: Option<DropDlg>,
    pub rename: Option<RenameDlg>,
    pub sfx: Option<SfxDlg>,
    pub recover: Option<RecoverDlg>,
    pub repair: Option<RepairDlg>,
    pub passman: Option<PassmanDlg>,
    pub settings: bool,
    pub about: bool,
    pub shortcuts: bool,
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
    pub toasts: Vec<Toast>,
    pub toast_seq: u64,
    /// Palette we are crossfading towards (and from where).
    pub palette_target: Palette,
    pub theme_from: Option<(Palette, Instant)>,
    /// Archive being opened on a background thread.
    pub pending_open: Option<PendingOpen>,
    /// Bumped whenever the listed folder changes, to replay the row entrance.
    pub list_epoch: u64,
    /// Files are being dragged over the window.
    pub drag_hover: bool,
    /// Last finished job, shown briefly as a completion state.
    pub job_finish: Option<JobFinish>,
    pub dialogs: Dialogs,
    pub settings_tab: usize,

    pub filter: String,
    pub find: FindState,
    pub comment_text: String,
    pub codepage: String,

    pub preview: Option<Preview>,
    /// Background reader for previews and thumbnails.
    pub loader: crate::preview::Loader,
    pub thumbs: HashMap<String, Thumb>,
    /// Explorer file-type icons, loaded in the background.
    pub shell_icons: crate::shellicon::ShellIcons,
    pub audio: crate::audio::AudioPlayer,
    /// Full-window image viewer, open over the main window.
    pub lightbox: Option<Lightbox>,
    pub text_wrap: bool,
    /// Show Markdown files as source instead of rendered.
    pub markdown_source: bool,
    /// Keyboard cursor in the file list (row key, like the selection).
    pub cursor_key: Option<String>,
    /// Row the list should scroll into view on the next frame.
    pub scroll_to_key: Option<String>,
    /// Last frame's list viewport: (scroll offset, height, page rows, grid columns).
    pub list_viewport: (f32, f32, usize, usize),
    /// Geometry of the file list as laid out last frame (hit-testing for
    /// zoom anchoring and marquee selection).
    pub list_layout: ListLayout,
    /// Action from the command line, run once the archive is open.
    pub cli_action: Option<crate::cli_actions::CliAction>,
    /// Close the window when the current job succeeds (quick extract).
    pub exit_after_job: bool,
    /// Title bar styled for the real window (done on the first frame).
    pub title_bar_ready: bool,
    /// Row kept under the pointer while a Ctrl+wheel zoom animates:
    /// (row index, pointer y relative to the list's top edge).
    pub zoom_anchor: Option<(usize, f32)>,
    pub history_back: Vec<String>,
    pub history_forward: Vec<String>,
    /// Type-ahead buffer for jumping to a file by typing its name.
    pub typeahead: (String, Instant),
    pub pending_drop: Vec<PathBuf>,
    pub status_text: String,
    pub title_cache: String,
    pub passman_master: Option<String>,
    pub sfx_cfg: engine::SfxMeta,
    pub started: Instant,
    pub last_save: Instant,
    /// The interface language last applied (see [`App::apply_language`]).
    pub lang_applied: String,
    pub confirm: Option<Confirm>,
    pub open_after: Option<PathBuf>,
    /// The extraction that is running, to repeat it with another password.
    pub extract_plan: Option<ExtractPlan>,
    /// An entry being unpacked to the temp folder, and what for.
    pub temp_open: Option<(PathBuf, TempUse)>,
    /// An archive opened from inside another one, and the folder of the
    /// outermost archive: files are extracted there, not in the temp folder.
    pub nested_home: Option<(PathBuf, PathBuf)>,
    /// Whether the file dragged over the window is an archive. Looking into
    /// it can take a moment, so a thread does it.
    pub drop_probe: Option<(PathBuf, Arc<std::sync::OnceLock<bool>>)>,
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
    /// Unpacking one entry to open it.
    OpenEntry,
}

pub struct Toast {
    pub id: u64,
    pub text: String,
    pub error: bool,
    pub born: Instant,
    pub until: Instant,
}

pub struct PendingOpen {
    pub path: PathBuf,
    pub rx: crossbeam_channel::Receiver<Result<ArchiveInfo, SzError>>,
    pub started: Instant,
}

pub struct JobFinish {
    pub title: String,
    pub at: Instant,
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
    pub kind: crate::preview::Kind,
    pub state: PreviewState,
}

pub enum PreviewState {
    Folder,
    Loading,
    Image {
        texture: egui::TextureHandle,
        size: [usize; 2],
    },
    Text {
        text: String,
        /// Byte offset where each line starts (for virtualised rendering).
        starts: Vec<usize>,
        /// Longest line in characters (sets the horizontal scroll width).
        max_len: usize,
        lines: usize,
        encoding: &'static str,
        truncated: bool,
        /// Byte ranges of web links in `text`, in order.
        links: Vec<std::ops::Range<usize>>,
        /// Parsed document for Markdown files.
        markdown: Option<crate::markdown::Doc>,
    },
    Hex {
        bytes: Vec<u8>,
        total: u64,
    },
    Audio,
    /// Video, documents, nested archives: no in-app rendering, just actions.
    External,
    TooLarge,
    Error(String),
}

pub enum Thumb {
    /// Requested at this time; re-requested if it never arrives.
    Pending(Instant),
    Ready {
        texture: egui::TextureHandle,
        size: [usize; 2],
    },
    Failed,
}

/// Last frame's file-list geometry, in screen coordinates.
#[derive(Clone, Copy, Debug)]
pub struct ListLayout {
    /// Visible list area (inside the scroll area).
    pub rect: egui::Rect,
    /// Scroll offset.
    pub offset: f32,
    /// Distance between the tops of consecutive lines.
    pub pitch: f32,
    /// Items per line (1 in Details).
    pub per_row: usize,
    /// Left inset of the first cell and width of one cell (grid views).
    pub inset: f32,
    pub cell_w: f32,
    pub total: usize,
}

impl Default for ListLayout {
    fn default() -> Self {
        Self { rect: egui::Rect::NOTHING, offset: 0.0, pitch: 0.0, per_row: 1, inset: 0.0, cell_w: 0.0, total: 0 }
    }
}

impl ListLayout {
    /// Row index of the item under `pos`, if any.
    pub fn index_at(&self, pos: egui::Pos2) -> Option<usize> {
        if self.pitch <= 0.0 || self.total == 0 || !self.rect.contains(pos) {
            return None;
        }
        let line = ((pos.y - self.rect.min.y + self.offset) / self.pitch).floor().max(0.0) as usize;
        let col = if self.per_row > 1 {
            let c = ((pos.x - self.rect.min.x - self.inset) / self.cell_w.max(1.0)).floor();
            if c < 0.0 || c as usize >= self.per_row {
                return None;
            }
            c as usize
        } else {
            0
        };
        let i = line * self.per_row.max(1) + col;
        (i < self.total).then_some(i)
    }

    /// Screen rect of item `i` (for marquee hit-testing).
    pub fn item_rect(&self, i: usize) -> egui::Rect {
        let per = self.per_row.max(1);
        let line = (i / per) as f32;
        let col = (i % per) as f32;
        let top = self.rect.min.y - self.offset + line * self.pitch;
        if per > 1 {
            let left = self.rect.min.x + self.inset + col * self.cell_w;
            egui::Rect::from_min_size(egui::pos2(left, top), egui::vec2(self.cell_w, self.pitch))
        } else {
            egui::Rect::from_min_size(egui::pos2(self.rect.min.x, top), egui::vec2(self.rect.width(), self.pitch))
        }
    }
}

#[derive(Clone, Copy)]
pub struct Lightbox {
    /// 0 = fit to window, otherwise screen pixels per image pixel.
    pub zoom: f32,
    pub pan: egui::Vec2,
}

impl Default for Lightbox {
    fn default() -> Self {
        Self {
            zoom: 0.0,
            pan: egui::Vec2::ZERO,
        }
    }
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let settings = Settings::load();
        crate::dragout::sweep(&settings.temp_path(), crate::dragout::KEEP_FOR);
        crate::i18n::set_language(&settings.language);
        let lang_applied = settings.language.clone();
        theme::install_fonts(&cc.egui_ctx, &settings);
        let dark = match settings.theme_mode {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => !crate::platform::system_prefers_light(),
        };
        crate::ui::anim::set_motion(settings.motion);
        let palette = theme::palette(dark, settings.accent);
        theme::apply(&cc.egui_ctx, &settings, dark);
        crate::platform::apply_title_bar(palette.title_bar(dark));
        let mut app = Self {
            sort: settings.sort_spec(),
            codepage: settings.default_codepage.clone(),
            palette_target: palette.clone(),
            theme_from: None,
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
            toasts: Vec::new(),
            toast_seq: 0,
            pending_open: None,
            list_epoch: 0,
            drag_hover: false,
            job_finish: None,
            dialogs: Dialogs::default(),
            settings_tab: 0,
            filter: String::new(),
            find: FindState::default(),
            comment_text: String::new(),
            preview: None,
            loader: crate::preview::Loader::new(&cc.egui_ctx),
            thumbs: HashMap::new(),
            shell_icons: crate::shellicon::ShellIcons::new(),
            audio: crate::audio::AudioPlayer::default(),
            lightbox: None,
            text_wrap: false,
            markdown_source: false,
            cursor_key: None,
            scroll_to_key: None,
            list_viewport: (0.0, 0.0, 10, 1),
            list_layout: ListLayout::default(),
            cli_action: None,
            exit_after_job: false,
            title_bar_ready: false,
            zoom_anchor: None,
            history_back: Vec::new(),
            history_forward: Vec::new(),
            typeahead: (String::new(), Instant::now()),
            pending_drop: Vec::new(),
            status_text: String::new(),
            title_cache: String::new(),
            passman_master: None,
            sfx_cfg: engine::SfxMeta::default(),
            started: Instant::now(),
            last_save: Instant::now(),
            lang_applied,
            confirm: None,
            open_after: None,
            extract_plan: None,
            temp_open: None,
            nested_home: None,
            drop_probe: None,
            show_tree: true,
            minimize_next: false,
            stats_info: None,
        };
        // Command line: open the first path argument (tolerate quotes added by
        // shells and drag & drop).
        let args: Vec<String> = crate::cli_actions::args();
        if std::env::var("SUPERZIP_DEBUG_ARGS").is_ok() {
            let _ = std::fs::write(
                std::env::temp_dir().join("superzip-args.txt"),
                format!("{args:?}"),
            );
        }
        let action = args.first().and_then(|a| crate::cli_actions::CliAction::from_flag(a));
        if args.first().map(String::as_str) == Some("--add") {
            // Explorer context menu: "Add to archive" with every selected item.
            let paths: Vec<PathBuf> = args[1..]
                .iter()
                .map(|a| PathBuf::from(a.trim_matches('"')))
                .filter(|p| p.exists())
                .collect();
            if !paths.is_empty() {
                app.open_create_dialog(paths);
            }
        } else {
            for a in &args {
                let cleaned = a.trim_matches('"').trim_matches('\'');
                // "/x" is a switch on Windows only; elsewhere it starts a path.
                if cleaned.is_empty() || cleaned.starts_with('-') || (cfg!(windows) && cleaned.starts_with('/')) {
                    continue;
                }
                let p = PathBuf::from(cleaned);
                if p.is_dir() {
                    // Dropping a folder means "compress this".
                    app.open_create_dialog(vec![p]);
                    break;
                }
                if p.exists() {
                    app.open_archive_now(p);
                    // Extract / test actions run once the archive is open.
                    app.cli_action = action;
                    break;
                }
            }
        }
        // Development helper: open a dialog immediately (used for screenshots).
        // See `App::debug_open_dialog` in src/ui/dialogs.rs for the names.
        if let Ok(which) = std::env::var("SUPERZIP_OPEN_DIALOG") {
            app.debug_open_dialog(&which);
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
            self.toast(tr!("Another operation is still running"), true);
            return;
        }
        self.job = Some(crate::jobs::spawn(title, f));
        self.job_kind = kind;
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Start the command-line action once the archive is open and nothing
    /// (password prompt, another job) is in the way.
    fn run_cli_action(&mut self) {
        use crate::cli_actions::CliAction;
        if self.pending_open.is_some() || self.job.is_some() || self.dialogs.open_count() > 0 {
            return;
        }
        let Some(act) = self.cli_action else {
            // Cancelled at a prompt: a later extraction must not close the
            // window.
            self.exit_after_job = false;
            return;
        };
        self.cli_action = None;
        if !self.has_archive() {
            return; // opening failed or the password prompt was cancelled
        }
        self.exit_after_job = act.exits_when_done();
        match act {
            CliAction::ExtractHere => self.extract_here(true),
            CliAction::ExtractToFolder => self.extract_to_subfolder(),
            CliAction::ExtractDialog => self.open_extract_dialog(false),
            CliAction::Test => self.test_archive(),
        }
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
        let extract_plan = self.extract_plan.take();
        let temp_open = self.temp_open.take();
        if let Some(Ok(stats)) = &outcome {
            if !matches!(kind, JobKind::Recover | JobKind::OpenEntry) && stats.warnings.is_empty() {
                self.job_finish = Some(JobFinish {
                    title: progress.title.lock().map(|g| g.clone()).unwrap_or_default(),
                    at: Instant::now(),
                });
            }
        }
        self.job = None;
        self.job_kind = JobKind::None;
        // Quick extract from the context menu: done means close, unless
        // something needs the user's attention.
        if std::mem::take(&mut self.exit_after_job) {
            if let Some(Ok(stats)) = &outcome {
                if kind == JobKind::Extract && stats.warnings.is_empty() {
                    if let Some(dir) = self.open_after.take() {
                        let _ = open_in_explorer(&dir);
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
            }
        }
        match outcome {
            Some(Ok(stats)) if kind == JobKind::OpenEntry => {
                if let Some((out, then)) = temp_open {
                    self.use_temp_file(out, then, &stats);
                }
            }
            Some(Ok(stats)) if !stats.warnings.is_empty() && matches!(kind, JobKind::Extract | JobKind::Test) => {
                self.open_after = None;
                let n = stats.warnings.len();
                let (title, description) = if kind == JobKind::Extract {
                    self.remember_password(extract_plan.and_then(|p| p.password));
                    (
                        tr!("Some files could not be extracted"),
                        trf!("{} file(s) failed. Everything else has been extracted.", n),
                    )
                } else {
                    (tr!("The archive is damaged"), trf!("{} problem(s) found. The other files are fine.", n))
                };
                self.dialogs.problems = Some(ProblemsDlg {
                    title: title.into(),
                    description,
                    lines: stats.warnings,
                });
            }
            Some(Ok(stats)) => {
                if kind == JobKind::Extract {
                    self.remember_password(extract_plan.and_then(|p| p.password));
                }
                let msg = match kind {
                    JobKind::Extract => trf!("Extraction completed. {}", stats.summary()),
                    JobKind::Create => trf!("Archiving completed. {}", stats.summary()),
                    JobKind::Test => tr!("No errors found during the test operation.").to_string(),
                    JobKind::Update => trf!("Archive updated. {}", stats.summary()),
                    JobKind::Recover => tr!("Password recovery finished").to_string(),
                    JobKind::Repair => trf!("Repair completed. {}", stats.summary()),
                    JobKind::None | JobKind::OpenEntry => stats.summary(),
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
                        d.result = Some(tr!("Repair completed successfully").into());
                    }
                    self.reload_after_change();
                }
            }
            Some(Err(e)) => {
                if e == "Cancelled" {
                    self.toast(tr!("Cancelled"), false);
                } else {
                    let msg = crate::error::ui_message(&e);
                    // Ask again and carry on from where it stopped.
                    let retry = match kind {
                        JobKind::Extract => extract_plan.map(AfterUnlock::Extract),
                        JobKind::Test => Some(AfterUnlock::Test),
                        JobKind::OpenEntry => temp_open.and_then(|(out, then)| {
                            Some(AfterUnlock::OpenEntry(self.entry_of_temp(&out)?, then))
                        }),
                        _ => None,
                    };
                    match retry {
                        Some(then) if is_password_message(&e) => {
                            self.remember_password(None);
                            self.ask_unlock(then);
                            if e != crate::error::NEED_PASSWORD {
                                if let Some(d) = self.dialogs.password.as_mut() {
                                    d.error = Some(msg);
                                }
                            }
                        }
                        _ => self.toast(&msg, true),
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
        // Re-posting the same message just refreshes its timer.
        let until = Instant::now() + Duration::from_secs(if error { 8 } else { 5 });
        if let Some(t) = self.toasts.iter_mut().find(|t| t.text == msg && t.error == error) {
            t.until = until;
            return;
        }
        self.toast_seq += 1;
        self.toasts.push(Toast {
            id: self.toast_seq,
            text: msg.to_string(),
            error,
            born: Instant::now(),
            until,
        });
        while self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
    }

    // -------------------------------------------------------------------
    // Opening / closing
    // -------------------------------------------------------------------

    fn open_ctx(&self, path: &Path) -> ReadCtx {
        ReadCtx {
            password: self.archive_password_for(path),
            encoding: crate::engine::text::encoding_for(&self.codepage),
            auto_detect: self.settings.auto_detect_codepage,
            ignore_crc: false,
        }
    }

    /// Open an archive and block until it is loaded. Used at startup, so the
    /// first frame already shows the archive instead of the start screen.
    pub fn open_archive_now(&mut self, path: PathBuf) {
        let ctx = self.open_ctx(&path);
        let result = engine::open(&path, &ctx);
        self.finish_open(path, result);
    }

    pub fn open_archive(&mut self, path: PathBuf) {
        if self.busy() {
            self.toast(tr!("Please wait for the current operation"), true);
            return;
        }
        let ctx = self.open_ctx(&path);
        // Read the index off the UI thread so large archives show a
        // skeleton list instead of freezing the window.
        let (tx, rx) = crossbeam_channel::bounded(1);
        let worker_path = path.clone();
        std::thread::spawn(move || {
            let _ = tx.send(engine::open(&worker_path, &ctx));
        });
        self.pending_open = Some(PendingOpen {
            path,
            rx,
            started: Instant::now(),
        });
    }

    /// Pick up the result of a background open, if it has arrived.
    fn poll_open(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending_open else {
            return;
        };
        let result = match pending.rx.try_recv() {
            Ok(r) => r,
            Err(crossbeam_channel::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(30));
                return;
            }
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                self.pending_open = None;
                self.toast(tr!("Cannot open the archive"), true);
                return;
            }
        };
        if let Some(pending) = self.pending_open.take() {
            self.finish_open(pending.path, result);
        }
    }

    fn finish_open(&mut self, path: PathBuf, result: Result<ArchiveInfo, SzError>) {
        match result {
            Ok(info) => {
                if std::env::var("SUPERZIP_DEBUG_ARGS").is_ok() {
                    let _ = std::fs::write(
                        std::env::temp_dir().join("superzip-open.txt"),
                        format!("ok entries={} format={:?}", info.entries.len(), info.format),
                    );
                }
                let nested = self.nested_home.as_ref().is_some_and(|(p, _)| *p == path);
                if !nested {
                    self.nested_home = None;
                    self.settings.push_recent(&path);
                }
                let warnings = info.warnings.clone();
                self.archive = Some(Arc::new(info));
                self.cwd.clear();
                self.selection.clear();
                self.filter.clear();
                self.find = FindState::default();
                self.preview = None;
                self.history_back.clear();
                self.history_forward.clear();
                self.cursor_key = None;
                self.comment_text = String::new();
                self.refresh_tree();
                self.list_epoch += 1;
                self.thumbs.clear();
                // A missing part or damage: what can be read is listed.
                self.status_text = warnings.join(" | ");
                if let Some(first) = warnings.first() {
                    self.toast(&crate::error::ui_message(first), true);
                }
                self.settings.last_extract_dir = self.home_dir().to_string_lossy().to_string();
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
                if is_password_message(&msg) {
                    self.ask_password(PasswordRequest::Open(path), tr!("Enter Password"), &crate::error::ui_message(&msg));
                } else {
                    self.toast(&crate::error::ui_message(&msg), true);
                }
            }
        }
    }

    fn archive_password_for(&self, _path: &Path) -> Option<String> {
        None
    }

    /// Where files from the open archive go by default: its own folder, or
    /// for an archive inside an archive the folder of the outer one.
    pub fn home_dir(&self) -> PathBuf {
        let path = self.archive.as_ref().map(|a| a.path.clone()).unwrap_or_default();
        match &self.nested_home {
            Some((nested, home)) if *nested == path => home.clone(),
            _ => path.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from(".")),
        }
    }

    /// Keep a password that worked, so previews and the next extraction
    /// don't ask again. `None` forgets one that didn't.
    fn remember_password(&mut self, password: Option<String>) {
        let password = password.filter(|p| !p.is_empty());
        let Some(info) = self.archive.as_mut() else { return };
        if info.ctx.password == password {
            return;
        }
        Arc::make_mut(info).ctx.password = password;
        // Previews that failed without it can load now.
        self.preview = None;
        self.loader.reset();
        self.thumbs.clear();
    }

    /// Ask for the password of the open archive, then go on with `then`.
    pub fn ask_unlock(&mut self, then: AfterUnlock) {
        self.ask_password(
            PasswordRequest::Unlock(then),
            tr!("Enter Password"),
            tr!("This archive is encrypted. Enter the password to continue."),
        );
    }

    fn after_unlock(&mut self, then: AfterUnlock) {
        match then {
            AfterUnlock::Nothing => {}
            AfterUnlock::Extract(mut plan) => {
                plan.password = None; // the archive has it now
                self.begin_extract(plan, SubfolderMode::None);
            }
            AfterUnlock::Test => self.test_archive(),
            AfterUnlock::OpenEntry(name, then) => self.open_entry(&name, then),
        }
    }

    fn needs_password(&self, mut entries: impl Iterator<Item = bool>) -> bool {
        self.archive.as_ref().is_some_and(|i| i.ctx.password.as_deref().is_none_or(str::is_empty))
            && entries.any(|encrypted| encrypted)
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
        self.history_back.clear();
        self.history_forward.clear();
        self.cursor_key = None;
        self.lightbox = None;
        self.audio.stop();
        self.loader.reset();
        self.thumbs.clear();
    }

    pub fn reload_after_change(&mut self) {
        if let Some(info) = &self.archive {
            // Editing a split archive can drop volumes; the first one stays.
            let path = if info.path.exists() {
                info.path.clone()
            } else {
                info.volumes.iter().find(|v| v.exists()).cloned().unwrap_or_else(|| info.path.clone())
            };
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
                Err(e) => self.toast(&e.ui_text(), true),
            }
        }
    }

    pub fn refresh_tree(&mut self) {
        self.rows_signature.clear();
        // Archive contents changed: cached thumbnails and queued reads are stale.
        self.loader.reset();
        self.thumbs.clear();
        if let Some(p) = &self.preview {
            if !matches!(p.state, PreviewState::Folder) {
                self.preview = None;
            }
        }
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
        if dir != self.cwd {
            self.history_back.push(self.cwd.clone());
            self.history_forward.clear();
        }
        self.set_cwd(dir);
    }

    fn set_cwd(&mut self, dir: String) {
        if dir != self.cwd {
            self.list_epoch += 1;
        }
        self.cwd = dir;
        self.selection.clear();
        self.preview = None;
        self.cursor_key = None;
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
        let left = self.cwd.clone();
        self.navigate(parent);
        // Land on the folder we just came out of, like Explorer does.
        self.focus_key(format!("{left}/"));
    }

    /// Go back (or forward) in the folder history.
    pub fn history_step(&mut self, back: bool) {
        let (from, to) = if back {
            (&mut self.history_back, &mut self.history_forward)
        } else {
            (&mut self.history_forward, &mut self.history_back)
        };
        let Some(dir) = from.pop() else { return };
        to.push(self.cwd.clone());
        let left = self.cwd.clone();
        self.set_cwd(dir);
        if back {
            self.focus_key(format!("{left}/"));
        }
    }

    /// Select a single row by key, move the cursor there and scroll to it.
    pub fn focus_key(&mut self, key: String) {
        self.selection.clear();
        self.selection.insert(key.clone());
        self.cursor_key = Some(key.clone());
        self.scroll_to_key = Some(key);
    }

    pub fn breadcrumbs(&self) -> Vec<(String, String)> {
        let root = self
            .archive
            .as_ref()
            .map(|a| single_stem(&a.path))
            .unwrap_or_else(|| tr!("Archive").to_string());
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

    /// `(key, display name, is_dir)` for every listed row, built in one pass.
    pub fn row_table(&self) -> Vec<(Option<String>, String, bool)> {
        let by_index: HashMap<usize, &Entry> = self
            .archive
            .as_ref()
            .map(|a| a.entries.iter().map(|e| (e.index, e)).collect())
            .unwrap_or_default();
        self.rows
            .iter()
            .map(|row| match row {
                ListRow::Dir { path, name, .. } => (Some(format!("{path}/")), name.clone(), true),
                ListRow::File(i) => match by_index.get(i) {
                    Some(e) => (Some(e.name.clone()), e.base_name().to_string(), e.is_dir),
                    None => (None, String::new(), false),
                },
                ListRow::Up => (None, "..".into(), true),
            })
            .collect()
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
            (f, 0) => trf!("{} file(s)", f),
            (0, d) => trf!("{} folder(s)", d),
            (f, d) => trf!("{} file(s), {} folder(s)", f, d),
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
        self.open_archive_dialog_in(None);
    }

    /// Open-archive picker starting in `dir` (or the last folder used).
    pub fn open_archive_dialog_in(&mut self, dir: Option<PathBuf>) {
        let mut dlg = rfd::FileDialog::new().set_title(crate::i18n::t_plain(tk!("Open Archive")));
        // Default filter shows every supported archive at once.
        let all: Vec<&str> = crate::format::KNOWN_EXTENSIONS.iter().map(|(e, _)| *e).collect();
        dlg = dlg.add_filter(crate::i18n::t_plain(tk!("All archives")), &all);
        for (ext, desc) in crate::format::KNOWN_EXTENSIONS {
            dlg = dlg.add_filter(crate::i18n::t_plain(desc), &[*ext]);
        }
        dlg = dlg.add_filter(crate::i18n::t_plain(tk!("All files")), &["*"]);
        if let Some(dir) = dir.or_else(|| self.last_dir()) {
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
        let parent = self.home_dir();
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
            overwrite: OverwritePolicy::Ask,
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
        let parent = self.home_dir();
        let plan = ExtractPlan {
            dest: parent,
            all: true,
            names: HashSet::new(),
            overwrite: OverwritePolicy::Ask,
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
            self.toast(tr!("Cannot locate the Desktop folder"), true);
            return;
        };
        let plan = ExtractPlan {
            dest: desk,
            all: true,
            names: HashSet::new(),
            overwrite: OverwritePolicy::Ask,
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
            self.toast(tr!("No file selected"), true);
            return;
        }
        if plan.password.as_deref().is_none_or(str::is_empty) {
            plan.password = info.ctx.password.clone();
            if self.needs_password(plan.selected_entries(&info).iter().map(|e| e.encrypted)) {
                self.ask_unlock(AfterUnlock::Extract(plan));
                return;
            }
        }
        if self.settings.scan_before_extract {
            let verdict = crate::amsi::scan_file(&info.path);
            if verdict == crate::amsi::ScanVerdict::Detected {
                self.toast(tr!("Malware has been detected in the archive. Extraction cancelled."), true);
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
        if !self.busy() {
            self.extract_plan = Some(plan.clone());
        }
        self.start_job(JobKind::Extract, tr!("Extracting"), move |job| {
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
            self.toast(tr!("No file selected"), true);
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
            let mut d = rfd::FileDialog::new().set_title(crate::i18n::t_plain(tk!("Add Files to Archive")));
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
            method: engine::Method::from_id(&self.settings.last_method)
                .unwrap_or(engine::Method::default_for(format))
                .for_format(format),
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
                self.toast(&e.ui_text(), true);
                return false;
            }
        };
        if files.is_empty() {
            self.toast(tr!("There are no files to archive"), true);
            return false;
        }
        let p = plan.clone();
        self.start_job(JobKind::Create, tr!("Archiving"), move |job| {
            engine::create(&p, &files, &job)
        });
        true
    }

    pub fn test_archive(&mut self) {
        let Some(info) = self.archive.clone() else {
            return;
        };
        if self.needs_password(info.entries.iter().map(|e| e.encrypted)) {
            self.ask_unlock(AfterUnlock::Test);
            return;
        }
        self.start_job(JobKind::Test, tr!("Testing archive"), move |job| {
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
            .set_title(crate::i18n::t_plain(tk!("Save As")))
            .set_file_name(name)
            .save_file()
        {
            if target == info.path {
                return;
            }
            match std::fs::copy(&info.path, &target) {
                Ok(_) => {
                    self.toast(tr!("The archive has been saved"), false);
                    self.open_archive(target);
                }
                Err(e) => self.toast(&trf!("Cannot save this file: {}", e), true),
            }
        }
    }

    pub fn delete_selected(&mut self) {
        let sel: Vec<String> = self.selection.iter().cloned().collect();
        if sel.is_empty() {
            return;
        }
        if !self.can_modify() {
            self.toast(tr!("This archive cannot be modified"), true);
            return;
        }
        if self.settings.confirm_delete {
            self.confirm = Some(Confirm {
                title: tr!("Delete").into(),
                message: trf!("Do you want to delete the selected {} item(s)?", sel.len()),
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
        self.start_job(JobKind::Update, tr!("Deleting"), move |job| {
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
            self.toast(tr!("Select one file to rename"), true);
            return;
        };
        if !self.can_modify() {
            self.toast(tr!("This archive cannot be modified"), true);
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
            return Some(tr!("The filename is incorrect").into());
        }
        if to.contains(['/', '\\', '<', '>', ':', '"', '|', '?', '*']) {
            return Some(tr!("Cannot use the file name with ? : \\ / * < > | \"").into());
        }
        let Some(info) = self.archive.clone() else {
            return Some(tr!("No archive is open").into());
        };
        // Keep the parent folder when renaming inside a tree.
        let target = match from.rfind('/') {
            Some(p) => format!("{}/{}", &from[..p], to),
            None => to,
        };
        if let Some(existing) = info.find(&target) {
            if existing.name != from {
                return Some(tr!("The same file name already exists").into());
            }
        }
        self.start_job(JobKind::Update, tr!("Renaming"), move |job| {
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
            self.toast(tr!("This archive cannot be modified"), true);
            return;
        }
        let mut d = rfd::FileDialog::new().set_title(crate::i18n::t_plain(tk!("Add Files to Archive")));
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
        // 7z and compressed TAR recompress on every edit.
        plan.level = self.settings.compression_level;
        let pwd = info.ctx.password.clone();
        plan.password = pwd;
        self.start_job(JobKind::Update, tr!("Adding files"), move |job| {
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
                self.toast(tr!("The comment has been saved"), false);
                self.reload_after_change();
            }
            Err(e) => self.toast(&e.ui_text(), true),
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
                let mut ctx = self.open_ctx(&path);
                ctx.password = Some(dlg.value.clone());
                match engine::open(&path, &ctx) {
                    Ok(info) => {
                        self.dialogs.password = None;
                        self.finish_open(path, Ok(info));
                    }
                    Err(e) => {
                        if let Some(d) = self.dialogs.password.as_mut() {
                            d.error = Some(e.ui_text());
                        }
                    }
                }
            }
            PasswordRequest::Unlock(then) => {
                let good = match &self.archive {
                    Some(info) => crate::engine::recover::verify(info, &dlg.value),
                    None => true,
                };
                if good {
                    self.dialogs.password = None;
                    self.remember_password(Some(dlg.value.clone()));
                    self.after_unlock(then.clone());
                } else if let Some(d) = self.dialogs.password.as_mut() {
                    d.error = Some(tr!("The password is incorrect.").into());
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
                            d.error = Some(tr!("Invalid master password").into());
                        }
                    }
                }
            }
            PasswordRequest::MasterNew => {
                if dlg.value != dlg.confirm {
                    if let Some(d) = self.dialogs.password.as_mut() {
                        d.error = Some(tr!("Passwords do not match").into());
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
        if self.settings.language != self.lang_applied {
            self.apply_language(ctx);
        }
        self.sort = self.settings.sort_spec();
        self.dark = match self.settings.theme_mode {
            ThemeMode::System => match ctx.system_theme() {
                Some(t) => t == egui::Theme::Dark,
                None => !crate::platform::system_prefers_light(),
            },
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
        };
        crate::ui::anim::set_motion(self.settings.motion);
        let target = theme::palette(self.dark, self.settings.accent);
        let changed = !target.same_as(&self.palette_target);
        if crate::ui::anim::enabled() && changed {
            // Crossfade from whatever is on screen right now.
            self.theme_from = Some((self.palette.clone(), Instant::now()));
            ctx.request_repaint();
        } else if !crate::ui::anim::enabled() || self.theme_from.is_none() {
            // No transition in flight (or motion is off): snap to the target.
            self.theme_from = None;
            self.palette = target.clone();
        }
        self.palette_target = target;
        theme::apply_palette(ctx, &self.settings, &self.palette);
        crate::platform::apply_title_bar(self.palette.title_bar(self.dark));
        self.compute_rows();
        self.maybe_save();
    }

    /// Switch the interface to `settings.language` right away: the next
    /// frame is drawn in the new language. Fonts are reloaded (CJK faces are
    /// ordered by language) and an installed Explorer context menu is
    /// relabelled.
    pub fn apply_language(&mut self, ctx: &egui::Context) {
        self.lang_applied = self.settings.language.clone();
        if !crate::i18n::set_language(&self.settings.language) {
            self.toast(&trf!("Language file not found: {}", self.settings.language), true);
        }
        theme::install_fonts(ctx, &self.settings);
        // Only the installed copy owns the Explorer menu (not a portable
        // copy, a dev build or a test).
        #[cfg(windows)]
        {
            let installed = crate::installer::installed_dir("Software");
            let here = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
            if let (Some(a), Some(b)) = (installed, here) {
                if a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()) {
                    crate::installer::relabel_context_menu("Software");
                }
            }
        }
        self.settings.save();
        ctx.request_repaint();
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

    pub fn update_preview(&mut self, _ctx: &egui::Context) {
        use crate::preview::{classify, Kind, PREVIEW_MAX_BYTES};
        if !self.settings.show_preview && self.lightbox.is_none() {
            if self.preview.take().is_some() {
                self.audio.stop();
            }
            return;
        }
        let Some(name) = self.single_selection() else {
            if self.preview.take().is_some() {
                self.audio.stop();
            }
            return;
        };
        if self.preview.as_ref().map(|p| p.name == name).unwrap_or(false) {
            return;
        }
        if self.audio.is_playing() || !self.audio.name.is_empty() {
            self.audio.stop();
        }
        let Some(info) = self.archive.clone() else { return };
        let Some(entry) = info.find(&name) else {
            // Synthesised folder rows have no entry of their own.
            if name.ends_with('/') {
                self.preview = Some(Preview {
                    name,
                    kind: Kind::Binary,
                    state: PreviewState::Folder,
                });
            }
            return;
        };
        let kind = classify(&entry.ext());
        let state = if entry.is_dir {
            PreviewState::Folder
        } else if matches!(kind, Kind::Video | Kind::Archive | Kind::Document) {
            PreviewState::External
        } else if entry.size > PREVIEW_MAX_BYTES {
            PreviewState::TooLarge
        } else {
            self.loader.request_preview(&info, &name, kind);
            PreviewState::Loading
        };
        self.preview = Some(Preview { name, kind, state });
    }

    /// Move finished background reads into textures / preview state.
    pub fn pump_loader(&mut self, ctx: &egui::Context) {
        use crate::preview::Payload;
        // A handful per frame keeps texture uploads from causing hitches.
        for res in self.loader.drain(8) {
            if res.thumb {
                let thumb = match res.result {
                    Ok(Payload::Image { image, size }) => Thumb::Ready {
                        texture: ctx.load_texture(
                            format!("thumb:{}", res.name),
                            image,
                            egui::TextureOptions::LINEAR,
                        ),
                        size,
                    },
                    _ => Thumb::Failed,
                };
                self.thumbs.insert(res.name, thumb);
                continue;
            }
            let Some(prev) = self.preview.as_mut() else { continue };
            if prev.name != res.name {
                continue;
            }
            prev.state = match res.result {
                Ok(Payload::Image { image, size }) => PreviewState::Image {
                    texture: ctx.load_texture(
                        format!("preview:{}", res.name),
                        image,
                        egui::TextureOptions::LINEAR,
                    ),
                    size,
                },
                Ok(Payload::Text {
                    text,
                    lines,
                    encoding,
                    truncated,
                    links,
                    markdown,
                }) => {
                    let mut starts = vec![0];
                    let mut max_len = 0;
                    let mut last = 0;
                    for (i, b) in text.bytes().enumerate() {
                        if b == b'\n' {
                            max_len = max_len.max(text[last..i].chars().count());
                            last = i + 1;
                            starts.push(last);
                        }
                    }
                    max_len = max_len.max(text[last..].chars().count());
                    if starts.len() > 1 && last == text.len() {
                        starts.pop(); // trailing newline, no empty last line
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
                    }
                }
                Ok(Payload::Hex { bytes, total }) => PreviewState::Hex { bytes, total },
                Ok(Payload::Audio { bytes }) => {
                    let ext = res.name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                    self.audio.load(&res.name, &ext, bytes);
                    PreviewState::Audio
                }
                Err(e) => PreviewState::Error(e),
            };
        }
        if self.loader.has_pending_results() {
            ctx.request_repaint();
        }
        if self.thumbs.len() > 800 {
            self.thumbs.clear();
        }
    }

    /// Thumbnail for an image entry, queuing a background decode if needed.
    pub fn thumb(&mut self, name: &str) -> Option<(egui::TextureId, [usize; 2])> {
        let info = self.archive.clone()?;
        // Solid archives decompress whole blocks per file: skip big ones.
        if info.solid && info.total_packed() > 512 * 1024 * 1024 {
            return None;
        }
        match self.thumbs.get(name) {
            Some(Thumb::Ready { texture, size }) => Some((texture.id(), *size)),
            Some(Thumb::Failed) => None,
            Some(Thumb::Pending(at)) if at.elapsed() < Duration::from_secs(4) => None,
            _ => {
                self.thumbs.insert(name.to_string(), Thumb::Pending(Instant::now()));
                self.loader.request_thumb(&info, name, 256);
                None
            }
        }
    }

    /// Unpack one entry to a temp folder of its own, then open it.
    pub fn open_entry(&mut self, name: &str, then: TempUse) {
        let Some(info) = self.archive.clone() else { return };
        let Some(entry) = info.find(name) else { return };
        if self.busy() {
            self.toast(tr!("Please wait for the current operation"), true);
            return;
        }
        if self.needs_password(std::iter::once(entry.encrypted)) {
            self.ask_unlock(AfterUnlock::OpenEntry(name.to_string(), then));
            return;
        }
        let temp = self.settings.temp_path();
        let dest = crate::dragout::open_dir(&temp);
        let Some(out) = engine::destination(&dest, name, true) else { return };
        let plan = ExtractPlan {
            dest,
            all: false,
            names: HashSet::from([name.to_string()]),
            overwrite: OverwritePolicy::Overwrite,
            flat: true,
            password: info.ctx.password.clone(),
            delete_after: false,
        };
        self.temp_open = Some((out, then));
        self.start_job(JobKind::OpenEntry, tr!("Extracting"), move |job| engine::extract(&info, &plan, &job));
    }

    /// The entry that `open_entry` unpacks to `out`.
    fn entry_of_temp(&self, out: &Path) -> Option<String> {
        let dir = out.parent()?;
        let info = self.archive.as_ref()?;
        let mut names = info.entries.iter().filter(|e| !e.is_dir).map(|e| &e.name);
        names.find(|n| engine::destination(dir, n, true).as_deref() == Some(out)).cloned()
    }

    fn use_temp_file(&mut self, out: PathBuf, then: TempUse, stats: &Stats) {
        if !out.is_file() {
            let why = stats.warnings.first().map_or_else(String::new, |w| crate::error::ui_message(w));
            self.toast(&trf!("Cannot open the file: {}", why), true);
            return;
        }
        if then == TempUse::Nested {
            self.nested_home = Some((out.clone(), self.home_dir()));
            self.open_archive(out);
            return;
        }
        let ext = out.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let runs = matches!(ext.as_str(), "exe" | "bat" | "cmd" | "com" | "msi" | "ps1" | "vbs" | "scr" | "sh" | "run" | "desktop" | "appimage" | "jar");
        if runs && self.settings.ask_before_open_executable {
            self.toast(tr!("This is an executable file and was extracted, not run"), false);
            #[cfg(windows)]
            let _ = std::process::Command::new("explorer").arg(format!("/select,{}", out.display())).spawn();
            // No common "select this file" call: show its folder.
            #[cfg(not(windows))]
            if let Some(dir) = out.parent() {
                let _ = open_in_explorer(dir);
            }
        } else if let Err(e) = open_in_explorer(&out) {
            self.toast(&trf!("Cannot open the file: {}", e), true);
        }
    }

    /// Open an entry with the program Windows associates with it.
    /// Follow a link clicked in a text or Markdown preview of `from`.
    /// Web addresses open in the browser; relative paths jump to that entry
    /// inside the archive.
    pub fn open_link(&mut self, url: &str, from: &str) {
        let url = url.trim();
        if url.is_empty() || url.starts_with('#') {
            return;
        }
        let lower = url.to_ascii_lowercase();
        if lower.starts_with("www.") || lower.contains(':') {
            let web = if lower.starts_with("www.") { format!("https://{url}") } else { url.to_string() };
            if !crate::platform::open_url(&web) {
                self.toast(tr!("This kind of link can't be opened"), true);
            }
            return;
        }
        let Some(target) = resolve_relative(from, url) else {
            self.toast(tr!("Link points outside the archive"), true);
            return;
        };
        let Some(info) = self.archive.clone() else { return };
        let is_dir = info.find(&target).map(|e| e.is_dir).unwrap_or(false)
            || self.tree.as_ref().and_then(|t| t.node(&target)).is_some();
        if is_dir {
            self.navigate(target);
        } else if info.find(&target).is_some() {
            let parent = target.rfind('/').map(|i| target[..i].to_string()).unwrap_or_default();
            self.navigate(parent);
            self.focus_key(target);
        } else {
            self.toast(&trf!("Not found in this archive: {}", target), true);
        }
    }

    pub fn open_entry_external(&mut self, name: &str) {
        self.open_entry(name, TempUse::External);
    }

    /// Open an archive stored inside the current archive.
    pub fn open_nested(&mut self, name: &str) {
        self.open_entry(name, TempUse::Nested);
    }

    /// Double-click / Enter on a file row.
    pub fn activate_file(&mut self, name: &str) {
        use crate::settings::DoubleClick;
        match self.settings.double_click {
            DoubleClick::Preview => {
                if !self.settings.show_preview {
                    self.settings.show_preview = true;
                }
                // Images get the full-window viewer on a second activation.
                if let Some(p) = &self.preview {
                    if p.name == name && matches!(p.state, PreviewState::Image { .. }) {
                        self.lightbox = Some(Lightbox::default());
                    }
                }
                match self.preview.as_ref() {
                    Some(p) if p.name == name && matches!(p.state, PreviewState::Audio) => {
                        self.audio.toggle();
                    }
                    // Double-clicking a song plays it once it has loaded.
                    _ if crate::preview::classify(
                        &name.rsplit('.').next().unwrap_or("").to_ascii_lowercase(),
                    ) == crate::preview::Kind::Audio =>
                    {
                        self.audio.autoplay_for = Some(name.to_string());
                    }
                    _ => {}
                }
            }
            DoubleClick::Open => self.open_entry_external(name),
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
                    let name = key.clone();
                    self.open_entry_external(&name);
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
        if paths.len() == 1 && crate::format::opens_as_archive(first) {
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
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // The window doesn't exist yet when App::new runs, so style the
        // title bar on the first frame, using eframe's own window handle.
        if !self.title_bar_ready {
            self.title_bar_ready = true;
            #[cfg(windows)]
            {
                use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                if let Ok(h) = frame.window_handle() {
                    if let RawWindowHandle::Win32(w) = h.as_raw() {
                        crate::platform::set_main_window(w.hwnd.get());
                    }
                }
            }
            crate::platform::apply_title_bar(self.palette.title_bar(self.dark));
        }
        let _ = frame;
        self.poll_job(ctx);
        self.poll_open(ctx);
        self.run_cli_action();
        self.shell_icons.poll(ctx);
        self.step_theme_transition(ctx);

        // ---- global keyboard ----
        // Shortcuts never fire while typing, or while a dialog, confirmation,
        // the image viewer or a menu has the keyboard (they handle Esc etc.).
        let typing = ctx.wants_keyboard_input();
        let modal = self.dialogs.open_count() > 0
            || self.confirm.is_some()
            || self.lightbox.is_some()
            || egui::Popup::is_any_open(ctx);
        let mut command = None;
        let mut quit = false;
        if !typing && !modal {
            ctx.input_mut(|i| {
                command = crate::shortcuts::take(i);
                quit = self.settings.exit_with_esc && i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
            });
        }

        // ---- drag and drop ----
        crate::dragout::filter_own_drops(ctx, &self.settings.temp_path());
        self.drag_hover = ctx.input(|i| !i.raw.hovered_files.is_empty());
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
        self.pump_loader(ctx);
        self.handle_list_keys(ctx);

        // ---- panels ----
        self.ui_menu_bar(ctx);
        self.ui_toolbar(ctx);
        self.ui_status_bar(ctx);
        self.ui_sidebar(ctx);
        self.ui_preview_panel(ctx);
        self.ui_central(ctx);

        // ---- dialogs ----
        self.ui_settings_dialog(ctx);
        self.ui_extract_dialog(ctx);
        self.ui_create_dialog(ctx);
        self.ui_password_dialog(ctx);
        self.ui_duplicate_dialog(ctx);
        self.ui_problems_dialog(ctx);
        self.ui_rename_dialog(ctx);
        self.ui_drop_dialog(ctx);
        self.ui_passman_dialog(ctx);
        self.ui_recover_dialog(ctx);
        self.ui_repair_dialog(ctx);
        self.ui_about_dialog(ctx);
        self.ui_shortcuts_dialog(ctx);
        self.ui_comment_dialog(ctx);
        self.ui_find_dialog(ctx);
        self.ui_sfx_dialog(ctx);
        self.ui_confirm(ctx);
        self.ui_toast(ctx);
        self.ui_lightbox(ctx);
        self.ui_progress_overlay(ctx);
        self.ui_drop_overlay(ctx);

        // ---- deferred actions ----
        if let Some(cmd) = command {
            self.run_command(cmd);
        }
        if quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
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
        // Idle means idle: animations, jobs and toasts request their own
        // repaints; Windows theme changes arrive as winit events.
        if self.settings.theme_mode == ThemeMode::System {
            if let Some(t) = ctx.system_theme() {
                if (t == egui::Theme::Dark) != self.dark {
                    self.apply_settings(ctx);
                }
            }
        }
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
        if self.problems.is_some() {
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
        if self.shortcuts {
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
    /// Run a keyboard shortcut's command.
    pub fn run_command(&mut self, cmd: crate::shortcuts::Command) {
        use crate::shortcuts::Command as C;
        match cmd {
            C::OpenArchive => self.open_archive_dialog(),
            C::NewArchive => self.open_create_dialog(Vec::new()),
            C::NewWindow => self.open_new_window(),
            C::Extract => {
                if self.can_extract() {
                    self.open_extract_dialog(false);
                }
            }
            C::Test => {
                if self.has_archive() && !self.busy() {
                    self.test_archive();
                }
            }
            C::Scan => self.scan_archive(),
            C::Find => {
                self.dialogs.find = true;
                self.find.active = true;
            }
            C::Refresh => {
                if self.has_archive() {
                    self.reload_after_change();
                }
            }
            C::CloseArchive | C::StartScreen => {
                if self.has_archive() {
                    self.close_archive();
                }
            }
            C::Settings => self.dialogs.settings = true,
            C::ToggleTree => self.settings.show_tree = !self.settings.show_tree,
            C::Rename => self.rename_selected(),
            C::Delete => self.delete_selected(),
            C::AddFiles => self.add_files_pressed(),
            C::About => self.dialogs.about = true,
        }
    }

    /// Start another SuperZip window.
    pub fn open_new_window(&mut self) {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).spawn();
        }
    }

    /// Ask the installed antivirus (AMSI) about the open archive.
    pub fn scan_archive(&mut self) {
        if self.busy() {
            return;
        }
        let Some(info) = &self.archive else { return };
        let path = info.path.clone();
        let verdict = crate::amsi::scan_file(&path);
        let msg = format!("{}: {}", crate::i18n::t(verdict.label()), path.display());
        self.toast(&msg, verdict == crate::amsi::ScanVerdict::Detected);
    }

    pub fn close_top_dialog(&mut self) {
        let d = &mut self.dialogs;
        if d.password.is_some() {
            d.password = None;
        } else if d.duplicate.is_some() {
            d.duplicate = None;
        } else if d.problems.is_some() {
            d.problems = None;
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
        } else if d.shortcuts {
            d.shortcuts = false;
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

/// Name of the folder "Extract to a folder" makes for an archive.
pub fn single_stem(path: &Path) -> String {
    crate::format::folder_name(path)
}

/// Whether an error message (always English here) asks for a password.
fn is_password_message(msg: &str) -> bool {
    msg == crate::error::NEED_PASSWORD || msg == SzError::Password.to_string()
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
    /// Advance an in-flight theme crossfade by one frame.
    fn step_theme_transition(&mut self, ctx: &egui::Context) {
        let Some((from, start)) = &self.theme_from else {
            return;
        };
        let raw = (start.elapsed().as_secs_f32() / crate::ui::anim::SLOW).clamp(0.0, 1.0);
        if raw >= 1.0 {
            self.palette = self.palette_target.clone();
            self.theme_from = None;
        } else {
            let t = egui::emath::easing::cubic_in_out(raw);
            self.palette = Palette::lerp(from, &self.palette_target, t);
            ctx.request_repaint();
        }
        theme::apply_palette(ctx, &self.settings, &self.palette);
        // The title bar fades with the window and ends on the new theme.
        crate::platform::apply_title_bar(self.palette.title_bar(self.dark));
    }

    pub fn opening(&self) -> bool {
        self.pending_open.is_some()
    }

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
    let mut s = trf!(
        "{} file(s), {} folder(s) — {} in {} ({})",
        tree.file_count,
        tree.folder_count,
        format_size(tree.total_size),
        format_size(tree.total_packed),
        crate::model::format_ratio(tree.total_packed, tree.total_size)
    );
    if tree.encrypted_count > 0 {
        s.push_str(" — ");
        s.push_str(&trf!("{} encrypted", tree.encrypted_count));
    }
    if tree.solid {
        s.push_str(" — ");
        s.push_str(tr!("solid"));
    }
    let _ = info;
    s
}

#[allow(dead_code)]
fn unused_map(_m: HashMap<String, u8>) {}

/// Resolve a relative link found in archive entry `from` to an entry name
/// (query, fragment and `%xx` escapes removed). `None` if it climbs above the
/// archive root.
pub fn resolve_relative(from: &str, link: &str) -> Option<String> {
    let link = link.split(['#', '?']).next().unwrap_or("");
    let link = percent_decode(link).replace('\\', "/");
    let mut parts: Vec<&str> = if link.starts_with('/') {
        Vec::new()
    } else {
        let dir = from.rfind('/').map(|i| &from[..i]).unwrap_or("");
        dir.split('/').filter(|p| !p.is_empty()).collect()
    };
    for seg in link.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok();
            if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod link_tests {
    use super::resolve_relative;

    #[test]
    fn relative_links() {
        assert_eq!(resolve_relative("docs/README.md", "guide.md").as_deref(), Some("docs/guide.md"));
        assert_eq!(resolve_relative("docs/README.md", "../img/a%20b.png#x").as_deref(), Some("img/a b.png"));
        assert_eq!(resolve_relative("docs/README.md", "/LICENSE").as_deref(), Some("LICENSE"));
        assert_eq!(resolve_relative("README.md", "../../etc"), None);
    }
}
