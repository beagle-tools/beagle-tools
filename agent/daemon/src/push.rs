//! Phone pushes for failed and timed-out runs: one record per run in the
//! `agent` event spool, which `beagle serve` pushes to the Beagle app
//! (`agent_core::push`; `docs/serve-push.md`, "agentd").
//!
//! Called right after the run's terminal state is committed, beside the
//! macOS banner ([`crate::notify`]). The daemon-wide `--notify` policy only
//! switches banners (the phone has its own settings), but an agent whose
//! manifest says `notify: off` stays silent on the phone too, and a noop
//! poller's silent timeout (a slept-through poll) is skipped as it is for
//! the banner. Best effort: never fails or delays the run.

use agent_core::push;
use agent_core::types::{AgentSpec, NotifyPolicy, Run, RunState};
use beagle_utils::events::Record;
use chrono::{DateTime, Utc};

/// Writes the push record for `run` ending in `state`, if it gets one.
pub fn run_finished(spec: Option<&AgentSpec>, run: &Run, state: RunState, exit_code: Option<i32>) {
    let headline = crate::notify::custom_message(run);
    if let Some(record) = event(spec, run, state, exit_code, headline.as_deref(), Utc::now()) {
        push::emit(&record);
    }
}

/// The record for `run` ending in `state` at `now`, or `None` when the
/// phone should hear nothing.
fn event(
    spec: Option<&AgentSpec>,
    run: &Run,
    state: RunState,
    exit_code: Option<i32>,
    headline: Option<&str>,
    now: DateTime<Utc>,
) -> Option<Record> {
    if spec.and_then(|s| s.notify) == Some(NotifyPolicy::Off) {
        return None;
    }
    if state == RunState::TimedOut
        && headline.is_none()
        && spec.is_some_and(|s| s.noop_retention_minutes.is_some())
    {
        return None;
    }
    push::record(run, state, exit_code, headline, now)
}

#[cfg(test)]
#[path = "tests/push.rs"]
mod tests;
