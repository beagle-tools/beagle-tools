//! Moving a running session onto crew's current rules after an upgrade:
//! `beagle crew refresh <project> | --manager`, which the watcher runs
//! detached, one at a time, when the session is idle
//! ([`crate::watch::refresh`]). A session keeps the role prompt it started
//! with, so only a new session gets the new rules.
//!
//! ```text
//! refresh <p> ──▶ watcher or user? STOP? ──▶ leads.lock ▶ <p>.lock
//!     alive, idle (presence) and its input box empty? no ──▶ Busy (stays queued)
//!     a user's answer waiting to be relayed to it? ──▶ Busy (stays queued)
//!     project closed, or every task in it closed? ──▶ Skipped
//!     handoff nudge ▶ wait for `ready` ([leads] stop_timeout)
//!         none ──▶ "carry on" line; left running as it was ──▶ Failed
//!     STOP set meanwhile? ──▶ left to `stop --all`
//!     /exit ▶ SIGTERM ▶ close (stop_locked) ▶ new session (fresh_locked) ──▶ Done
//! refresh --manager ──▶ _manager.lock ▶ alive, idle, input empty? ▶ /exit ▶ …
//!     ▶ new manager session ▶ its brief: refreshed after an upgrade ──▶ Done
//! ```

use serde_json::json;

use super::manager::{prompt_is_empty, LOCK as MANAGER_LOCK};
use super::seat::Seat;
use super::{Actor, Crew, Report};
use crate::names;
use crate::ports::ScoutProject;
use crate::state::{LeadRecord, LeadState};

/// Typed into a lead whose handoff never came: it isn't stopped after all.
pub fn carry_on_text() -> String {
    "[crew] Not stopping after all: carry on with your task.".to_owned()
}

/// What one refresh did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refreshed {
    /// Stopped and started again as a new session: what it printed.
    Done(Report),
    /// Mid-turn, the user typing, or STOP set: try again later.
    Busy(String),
    /// Nothing to refresh: not running, or its project closed.
    Skipped(String),
    /// Tried and failed; a lead whose handoff never came runs on as it was.
    Failed(String),
}

