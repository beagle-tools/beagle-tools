//! The words of a stop: the checkpoint turn's prompt, and what the
//! runner's own checkpoint says (from `state.json`, `runner.log`, the
//! hook record and git).

use std::fs;
use std::path::Path;

use serde_json::Value;

use super::checkpoint::{Facts, TEMPLATE};
use super::folder::{self, Layout};
use super::hooks::Stopping;
use super::wip::GitState;
use crate::stop::StopReason;
use crate::stream::Service;

/// Lines of `runner.log` the runner's checkpoint quotes.
const LOG_TAIL: usize = 12;
/// Hook decisions it quotes.
const HOOK_TAIL: usize = 5;

/// The attempt from `run.toml` (1 when unreadable).
pub(crate) fn attempt(layout: &Layout) -> u32 {
    folder::read_run_toml(layout).map_or(1, |r| r.attempt)
}

/// The last `n` non-blank lines of a file.
pub(crate) fn tail(path: &Path, n: usize) -> Vec<String> {
    let text = fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(n)..]
        .iter()
        .map(|l| (*l).to_owned())
        .collect()
}

/// The checkpoint turn's prompt.
pub(crate) fn turn_prompt(s: &Stopping<'_>, branch: &str) -> String {
    let detail = s.state.detail.as_deref().unwrap_or("");
    format!(
        "The sandbox run is stopping: {reason} ({detail}).\n\n\
         This is your last turn and it is short (a few minutes). Do not start new work and \
         do not push: the runner commits what is uncommitted and pushes it to `{branch}` \
         after this turn.\n\n\
         Write /sandbox/out/checkpoint.md in exactly this format, then end your turn:\n\n\
         ```markdown\n{TEMPLATE}```\n\n\
         Use sandbox = \"{id}\", iteration = {round}, stop_reason = \"{reason}\" and \
         branch = \"{branch}\". Under Blocked by, say the blocker in plain words. Under Next, \
         give the exact first step for whoever continues.\n",
        reason = s.reason,
        id = s.names.id,
        round = s.state.round,
    )
}

/// The exact next step for a reason.
fn next_step(reason: StopReason, auth: Option<Service>, id: &str, branch: &str) -> String {
    let resume = format!("then resume (`beagle sandbox resume {id}`) from `{branch}`");
    match (reason, auth) {
        (StopReason::BlockedAuth, Some(Service::Claude)) => {
            format!("Store a working Claude token (`beagle sandbox auth set-claude`), {resume}.")
        }
        (StopReason::BlockedAuth, Some(Service::Github)) => format!(
            "Check GitHub (`beagle sandbox auth check-github <owner/repo>` shows the login or App in use), {resume}."
        ),
        (StopReason::BlockedAuth, Some(Service::Aws)) => {
            format!(
                "Fix AWS as Blocked by says (`aws sso login --profile <name>` for a plan with `via profile`, else store a working assumer key with `beagle sandbox auth set-aws`), {resume}."
            )
        }
        (StopReason::BlockedAuth, None) => {
            format!("Renew the credential named under Blocked by, {resume}.")
        }
        (StopReason::Done, _) => "Nothing: the Done-when checks pass. Review the draft PRs.".to_owned(),
        (StopReason::CriticalCommand, _) => format!(
            "Decide whether the plan needs the refused command under Learned; edit the plan, {resume}."
        ),
        (StopReason::Budget, _) => {
            format!("Raise the plan's `## Budget` if the work is worth more, {resume}.")
        }
        (StopReason::Timeout, _) => {
            format!("Raise the wall clock in the plan's `## Budget`, {resume}.")
        }
        (StopReason::NoProgress, _) => format!(
            "Read the last rounds (`logs/round-NNN.jsonl`) to see where it loops, tighten the plan, {resume}."
        ),
        (StopReason::AgentBlocked, _) => {
            format!("Answer the blocker under Blocked by in the plan, {resume}.")
        }
        (StopReason::Killed, _) => format!("When ready, {resume}."),
    }
}

/// Policy-hook decisions other than `allow`, newest last.
fn hook_record(layout: &Layout) -> Vec<String> {
    let mut found: Vec<String> = [
        layout.logs().join("hook.jsonl"),
        layout.out().join("hook.jsonl"),
    ]
    .iter()
    .flat_map(|p| tail(p, 200))
    .filter_map(|line| {
        let v: Value = serde_json::from_str(&line).ok()?;
        let decision = v.get("decision").and_then(Value::as_str)?;
        if decision == "allow" {
            return None;
        }
        let reason = v.get("reason").and_then(Value::as_str).unwrap_or("");
        let input = match v.get("input") {
            Some(Value::String(s)) => s.clone(),
            Some(other) => other.to_string(),
            None => String::new(),
        };
        let input: String = input.chars().take(160).collect();
        Some(format!("{decision}: {reason}: {input}"))
    })
    .collect();
    let keep = found.len().saturating_sub(HOOK_TAIL);
    found.drain(..keep);
    found
}

/// What the runner's checkpoint says.
pub(crate) fn facts(
    s: &Stopping<'_>,
    git: &GitState,
    push_note: &str,
    branch: &str,
    why_runner: &str,
) -> Facts {
    let st = s.state;
    Facts {
        summary: format!(
            "{} round(s) run, {} turns, about ${:.2} estimated; HEAD was on {}.",
            st.round,
            st.turns,
            st.cost_usd,
            git.branch.as_deref().unwrap_or("an unknown branch")
        ),
        detail: st
            .detail
            .clone()
            .unwrap_or_else(|| "no detail recorded".to_owned()),
        next: next_step(s.reason, s.auth, &s.names.id, branch),
        push_note: push_note.to_owned(),
        commits: git.commits.clone(),
        dirty: git.dirty.clone(),
        hook: hook_record(s.layout),
        log_tail: tail(&s.layout.runner_log(), LOG_TAIL),
        why_runner: why_runner.to_owned(),
    }
}
