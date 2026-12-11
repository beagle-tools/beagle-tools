//! Stopping a lead: ask for its handoff, wait for `beagle crew ready`,
//! then `/exit`, then SIGTERM, then close the window. Never `kill -9`.

use std::time::Duration;

use super::{Crew, Report};
use crate::ports::Exit;
use crate::state::{LeadRecord, LeadState};

/// Typed into the lead's pane before it is stopped.
pub fn stop_text(project: &str) -> String {
    format!(
        "[crew] Stopping: write your handoff now (your current task's Outcome and Next \
         steps in scout), then run `beagle crew ready {project}`."
    )
}

/// How often `stop` looks for the ready mark.
pub(super) const READY_POLL: Duration = Duration::from_secs(2);

/// How long to wait after SIGTERM.
const TERM_WAIT: Duration = Duration::from_secs(5);

impl Crew<'_> {
    /// Stops `rec`'s lead (the caller holds the project lock). `now`
    /// skips the handoff request.
    pub(super) fn stop_locked(&self, rec: &mut LeadRecord, now: bool) -> Result<Report, String> {
        let project = rec.project.clone();
        let (s, b) = (rec.rex.session_id.clone(), rec.rex.block_id.clone());
        let Some(pid) = self.alive(rec) else {
            if !rec.rex.window_id.is_empty() {
                let _ = self.rex.close_window(&s, &rec.rex.window_id);
            }
            self.clean_presence(rec);
            rec.state = LeadState::Stopped;
            rec.pid = None;
            self.state.write_lead(rec)?;
            return Ok(vec![format!(
                "{project}: lead was not running; marked stopped"
            )]);
        };
        rec.state = LeadState::Stopping;
        self.state.write_lead(rec)?;
        let mut out = Vec::new();
        if !now {
            out.push(self.request_handoff(rec));
        }
        let _ = self.rex.send_key(&s, &b, "ctrl+u");
        let _ = self.rex.send_text(&s, &b, "/exit");
        let _ = self.rex.send_key(&s, &b, "enter");
        let mut exit = self.rex.wait_exit(&s, &b, self.timing.exit);
        if !matches!(exit, Ok(Exit::Exited(_))) && self.host.pid_alive(pid) {
            out.push(format!(
                "{project}: /exit did not end it; sending SIGTERM to {pid}"
            ));
            self.host.terminate(pid)?;
            exit = self.rex.wait_exit(&s, &b, TERM_WAIT);
        }
        if !rec.rex.window_id.is_empty() {
            self.rex.close_window(&s, &rec.rex.window_id)?;
        }
        if self.host.pid_alive(pid) {
            rec.state = LeadState::Alive;
            self.state.write_lead(rec)?;
            return Err(format!(
                "{project}: pid {pid} is still running after /exit, SIGTERM and closing its \
                 window; crew never kill -9s a lead, so check it by hand"
            ));
        }
        self.clean_presence(rec);
        rec.state = LeadState::Stopped;
        rec.pid = None;
        self.state.write_lead(rec)?;
        let code = match exit {
            Ok(Exit::Exited(Some(c))) => format!(" (exit {c})"),
            _ => String::new(),
        };
        out.push(format!(
            "{project}: lead stopped{code}; `beagle crew lead {project}` resumes it"
        ));
        Ok(out)
    }

    /// Types the handoff request and waits for `beagle crew ready`, up to
    /// `[leads] stop_timeout`.
    fn request_handoff(&self, rec: &LeadRecord) -> String {
        let project = &rec.project;
        let asked = self.host.now();
        let mut out = Vec::new();
        self.type_line(rec, &stop_text(project), &mut out);
        if let Some(warning) = out.pop() {
            return warning;
        }
        let limit = self.config.stop_timeout_secs().unwrap_or(300);
        let polls = (limit / READY_POLL.as_secs()).max(1);
        for _ in 0..polls {
            if self.state.ready_at(project).is_some_and(|t| t >= asked) {
                return format!("{project}: handoff written");
            }
            if self.alive(rec).is_none() {
                return format!("{project}: lead exited before saying its handoff was ready");
            }
            self.host.sleep(READY_POLL);
        }
        format!("{project}: no handoff after {limit}s ([leads] stop_timeout); stopping anyway")
    }

    /// Removes presence files of this session whose pid is gone.
    pub(super) fn clean_presence(&self, rec: &LeadRecord) {
        for p in self.host.presences() {
            if p.session_id == rec.session_id && !self.host.pid_alive(p.pid) {
                self.host.remove_file(&p.file);
            }
        }
    }
}