impl Crew<'_> {
    /// `Ok(pid)` when `rec`'s session runs, has been idle (its presence
    /// file says so) for at least `settle` seconds, and its input box is
    /// empty: not mid-turn, nobody typing, no dialog. Else why not.
    pub(crate) fn session_idle(&self, rec: &LeadRecord, settle: i64) -> Result<u32, String> {
        let pid = self.alive(rec).ok_or("not running")?;
        let since = self
            .host
            .presences()
            .into_iter()
            .find(|p| p.session_id == rec.session_id && p.pid == pid)
            .and_then(|p| p.idle_since);
        if since.is_none_or(|s| self.host.now() - s < settle) {
            return Err("mid-turn".to_owned());
        }
        let screen = self
            .rex
            .capture(&rec.rex.session_id, &rec.rex.block_id)
            .unwrap_or_default();
        if !prompt_is_empty(&screen) {
            return Err("its input box isn't empty".to_owned());
        }
        Ok(pid)
    }

    /// `start` or `lead` on a recorded lead that isn't running: resumed,
    /// except a lead that went through the stop path (`stopped`: its
    /// handoff is written) whose role prompt changed since its session
    /// started (crew was upgraded): a new session with the new rules
    /// instead. A crashed lead is always resumed (with the warning). The
    /// caller holds the locks and checked STOP, scout and `max_leads`.
    pub(super) fn resume_or_fresh(
        &self,
        rec: LeadRecord,
        scout: &ScoutProject,
    ) -> Result<Report, String> {
        if rec.state != LeadState::Stopped || !self.prompt_changed(&rec) {
            return self.resume(rec, scout, None);
        }
        let mut out = vec![format!(
            "{}: the lead role prompt changed since session {} started (crew was upgraded) \
             and the lead stopped with its handoff; starting a new session with the new rules",
            rec.project, rec.session_id
        )];
        out.extend(self.fresh_locked(&rec, scout, Some("role prompt changed"))?);
        Ok(out)
    }

    /// Whether the role prompt `rec`'s seat would get now differs from the
    /// one its session started with ([`Crew::prompt_warning`]'s test).
    fn prompt_changed(&self, rec: &LeadRecord) -> bool {
        self.role_prompt(Seat::of(rec), &rec.dir)
            .is_ok_and(|(role, ctx, _)| {
                crate::prompts::sha256_hex(&crate::prompts::render(role, &ctx))
                    != rec.role_prompt_sha256
            })
    }

    /// A new session for `rec`'s project, which is not running (the caller
    /// holds the locks and stopped it): the old id joins
    /// `previous_sessions`. Audited `lead.fresh` (with `why`, when given).
    pub(super) fn fresh_locked(
        &self,
        rec: &LeadRecord,
        scout: &ScoutProject,
        why: Option<&str>,
    ) -> Result<Report, String> {
        let project = rec.project.as_str();
        self.check_max_leads(project)?;
        let mut previous = rec.previous_sessions.clone();
        let old = rec.session_id.clone();
        previous.push(old.clone());
        let started = self.start_new(project, Some(&rec.dir), scout, previous);
        let new = self.state.read_lead(project)?.map(|r| r.session_id);
        self.audit(
            "lead.fresh",
            project,
            new.as_deref(),
            if started.is_ok() { "ok" } else { "error" },
            json!({ "previous_session": old, "why": why }),
        );
        started
    }

    /// `beagle crew refresh <project>`: hand off, stop, start fresh.
    /// Audited `refresh.lead`.
    pub fn refresh_lead(&self, project: &str) -> Refreshed {
        let done = self.refresh_lead_checked(project);
        self.audit_refresh("refresh.lead", project, &done);
        done
    }

    fn refresh_lead_checked(&self, project: &str) -> Refreshed {
        if let Err(e) = names::check_slug(project).and_then(|()| self.refuse_refresh(project)) {
            return Refreshed::Failed(e);
        }
        if self.state.stop_latched() {
            return Refreshed::Busy("the kill switch (STOP) is on".to_owned());
        }
        let locks = self
            .lock("leads")
            .and_then(|leads| Ok((leads, self.lock(project)?)));
        let _locks = match locks {
            Ok(held) => held,
            Err(e) => return Refreshed::Failed(e),
        };
        let mut rec = match self.state.read_lead(project) {
            Ok(Some(r)) if matches!(r.state, LeadState::Alive | LeadState::Starting) => r,
            Ok(_) => return Refreshed::Skipped("no running lead".to_owned()),
            Err(e) => return Refreshed::Failed(e),
        };
        if let Err(why) = self.session_idle(&rec, 0) {
            return if self.alive(&rec).is_none() {
                Refreshed::Skipped(why)
            } else {
                Refreshed::Busy(why)
            };
        }
        if crate::relay::ledger::pending_for(&self.state, project) {
            return Refreshed::Busy("a user's answer is being relayed to it".to_owned());
        }
        let scout = match self.scout.project(project) {
            Ok(Some(s)) if !s.is_closed() => s,
            Ok(_) => return Refreshed::Skipped("its project is closed or gone".to_owned()),
            Err(e) => return Refreshed::Failed(e),
        };
        // Every task closed: a new session would have nothing to do (the
        // watcher asks the lead to finish the project instead). When the
        // list can't be read, refresh as before.
        let rows = self.scout.list().unwrap_or_default();
        if rows.iter().any(|r| r.id == project && r.finished()) {
            return Refreshed::Skipped("its project has no open tasks".to_owned());
        }
        let asked = self.host.now();
        let mut out = vec![self.request_handoff(&rec)];
        if self.state.ready_at(project).is_none_or(|t| t < asked) {
            if self.alive(&rec).is_none() {
                return Refreshed::Failed("it exited before writing its handoff".to_owned());
            }
            let screen = self
                .rex
                .capture(&rec.rex.session_id, &rec.rex.block_id)
                .unwrap_or_default();
            // A user's answer on its way is the lead's next turn anyway;
            // a line typed first could keep it out.
            if prompt_is_empty(&screen) && !crate::relay::ledger::pending_for(&self.state, project)
            {
                self.type_line(&rec, "refresh", &carry_on_text(), &mut out);
            }
            let limit = self.config.stop_timeout_secs().unwrap_or(300);
            return Refreshed::Failed(format!(
                "no handoff within {limit}s ([leads] stop_timeout); left running as it was"
            ));
        }
        // `stop --all` may have set STOP during the wait: it stops the lead.
        if self.state.stop_latched() {
            return Refreshed::Busy("the kill switch (STOP) was set".to_owned());
        }
        match self.stop_locked(&mut rec, true) {
            Ok(lines) => out.extend(lines),
            Err(e) => return Refreshed::Failed(e),
        }
        if self.state.stop_latched() {
            return Refreshed::Skipped("stopped, and STOP is set: no new session".to_owned());
        }
        match self.fresh_locked(&rec, &scout, Some("refresh after an upgrade")) {
            Ok(lines) => {
                out.extend(lines);
                Refreshed::Done(out)
            }
            Err(e) => Refreshed::Failed(format!(
                "stopped, but its new session didn't start: {e}; `beagle crew lead {project} \
                 --fresh` starts one"
            )),
        }
    }

    /// `beagle crew refresh --manager`: `/exit` an idle manager, start a
    /// new one in its window and type `brief` into it. Audited
    /// `refresh.manager`.
    pub fn refresh_manager(&self, brief: &str) -> Refreshed {
        let done = self.refresh_manager_checked(brief);
        self.audit_refresh("refresh.manager", "", &done);
        done
    }

    fn refresh_manager_checked(&self, brief: &str) -> Refreshed {
        if let Err(e) = self.refuse_refresh("") {
            return Refreshed::Failed(e);
        }
        if self.state.stop_latched() {
            return Refreshed::Busy("the kill switch (STOP) is on".to_owned());
        }
        let _lock = match self.lock(MANAGER_LOCK) {
            Ok(l) => l,
            Err(e) => return Refreshed::Failed(e),
        };
        let mut rec = match self.state.read_manager() {
            Ok(Some(r)) => r,
            Ok(None) => return Refreshed::Skipped("no manager".to_owned()),
            Err(e) => return Refreshed::Failed(e),
        };
        if let Err(why) = self.session_idle(&rec, 0) {
            return if self.alive(&rec).is_none() {
                Refreshed::Skipped(format!("the manager is {why}"))
            } else {
                Refreshed::Busy(why)
            };
        }
        let mut out = match self.stop_locked(&mut rec, true) {
            Ok(lines) => lines,
            Err(e) => return Refreshed::Failed(e),
        };
        if self.state.stop_latched() {
            return Refreshed::Skipped("stopped, and STOP is set: no new manager".to_owned());
        }
        let mut previous = rec.previous_sessions.clone();
        previous.push(rec.session_id.clone());
        self.close_old_window(&rec);
        match self.start_manager(previous) {
            Ok(lines) => out.extend(lines),
            Err(e) => {
                return Refreshed::Failed(format!(
                    "stopped, but the new manager didn't start: {e}; `beagle crew manager` \
                     starts it"
                ))
            }
        }
        if let Ok(Some(new)) = self.state.read_manager() {
            self.type_line(&new, "refresh", brief, &mut out);
        }
        Refreshed::Done(out)
    }

    /// Only the watcher (and the user, by hand) refreshes sessions.
    fn refuse_refresh(&self, project: &str) -> Result<(), String> {
        if matches!(self.actor, Actor::User | Actor::Watcher) {
            return Ok(());
        }
        Err(self.refuse(
            project,
            "role",
            format!(
                "a {} may not run `beagle crew refresh`; crew's watcher does",
                self.actor.as_str()
            ),
            json!({ "verb": "refresh" }),
        ))
    }

    fn audit_refresh(&self, action: &str, project: &str, done: &Refreshed) {
        let (result, detail) = match done {
            Refreshed::Done(_) => ("ok", json!({ "version": env!("CARGO_PKG_VERSION") })),
            Refreshed::Busy(why) => ("refused", json!({ "busy": why })),
            Refreshed::Skipped(why) => ("refused", json!({ "skipped": why })),
            Refreshed::Failed(why) => ("error", json!({ "error": crate::audit::first_line(why) })),
        };
        self.audit(action, project, None, result, detail);
    }
}
