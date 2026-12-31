//! Persisted application settings.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{SortKey, SortSpec};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub fn label(&self) -> &'static str {
        match self {
            ThemeMode::System => crate::tk!("Follow Windows"),
            ThemeMode::Light => crate::tk!("Light"),
            ThemeMode::Dark => crate::tk!("Dark"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Accent {
    Blue,
    Indigo,
    Violet,
    Emerald,
    Amber,
    Rose,
    Cyan,
    Graphite,
}

impl Accent {
    pub const ALL: &'static [Accent] = &[
        Accent::Blue,
        Accent::Indigo,
        Accent::Violet,
        Accent::Emerald,
        Accent::Amber,
        Accent::Rose,
        Accent::Cyan,
        Accent::Graphite,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            Accent::Blue => crate::tk!("Blue"),
            Accent::Indigo => crate::tk!("Indigo"),
            Accent::Violet => crate::tk!("Violet"),
            Accent::Emerald => crate::tk!("Emerald"),
            Accent::Amber => crate::tk!("Amber"),
            Accent::Rose => crate::tk!("Rose"),
            Accent::Cyan => crate::tk!("Cyan"),
            Accent::Graphite => crate::tk!("Graphite"),
        }
    }

    /// Accent for light theme.
    pub fn light_rgb(&self) -> (u8, u8, u8) {
        match self {
            Accent::Blue => (37, 99, 235),
            Accent::Indigo => (79, 70, 229),
            Accent::Violet => (124, 58, 237),
            Accent::Emerald => (5, 150, 105),
            Accent::Amber => (180, 83, 9),
            Accent::Rose => (225, 29, 72),
            Accent::Cyan => (8, 145, 178),
            Accent::Graphite => (51, 65, 85),
        }
    }

    /// Accent for dark theme (slightly lifted for contrast).
    pub fn dark_rgb(&self) -> (u8, u8, u8) {
        match self {
            Accent::Blue => (96, 165, 250),
            Accent::Indigo => (129, 140, 248),
            Accent::Violet => (167, 139, 250),
            Accent::Emerald => (52, 211, 153),
            Accent::Amber => (251, 191, 36),
            Accent::Rose => (251, 113, 133),
            Accent::Cyan => (34, 211, 238),
            Accent::Graphite => (148, 163, 184),
        }
    }
}

/// File-list layout. Mirrors Explorer's views (minus List/Tiles/Content).
///
/// Older settings files stored `List` and `Icons`; the aliases map them onto
/// the new variants so a stale value never resets the whole settings file.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ListViewMode {
    #[serde(alias = "List")]
    Details,
    SmallIcons,
    #[serde(alias = "Icons")]
    MediumIcons,
    LargeIcons,
    ExtraLargeIcons,
}

/// Smallest and largest icon size reachable with Ctrl+wheel.
pub const ICON_SIZE_MIN: f32 = 16.0;
pub const ICON_SIZE_MAX: f32 = 256.0;

