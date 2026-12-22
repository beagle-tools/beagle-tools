//! Retiring a lead whose scout project closed (`done` or `dropped`): label
//! its window `<project> · retiring`, ask it for the project's lessons and
//! its final handoff, wait for `beagle crew ready` up to `[leads]
//! retire_timeout`, stop it, and move its record to `leads/retired/`.
//!
//! The ask is remembered in the record (`retire.requested_at`), so the
//! watcher can take one step per round instead of blocking for 20
//! minutes, and a watcher restart carries on where it was. Once retired,
//! its clone is cleaned ([`Crew::clean_workdir`]) and the manager is told
//! in one line ([`retired_text`]).

use serde_json::{json, Value};

use super::manager::Told;
use super::stop::READY_POLL;
use super::{Crew, Report};
use crate::names;
use crate::state::{LeadRecord, LeadState};

/// Whether `beagle crew brain write` exists (it does): a retiring lead
/// whose project may write a brain is asked to write its lessons there.
pub const BRAIN_WRITE_READY: bool = true;

/// Typed into a retiring lead's pane. `brains`: the lead may write a brain
/// and the brain write path exists. `beagle`: the binary the lead runs
/// ([`Crew::beagle`]).
pub fn retire_text(project: &str, brains: bool, beagle: &str) -> String {
    let lessons = if brains {
        format!(
            "Search the brain (`{beagle} crew brain ls`), then write its lessons with `crew \
             brain write`, each note linked from an existing hub"
        )
    } else {
        "Put its lessons in your current task's Outcome".to_owned()
    };
    format!(
        "[crew] The project is closed. {lessons}, write the final handoff, then run \
         `{beagle} crew ready {project}`."
    )
}

/// How a retired lead ended, for the manager's line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It ran `crew ready` after the ask.
    Ready,
    /// No answer within `retire_timeout`: stopped anyway.
    TimedOut,
    /// It exited after the ask, before `crew ready`.
    Exited,
    /// It wasn't running when the project closed: never asked.
    NotRunning,
}

/// Typed into the manager's pane once `project`'s lead is retired.
/// `status`: the project's scout status (`done`, `dropped`).
pub fn retired_text(project: &str, status: &str, ended: Ended) -> String {
    let what = match status {
        "done" => "finished",
        "dropped" => "was dropped",
        _ => "closed",
    };
    let how = match ended {
        Ended::Ready => "wrote its lessons and retired",
        Ended::TimedOut => "didn't answer within retire_timeout, so crew stopped and retired it",
        Ended::Exited => "exited before its write-up and was retired",
        Ended::NotRunning => "wasn't running, so it retired without a write-up",
    };
    format!(
        "[crew] {project} {what}: its lead {how}. Nothing to start or stop; tell the user in \
         one line, together with anything else that needs them."
    )
}

/// What one [`Crew::retire`] call got to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Retire {
    /// Another crew command holds the project's lock; try again later.
    Busy,
    /// The lead was asked (now or earlier) and has not answered yet.
    Asked(Report),
    /// Stopped and moved to `leads/retired/`.
    Done(Report),
}

/// `retire.requested_at` in a record, when set.
fn requested_at(rec: &LeadRecord) -> Option<i64> {
    rec.extra
        .get("retire")
        .and_then(|r| r.get("requested_at"))
        .and_then(Value::as_i64)
}

