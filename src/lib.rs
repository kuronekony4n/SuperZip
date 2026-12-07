//! SuperZip — a fast all-in-one archive manager.
//!
//! The crate is split into a headless engine (`engine`), the persisted
//! configuration (`settings`) and the egui front-end (`app`). The CLI binary
//! uses only the first two.

pub mod amsi;
pub mod app;
pub mod audio;
pub mod cli_actions;
pub mod dragout;
pub mod engine;
pub mod error;
pub mod format;
pub mod i18n;
pub mod icon_art;
#[cfg(windows)]
pub mod installer;
pub mod jobs;
pub mod markdown;
pub mod model;
pub mod passman;
pub mod platform;
pub mod preview;
pub mod settings;
pub mod shellicon;
pub mod shortcuts;
pub mod theme;
pub mod ui;

pub use error::{Result, SzError};

/// Application identity.
pub const APP_NAME: &str = "SuperZip";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const APP_AUTHOR: &str = "kuronekony4n";
pub const APP_AUTHOR_URL: &str = "https://github.com/kuronekony4n";
/// Source code and issue tracker.
pub const APP_REPO_URL: &str = env!("CARGO_PKG_REPOSITORY");
/// Where to support the project.
pub const APP_DONATE_URL: &str = "https://ko-fi.com/0willy";

/// A short build description used by the About box.
pub fn build_info() -> String {
    format!(
        "{} {} ({} build)",
        APP_NAME,
        APP_VERSION,
        if cfg!(debug_assertions) { "debug" } else { "release" }
    )
}
