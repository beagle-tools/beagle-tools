//! The kill switch (`crew/docs/design.md`, "Hardening map", "Limits enforced
//! by crew"): `beagle crew stop --all`, `beagle crew unstop`, and
//! `beagle crew manager --stop`.
//!
//! ```text
//! stop --all ──▶ STOP (nothing new starts, the watcher idles)
//!            ──▶ leads.lock ▶ every lead's lock
//!            ──▶ handoff nudge to every live lead, one shared wait (≤ 60 s)
//!            ──▶ each lead: /exit ▶ SIGTERM ▶ close window ▶ stopped
//!            ──▶ the manager: same, no handoff
//!            ──▶ crew-started sandbox runs (leads' `workers`): beagle sandbox stop
//!            ──▶ crew's Rex session, by a recorded id, once no window is left: rex kill
//! unstop     ──▶ removes STOP (the user's alone)
//! ```
//!
//! Windows in crew's Rex session that crew has no record of are reported,
//! never closed: crew doesn't touch what it can't attribute. For the same
//! reason the session itself is ended only when it is empty and its id is
//! one a lead or manager record holds.

use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::{json, Value};

use super::manager::LOCK as MANAGER_LOCK;
use super::stop::{stop_text, READY_POLL};
use super::{Actor, Crew, Report};
use crate::state::{LeadRecord, LeadState, Lock};

/// The longest `stop --all` waits for handoffs, shared by every lead.
pub const STOP_ALL_HANDOFF: Duration = Duration::from_secs(60);

