//! The Audit tab (`crew/docs/tui.md`, "Audit"): every crew action, newest
//! first, filtered by time window, project and text. Pure, like `app.rs`;
//! the lines come from a loader thread in `mod.rs` (`audit::query`, the
//! rotated files too) while the tab is open.

use crossterm::event::{KeyCode, KeyEvent};

use super::app::{App, Effect};
use super::keys::Action;
use super::open::scout_show;
use crate::audit::Line;

/// The time window (`f` cycles it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Window {
    Hour,
    #[default]
    Day,
    Week,
    All,
}

impl Window {
    /// Its length in seconds; `None` for all of it.
    pub(crate) fn secs(self) -> Option<i64> {
        match self {
            Window::Hour => Some(3600),
            Window::Day => Some(86_400),
            Window::Week => Some(7 * 86_400),
            Window::All => None,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Window::Hour => "1h",
            Window::Day => "24h",
            Window::Week => "7d",
            Window::All => "all",
        }
    }

    fn next(self) -> Window {
        match self {
            Window::Hour => Window::Day,
            Window::Day => Window::Week,
            Window::Week => Window::All,
            Window::All => Window::Hour,
        }
    }
}

/// The Audit tab's state.
#[derive(Debug, Default)]
pub(crate) struct AuditTab {
    pub(crate) window: Window,
    /// Only this project's lines (`p`).
    pub(crate) project: Option<String>,
    /// `/`'s text, matched in any field, any case.
    pub(crate) query: String,
    /// `/` is being typed.
    pub(crate) typing: bool,
    /// The selected line of [`App::audit_lines`].
    pub(crate) sel: usize,
    /// `Enter`: the selected record in full.
    pub(crate) detail: bool,
    /// The newest load for `window`, newest first.
    pub(crate) lines: Option<Result<Vec<Line>, String>>,
}

/// One line as the table shows it, and as `/` and `y` see it.
pub(crate) fn line_text(l: &Line) -> String {
    let detail = if l.detail.is_null() {
        String::new()
    } else {
        l.detail.to_string()
    };
    let project = if l.project.is_empty() {
        "—"
    } else {
        &l.project
    };
    format!(
        "{} {} {} {} {project} {detail}",
        l.time,
        l.actor.label(),
        l.action,
        l.result
    )
}

impl App {
    /// The loaded lines that pass the project and text filters.
    pub(crate) fn audit_lines(&self) -> Vec<&Line> {
        let tab = &self.audit;
        let Some(Ok(lines)) = &tab.lines else {
            return Vec::new();
        };
        let query = tab.query.to_lowercase();
        lines
            .iter()
            .filter(|l| tab.project.as_deref().is_none_or(|p| l.project == p))
            .filter(|l| query.is_empty() || line_text(l).to_lowercase().contains(&query))
            .collect()
    }

    /// The selected line.
    pub(crate) fn audit_line(&self) -> Option<&Line> {
        self.audit_lines().get(self.audit.sel).copied()
    }

    /// One key on the Audit tab.
    pub(crate) fn apply_audit(&mut self, action: Action) -> Effect {
        let last = self.audit_lines().len().saturating_sub(1);
        let page = self.half_page.max(1);
        let tab = &mut self.audit;
        match action {
            Action::Up => tab.sel = tab.sel.saturating_sub(1),
            Action::Down => tab.sel = (tab.sel + 1).min(last),
            Action::Top => tab.sel = 0,
            Action::Bottom => tab.sel = last,
            Action::PageDown => tab.sel = (tab.sel + page).min(last),
            Action::PageUp => tab.sel = tab.sel.saturating_sub(page),
            Action::Open => tab.detail = !tab.detail,
            Action::Back if tab.detail => tab.detail = false,
            Action::Back => self.on_audit = false,
            Action::Search => {
                tab.typing = true;
                tab.sel = 0;
            }
            Action::Since => {
                tab.window = tab.window.next();
                tab.lines = None;
                tab.sel = 0;
            }
            Action::ProjectOnly => {
                if tab.project.take().is_none() {
                    let project = self.audit_line().map(|l| l.project.clone());
                    match project.filter(|p| !p.is_empty()) {
                        Some(p) => self.audit.project = Some(p),
                        None => return self.note("this line is crew-wide: pick a project's line"),
                    }
                }
                self.audit.sel = 0;
            }
            Action::Scout => {
                if let Some(p) = self
                    .audit_line()
                    .map(|l| l.project.clone())
                    .filter(|p| !p.is_empty())
                {
                    return Effect::Pager(scout_show(&p));
                }
                return self.note("this line is crew-wide: no scout project");
            }
            Action::Copy => {
                return self
                    .audit_line()
                    .map_or(Effect::None, |l| Effect::Copy(line_text(l)));
            }
            Action::CopyId => {
                let id = self.audit_line().and_then(|l| {
                    l.session
                        .clone()
                        .or_else(|| (!l.project.is_empty()).then(|| l.project.clone()))
                });
                return id.map_or(Effect::None, Effect::Copy);
            }
            _ => {}
        }
        Effect::None
    }

    /// A key while `/` is typed: text, backspace, enter or esc to finish
    /// (esc also clears it).
    pub(crate) fn type_query(&mut self, key: KeyEvent) {
        let tab = &mut self.audit;
        match key.code {
            KeyCode::Char(c) => tab.query.push(c),
            KeyCode::Backspace => {
                tab.query.pop();
            }
            KeyCode::Enter => tab.typing = false,
            KeyCode::Esc => {
                tab.typing = false;
                tab.query.clear();
            }
            _ => {}
        }
        tab.sel = 0;
    }
}
