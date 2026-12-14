//! Keys → [`Action`], and the `?` sheet (`crew/docs/tui.md`, "Keys").
//!
//! The standard keymap (`beagle_tui::keymap`, `docs/CODING_STANDARDS.md`
//! "Terminal UIs") comes first: `o` shows the project in scout, as
//! `beagle sandbox` does, and `v` a worker's runner log. Crew's actions
//! are `t R s F ! u`: no GitHub-write capital (`A M P D X`) is bound.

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
    /// t: jump to the seat's Rex window.
    Jump,
    /// R: start or resume (asks first).
    Start,
    /// s: stop the seat, or the selected run (asks first).
    Stop,
    /// F: stop and start a new session (asks first).
    Fresh,
    /// !: stop everything (asks first).
    StopAll,
    /// u: clear STOP (asks first).
    Unstop,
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
    ("t", "jump to the lead's (or manager's) window in Rex"),
    ("R", "start the lead, or resume it (asks first)"),
    (
        "s",
        "stop the lead with a handoff; on Workers, stop the run (asks first)",
    ),
    ("F", "fresh: stop it and start a new session (asks first)"),
    ("!", "stop everything and latch STOP (asks first)"),
    ("u", "clear STOP (asks first)"),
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
        KeyCode::Char('t') => Action::Jump,
        KeyCode::Char('R') => Action::Start,
        KeyCode::Char('s') => Action::Stop,
        KeyCode::Char('F') => Action::Fresh,
        KeyCode::Char('!') => Action::StopAll,
        KeyCode::Char('u') => Action::Unstop,
        KeyCode::Char('r') => Action::Reload,
        KeyCode::Char('?') => Action::ToggleHelp,
        _ => Action::None,
    }
}
