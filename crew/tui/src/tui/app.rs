//! The TUI's state and what each key does to it. Pure: anything that
//! touches the world (quitting, asking the refresh thread for a build)
//! comes back as an [`Effect`] for the shell in `mod.rs` to carry out.

use beagle_tui::chrome::Tone;

use super::act::Job;
use super::audit_tab::AuditTab;
use super::confirm::Confirm;
use super::keys::Action;
use super::open::{scout_show, Open};
use super::CrewView;

/// A row of the main list: waiting on you, then the leads, then the
/// manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Item {
    /// `status.waiting_on_you[i]`.
    Waiting(usize),
    /// `status.projects[i]`.
    Lead(usize),
    /// The manager.
    Manager,
}

/// What a row is about, to keep the cursor on it across refreshes.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Key {
    Waiting(String, String),
    Lead(String),
    Manager,
}

/// What the shell does after a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Effect {
    None,
    Quit,
    /// Ask the refresh thread for a build now.
    Reload,
    /// Run `beagle <args>` in a pager, the TUI suspended.
    Pager(Vec<String>),
    /// Put this on the clipboard.
    Copy(String),
    /// Run this action on the job thread.
    Run(Job),
}

/// Everything the screen shows and where the cursor is.
#[derive(Debug, Default)]
pub(crate) struct App {
    /// The newest build; `None` until the first one lands.
    pub(crate) view: Option<CrewView>,
    /// The selected row of [`App::items`].
    pub(crate) sel: usize,
    pub(crate) show_help: bool,
    /// The footer's message, until the next key.
    pub(crate) status: Option<(String, Tone)>,
    /// ctrl-d / ctrl-u step, set from the terminal's height.
    pub(crate) half_page: usize,
    /// The lead detail, when one is open.
    pub(crate) open: Option<Open>,
    /// The Session tab's newest capture of the lead's pane.
    pub(crate) session: Option<Result<String, String>>,
    /// The question over the screen, when an action asks first.
    pub(crate) confirm: Option<Confirm>,
    /// The action running on the job thread (its label).
    pub(crate) busy: Option<String>,
    /// The Audit tab is showing (else the Crew tab).
    pub(crate) on_audit: bool,
    pub(crate) audit: AuditTab,
}

impl App {
    /// Every row, in screen order.
    pub(crate) fn items(&self) -> Vec<Item> {
        let Some(view) = &self.view else {
            return Vec::new();
        };
        let waiting = (0..view.status.waiting_on_you.len()).map(Item::Waiting);
        let leads = (0..view.status.projects.len()).map(Item::Lead);
        waiting
            .chain(leads)
            .chain(std::iter::once(Item::Manager))
            .collect()
    }

    /// The selected row.
    pub(crate) fn selected(&self) -> Option<Item> {
        self.items().get(self.sel).copied()
    }

    /// The project a row is about (`None` for the manager).
    pub(crate) fn project_of(&self, item: Item) -> Option<&str> {
        let s = &self.view.as_ref()?.status;
        match item {
            Item::Waiting(i) => s.waiting_on_you.get(i).map(|w| w.project.as_str()),
            Item::Lead(i) => s.projects.get(i).map(|p| p.project.as_str()),
            Item::Manager => None,
        }
    }

    /// Takes a build from the refresh thread, keeping the cursor on the
    /// same row. A failed build keeps the last view and says why.
    pub(crate) fn update(&mut self, built: Result<CrewView, String>) {
        match built {
            Ok(mut view) => {
                let key = self.selected().and_then(|i| self.key(i));
                // Oldest question first; one with no logged time last.
                view.status
                    .waiting_on_you
                    .sort_by_key(|w| std::cmp::Reverse(w.asked.as_ref().map(|a| a.age_secs)));
                self.view = Some(view);
                self.sel = key
                    .and_then(|k| {
                        self.items()
                            .iter()
                            .position(|&i| self.key(i) == Some(k.clone()))
                    })
                    .unwrap_or(self.sel)
                    .min(self.items().len().saturating_sub(1));
                if matches!(self.status, Some((_, Tone::Busy | Tone::Error))) {
                    self.status = None;
                }
            }
            Err(e) => self.status = Some((format!("refresh failed: {e}"), Tone::Error)),
        }
    }

