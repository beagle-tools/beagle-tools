//! A lead's detail (`crew/docs/tui.md`, "Lead detail"): which project is
//! open, its tab, and what each key does there. Pure, like `app.rs`.

use super::app::{App, Effect};
use super::data::{LeadDetail, WorkerView};
use super::keys::Action;
use crate::state::LeadRecord;

/// The detail's tabs, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Overview,
    Log,
    Session,
    Workers,
}

impl Tab {
    pub(crate) const ALL: [Tab; 4] = [Tab::Overview, Tab::Log, Tab::Session, Tab::Workers];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Tab::Overview => "Overview",
            Tab::Log => "Log",
            Tab::Session => "Session",
            Tab::Workers => "Workers",
        }
    }

    fn index(self) -> usize {
        Self::ALL.iter().position(|&t| t == self).unwrap_or(0)
    }

    fn step(self, by: isize) -> Tab {
        let n = Self::ALL.len().cast_signed();
        let i = (self.index().cast_signed() + by).rem_euclid(n);
        Self::ALL[i.cast_unsigned()]
    }
}

/// The open detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Open {
    /// The scout slug.
    pub(crate) project: String,
    pub(crate) tab: Tab,
    /// Overview: the selected task.
    pub(crate) task: usize,
    /// Log: lines scrolled up from the newest; 0 follows new lines.
    pub(crate) log_back: usize,
    /// Workers: the selected run.
    pub(crate) worker: usize,
}

impl App {
    /// The open project's detail, as of the newest build.
    pub(crate) fn detail(&self) -> Option<&LeadDetail> {
        let open = self.open.as_ref()?;
        self.view.as_ref()?.leads.get(&open.project)
    }

    /// The open lead's record.
    pub(crate) fn record(&self) -> Option<&LeadRecord> {
        self.detail()?.record.as_ref()
    }

    /// The selected worker, on any tab.
    pub(crate) fn worker(&self) -> Option<&WorkerView> {
        self.detail()?.workers.get(self.open.as_ref()?.worker)
    }

    /// `(rex session, block)` to capture: the lead's pane, while the
    /// Session tab is open and the lead is alive.
    pub(crate) fn capture_target(&self) -> Option<(String, String)> {
        let open = self.open.as_ref()?;
        if open.tab != Tab::Session {
            return None;
        }
        let row = self
            .view
            .as_ref()?
            .status
            .projects
            .iter()
            .find(|p| p.project == open.project)?;
        if row.lead.state != "alive" {
            return None;
        }
        let rex = &self.record()?.rex;
        (!rex.session_id.is_empty() && !rex.block_id.is_empty())
            .then(|| (rex.session_id.clone(), rex.block_id.clone()))
    }

    /// Opens `project`'s detail on its task `task_id` (else its first).
    pub(crate) fn open_project(&mut self, project: &str, task_id: Option<&str>) {
        let task = self
            .view
            .as_ref()
            .and_then(|v| v.leads.get(project))
            .and_then(|d| d.tasks.iter().position(|t| Some(t.id.as_str()) == task_id))
            .unwrap_or(0);
        self.open = Some(Open {
            project: project.to_owned(),
            tab: Tab::Overview,
            task,
            log_back: 0,
            worker: 0,
        });
        self.session = None;
    }

    /// One key in the detail.
    pub(crate) fn apply_open(&mut self, action: Action) -> Effect {
        let sizes = self
            .detail()
            .map_or((0, 0, 0), |d| (d.tasks.len(), d.log.len(), d.workers.len()));
        let page = self.half_page.max(1);
        let Some(open) = self.open.as_mut() else {
            return Effect::None;
        };
        match action {
            Action::Back => {
                self.open = None;
                self.session = None;
            }
            Action::NextTab => open.tab = open.tab.step(1),
            Action::PrevTab => open.tab = open.tab.step(-1),
            Action::Tab(n) => {
                if let Some(&t) = Tab::ALL.get(usize::from(n).saturating_sub(1)) {
                    open.tab = t;
                }
            }
            Action::Scout => return Effect::Pager(scout_show(&open.project)),
            Action::RunLog => return self.run_log(),
            Action::Copy => return self.copy_line(),
            Action::CopyUrl => return self.copy_url(),
            Action::CopyId => return self.copy_id(),
            _ => move_in(open, action, page, sizes),
        }
        Effect::None
    }