impl ListViewMode {
    /// Menu order, largest first (as in Explorer's View menu).
    pub const ALL: [ListViewMode; 5] = [
        ListViewMode::ExtraLargeIcons,
        ListViewMode::LargeIcons,
        ListViewMode::MediumIcons,
        ListViewMode::SmallIcons,
        ListViewMode::Details,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            ListViewMode::Details => crate::tk!("Details"),
            ListViewMode::SmallIcons => crate::tk!("Small icons"),
            ListViewMode::MediumIcons => crate::tk!("Medium icons"),
            ListViewMode::LargeIcons => crate::tk!("Large icons"),
            ListViewMode::ExtraLargeIcons => crate::tk!("Extra large icons"),
        }
    }

    /// Explorer's keyboard shortcut for this view.
    pub fn shortcut(&self) -> &'static str {
        match self {
            ListViewMode::ExtraLargeIcons => "Ctrl+Shift+1",
            ListViewMode::LargeIcons => "Ctrl+Shift+2",
            ListViewMode::MediumIcons => "Ctrl+Shift+3",
            ListViewMode::SmallIcons => "Ctrl+Shift+4",
            ListViewMode::Details => "Ctrl+Shift+6",
        }
    }

    /// Icon edge length this view snaps to when picked from a menu.
    pub fn canonical_size(&self) -> f32 {
        match self {
            ListViewMode::Details => 16.0,
            ListViewMode::SmallIcons => 24.0,
            ListViewMode::MediumIcons => 48.0,
            ListViewMode::LargeIcons => 96.0,
            ListViewMode::ExtraLargeIcons => 256.0,
        }
    }

    /// View shown for a (possibly in-between) icon size while zooming.
    pub fn from_size(size: f32) -> ListViewMode {
        if size < 20.0 {
            ListViewMode::Details
        } else if size < 36.0 {
            ListViewMode::SmallIcons
        } else if size < 72.0 {
            ListViewMode::MediumIcons
        } else if size < 160.0 {
            ListViewMode::LargeIcons
        } else {
            ListViewMode::ExtraLargeIcons
        }
    }

    /// Grid views lay tiles out in rows; the others are line based.
    pub fn is_grid(&self) -> bool {
        matches!(
            self,
            ListViewMode::MediumIcons | ListViewMode::LargeIcons | ListViewMode::ExtraLargeIcons
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ToolbarSize {
    Large,
    Small,
    Hidden,
}

impl ToolbarSize {
    pub fn label(&self) -> &'static str {
        match self {
            ToolbarSize::Large => crate::tk!("Large"),
            ToolbarSize::Small => crate::tk!("Small"),
            ToolbarSize::Hidden => crate::tk!("Hidden"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Density {
    Comfortable,
    Compact,
}

impl Density {
    pub fn row_height(&self) -> f32 {
        match self {
            Density::Comfortable => 28.0,
            Density::Compact => 22.0,
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            Density::Comfortable => crate::tk!("Comfortable"),
            Density::Compact => crate::tk!("Compact"),
        }
    }
}

/// What double-clicking (or Enter on) a file does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum DoubleClick {
    /// Show it in the preview pane (images open full-window on a second go).
    Preview,
    /// Extract to a temp folder and open with the associated program.
    Open,
}

impl DoubleClick {
    pub fn label(&self) -> &'static str {
        match self {
            DoubleClick::Preview => crate::tk!("Preview it"),
            DoubleClick::Open => crate::tk!("Open with the default app"),
        }
    }
}

/// How much UI motion to play.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Motion {
    /// Fades, slides and staggered entrances.
    Full,
    /// Fades only, no movement.
    Reduced,
    /// Everything snaps instantly.
    Off,
}

impl Motion {
    pub const ALL: &'static [Motion] = &[Motion::Full, Motion::Reduced, Motion::Off];
    pub fn label(&self) -> &'static str {
        match self {
            Motion::Full => crate::tk!("Full"),
            Motion::Reduced => crate::tk!("Reduced"),
            Motion::Off => crate::tk!("Off"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum OverwritePolicy {
    Ask,
    Overwrite,
    Skip,
    Rename,
}

impl OverwritePolicy {
    pub fn label(&self) -> &'static str {
        match self {
            OverwritePolicy::Ask => crate::tk!("Ask"),
            OverwritePolicy::Overwrite => crate::tk!("Overwrite all"),
            OverwritePolicy::Skip => crate::tk!("Skip existing"),
            OverwritePolicy::Rename => crate::tk!("Rename automatically"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum SubfolderMode {
    None,
    ArchiveName,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Columns {
    pub compressed: bool,
    pub original: bool,
    pub kind: bool,
    pub modified: bool,
    pub method: bool,
    pub encryption: bool,
    pub crc: bool,
    pub attributes: bool,
    pub comment: bool,
    pub folder_path: bool,
    /// User-resized column widths, keyed by column label.
    pub widths: std::collections::BTreeMap<String, f32>,
}

impl Default for Columns {
    fn default() -> Self {
        Self {
            compressed: true,
            original: true,
            kind: true,
            modified: true,
            method: false,
            encryption: false,
            crc: false,
            attributes: false,
            comment: false,
            folder_path: false,
            widths: Default::default(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // ---- appearance ----
    pub theme_mode: ThemeMode,
    pub accent: Accent,
    pub font_scale: f32,
    pub density: Density,
    pub use_system_font: bool,
    pub motion: Motion,

    // ---- view ----
    pub list_view: ListViewMode,
    /// Current icon edge length; Ctrl+wheel changes it continuously.
    pub icon_size: f32,
    pub show_grid: bool,
    pub full_row_select: bool,
    pub single_click_open: bool,
    pub show_dotdot: bool,
    pub show_tree: bool,
    pub show_status_bar: bool,
    pub show_toolbar: ToolbarSize,
    pub show_preview: bool,
    pub double_click: DoubleClick,
    pub show_thumbnails: bool,
    /// Old bottom-of-list comment strip (off by default); no longer shown,
    /// kept so older settings files still parse.
    pub show_comment: bool,
    /// Archive comment section at the bottom of the navigation pane.
    pub show_comment_pane: bool,
    pub show_folder_size: bool,
    pub show_start_screen: bool,
    pub auto_expand_tree: bool,
    pub show_full_path_in_title: bool,
    pub columns: Columns,
    pub sort_key: SortKey,
    pub sort_ascending: bool,
    pub folders_first: bool,
    pub window_size: [f32; 2],
    pub window_maximized: bool,

    // ---- behaviour ----
    pub exit_with_esc: bool,
    pub confirm_delete: bool,
    pub use_long_paths: bool,
    pub delete_to_recycle: bool,
    pub close_progress_after_done: bool,
    pub open_folder_after_extract: bool,
    pub remember_extract_settings: bool,
    pub auto_detect_codepage: bool,
    pub default_codepage: String,
    pub parallel_extract: bool,
    pub smart_single_root: bool,
    pub tgz_as_solid: bool,
    pub localize_filenames: bool,

    // ---- compression ----
    pub compression_level: u8,
    pub last_format: String,
    /// Last compression method picked (`Method::id`), applied when the
    /// format offers it.
    pub last_method: String,
    pub use_utf8_names: bool,
    pub force_zip64: bool,
    pub exclude_junk: bool,
    pub exclude_filter: String,
    pub test_after_compress: bool,
    pub delete_src_after_compress: bool,
    pub preallocate: bool,

    // ---- extraction ----
    pub last_extract_dir: String,
    pub last_overwrite: OverwritePolicy,
    pub last_subfolder: SubfolderMode,

    // ---- misc ----
    pub scan_before_extract: bool,
    pub ask_before_open_executable: bool,
    pub temp_dir: String,
    pub use_temp_dir: bool,
    pub recent: Vec<String>,
    pub recent_limit: usize,
    pub language: String,
    pub minimize_to_tray: bool,
    pub low_priority: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::System,
            accent: Accent::Blue,
            font_scale: 1.0,
            density: Density::Comfortable,
            use_system_font: true,
            motion: Motion::Full,

            list_view: ListViewMode::Details,
            icon_size: 16.0,
            show_grid: false,
            full_row_select: true,
            single_click_open: false,
            show_dotdot: true,
            show_tree: true,
            show_status_bar: true,
            show_toolbar: ToolbarSize::Large,
            show_preview: false,
            double_click: DoubleClick::Preview,
            show_thumbnails: true,
            show_comment: false,
            show_comment_pane: true,
            show_folder_size: true,
            show_start_screen: true,
            auto_expand_tree: true,
            show_full_path_in_title: false,
            columns: Columns::default(),
            sort_key: SortKey::Name,
            sort_ascending: true,
            folders_first: true,
            window_size: [1180.0, 760.0],
            window_maximized: false,

            exit_with_esc: true,
            confirm_delete: true,
            use_long_paths: true,
            delete_to_recycle: false,
            close_progress_after_done: false,
            open_folder_after_extract: false,
            remember_extract_settings: true,
            auto_detect_codepage: true,
            default_codepage: "auto".into(),
            parallel_extract: true,
            smart_single_root: true,
            tgz_as_solid: true,
            localize_filenames: true,

            compression_level: 5,
            last_format: "zip".into(),
            last_method: String::new(),
            use_utf8_names: true,
            force_zip64: false,
            exclude_junk: true,
            exclude_filter: "Thumbs.db;.DS_Store;desktop.ini".into(),
            test_after_compress: false,
            delete_src_after_compress: false,
            preallocate: true,

            last_extract_dir: String::new(),
            last_overwrite: OverwritePolicy::Ask,
            last_subfolder: SubfolderMode::None,

            scan_before_extract: false,
            ask_before_open_executable: true,
            temp_dir: String::new(),
            use_temp_dir: false,
            recent: Vec::new(),
            recent_limit: 12,
            language: "English".into(),
            minimize_to_tray: false,
            low_priority: false,
        }
    }
}

impl Settings {
    pub fn sort_spec(&self) -> SortSpec {
        SortSpec {
            key: self.sort_key,
            ascending: self.sort_ascending,
            folders_first: self.folders_first,
        }
    }

    pub fn push_recent(&mut self, path: &Path) {
        let s = path.to_string_lossy().to_string();
        self.recent.retain(|r| !r.eq_ignore_ascii_case(&s));
        self.recent.insert(0, s);
        self.recent.truncate(self.recent_limit.max(1));
    }

    pub fn clear_recent(&mut self) {
        self.recent.clear();
    }

    // ---- location ----

    /// Directory holding config. Portable mode uses the executable folder.
    pub fn config_dir() -> PathBuf {
        if let Some(portable) = portable_dir() {
            return portable;
        }
        #[cfg(windows)]
        let base = std::env::var_os("APPDATA").map(PathBuf::from);
        // XDG: a relative XDG_CONFIG_HOME is to be ignored.
        #[cfg(not(windows))]
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
        let base = base.unwrap_or_else(|| PathBuf::from("."));
        base.join("SuperZip")
    }

    pub fn config_path() -> PathBuf {
        Self::config_dir().join("settings.json")
    }

    pub fn load() -> Settings {
        let path = Self::config_path();
        let mut s = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str::<Settings>(&text).unwrap_or_default(),
            Err(_) => {
                // First run: follow the Windows display language when a
                // translation for it is bundled.
                let mut s = Settings::default();
                s.language = crate::i18n::system_language();
                s
            }
        };
        s.sync_icon_size();
        s
    }

    /// Keep `icon_size` consistent with `list_view` (older files lack it).
    pub fn sync_icon_size(&mut self) {
        self.icon_size = self.icon_size.clamp(ICON_SIZE_MIN, ICON_SIZE_MAX);
        if ListViewMode::from_size(self.icon_size) != self.list_view {
            self.icon_size = self.list_view.canonical_size();
        }
    }

    /// Switch view, snapping the icon size to the view's canonical size.
    pub fn set_view(&mut self, view: ListViewMode) {
        self.list_view = view;
        self.icon_size = view.canonical_size();
    }

    pub fn save(&self) {
        let dir = Self::config_dir();
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let tmp = dir.join("settings.json.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, Self::config_path());
            }
        }
    }

    /// Effective temp directory.
    pub fn temp_path(&self) -> PathBuf {
        if self.use_temp_dir && !self.temp_dir.is_empty() {
            PathBuf::from(&self.temp_dir)
        } else {
            std::env::temp_dir().join("SuperZip")
        }
    }

    pub fn excluded_patterns(&self) -> Vec<String> {
        if !self.exclude_junk {
            return Vec::new();
        }
        self.exclude_filter
            .split(';')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect()
    }
}

/// Portable mode: a `superzip.ini` sitting next to the executable.
fn portable_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    if dir.join("superzip.ini").exists() || dir.join("portable.ini").exists() {
        Some(dir.to_path_buf())
    } else {
        None
    }
}

/// Parse a human readable size such as "100MB", "4.7GB", "1440k".
pub fn parse_size(text: &str) -> Option<u64> {
    let t = text.trim().to_ascii_lowercase().replace(' ', "");
    if t.is_empty() {
        return None;
    }
    let (num, mult) = if let Some(v) = t.strip_suffix("tb") {
        (v, 1024u64.pow(4))
    } else if let Some(v) = t.strip_suffix("gb") {
        (v, 1024u64.pow(3))
    } else if let Some(v) = t.strip_suffix("mb") {
        (v, 1024 * 1024)
    } else if let Some(v) = t.strip_suffix("kb") {
        (v, 1024)
    } else if let Some(v) = t.strip_suffix('k') {
        (v, 1024)
    } else if let Some(v) = t.strip_suffix('m') {
        (v, 1024 * 1024)
    } else if let Some(v) = t.strip_suffix('g') {
        (v, 1024 * 1024 * 1024)
    } else if let Some(v) = t.strip_suffix('b') {
        (v, 1)
    } else {
        (t.as_str(), 1)
    };
    let n: f64 = num.parse().ok()?;
    if n <= 0.0 {
        return None;
    }
    Some((n * mult as f64) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_parsing() {
        assert_eq!(parse_size("100MB"), Some(100 * 1024 * 1024));
        assert_eq!(parse_size("1440k"), Some(1440 * 1024));
        assert_eq!(parse_size("4096"), Some(4096));
        assert_eq!(parse_size("nope"), None);
    }

    #[test]
    fn settings_roundtrip() {
        let mut s = Settings::default();
        s.accent = Accent::Emerald;
        s.push_recent(Path::new("C:/x/y.zip"));
        s.push_recent(Path::new("C:/x/y.zip"));
        assert_eq!(s.recent.len(), 1);
        let text = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back.accent, Accent::Emerald);
    }

    #[test]
    fn legacy_view_modes_migrate() {
        let mut v = serde_json::to_value(Settings { accent: Accent::Emerald, ..Settings::default() }).unwrap();
        v["list_view"] = serde_json::json!("List");
        v["columns"].as_object_mut().unwrap().remove("widths");
        let back: Settings = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(back.list_view, ListViewMode::Details);
        assert_eq!(back.accent, Accent::Emerald);
        v["list_view"] = serde_json::json!("Icons");
        let back: Settings = serde_json::from_value(v).unwrap();
        assert_eq!(back.list_view, ListViewMode::MediumIcons);
    }

    #[test]
    fn view_size_mapping() {
        for m in ListViewMode::ALL {
            assert_eq!(ListViewMode::from_size(m.canonical_size()), m);
        }
    }
}
