//! The TUI's state and what each key does to it. Pure: anything that
//! touches the world (quitting, asking the refresh thread for a build)
//! comes back as an [`Effect`] for the shell in `mod.rs` to carry out.

use beagle_tui::chrome::Tone;

use super::keys::Action;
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Effect {
    None,
    Quit,
    /// Ask the refresh thread for a build now.
    Reload,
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
            Action::None => {}
        }
        Effect::None
    }
}
