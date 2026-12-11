//! The TUI's state and what each [`Action`] does to it. Pure: anything
//! that touches the world (spawning `beagle sandbox stop`, the clipboard,
//! the scout pager) comes back as an [`Effect`] for `tui::run` to carry out,
//! so the tests drive every key without a terminal or a process.

use std::path::PathBuf;

use beagle_tui::chrome::Tone;
use time::OffsetDateTime;

use super::data::{self, Detail, Row};
use super::keys::Action;
use super::traffic::Feed;
use crate::net::podman::run_dir;

/// How many `runner.log` lines the detail keeps.
const LOG_LINES: usize = 200;

/// The detail's tabs, in `Tab` order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Overview,
    Traffic,
}

/// A `beagle sandbox …` command to run in the background, and what to say
/// about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Job {
    pub id: String,
    /// `stop`, `resume`, `block api.github.com`, for the footer.
    pub what: String,
    /// The arguments after `beagle`.
    pub args: Vec<String>,
}

/// What a key asks `tui::run` to do outside the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Effect {
    None,
    Quit,
    /// Re-read the run folders now.
    Reload,
    /// Spawn `beagle <args>` detached and report how it ended.
    Spawn(Job),
    /// Page `beagle scout show <project>`, then the task's file when the
    /// run reports into a lead's task.
    Scout(String, Option<String>),
    Copy {
        text: String,
        what: &'static str,
    },
}

/// The y/n pane in front of a stop, resume, block or allow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Confirm {
    pub title: String,
    pub body: Vec<String>,
    pub job: Job,
}

/// The run whose detail is open.
#[derive(Debug, Clone)]
pub(crate) struct Open {
    pub id: String,
    pub tab: Tab,
    pub detail: Detail,
    pub feed: Feed,
    /// The traffic row under the cursor.
    pub cursor: usize,
    /// The cursor rides the newest traffic row (`G`; moving up stops it).
    pub follow: bool,
    /// The overview's checkpoint scroll.
    pub scroll: u16,
}

/// Everything on screen.
pub(crate) struct App {
    pub home: PathBuf,
    pub rows: Vec<Row>,
    pub sel: usize,
    pub open: Option<Open>,
    pub confirm: Option<Confirm>,
    pub show_help: bool,
    pub status: Option<(String, Tone)>,
    /// Rows `ctrl-d` / `ctrl-u` move.
    pub half_page: usize,
    clock: fn() -> OffsetDateTime,
    alive: fn(u32) -> bool,
}

impl App {
    /// The app over `home`'s run folders, with the given clock and pid check.
    pub(crate) fn new(
        home: PathBuf,
        clock: fn() -> OffsetDateTime,
        alive: fn(u32) -> bool,
    ) -> Self {
        let mut app = Self {
            home,
            rows: Vec::new(),
            sel: 0,
            open: None,
            confirm: None,
            show_help: false,
            status: None,
            half_page: 5,
            clock,
            alive,
        };
        app.refresh();
        app
    }

    /// Re-reads the list and, when open, the detail (the traffic feed is
    /// polled separately, more often).
    pub(crate) fn refresh(&mut self) {
        let selected = self.selected().map(|r| r.id.clone());
        self.rows = data::rows(&self.home, (self.clock)(), &self.alive);
        if let Some(id) = selected {
            if let Some(i) = self.rows.iter().position(|r| r.id == id) {
                self.sel = i;
            }
        }
        self.sel = self.sel.min(self.rows.len().saturating_sub(1));
        if let Some(open) = &mut self.open {
            open.detail = data::detail(&self.home, &open.id, LOG_LINES);
        }
    }

    /// Reads new traffic; `true` when there is something new to draw.
    pub(crate) fn poll_traffic(&mut self) -> bool {
        let Some(open) = &mut self.open else {
            return false;
        };
        let changed = open.feed.poll();
        if changed && open.follow {
            open.cursor = open.feed.lines.len().saturating_sub(1);
        }
        changed
    }

    /// Now, by the app's clock.
    pub(crate) fn now(&self) -> OffsetDateTime {
        (self.clock)()
    }

    pub(crate) fn selected(&self) -> Option<&Row> {
        self.rows.get(self.sel)
    }

    pub(crate) fn set_status(&mut self, message: impl Into<String>, tone: Tone) {
        self.status = Some((message.into(), tone));
    }