impl Crew<'_> {
    /// Retires `project`'s lead. Asks it once, then finishes when it says
    /// ready, dies, or `retire_timeout` passes. `wait`: poll until then
    /// (`beagle crew sweep`); otherwise return [`Retire::Asked`] and let
    /// the next call carry on (the watcher). The caller checked the
    /// project is closed.
    pub fn retire(&self, project: &str, wait: bool) -> Result<Retire, String> {
        names::check_slug(project)?;
        let Some(_lock) = self.try_lock(project)? else {
            return Ok(Retire::Busy);
        };
        let Some(mut rec) = self.state.read_lead(project)? else {
            return Err(format!("no lead recorded for `{project}`"));
        };
        let mut out = Vec::new();
        let requested = match requested_at(&rec) {
            Some(t) => t,
            None if self.alive(&rec).is_none() => {
                out.push(format!(
                    "{project}: project closed and the lead is not running; retiring it \
                     without a write-up"
                ));
                return self.finish_retire(rec, None, false, out);
            }
            None => self.ask_to_retire(&mut rec, &mut out)?,
        };
        let limit =
            i64::try_from(self.config.retire_timeout_secs().unwrap_or(1200)).unwrap_or(i64::MAX);
        loop {
            let ready = self.state.ready_at(project).is_some_and(|t| t >= requested);
            let timed_out = self.host.now() - requested >= limit;
            if ready {
                out.push(format!("{project}: write-up done"));
                return self.finish_retire(rec, Some(requested), false, out);
            }
            if self.alive(&rec).is_none() {
                out.push(format!(
                    "{project}: the lead exited before saying it was ready"
                ));
                return self.finish_retire(rec, Some(requested), false, out);
            }
            if timed_out {
                out.push(format!(
                    "{project}: no answer after {limit}s ([leads] retire_timeout); stopping it \
                     anyway"
                ));
                return self.finish_retire(rec, Some(requested), true, out);
            }
            if !wait {
                return Ok(Retire::Asked(out));
            }
            self.host.sleep(READY_POLL);
        }
    }

    /// Marks the lead retiring, relabels its window and types the ask.
    /// Returns when it asked.
    fn ask_to_retire(&self, rec: &mut LeadRecord, out: &mut Report) -> Result<i64, String> {
        let project = rec.project.clone();
        let now = self.host.now();
        rec.state = LeadState::Retiring;
        rec.extra.insert(
            "retire".to_owned(),
            json!({ "requested_at": now, "ready_at": null }),
        );
        let label = names::retiring_label(&project);
        if self
            .rex
            .rename_window(&rec.rex.session_id, &rec.rex.window_id, &label)
            .is_ok()
        {
            self.audit(
                "window.rename",
                &project,
                Some(&rec.session_id),
                "ok",
                json!({ "from": rec.window_label, "to": label }),
            );
            rec.window_label = label;
        }
        self.state.write_lead(rec)?;
        let brains = BRAIN_WRITE_READY && !self.config.writable_brains(&project).is_empty();
        self.type_line(
            rec,
            "retire",
            &retire_text(&project, brains, &self.beagle()),
            out,
        );
        let limit = self.config.retire_timeout_secs().unwrap_or(1200);
        out.push(format!(
            "{project}: project closed; asked the lead for its lessons and final handoff \
             (up to {limit}s)"
        ));
        Ok(now)
    }

    /// Stops the lead (no second handoff ask) and moves its record.
    fn finish_retire(
        &self,
        mut rec: LeadRecord,
        requested: Option<i64>,
        timed_out: bool,
        mut out: Report,
    ) -> Result<Retire, String> {
        let project = rec.project.clone();
        let ended = match requested {
            None => Ended::NotRunning,
            Some(r) if self.state.ready_at(&project).is_some_and(|t| t >= r) => Ended::Ready,
            Some(_) if timed_out => Ended::TimedOut,
            Some(_) => Ended::Exited,
        };
        let stopped = self.stop_locked(&mut rec, true)?;
        // Keep stop's warnings (SIGTERM); its "resume with `lead`" lines
        // don't apply to a retired lead.
        out.extend(
            stopped
                .into_iter()
                .filter(|l| !l.starts_with(&format!("{project}: lead "))),
        );
        let now = self.host.now();
        rec.state = LeadState::Retired;
        rec.pid = None;
        rec.extra.insert(
            "retire".to_owned(),
            json!({
                "requested_at": requested,
                "ready_at": self.state.ready_at(&project),
                "retired_at": now,
                "timed_out": timed_out,
            }),
        );
        let path = self.state.retire_lead(&rec, now)?;
        self.audit(
            "lead.retire",
            &project,
            Some(&rec.session_id),
            "ok",
            json!({ "timed_out": timed_out, "asked": requested.is_some() }),
        );
        out.push(format!(
            "{project}: lead retired; window closed, record moved to {}",
            path.display()
        ));
        let status = match self.scout.project(&project) {
            Ok(Some(p)) => p.status,
            _ => String::new(),
        };
        out.extend(
            self.clean_workdir(&project, &rec.dir, status == "done", false, true)
                .lines,
        );
        let line = retired_text(&project, &status, ended);
        if self.tell_manager("retire", &line, &mut out) == Told::Busy {
            out.push(format!(
                "{project}: the manager's input box isn't empty; it wasn't told of the retire"
            ));
        }
        Ok(Retire::Done(out))
    }
}
