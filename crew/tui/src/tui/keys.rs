//! Keys → [`Action`], and the `?` sheet (`crew/docs/tui.md`, "Keys").
//!
//! The standard keymap (`beagle_tui::keymap`, `docs/CODING_STANDARDS.md`
//! "Terminal UIs") comes first: `o` shows the project in scout, as
//! `beagle sandbox` does, and `v` a worker's runner log. Crew's actions
//! (`t R s F ! u`) arrive with task 06.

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
    /// enter: a lead's detail.
    Open,
    /// esc / b.
    Back,
    NextTab,
    PrevTab,
    /// 1–4: that tab.
    Tab(u8),
    /// o: the project in scout (`beagle scout show`, in a pager).
    Scout,
    /// v: the selected worker's runner log (`beagle sandbox logs`).
    RunLog,
    /// y: the line or selection.
    Copy,
    /// Y: the URL (a worker's PR).
    CopyUrl,
    /// i: the id (project, session or run).
    CopyId,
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
    ("enter", "open a lead: overview, log, session, workers"),
    ("esc / b", "back to the list"),
    ("tab ] [ 1-4", "the lead's tabs"),
    ("o", "the project in scout (beagle scout show, in a pager)"),
    ("v", "workers: the run's runner log (beagle sandbox logs)"),
    ("y / Y / i", "copy the line / the URL (a PR) / the id"),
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
        KeyCode::Esc | KeyCode::Char('b') => Action::Back,
        KeyCode::Enter => Action::Open,
        KeyCode::Tab | KeyCode::Char(']') => Action::NextTab,
        KeyCode::BackTab | KeyCode::Char('[') => Action::PrevTab,
        KeyCode::Char(c @ '1'..='4') => Action::Tab(c as u8 - b'0'),
        KeyCode::Char('o') => Action::Scout,
        KeyCode::Char('v') => Action::RunLog,
        KeyCode::Char('y') => Action::Copy,
        KeyCode::Char('Y') => Action::CopyUrl,
        KeyCode::Char('i') => Action::CopyId,
        KeyCode::Char('j') | KeyCode::Down => Action::Down,
        KeyCode::Char('k') | KeyCode::Up => Action::Up,
        KeyCode::Char('g') | KeyCode::Home => Action::Top,
        KeyCode::Char('G') | KeyCode::End => Action::Bottom,
        KeyCode::Char('r') => Action::Reload,
        KeyCode::Char('?') => Action::ToggleHelp,
        _ => Action::None,
    }
}