    /// One key's action. Help and the confirm pane are handled before this.
    pub(crate) fn apply(&mut self, action: Action) -> Effect {
        if !matches!(action, Action::None) {
            self.status = None;
        }
        match action {
            Action::ForceQuit | Action::Quit => return Effect::Quit,
            Action::ToggleHelp => self.show_help = true,
            Action::Reload => return Effect::Reload,
            Action::Back => self.open = None,
            Action::Open => self.open_detail(Tab::Overview),
            Action::Traffic => self.open_detail(Tab::Traffic),
            Action::NextTab | Action::PrevTab => {
                if let Some(open) = &mut self.open {
                    open.tab = match open.tab {
                        Tab::Overview => Tab::Traffic,
                        Tab::Traffic => Tab::Overview,
                    };
                }
            }
            Action::Up => self.step(-1),
            Action::Down => self.step(1),
            Action::PageUp => self.step(-signed(self.half_page)),
            Action::PageDown => self.step(signed(self.half_page)),
            Action::Top => self.step(isize::MIN / 2),
            Action::Bottom => self.step(isize::MAX / 2),
            Action::Stop => self.ask_stop(),
            Action::Resume => self.ask_resume(),
            Action::Deny => self.ask_net("block"),
            Action::Allow => self.ask_net("allow"),
            Action::Scout => {
                if let Some(row) = self.selected() {
                    let project = row
                        .state
                        .scout_project
                        .clone()
                        .unwrap_or_else(|| format!("sandbox-{}", row.id));
                    return Effect::Scout(project, row.state.scout_task.clone());
                }
            }
            Action::Copy => return self.copy_selection(),
            Action::CopyUrl => {
                if let Some(row) = self.selected() {
                    return Effect::Copy {
                        text: format!("beagle://sandbox/{}", row.id),
                        what: "the sandbox link",
                    };
                }
            }
            Action::CopyId => {
                if let Some(row) = self.selected() {
                    return Effect::Copy {
                        text: row.id.clone(),
                        what: "the id",
                    };
                }
            }
            Action::None => {}
        }
        Effect::None
    }

    /// Keys while the confirm pane is open: enter / y runs it, esc / n / q
    /// closes it, anything else is swallowed.
    pub(crate) fn confirm_key(&mut self, yes: Option<bool>) -> Effect {
        match yes {
            Some(true) => self
                .confirm
                .take()
                .map_or(Effect::None, |c| Effect::Spawn(c.job)),
            Some(false) => {
                self.confirm = None;
                Effect::None
            }
            None => Effect::None,
        }
    }

    fn open_detail(&mut self, tab: Tab) {
        if let Some(open) = &mut self.open {
            open.tab = tab;
            return;
        }
        let Some(id) = self.selected().map(|r| r.id.clone()) else {
            return;
        };
        let mut feed = Feed::new(&run_dir(&self.home, &id));
        feed.poll();
        self.open = Some(Open {
            detail: data::detail(&self.home, &id, LOG_LINES),
            cursor: feed.lines.len().saturating_sub(1),
            feed,
            id,
            tab,
            follow: true,
            scroll: 0,
        });
    }

    /// Moves whatever has the cursor by `by` rows.
    fn step(&mut self, by: isize) {
        match &mut self.open {
            None => self.sel = clamp_add(self.sel, by, self.rows.len()),
            Some(open) if open.tab == Tab::Traffic => {
                let len = open.feed.lines.len();
                open.cursor = clamp_add(open.cursor, by, len);
                open.follow = open.cursor + 1 >= len;
            }
            Some(open) => {
                let at = clamp_add(usize::from(open.scroll), by, usize::from(u16::MAX));
                open.scroll = u16::try_from(at).unwrap_or(u16::MAX);
            }
        }
    }

    fn copy_selection(&self) -> Effect {
        if let Some(open) = self.open.as_ref().filter(|o| o.tab == Tab::Traffic) {
            if let Some(line) = open.feed.lines.get(open.cursor) {
                return Effect::Copy {
                    text: line.text.trim_end().to_owned(),
                    what: "the traffic row",
                };
            }
        }
        self.selected().map_or(Effect::None, |row| Effect::Copy {
            text: row.id.clone(),
            what: "the id",
        })
    }
}

fn signed(n: usize) -> isize {
    isize::try_from(n).unwrap_or(isize::MAX)
}

/// `at + by`, kept within `0..len`.
fn clamp_add(at: usize, by: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    at.saturating_add_signed(by).min(len - 1)
}
