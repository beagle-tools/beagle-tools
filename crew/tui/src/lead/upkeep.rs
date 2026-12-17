//! Keeping leads in step with scout, for the watcher and the sweep: the
//! window label follows the current task, and a crashed lead comes back
//! by itself under `[leads] auto_resume` and `max_restarts_per_day`. A lead
//! that exited 0 left on purpose and stays down.
//!
//! Everything here takes the project lock only if it is free: a `stop` or
//! `start` holding it is never waited for, the next round tries again.

use std::time::Duration;

use super::limits::auto_restarts_today;
use super::retire::Retire;
use super::seat::Seat;
use super::{Crew, Report};
use crate::ports::Exit;
use crate::state::{LeadRecord, LeadState, Lock, Restart};

/// What [`Crew::recover`] found or did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recovery {
    /// Another crew command holds the project's lock; try again later.
    Busy,
    /// Nothing to do: no record, the lead was stopped, retiring or
    /// retired, or its project is missing or closed (the sweep handles
    /// those).
    Skipped,
    /// Running (pid).
    Alive(u32),
    /// Was dead; resumed.
    Resumed(Report),
    /// Exited 0 by itself: marked stopped, not resumed.
    Stopped(String),
    /// Dead and not resumed (cap, `auto_resume` off, STOP, or the resume
    /// failed): why.
    Dead(String),
}

/// How long the dead check waits on `rex wait` for the exit code.
const EXIT_PEEK: Duration = Duration::from_secs(1);

