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
            ThemeMode::System => "Follow Windows",
            ThemeMode::Light => "Light",
            ThemeMode::Dark => "Dark",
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
            Accent::Blue => "Blue",
            Accent::Indigo => "Indigo",
            Accent::Violet => "Violet",
            Accent::Emerald => "Emerald",
            Accent::Amber => "Amber",
            Accent::Rose => "Rose",
            Accent::Cyan => "Cyan",
            Accent::Graphite => "Graphite",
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

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ListViewMode {
    Details,
    List,
    Icons,
    LargeIcons,
}

impl ListViewMode {
    pub fn label(&self) -> &'static str {
        match self {
            ListViewMode::Details => "Details",
            ListViewMode::List => "List",
            ListViewMode::Icons => "Icons",
            ListViewMode::LargeIcons => "Large icons",
        }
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
            ToolbarSize::Large => "Large",
            ToolbarSize::Small => "Small",
            ToolbarSize::Hidden => "Hidden",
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
            Density::Comfortable => "Comfortable",
            Density::Compact => "Compact",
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
            OverwritePolicy::Ask => "Ask",
            OverwritePolicy::Overwrite => "Overwrite all",
            OverwritePolicy::Skip => "Skip existing",
            OverwritePolicy::Rename => "Rename automatically",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum SubfolderMode {
    None,
    ArchiveName,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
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

    // ---- view ----
    pub list_view: ListViewMode,
    pub show_grid: bool,
    pub full_row_select: bool,
    pub single_click_open: bool,
    pub show_dotdot: bool,
    pub show_tree: bool,
    pub show_status_bar: bool,
    pub show_toolbar: ToolbarSize,
    pub show_preview: bool,
    pub show_comment: bool,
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

            list_view: ListViewMode::Details,
            show_grid: false,
            full_row_select: true,
            single_click_open: false,
            show_dotdot: true,
            show_tree: true,
            show_status_bar: true,
            show_toolbar: ToolbarSize::Large,
            show_preview: false,
            show_comment: false,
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
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("SuperZip")
    }

    pub fn config_path() -> PathBuf {
        Self::config_dir().join("settings.json")
    }

    pub fn load() -> Settings {
        let path = Self::config_path();
        match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str::<Settings>(&text).unwrap_or_default(),
            Err(_) => Settings::default(),
        }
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
}
