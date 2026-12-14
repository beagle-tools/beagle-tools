//! Keys → [`Action`], and the `?` sheet (`crew/docs/tui.md`, "Keys").
//!
//! The standard keymap (`beagle_tui::keymap`, `docs/CODING_STANDARDS.md`
//! "Terminal UIs") comes first. Crew's own keys (`t R s F ! u v`) arrive
//! with the actions; `Enter` arrives with the lead detail.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// What a key asks for; [`super::app::App::apply`] decides what it means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// ctrl-c.
    ForceQuit,
    Quit,
    Up,
    Down,
    Top,
    Bottom,
    PageDown,
    PageUp,
    /// r: build the view now.
    Reload,
    ToggleHelp,
    None,
}

/// The `?` sheet, drawn by `chrome::draw_help`.
pub(crate) const HELP: &[(&str, &str)] = &[
    (
        "j/k ↑/↓",
        "move · g/G top/bottom · ctrl-d/ctrl-u half a page",
    ),
    ("r", "refresh now (the screen also refreshes every 2 s)"),
    ("?", "this help (any key closes)"),
    ("q / Q", "quit (ctrl-c too)"),
];

/// Maps one key press.
pub(crate) fn map_key(key: KeyEvent) -> Action {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return match key.code {
            KeyCode::Char('c') => Action::ForceQuit,
            KeyCode::Char('d') => Action::PageDown,
            KeyCode::Char('u') => Action::PageUp,
            _ => Action::None,
        };
    }
    match key.code {
        KeyCode::Char('q' | 'Q') => Action::Quit,
        KeyCode::Char('j') | KeyCode::Down => Action::Down,
        KeyCode::Char('k') | KeyCode::Up => Action::Up,
        KeyCode::Char('g') | KeyCode::Home => Action::Top,
        KeyCode::Char('G') | KeyCode::End => Action::Bottom,
        KeyCode::Char('r') => Action::Reload,
        KeyCode::Char('?') => Action::ToggleHelp,
        _ => Action::None,
    }
}