impl Crew<'_> {
    /// The project lock if it is free (`Ok(None)` when it isn't).
    pub(super) fn try_lock(&self, project: &str) -> Result<Option<Lock>, String> {
        self.state
            .try_lock(project)
            .map_err(|e| format!("lock {project}: {e}"))
    }

    /// Renames a live lead's window when its project's current task
    /// changed; the new label when it did.
    pub fn refresh_label(&self, project: &str) -> Result<Option<String>, String> {
        let Some(_lock) = self.try_lock(project)? else {
            return Ok(None);
        };
        let Some(mut rec) = self.state.read_lead(project)? else {
            return Ok(None);
        };
        if !matches!(rec.state, LeadState::Alive | LeadState::Starting) {
            return Ok(None);
        }
        let Some(scout) = self.scout.project(project)? else {
            return Ok(None);
        };
        let before = rec.window_label.clone();
        self.sync_label(&mut rec, &scout);
        if rec.window_label == before {
            return Ok(None);
        }
        self.state.write_lead(&rec)?;
        Ok(Some(rec.window_label))
    }

    /// One scout change for `project` (an event, or the minute's poll):
    /// retire the lead if the project closed (one step, no waiting), else
    /// keep its window label current. Lines for the watcher's log.
    pub fn follow_project(&self, project: &str) -> Report {
        let rec = match self.state.read_lead(project) {
            Ok(Some(rec)) => rec,
            Ok(None) => return Vec::new(),
            Err(e) => return vec![e],
        };
        let scout = match self.scout.project(project) {
            Ok(Some(s)) => s,
            // Orphans are the sweep's to report.
            Ok(None) => return Vec::new(),
            Err(e) => return vec![format!("{project}: scout: {e}")],
        };
        if scout.is_closed() || rec.state == LeadState::Retiring {
            return match self.retire(project, false) {
                Ok(Retire::Asked(lines) | Retire::Done(lines)) => lines,
                Ok(Retire::Busy) => Vec::new(),
                Err(e) => vec![format!("{project}: retire: {e}")],
            };
        }
        match self.refresh_label(project) {
            Ok(Some(label)) => vec![format!("{project}: window renamed to \"{label}\"")],
            Ok(None) => Vec::new(),
            Err(e) => vec![format!("{project}: {e}")],
        }
    }

    /// Checks a lead that should be running and brings it back if it
    /// crashed: exit 0 → stopped; else resumed if `[leads] auto_resume` is
    /// on, STOP is off and it has fewer than `max_restarts_per_day`
    /// automatic restarts in 24 h. A failed resume counts as a restart.
    pub fn recover(&self, project: &str) -> Result<Recovery, String> {
        // Lock order: leads.lock, then the project's (max_leads is counted).
        let Some(_leads) = self.try_lock("leads")? else {
            return Ok(Recovery::Busy);
        };
        let Some(_lock) = self.try_lock(project)? else {
            return Ok(Recovery::Busy);
        };
        let Some(mut rec) = self.state.read_lead(project)? else {
            return Ok(Recovery::Skipped);
        };
        if !matches!(
            rec.state,
            LeadState::Alive | LeadState::Starting | LeadState::Dead
        ) {
            return Ok(Recovery::Skipped);
        }
        if let Some(pid) = self.alive(&rec) {
            if rec.state != LeadState::Alive || rec.pid != Some(pid) {
                rec.state = LeadState::Alive;
                rec.pid = Some(pid);
                self.state.write_lead(&rec)?;
            }
            return Ok(Recovery::Alive(pid));
        }
        let exit = self.exit_code(&rec);
        let shown = exit.map_or_else(|| "exit unknown".to_owned(), |c| format!("exit {c}"));
        if self.left_on_purpose(&rec, exit) {
            let how = if exit == Some(0) {
                "exit 0".to_owned()
            } else {
                "/exit typed in its pane".to_owned()
            };
            if !rec.rex.window_id.is_empty() {
                let _ = self
                    .rex
                    .close_window(&rec.rex.session_id, &rec.rex.window_id);
            }
            self.clean_presence(&rec);
            rec.state = LeadState::Stopped;
            rec.pid = None;
            self.state.write_lead(&rec)?;
            self.audit(
                "lead.stop",
                project,
                Some(&rec.session_id),
                "ok",
                serde_json::json!({ "by_itself": true, "exit_code": exit, "how": how }),
            );
            return Ok(Recovery::Stopped(format!(
                "{project}: lead exited by itself ({how}); marked stopped, not resumed. \
                 `beagle crew lead {project}` resumes it"
            )));
        }
        let scout = match self.scout.project(project)? {
            Some(s) if !s.is_closed() => s,
            _ => return Ok(Recovery::Skipped),
        };
        let now = self.host.now();
        let (why, limit) = self.resume_blocker(&rec, project, now);
        if let Some(why) = why {
            // Audited once, when the lead is first found dead.
            if rec.state != LeadState::Dead {
                let detail = serde_json::json!({ "exit_code": exit, "why": why });
                match limit {
                    Some(limit) => {
                        self.refuse(project, limit, String::new(), detail);
                    }
                    None => self.audit("lead.dead", project, Some(&rec.session_id), "ok", detail),
                }
            }
            self.mark_dead(&mut rec)?;
            return Ok(Recovery::Dead(format!(
                "{project}: lead is dead ({shown}); not resumed: {why}. \
                 `beagle crew lead {project}` resumes it"
            )));
        }
        if let Some(stopped) = self.refuse_untrusted(&mut rec, exit)? {
            return Ok(stopped);
        }
        match self.resume(rec, &scout, exit) {
            Ok(lines) => Ok(Recovery::Resumed(lines)),
            Err(e) => {
                // Count the attempt, so a lead that can't come back is
                // tried at most `max_restarts_per_day` times.
                if let Some(mut rec) = self.state.read_lead(project)? {
                    rec.restarts.push(Restart {
                        at: crate::state::rfc3339(now),
                        at_unix: now,
                        exit_code: exit,
                        by: self.actor.as_str().to_owned(),
                    });
                    self.mark_dead(&mut rec)?;
                }
                Ok(Recovery::Dead(format!(
                    "{project}: lead is dead ({shown}); resume failed: {e}"
                )))
            }
        }
    }

    /// A dead lead in a folder Claude Code doesn't trust: only the user
    /// can trust it, so it is marked stopped (never retried) and reported.
    fn refuse_untrusted(
        &self,
        rec: &mut LeadRecord,
        exit: Option<i32>,
    ) -> Result<Option<Recovery>, String> {
        if self.waits_for_trust()
            || self.host.folder_trusted(&rec.dir)
            || self.trust_own_folder(&rec.dir, &rec.project)
        {
            return Ok(None);
        }
        rec.state = LeadState::Stopped;
        rec.pid = None;
        self.state.write_lead(rec)?;
        let project = rec.project.clone();
        let why = super::window::trust_message(&rec.dir, &super::trust::again_command(&project));
        self.audit(
            "lead.resume",
            &project,
            Some(&rec.session_id),
            "error",
            serde_json::json!({ "error": why, "exit_code": exit }),
        );
        Ok(Some(Recovery::Stopped(format!(
            "{project}: not resumed: {why}"
        ))))
    }

    /// Why an automatic resume may not happen, and the limit behind it
    /// (`None` for `auto_resume = false`, a setting rather than a limit).
    fn resume_blocker(
        &self,
        rec: &LeadRecord,
        project: &str,
        now: i64,
    ) -> (Option<String>, Option<&'static str>) {
        let cap = self.config.leads.max_restarts_per_day as usize;
        let restarts = auto_restarts_today(rec, now);
        let max = self.config.limits.max_leads as usize;
        if !self.config.leads.auto_resume {
            return (Some("[leads] auto_resume is off".to_owned()), None);
        }
        if self.state.stop_latched() {
            return (
                Some("the kill switch (STOP) is on".to_owned()),
                Some("STOP"),
            );
        }
        if restarts >= cap {
            return (
                Some(format!(
                    "{restarts} automatic restart(s) in 24 h, the cap ([leads] \
                     max_restarts_per_day = {cap})"
                )),
                Some("max_restarts_per_day"),
            );
        }
        let live = self.live_leads(project);
        if live >= max {
            return (
                Some(format!(
                    "{live} other lead(s) running ([limits] max_leads = {max})"
                )),
                Some("max_leads"),
            );
        }
        (None, None)
    }

    fn mark_dead(&self, rec: &mut LeadRecord) -> Result<(), String> {
        if rec.state != LeadState::Dead || rec.pid.is_some() {
            rec.state = LeadState::Dead;
            rec.pid = None;
        }
        self.state.write_lead(rec)
    }

    /// Whether a session that is not running left on purpose.
    pub(crate) fn exited_cleanly(&self, rec: &LeadRecord) -> bool {
        self.left_on_purpose(rec, self.exit_code(rec))
    }

    /// [`Crew::exited_cleanly`] with the block's exit code already read.
    /// A known code decides: 0 is clean. Rex closes the pane when the
    /// program ends, so the code is usually gone; then the session must
    /// have been running (`pid` recorded) and Claude must have removed its
    /// presence file, which a crash or `kill -9` doesn't. Claude removes
    /// it on SIGTERM and SIGHUP too (a Mac restart, Rex going away), so for
    /// a lead the last prompt typed since it was launched must also be
    /// `/exit` or `/quit`. The manager is never resumed by crew, so its
    /// removed presence file is enough to show it as stopped.
    pub(crate) fn left_on_purpose(&self, rec: &LeadRecord, exit: Option<i32>) -> bool {
        if let Some(code) = exit {
            return code == 0;
        }
        if rec.pid.is_none()
            || self
                .host
                .presences()
                .iter()
                .any(|p| p.session_id == rec.session_id)
        {
            return false;
        }
        match Seat::of(rec) {
            Seat::Manager => true,
            Seat::Lead(_) => self.typed_exit(rec),
        }
    }

    /// Whether the last prompt typed into the session since it was last
    /// launched is `/exit` or `/quit`.
    fn typed_exit(&self, rec: &LeadRecord) -> bool {
        let Some((text, at)) = self.host.last_prompt(&rec.session_id) else {
            return false;
        };
        matches!(text.trim(), "/exit" | "/quit") && at > launched_at(rec)
    }

    /// How the lead's block ended, while Rex still knows it.
    pub(crate) fn exit_code(&self, rec: &LeadRecord) -> Option<i32> {
        if rec.rex.block_id.is_empty() {
            return None;
        }
        match self
            .rex
            .wait_exit(&rec.rex.session_id, &rec.rex.block_id, EXIT_PEEK)
        {
            Ok(Exit::Exited(code)) => code,
            _ => None,
        }
    }
}

/// When the session's current process was launched (Unix seconds): its
/// last restart, else its start; 0 when neither can be read.
fn launched_at(rec: &LeadRecord) -> i64 {
    rec.restarts.last().map_or_else(
        || {
            time::OffsetDateTime::parse(
                &rec.started_at,
                &time::format_description::well_known::Rfc3339,
            )
            .map_or(0, time::OffsetDateTime::unix_timestamp)
        },
        |r| r.at_unix,
    )
}
