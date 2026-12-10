//! Keys → [`Action`], and the `?` sheet.
//!
//! The standard keymap (`beagle_tui::keymap`, `docs/CODING_STANDARDS.md`
//! "Terminal UIs") wins where the sandbox's own keys would clash: `r` is
//! reload, so resume is `R` (as in agenttop, behind a confirm), and `b` is
//! back, so blocking a host is `d` (deny), the pair of `a` (allow).

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// What a key asks for; `app::App::apply` decides what it means where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// ctrl-c.
    ForceQuit,
    Quit,
    Back,
    Up,
    Down,
    Top,
    Bottom,
    PageDown,
    PageUp,
    /// enter: the run's detail.
    Open,
    NextTab,
    PrevTab,
    /// n: the detail's traffic tab.
    Traffic,
    /// s: stop the run (asks first).
    Stop,
    /// R: resume the run (asks first).
    Resume,
    /// d: block the traffic row's host (asks first).
    Deny,
    /// a: allow it (asks first).
    Allow,
    /// o: the run's scout project, `beagle scout show sandbox-<id>`.
    Scout,
    Reload,
    /// y: the selection (the traffic row, else the id).
    Copy,
    /// Y: the run's `beagle://sandbox/<id>` link.
    CopyUrl,
    /// i: the id.
    CopyId,
    ToggleHelp,
    None,
}

/// The `?` sheet, drawn by `chrome::draw_help`.
pub(crate) const HELP: &[(&str, &str)] = &[
    (
        "j/k ↑/↓",
        "move · g/G top/bottom · ctrl-d/ctrl-u half a page",
    ),
    ("enter", "open the run: status, checkpoint, PR stack, log"),
    ("esc / b", "back to the list"),
    ("tab ] [", "cycle the run's tabs: overview, traffic"),
    ("n", "the run's live traffic (allowed and denied)"),
    (
        "d / a",
        "traffic: block / allow the row's host (asks first)",
    ),
    ("s", "stop the run: checkpoint, push, teardown (asks first)"),
    ("R", "resume a stopped run as its next attempt (asks first)"),
    ("o", "the run's scout project (beagle scout show)"),
    ("r", "reload now (the list also refreshes every 2 s)"),
    (
        "y / Y / i",
        "copy the selection / the sandbox link / the id",
    ),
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
        KeyCode::Char('j') | KeyCode::Down => Action::Down,
        KeyCode::Char('k') | KeyCode::Up => Action::Up,
        KeyCode::Char('g') | KeyCode::Home => Action::Top,
        KeyCode::Char('G') | KeyCode::End => Action::Bottom,
        KeyCode::Enter => Action::Open,
        KeyCode::Tab | KeyCode::Char(']') => Action::NextTab,
        KeyCode::BackTab | KeyCode::Char('[') => Action::PrevTab,
        KeyCode::Char('n') => Action::Traffic,
        KeyCode::Char('s') => Action::Stop,
        KeyCode::Char('R') => Action::Resume,
        KeyCode::Char('d') => Action::Deny,
        KeyCode::Char('a') => Action::Allow,
        KeyCode::Char('o') => Action::Scout,
        KeyCode::Char('r') => Action::Reload,
        KeyCode::Char('y') => Action::Copy,
        KeyCode::Char('Y') => Action::CopyUrl,
        KeyCode::Char('i') => Action::CopyId,
        KeyCode::Char('?') => Action::ToggleHelp,
        _ => Action::None,
    }
}
