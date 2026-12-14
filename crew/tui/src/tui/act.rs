//! The TUI's actions (`crew/docs/tui.md`, "Keys"): each is the same
//! [`Crew`] call the command line makes, so it takes the same locks, keeps
//! the same limits and writes the same audit lines. They run on a job
//! thread (see `mod.rs`), one at a time.
//!
//! ```text
//! key ▶ confirm (y) ▶ Job ▶ job thread: Crew::tui_job ▶ Report ▶ footer ▶ refresh now
//! ```

use serde_json::json;

use crate::lead::{trust, Crew, Report};
use crate::worker;

/// One action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Job {
    /// `t`: bring a live lead's (or, with `None`, the manager's) window to
    /// the front.
    Jump(Option<String>),
    /// `R`: `beagle crew start <p>` (starts, or resumes a dead or stopped
    /// lead).
    Start(String),
    /// `s`: `beagle crew stop <p>` (the handoff first).
    Stop(String),
    /// `F`: `beagle crew lead <p> --fresh`.
    Fresh(String),
    /// `R` on the manager: `beagle crew manager`.
    StartManager,
    /// `s` on the manager: `beagle crew manager --stop`.
    StopManager,
    /// `F` on the manager: stop it, then `beagle crew manager --fresh`.
    FreshManager,
    /// `!`: `beagle crew stop --all`.
    StopAll,
    /// `u`: `beagle crew unstop`.
    Unstop,
    /// `s` on a worker: `beagle sandbox stop <id>`, recorded as asked for.
    StopRun { project: String, id: String },
}

impl Job {
    /// What the footer says while it runs.
    pub(crate) fn label(&self) -> String {
        match self {
            Job::Jump(Some(p)) => format!("jumping to {p}"),
            Job::Jump(None) => "jumping to the manager".to_owned(),
            Job::Start(p) => format!("starting {p}"),
            Job::Stop(p) => format!("stopping {p}"),
            Job::Fresh(p) => format!("restarting {p} fresh"),
            Job::StartManager => "starting the manager".to_owned(),
            Job::StopManager => "stopping the manager".to_owned(),
            Job::FreshManager => "restarting the manager fresh".to_owned(),
            Job::StopAll => "stopping everything".to_owned(),
            Job::Unstop => "clearing STOP".to_owned(),
            Job::StopRun { id, .. } => format!("stopping run {id}"),
        }
    }
}

impl Crew<'_> {
    /// Runs one TUI action.
    pub(crate) fn tui_job(&self, job: &Job) -> Result<Report, String> {
        match job {
            Job::Jump(project) => self.jump(project.as_deref()),
            Job::Start(p) => self.start(p, None),
            Job::Stop(p) => self.stop(p, false),
            Job::Fresh(p) => self.lead(p, true),
            Job::StartManager => self.manager(false),
            Job::StopManager => self.stop_manager(),
            Job::FreshManager => {
                let mut out = self.stop_manager()?;
                out.extend(self.manager(true)?);
                Ok(out)
            }
            Job::StopAll => self.stop_all(),
            Job::Unstop => self.unstop(),
            Job::StopRun { project, id } => self.stop_run(project, id),
        }
    }

    /// Focuses a live seat's window and switches the Rex app to it; says
    /// where to switch by hand when the app can't be driven.
    fn jump(&self, project: Option<&str>) -> Result<Report, String> {
        let who = project.unwrap_or("the manager");
        let rec = match project {
            Some(p) => self.state.read_lead(p)?,
            None => self.state.read_manager()?,
        }
        .ok_or_else(|| format!("{who}: never started; R starts it"))?;
        if self.alive(&rec).is_none() {
            return Err(format!("{who}: not running; R resumes it"));
        }
        let (session, window) = (&rec.rex.session_id, &rec.rex.window_id);
        self.rex.focus_window(session, window)?;
        Ok(vec![match self.rex.show_window(session, window) {
            Ok(()) => format!("{who}: its window is in front"),
            Err(e) => trust::switch_line(&self.rex_label, &rec.window_label, &e),
        }])
    }

    /// Stops one of `project`'s sandbox runs, marked as asked for first so
    /// its `killed` stop is recorded, never auto-resumed.
    fn stop_run(&self, project: &str, id: &str) -> Result<Report, String> {
        let _lock = self.lock(project)?;
        let mut rec = self
            .state
            .read_lead(project)?
            .ok_or_else(|| format!("no lead recorded for `{project}`"))?;
        let mut workers = worker::workers(&rec);
        let w = workers
            .iter_mut()
            .find(|w| w.sandbox_id == id)
            .ok_or_else(|| format!("{project}: no sandbox run {id}"))?;
        w.stop_requested = Some("crew tui".to_owned());
        worker::set_workers(&mut rec, &workers);
        self.state.write_lead(&rec)?;
        let result = self.host.stop_sandbox(id);
        self.audit(
            "worker.stop",
            project,
            None,
            if result.is_ok() { "ok" } else { "error" },
            json!({ "sandbox_id": id, "by": "crew tui" }),
        );
        result.map(|()| vec![format!("{project}: sandbox run {id} stopped")])
    }
}
