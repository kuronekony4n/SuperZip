//! Keyboard shortcuts.
//!
//! [`GLOBAL`] drives the window-wide key handling, and together with
//! [`LIST`] it is what Help › Keyboard Shortcuts shows, so the labels in the
//! UI and the keys that actually work come from one place.

use crate::tk;
use eframe::egui::{InputState, Key, Modifiers};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    OpenArchive,
    NewArchive,
    NewWindow,
    Extract,
    Test,
    Scan,
    Find,
    Refresh,
    CloseArchive,
    Settings,
    StartScreen,
    ToggleTree,
    Rename,
    Delete,
    AddFiles,
    About,
}

pub struct Shortcut {
    pub command: Command,
    pub mods: Modifiers,
    pub key: Key,
    pub keys: &'static str,
    pub what: &'static str,
}

const CTRL: Modifiers = Modifiers::COMMAND;
const CTRL_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);
const NONE: Modifiers = Modifiers::NONE;

const fn sc(command: Command, mods: Modifiers, key: Key, keys: &'static str, what: &'static str) -> Shortcut {
    Shortcut { command, mods, key, keys, what }
}

/// Window-wide shortcuts. egui ignores extra Shift when matching, so the
/// Ctrl+Shift combinations must come before their Ctrl-only siblings.
pub const GLOBAL: &[Shortcut] = &[
    sc(Command::NewWindow, CTRL_SHIFT, Key::N, "Ctrl+Shift+N", tk!("New window")),
    sc(Command::OpenArchive, CTRL, Key::O, "Ctrl+O", tk!("Open an archive")),
    sc(Command::NewArchive, CTRL, Key::N, "Ctrl+N", tk!("New archive")),
    sc(Command::Extract, CTRL, Key::E, "Ctrl+E", tk!("Extract files")),
    sc(Command::Test, CTRL, Key::T, "Ctrl+T", tk!("Test the archive")),
    sc(Command::Scan, CTRL, Key::I, "Ctrl+I", tk!("Antimalware scan")),
    sc(Command::Find, CTRL, Key::F, "Ctrl+F", tk!("Find files")),
    sc(Command::Refresh, CTRL, Key::R, "Ctrl+R", tk!("Refresh")),
    sc(Command::About, NONE, Key::F1, "F1", tk!("About SuperZip")),
    sc(Command::Rename, NONE, Key::F2, "F2", tk!("Rename the selected file")),
    sc(Command::CloseArchive, NONE, Key::F4, "F4", tk!("Close the archive")),
    sc(Command::Settings, NONE, Key::F5, "F5", tk!("Settings")),
    sc(Command::StartScreen, NONE, Key::F6, "F6", tk!("Start screen")),
    sc(Command::ToggleTree, NONE, Key::F7, "F7", tk!("Show or hide the navigation pane")),
    sc(Command::Delete, NONE, Key::Delete, "Del", tk!("Delete the selected files")),
    sc(Command::AddFiles, NONE, Key::Insert, "Ins", tk!("Add files to the archive")),
];

/// File-list keys (handled by the list itself), for the help dialog.
pub const LIST: &[(&str, &str)] = &[
    ("Enter", tk!("Open the selected item")),
    ("Ctrl+Enter", tk!("Open with the default app")),
    ("Space", tk!("Show or hide the preview pane")),
    ("Alt+P", tk!("Show or hide the preview pane")),
    ("Ctrl+A", tk!("Select all")),
    ("Arrows, Home, End, PgUp, PgDn", tk!("Move; add Shift to select")),
    (tk!("Type a name"), tk!("Jump to the matching item")),
    ("Backspace / Alt+Up", tk!("Up one folder")),
    ("Alt+Left / Alt+Right", tk!("Back / forward (mouse side buttons too)")),
    ("Ctrl+L / Alt+D", tk!("Type a path")),
    ("Ctrl+Shift+1 / 2 / 3 / 4", tk!("Extra large / large / medium / small icons")),
    ("Ctrl+Shift+6", tk!("Details")),
    (tk!("Ctrl+mouse wheel"), tk!("Make icons bigger or smaller")),
    ("Esc", tk!("Close a dialog (or the window, if enabled in Settings)")),
];

/// The shortcut pressed this frame, if any (consumed from the input).
pub fn take(input: &mut InputState) -> Option<Command> {
    GLOBAL.iter().find(|s| input.consume_key(s.mods, s.key)).map(|s| s.command)
}

/// Keys label for a command, as shown in menus.
pub fn keys_for(command: Command) -> &'static str {
    GLOBAL.iter().find(|s| s.command == command).map(|s| s.keys).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{self, Event};

    /// Run one frame with `key` pressed (modifiers as Windows reports them:
    /// Ctrl sets both `ctrl` and `command`) and return what `take` matched.
    fn press(key: Key, pattern: Modifiers) -> Option<Command> {
        let mut mods = pattern;
        if mods.command {
            mods.ctrl = true;
        }
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput { modifiers: mods, ..Default::default() };
        raw.events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: mods });
        let mut got = None;
        let _ = ctx.run(raw, |ctx| got = ctx.input_mut(take));
        got
    }

    #[test]
    fn every_shortcut_maps_to_its_command() {
        for s in GLOBAL {
            assert_eq!(press(s.key, s.mods), Some(s.command), "{} should run {:?}", s.keys, s.command);
        }
        // The Shift variant must not fall through to the plain one, and
        // plain function keys must not fire with Ctrl held.
        assert_eq!(press(Key::N, CTRL_SHIFT), Some(Command::NewWindow));
        assert_eq!(press(Key::N, CTRL), Some(Command::NewArchive));
        assert_eq!(press(Key::F5, CTRL), None);
        assert_eq!(press(Key::O, NONE), None, "plain letters are for type-ahead");
    }

    #[test]
    fn each_key_combination_is_used_once() {
        for (i, a) in GLOBAL.iter().enumerate() {
            for b in &GLOBAL[i + 1..] {
                assert!(!(a.key == b.key && a.mods == b.mods), "{} is bound twice", a.keys);
            }
        }
    }

    #[test]
    fn shift_variants_come_first() {
        // A Ctrl+X entry before Ctrl+Shift+X would swallow the Shift variant.
        for (i, a) in GLOBAL.iter().enumerate() {
            for b in &GLOBAL[i + 1..] {
                if a.key == b.key && !a.mods.shift && b.mods.shift {
                    panic!("{} must come before {}", b.keys, a.keys);
                }
            }
        }
    }
}