impl Crew<'_> {
    /// `beagle crew stop --all`: sets STOP first, then stops every lead
    /// (one short shared handoff wait, then `/exit`, SIGTERM), the manager
    /// and every crew-started sandbox run. `Err` (with the whole report)
    /// when something is still running.
    pub fn stop_all(&self) -> Result<Report, String> {
        self.refuse_seat_role("", "stop --all")?;
        let mut out = Vec::new();
        let mut failed = false;
        let now = self.host.now();
        let newly = self.state.set_stop(now, self.actor.as_str())?;
        self.audit(
            "killswitch.on",
            "",
            None,
            "ok",
            json!({ "already_set": !newly, "by": "stop --all" }),
        );
        out.push(format!(
            "STOP set ({}): nothing starts or resumes and the watcher idles; \
             `beagle crew unstop` clears it",
            self.state.stop_file().display()
        ));
        let _leads = self.lock("leads")?;
        let mut held: Vec<(Lock, LeadRecord)> = Vec::new();
        for project in self.state.lead_projects() {
            let lock = self.lock(&project)?;
            match self.state.read_lead(&project) {
                Ok(Some(rec)) if rec.state != LeadState::Retired => held.push((lock, rec)),
                Ok(_) => {}
                Err(e) => {
                    failed = true;
                    out.push(e);
                }
            }
        }
        let (asked, late) = self.ask_all_for_handoffs(&held, &mut out);
        let mut stopped = 0;
        for (_lock, rec) in &mut held {
            match self.stop_locked(rec, true) {
                Ok(lines) => {
                    stopped += 1;
                    out.extend(lines);
                }
                Err(e) => {
                    failed = true;
                    out.push(e);
                }
            }
        }
        let manager = match self.stop_manager_inner() {
            Ok(lines) => {
                out.extend(lines);
                true
            }
            Err(e) => {
                failed = true;
                out.push(e);
                false
            }
        };
        let sandboxes = self.stop_sandboxes(&mut held, &mut out, &mut failed);
        let mut recorded: BTreeSet<String> = held
            .iter()
            .map(|(_, rec)| rec.rex.session_id.clone())
            .collect();
        if let Ok(Some(m)) = self.state.read_manager() {
            recorded.insert(m.rex.session_id);
        }
        recorded.remove("");
        let (session, left) = self.unknown_windows();
        if !left.is_empty() {
            out.push(format!(
                "left open (crew has no record of them): {}",
                left.join(", ")
            ));
        }
        let session_closed = left.is_empty()
            && session.is_some_and(|s| self.close_session(&s, &recorded, &mut out, &mut failed));
        self.audit(
            "crew.stop_all",
            "",
            None,
            if failed { "error" } else { "ok" },
            json!({
                "leads_stopped": stopped,
                "manager_stopped": manager,
                "sandboxes_stopped": sandboxes,
                "handoffs_asked": asked,
                "handoffs_timed_out": late,
                "unknown_windows_left": left.len(),
                "session_closed": session_closed,
            }),
        );
        if failed {
            return Err(out.join("\n"));
        }
        out.push("everything crew started is stopped".to_owned());
        Ok(out)
    }

    /// Types the handoff request into every live lead, then waits until
    /// each has said ready or died, up to [`STOP_ALL_HANDOFF`] in all.
    /// Returns how many were asked and how many timed out.
    fn ask_all_for_handoffs(
        &self,
        held: &[(Lock, LeadRecord)],
        out: &mut Report,
    ) -> (usize, usize) {
        let asked = self.host.now();
        let mut waiting = Vec::new();
        for (_, rec) in held {
            if self.alive(rec).is_some() {
                let mut lines = Vec::new();
                self.type_line(
                    rec,
                    "stop",
                    &stop_text(&rec.project, &self.beagle()),
                    &mut lines,
                );
                out.extend(lines);
                waiting.push(rec);
            }
        }
        let asked_n = waiting.len();
        let limit = self
            .config
            .stop_timeout_secs()
            .unwrap_or(300)
            .min(STOP_ALL_HANDOFF.as_secs());
        let polls = (limit / READY_POLL.as_secs()).max(1);
        for _ in 0..polls {
            waiting.retain(|rec| {
                let ready = self
                    .state
                    .ready_at(&rec.project)
                    .is_some_and(|t| t >= asked);
                !ready && self.alive(rec).is_some()
            });
            if waiting.is_empty() {
                return (asked_n, 0);
            }
            self.host.sleep(READY_POLL);
        }
        let late = waiting.len();
        for rec in waiting {
            out.push(format!(
                "{}: no handoff after {limit}s; stopping anyway",
                rec.project
            ));
        }
        (asked_n, late)
    }

    /// `beagle crew manager --stop`: stops the manager like a lead (no
    /// handoff: it keeps none), `stopped` until `beagle crew manager`.
    pub fn stop_manager(&self) -> Result<Report, String> {
        self.refuse_seat_role("", "manager --stop")?;
        self.stop_manager_inner()
    }

    fn stop_manager_inner(&self) -> Result<Report, String> {
        let _lock = self.lock(MANAGER_LOCK)?;
        let Some(mut rec) = self.state.read_manager()? else {
            return Ok(vec!["manager: none recorded".to_owned()]);
        };
        if rec.state == LeadState::Stopped && self.alive(&rec).is_none() {
            return Ok(vec!["manager: already stopped".to_owned()]);
        }
        self.stop_locked(&mut rec, true)
    }

    /// `beagle crew unstop`: removes STOP. Only the user clears the kill
    /// switch.
    pub fn unstop(&self) -> Result<Report, String> {
        if self.actor != Actor::User {
            return Err(self.refuse(
                "",
                "role",
                format!(
                    "only the user clears the kill switch (BEAGLE_CREW_ROLE={})",
                    self.actor.as_str()
                ),
                json!({ "verb": "unstop" }),
            ));
        }
        let was = self.state.clear_stop()?;
        self.audit("killswitch.off", "", None, "ok", json!({ "was_set": was }));
        Ok(vec![if was {
            "STOP cleared: crew starts and resumes again; stopped leads stay stopped until \
             `beagle crew lead <project>`"
                .to_owned()
        } else {
            "STOP was not set".to_owned()
        }])
    }

    /// Only the user runs `stop --all` or `manager --stop` (denied in
    /// every session's tool rules too); a command claiming to be the
    /// watcher may not either.
    fn refuse_seat_role(&self, project: &str, verb: &str) -> Result<(), String> {
        if self.actor == Actor::User {
            return Ok(());
        }
        Err(self.refuse(
            project,
            "role",
            format!(
                "`beagle crew {verb}` is the user's (BEAGLE_CREW_ROLE={})",
                self.actor.as_str()
            ),
            json!({ "verb": verb }),
        ))
    }

    /// Stops every sandbox run a lead's record lists as running
    /// (`workers[].sandbox_id`), marking each as stopped by `stop --all` so
    /// the watcher doesn't treat its `killed` as a crash. Returns how many
    /// were stopped.
    fn stop_sandboxes(
        &self,
        held: &mut [(Lock, LeadRecord)],
        out: &mut Report,
        failed: &mut bool,
    ) -> usize {
        let mut stopped = 0;
        for (_, rec) in held {
            let ids = running_sandboxes(rec);
            if ids.is_empty() {
                continue;
            }
            let mut workers = crate::worker::workers(rec);
            for w in workers.iter_mut().filter(|w| ids.contains(&w.sandbox_id)) {
                w.stop_requested = Some("stop --all".to_owned());
            }
            crate::worker::set_workers(rec, &workers);
            if let Err(e) = self.state.write_lead(rec) {
                out.push(format!("{}: {e}", rec.project));
            }
            for id in ids {
                let result = self.host.stop_sandbox(&id);
                self.audit(
                    "worker.stop",
                    &rec.project,
                    None,
                    if result.is_ok() { "ok" } else { "error" },
                    json!({ "sandbox_id": id, "by": "stop --all" }),
                );
                match result {
                    Ok(()) => {
                        stopped += 1;
                        out.push(format!("{}: sandbox run {id} stopped", rec.project));
                    }
                    Err(e) => {
                        *failed = true;
                        out.push(format!("{}: sandbox run {id}: {e}", rec.project));
                    }
                }
            }
        }
        stopped
    }

    /// Crew's Rex session, if there is one, and the labels of the windows
    /// left in it.
    fn unknown_windows(&self) -> (Option<String>, Vec<String>) {
        let Ok(Some(session)) = self.rex.find_session(&self.rex_label) else {
            return (None, Vec::new());
        };
        let left = self
            .rex
            .list_windows(&session)
            .unwrap_or_default()
            .into_iter()
            .map(|(_, label)| label)
            .collect();
        (Some(session), left)
    }

    /// Ends crew's emptied Rex session (`rex kill`), only when `session` is
    /// an id a record holds and Rex lists no window in it. Returns whether
    /// it was ended.
    fn close_session(
        &self,
        session: &str,
        recorded: &BTreeSet<String>,
        out: &mut Report,
        failed: &mut bool,
    ) -> bool {
        if !recorded.contains(session) {
            out.push(format!(
                "Rex session `{}` ({session}) is not one crew recorded; left open",
                self.rex_label
            ));
            return false;
        }
        // Look again just before: a window opened since is left alone.
        if !self.rex.list_windows(session).is_ok_and(|w| w.is_empty()) {
            return false;
        }
        match self.rex.kill_session(session) {
            Ok(()) => {
                out.push(format!("Rex session `{}` closed", self.rex_label));
                true
            }
            Err(e) => {
                *failed = true;
                out.push(format!("Rex session `{}`: {e}", self.rex_label));
                false
            }
        }
    }
}

/// Sandbox ids in a lead record's `workers` whose `status` is absent or
/// `running`.
pub fn running_sandboxes(rec: &LeadRecord) -> Vec<String> {
    rec.extra
        .get("workers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|w| {
            w.get("status")
                .and_then(Value::as_str)
                .is_none_or(|s| s == "running")
        })
        .filter_map(|w| w.get("sandbox_id").and_then(Value::as_str))
        .map(str::to_owned)
        .collect()
}
