//! Stopping a lead: ask for its handoff, wait for `beagle crew ready`,
//! then `/exit`, then SIGTERM, then close the window. Never `kill -9`.

use std::time::Duration;

use serde_json::json;

use super::identity;
use super::seat::Seat;
use super::{Crew, Report};
use crate::ports::Exit;
use crate::state::{LeadRecord, LeadState};

/// Typed into the lead's pane before it is stopped.
/// `beagle`: the binary the lead runs ([`Crew::beagle`]).
pub fn stop_text(project: &str, beagle: &str) -> String {
    format!(
        "[crew] Stopping: write your handoff now (your current task's Outcome and Next \
         steps in scout), then run `{beagle} crew ready {project}`."
    )
}

/// How often `stop` looks for the ready mark.
pub(super) const READY_POLL: Duration = Duration::from_secs(2);

/// How long to wait after SIGTERM.
const TERM_WAIT: Duration = Duration::from_secs(5);

impl Crew<'_> {
    /// Stops `rec`'s lead or the manager (the caller holds its lock).
    /// `now` skips the handoff request; the manager has none to write.
    pub(super) fn stop_locked(&self, rec: &mut LeadRecord, now: bool) -> Result<Report, String> {
        let (who, again, action) = match Seat::of(rec) {
            Seat::Manager => (
                "manager".to_owned(),
                "beagle crew manager".to_owned(),
                "manager.stop",
            ),
            Seat::Lead(p) => (
                format!("{p}: lead"),
                format!("beagle crew lead {p}"),
                "lead.stop",
            ),
        };
        let now = now || Seat::of(rec) == Seat::Manager;
        let (s, b) = (rec.rex.session_id.clone(), rec.rex.block_id.clone());
        let Some(pid) = self.alive(rec) else {
            if !rec.rex.window_id.is_empty() {
                let _ = self.rex.close_window(&s, &rec.rex.window_id);
            }
            self.clean_presence(rec);
            rec.state = LeadState::Stopped;
            rec.pid = None;
            self.save(rec)?;
            self.audit(
                action,
                &rec.project,
                Some(&rec.session_id),
                "ok",
                json!({ "was_running": false }),
            );
            return Ok(vec![format!("{who} was not running; marked stopped")]);
        };
        rec.state = LeadState::Stopping;
        self.save(rec)?;
        let mut out = Vec::new();
        let mut handoff = None;
        if !now {
            let line = self.request_handoff(rec);
            handoff = Some(!line.contains("no handoff") && !line.contains("exited before"));
            out.push(line);
        }
        let _ = self.rex.send_key(&s, &b, "ctrl+u");
        let _ = self.rex.send_text(&s, &b, "/exit");
        let _ = self.rex.send_key(&s, &b, "enter");
        let mut exit = self.rex.wait_exit(&s, &b, self.timing.exit);
        let mut forced = false;
        let mut unverified = false;
        if !matches!(exit, Ok(Exit::Exited(_))) && self.host.pid_alive(pid) {
            if self.terminate_checked(rec, pid, &who, &mut out)? {
                forced = true;
                exit = self.rex.wait_exit(&s, &b, TERM_WAIT);
            } else {
                unverified = true;
            }
        }
        if !rec.rex.window_id.is_empty() {
            self.rex.close_window(&s, &rec.rex.window_id)?;
        }
        if self.host.pid_alive(pid) {
            rec.state = LeadState::Alive;
            self.save(rec)?;
            self.audit(
                action,
                &rec.project,
                Some(&rec.session_id),
                "error",
                json!({ "pid": pid, "error": "still running after /exit, SIGTERM and close" }),
            );
            let what = if unverified {
                "/exit and closing its window (crew could not confirm it is this session's \
                 claude, so sent no SIGTERM)"
            } else {
                "/exit, SIGTERM and closing its window"
            };
            return Err(format!(
                "{who}: pid {pid} is still running after {what}; crew never kill -9s a \
                 session, so check it by hand"
            ));
        }
        self.clean_presence(rec);
        rec.state = LeadState::Stopped;
        rec.pid = None;
        self.save(rec)?;
        let code = match exit {
            Ok(Exit::Exited(Some(c))) => Some(c),
            _ => None,
        };
        self.audit(
            action,
            &rec.project,
            Some(&rec.session_id),
            "ok",
            json!({ "pid": pid, "handoff": handoff, "sigterm": forced, "exit_code": code }),
        );
        let code = code.map(|c| format!(" (exit {c})")).unwrap_or_default();
        out.push(format!("{who} stopped{code}; `{again}` resumes it"));
        Ok(out)
    }

    /// SIGTERM to `pid`, only when its command line is `rec`'s `claude`
    /// with its session id; otherwise says so and audits
    /// `sigterm.skipped`. Returns whether the signal was sent.
    fn terminate_checked(
        &self,
        rec: &LeadRecord,
        pid: u32,
        who: &str,
        out: &mut Report,
    ) -> Result<bool, String> {
        if self.is_session(rec, pid) {
            out.push(format!(
                "{who}: /exit did not end it; sending SIGTERM to {pid}"
            ));
            self.host.terminate(pid)?;
            return Ok(true);
        }
        out.push(format!(
            "{who}: /exit did not end it, and pid {pid}'s command line is not {} with \
             session {}; not sending SIGTERM to a process crew can't attribute",
            rec.claude.path.display(),
            rec.session_id
        ));
        self.audit(
            "sigterm.skipped",
            &rec.project,
            Some(&rec.session_id),
            "refused",
            json!({ "pid": pid, "reason": "command line does not match" }),
        );
        Ok(false)
    }

    /// Types the handoff request and waits for `beagle crew ready`, up to
    /// `[leads] stop_timeout`.
    pub(super) fn request_handoff(&self, rec: &LeadRecord) -> String {
        let project = &rec.project;
        let asked = self.host.now();
        let mut out = Vec::new();
        self.type_line(rec, "stop", &stop_text(project, &self.beagle()), &mut out);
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

    /// Removes presence files of this session whose pid is gone, or now
    /// runs something other than `claude` (a reused pid).
    pub(super) fn clean_presence(&self, rec: &LeadRecord) {
        for p in self.host.presences() {
            let stale = !self.host.pid_alive(p.pid)
                || self
                    .host
                    .command_line(p.pid)
                    .is_some_and(|c| !identity::runs_claude(&c, &rec.claude.path));
            if p.session_id == rec.session_id && stale {
                self.host.remove_file(&p.file);
            }
        }
    }
}