    fn key(&self, item: Item) -> Option<Key> {
        let s = &self.view.as_ref()?.status;
        Some(match item {
            Item::Waiting(i) => {
                let w = s.waiting_on_you.get(i)?;
                Key::Waiting(w.project.clone(), w.task.id.clone())
            }
            Item::Lead(i) => Key::Lead(s.projects.get(i)?.project.clone()),
            Item::Manager => Key::Manager,
        })
    }

    /// Carries out one key.
    pub(crate) fn apply(&mut self, action: Action) -> Effect {
        if action != Action::None {
            self.status = None;
        }
        match action {
            Action::ForceQuit | Action::Quit => return Effect::Quit,
            Action::Jump
            | Action::Start
            | Action::Stop
            | Action::Fresh
            | Action::StopAll
            | Action::Unstop
                if self.on_audit =>
            {
                return self.note("switch to the Crew tab (Tab) to act on a lead");
            }
            Action::Jump
            | Action::Start
            | Action::Stop
            | Action::Fresh
            | Action::StopAll
            | Action::Unstop => return self.act(action),
            Action::Reload | Action::ToggleHelp => {}
            Action::NextTab | Action::PrevTab if self.open.is_none() => {
                self.on_audit = !self.on_audit;
                return Effect::None;
            }
            Action::Tab(n @ (1 | 2)) if self.open.is_none() => {
                self.on_audit = n == 2;
                return Effect::None;
            }
            _ if self.on_audit => return self.apply_audit(action),
            _ if self.open.is_some() => return self.apply_open(action),
            Action::Search => {
                self.on_audit = true;
                self.audit.typing = true;
                return self.note("/ filters the Audit tab");
            }
            _ => {}
        }
        let last = self.items().len().saturating_sub(1);
        let page = self.half_page.max(1);
        match action {
            Action::ForceQuit | Action::Quit => return Effect::Quit,
            Action::Up => self.sel = self.sel.saturating_sub(1),
            Action::Down => self.sel = (self.sel + 1).min(last),
            Action::Top => self.sel = 0,
            Action::Bottom => self.sel = last,
            Action::PageDown => self.sel = (self.sel + page).min(last),
            Action::PageUp => self.sel = self.sel.saturating_sub(page),
            Action::Reload => {
                self.status = Some(("refreshing…".to_owned(), Tone::Busy));
                return Effect::Reload;
            }
            Action::ToggleHelp => self.show_help = !self.show_help,
            Action::Open => self.open_selected(),
            Action::Scout => {
                if let Some(p) = self.selected().and_then(|i| self.project_of(i)) {
                    return Effect::Pager(scout_show(p));
                }
            }
            Action::Copy | Action::CopyId => return self.copy_row(action == Action::CopyId),
            Action::CopyUrl => return self.note("Y copies a PR: open a lead's Workers tab"),
            _ => {}
        }
        Effect::None
    }

    /// Enter on the list: the lead's detail, on the waiting row's task.
    fn open_selected(&mut self) {
        let Some(view) = &self.view else {
            return;
        };
        let (project, task) = match self.selected() {
            Some(Item::Waiting(i)) => {
                let w = &view.status.waiting_on_you[i];
                (w.project.clone(), Some(w.task.id.clone()))
            }
            Some(Item::Lead(i)) => {
                let p = &view.status.projects[i];
                (p.project.clone(), p.task.as_ref().map(|t| t.id.clone()))
            }
            Some(Item::Manager) => {
                self.note("the manager has no detail view");
                return;
            }
            None => return,
        };
        self.open_project(&project, task.as_deref());
    }

    /// y / i on the list: the row's project and task, or its id.
    fn copy_row(&mut self, id_only: bool) -> Effect {
        let Some(view) = &self.view else {
            return Effect::None;
        };
        let s = &view.status;
        let (id, task) = match self.selected() {
            Some(Item::Waiting(i)) => (
                s.waiting_on_you[i].project.clone(),
                Some(&s.waiting_on_you[i].task),
            ),
            Some(Item::Lead(i)) => (s.projects[i].project.clone(), s.projects[i].task.as_ref()),
            Some(Item::Manager) => (s.manager.session_id.clone().unwrap_or_default(), None),
            None => return Effect::None,
        };
        let line = match task {
            Some(t) if !id_only => format!("{id} {}", t.id),
            _ => id,
        };
        if line.is_empty() {
            return self.note("nothing to copy here");
        }
        Effect::Copy(line)
    }
}