    fn run_log(&mut self) -> Effect {
        let on_workers = self.open.as_ref().is_some_and(|o| o.tab == Tab::Workers);
        match self.worker() {
            Some(w) if on_workers => Effect::Pager(vec![
                "sandbox".to_owned(),
                "logs".to_owned(),
                w.worker.sandbox_id.clone(),
            ]),
            _ => self.note("v shows a run's log: pick one on the Workers tab"),
        }
    }

    fn copy_line(&mut self) -> Effect {
        let Some(open) = self.open.as_ref() else {
            return Effect::None;
        };
        let detail = self.detail();
        let text = match open.tab {
            Tab::Overview => detail.and_then(|d| d.tasks.get(open.task)).map(|t| {
                format!("{} {}", t.id, t.title.as_deref().unwrap_or_default())
                    .trim_end()
                    .to_owned()
            }),
            Tab::Log => detail.and_then(|d| {
                let i = d.log.len().checked_sub(1 + open.log_back)?;
                d.log.get(i).map(|l| l.text.clone())
            }),
            Tab::Session => self.session.as_ref().and_then(|s| s.as_ref().ok()).cloned(),
            Tab::Workers => self.worker().map(|w| {
                format!(
                    "{} {} {}",
                    w.worker.sandbox_id, w.worker.task, w.worker.status
                )
            }),
        };
        match text {
            Some(text) => Effect::Copy(text),
            None => self.note("nothing to copy here"),
        }
    }

    fn copy_url(&mut self) -> Effect {
        let url = self
            .worker()
            .filter(|_| self.open.as_ref().is_some_and(|o| o.tab == Tab::Workers))
            .and_then(|w| w.run.as_ref()?.prs.first().cloned());
        match url {
            Some(url) => Effect::Copy(url),
            None => self.note("Y copies a run's PR: pick one with a PR on the Workers tab"),
        }
    }

    fn copy_id(&mut self) -> Effect {
        let Some(open) = self.open.as_ref() else {
            return Effect::None;
        };
        let id = match open.tab {
            Tab::Session => self.record().map(|r| r.session_id.clone()),
            Tab::Workers => self.worker().map(|w| w.worker.sandbox_id.clone()),
            Tab::Overview | Tab::Log => Some(open.project.clone()),
        };
        id.map_or(Effect::None, Effect::Copy)
    }

    /// Puts `text` in the footer.
    pub(crate) fn note(&mut self, text: &str) -> Effect {
        self.status = Some((text.to_owned(), beagle_tui::chrome::Tone::Info));
        Effect::None
    }
}

/// Moves the Overview's task, the Log's scroll or the Workers' run.
/// `sizes` = (tasks, log lines, workers). In the Log, down is newer.
fn move_in(open: &mut Open, action: Action, page: usize, sizes: (usize, usize, usize)) {
    let (pos, len, back) = match open.tab {
        Tab::Overview => (&mut open.task, sizes.0, false),
        Tab::Log => (&mut open.log_back, sizes.1, true),
        Tab::Workers => (&mut open.worker, sizes.2, false),
        Tab::Session => return,
    };
    let last = len.saturating_sub(1);
    let (down, n) = match action {
        Action::Down => (true, 1),
        Action::Up => (false, 1),
        Action::PageDown => (true, page),
        Action::PageUp => (false, page),
        Action::Top => {
            *pos = if back { last } else { 0 };
            return;
        }
        Action::Bottom => {
            *pos = if back { 0 } else { last };
            return;
        }
        _ => return,
    };
    *pos = if down == back {
        pos.saturating_sub(n)
    } else {
        (*pos + n).min(last)
    };
}

/// `beagle scout show <project>`'s arguments.
pub(crate) fn scout_show(project: &str) -> Vec<String> {
    vec!["scout".to_owned(), "show".to_owned(), project.to_owned()]
}
