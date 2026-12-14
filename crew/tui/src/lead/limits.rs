//! The limits crew enforces itself, whatever a prompt says
//! (`crew/docs/design.md`, "Hardening map"): the `STOP` latch, `[limits]
//! max_leads`, and what a lead may not run. Each refusal is audited as
//! `limit.refused` with the limit's name.

use super::{Actor, Crew};
use crate::ports::Host;
use crate::state::{LeadRecord, LeadState, StateDir};

impl Actor {
    /// How much this actor may do: a lead least, the user most.
    fn power(self) -> u8 {
        match self {
            Self::Lead => 0,
            Self::Manager => 1,
            Self::Watcher | Self::Sweep => 2,
            Self::User => 3,
        }
    }

    /// The less powerful of `self` and `other`.
    #[must_use]
    pub fn narrow(self, other: Self) -> Self {
        if other.power() < self.power() {
            other
        } else {
            self
        }
    }
}

impl Crew<'_> {
    /// Refuses when `[limits] max_leads` other leads are alive (the caller
    /// holds `leads.lock`). Audited as `limit.refused`.
    pub(crate) fn check_max_leads(&self, project: &str) -> Result<(), String> {
        let live = self.live_leads(project);
        let max = self.config.limits.max_leads as usize;
        if live < max {
            return Ok(());
        }
        Err(self.refuse(
            project,
            "max_leads",
            format!("{live} lead(s) already running ([limits] max_leads = {max}); stop one first"),
            serde_json::json!({ "live": live, "max": max }),
        ))
    }

    /// Only the user and the manager start, resume or replace sessions
    /// (`start`, `lead`, `manager`): never a lead, nor a command claiming to
    /// be the watcher. A second line behind the tool rules, which deny
    /// these to leads.
    pub(crate) fn refuse_lead_role(&self, project: &str, verb: &str) -> Result<(), String> {
        if matches!(self.actor, Actor::User | Actor::Manager) {
            return Ok(());
        }
        Err(self.refuse(
            project,
            "role",
            format!(
                "a {} may not run `beagle crew {verb}`; ask the user or the manager",
                self.actor.as_str()
            ),
            serde_json::json!({ "verb": verb }),
        ))
    }

    /// Refuses while the `STOP` latch is set (audited as `limit.refused`).
    pub(crate) fn refuse_if_stopped(&self, project: &str) -> Result<(), String> {
        if self.state.stop_latched() {
            return Err(self.refuse(
                project,
                "STOP",
                format!(
                    "the kill switch is on ({}); nothing starts or resumes until \
                     `beagle crew unstop` clears it",
                    self.state.stop_file().display()
                ),
                serde_json::Value::Null,
            ));
        }
        Ok(())
    }

    /// Live leads other than `except`'s.
    pub(super) fn live_leads(&self, except: &str) -> usize {
        self.state
            .lead_projects()
            .iter()
            .filter(|p| p.as_str() != except)
            .filter_map(|p| self.state.read_lead(p).ok().flatten())
            .filter(|r| r.state != LeadState::Retired && self.alive(r).is_some())
            .count()
    }
}

/// The caller's role: `claimed` (from `BEAGLE_CREW_ROLE`) narrowed by its
/// process ancestry. When a live crew session (its Claude process, by
/// presence file) is among this command's parents, the command runs as
/// that session at most, whatever the variable says. So unsetting or
/// rewriting `BEAGLE_CREW_ROLE` in a lead's shell (`env -u`,
/// `BEAGLE_CREW_ROLE=watcher`, a Makefile or test the lead runs) never
/// makes it the user or the watcher.
pub fn caller_actor(state: &StateDir, host: &dyn Host, claimed: Actor) -> Actor {
    let ancestors = host.ancestors();
    if ancestors.is_empty() {
        return claimed;
    }
    let mut seats: Vec<(String, Actor)> = state
        .lead_projects()
        .iter()
        .filter_map(|p| state.read_lead(p).ok().flatten())
        .map(|r| (r.session_id, Actor::Lead))
        .collect();
    if let Ok(Some(m)) = state.read_manager() {
        seats.push((m.session_id, Actor::Manager));
    }
    host.presences()
        .into_iter()
        .filter(|p| ancestors.contains(&p.pid) && host.pid_alive(p.pid))
        .filter_map(|p| {
            seats
                .iter()
                .find(|(id, _)| *id == p.session_id)
                .map(|(_, a)| *a)
        })
        .fold(claimed, Actor::narrow)
}

/// Restarts in the 24 hours before `now` that nobody asked for by hand:
/// what `[leads] max_restarts_per_day` counts.
pub(super) fn auto_restarts_today(rec: &LeadRecord, now: i64) -> usize {
    rec.restarts
        .iter()
        .filter(|r| r.by != "user" && r.at_unix > now - 86_400)
        .count()
}
