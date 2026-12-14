//! The graceful stop (`sandbox/docs/design.md`, "What every stop does"):
//! every stop reason ends the same way, before teardown.
//!
//! ```text
//! read /work ─▶ checkpoint this round? ── no ─▶ agent able? ── yes ─▶ one short claude -p turn
//!                  │ yes                          │ no                   (policy hook as always)
//!                  ▼                              ▼                         │ no valid draft
//!             the agent's  ◀──────────────── runner's own (state, log, hook record, git) ◀┘
//!                  │
//! WIP commit ─▶ push HEAD to sandbox/<id>/… (already on origin ─▶ nothing to push;
//!               no token or GitHub blocked ─▶ skip, out/wip.bundle)
//!            ─▶ stamp branch/head/stop_reason ─▶ checkpoint.md + checkpoints/NNN.md ─▶ report
//! ```
//!
//! Nothing here can stop the teardown: each step's failure is logged and
//! said in the checkpoint, and the runner tears down whatever this returns.

use std::fs::{self, File};
use std::io::Write;
use std::sync::atomic::Ordering;
use std::time::Duration;

use super::checkpoint::{self, Stamp};
use super::creds::env_args;
use super::engine::{claude_cmd, exec_args, PODMAN};
use super::hooks::{OnStop, StopReport, Stopping};
use super::notes;
use super::signals;
use super::stack;
use super::wip;
use crate::budget::{Limits, Tracker};
use crate::image::Exec;
use crate::stop::StopReason;
use crate::stream::Service;

/// The checkpoint turn's cap (the design allows up to 5 minutes; `stop`
/// waits for the whole stop).
pub(crate) const TURN_TIMEOUT: Duration = Duration::from_mins(3);
/// The push's cap.
pub(crate) const PUSH_TIMEOUT: Duration = Duration::from_mins(2);
/// Turns the checkpoint turn may take: read, write, done.
pub(crate) const TURN_MAX_TURNS: u32 = 6;

/// The stop the runner uses: checkpoint turn, runner fallback, WIP push.
#[derive(Debug, Clone)]
pub(crate) struct Graceful {
    pub turn_timeout: Duration,
    pub push_timeout: Duration,
    pub max_turns: u32,
}

impl Default for Graceful {
    fn default() -> Self {
        Self {
            turn_timeout: TURN_TIMEOUT,
            push_timeout: PUSH_TIMEOUT,
            max_turns: TURN_MAX_TURNS,
        }
    }
}

impl OnStop for Graceful {
    fn on_stop(&mut self, mut s: Stopping<'_>) -> StopReport {
        let mut report = StopReport::default();
        let round = s.state.round;
        let git = wip::read(s.rt, s.names, s.layout, s.base);
        if let Err(e) = &git {
            s.log.line(&format!("stop: can't read /work: {e}"));
        }
        let before = git.clone().unwrap_or_default();
        let named = std::fs::read_to_string(s.layout.plan())
            .ok()
            .and_then(|t| beagle_sandbox_policy::stack::Plan::parse(&t).ok())
            .map(|p| p.named_branches())
            .unwrap_or_default();
        let branch = wip::branch_for(&s.names.id, before.branch.as_deref(), s.base, &named);

        signals::take_checkpoint(s.layout, round);
        let mut draft = this_rounds_checkpoint(&s, round);
        if draft.is_err() {
            draft = match why_agent_cant(&s, git.is_ok()) {
                Some(why) => Err(why),
                None => self.turn(&mut s, &branch, &mut report),
            };
        }
        if let Err(why) = &draft {
            s.log
                .line(&format!("stop: the runner writes the checkpoint ({why})"));
        }

        let (pushed, note) = self.push(&mut s, git.is_ok(), &branch);
        s.log.line(&format!("stop: {note}"));
        let stack = stack::read(&s.layout.out(), &s.names.id, s.repo);
        s.log.line(&format!("stop: {}", stack::summary(&stack)));
        let after = git
            .is_ok()
            .then(|| wip::read(s.rt, s.names, s.layout, s.base).ok())
            .flatten()
            .unwrap_or_else(|| before.clone());
        let stamp = Stamp {
            sandbox: s.names.id.clone(),
            attempt: notes::attempt(s.layout),
            iteration: round,
            time: crate::now_rfc3339(),
            stop_reason: s.reason.as_str().to_owned(),
            branch: pushed.clone().unwrap_or(branch),
            head: after.head.clone(),
            stack: stack.clone(),
        };
        let (text, by) = match draft.and_then(|d| checkpoint::stamp(&d, &stamp, &note)) {
            Ok(text) => (text, "agent"),
            Err(why) => {
                let facts = notes::facts(&s, &before, &note, &stamp.branch, &why);
                (checkpoint::fallback(&stamp, &facts), "runner")
            }
        };
        let numbered = s.layout.checkpoints().join(format!("{round:03}.md"));
        let saved = beagle_utils::fs::write_atomic(s.layout.checkpoint(), text.as_bytes())
            .and_then(|()| beagle_utils::fs::write_atomic(numbered, text.as_bytes()));
        match saved {
            Ok(()) => {
                s.log
                    .line(&format!("stop: checkpoint saved (written by the {by})"));
                report.checkpoint = Some(s.layout.checkpoint().display().to_string());
                report.checkpoint_by = Some(by);
            }
            Err(e) => s
                .log
                .line(&format!("stop: couldn't save the checkpoint: {e}")),
        }
        report.pushed = pushed;
        report.stack = stack;
        report.push_note = Some(note);
        report
    }
}

/// A valid checkpoint the agent saved this round (`checkpoints/NNN.md`).
fn this_rounds_checkpoint(s: &Stopping<'_>, round: u32) -> Result<String, String> {
    let path = s.layout.checkpoints().join(format!("{round:03}.md"));
    let text = fs::read_to_string(path).map_err(|_| "no checkpoint this round".to_owned())?;
    checkpoint::validate(&text)
        .map(|()| text)
        .map_err(|e| format!("this round's checkpoint is invalid: {e}"))
}

/// Why the agent can't take the checkpoint turn, `None` when it can.
fn why_agent_cant(s: &Stopping<'_>, reachable: bool) -> Option<String> {
    if s.hard {
        Some("the run was stopped hard (a signal, or Claude stopped answering)".to_owned())
    } else if s.reason == StopReason::BlockedAuth && s.auth == Some(Service::Claude) {
        Some("Claude's credential failed, so the agent can't run".to_owned())
    } else if !reachable {
        Some("the agent container can't be reached".to_owned())
    } else if s.state.round == 0 {
        Some("no round ran".to_owned())
    } else {
        None
    }
}

impl Graceful {
    /// The checkpoint turn: one short `claude -p` through the same policy
    /// hook as every round. `Ok` is a valid draft.
    fn turn(
        &self,
        s: &mut Stopping<'_>,
        branch: &str,
        report: &mut StopReport,
    ) -> Result<String, String> {
        let draft_path = s.layout.out().join("checkpoint.md");
        let _ = fs::remove_file(&draft_path);
        let max = self.max_turns.to_string();
        let full = claude_cmd(s.claude);
        let mut cmd: Vec<&str> = full.iter().map(String::as_str).collect();
        cmd.extend(["--max-turns", &max]);
        let exec = Exec {
            args: exec_args(s.names, &env_args(s.env), &cmd),
            env: s.env.to_vec(),
            stdin: notes::turn_prompt(s, branch),
            stderr: Some(s.layout.exec_stderr()),
        };
        s.log.line("stop: asking the agent for its checkpoint");
        let deadline = s.clock.elapsed() + self.turn_timeout;
        let mut tracker = Tracker::new(Limits::default());
        let mut file = File::create(s.layout.logs().join("checkpoint-turn.jsonl")).ok();
        let mut out_of_time = false;
        let (clock, signal, log) = (s.clock, s.signal, s.log);
        let code = s.rt.stream(PODMAN, &exec, &mut |line| {
            if let Some(line) = line {
                if let Some(f) = file.as_mut() {
                    let _ = writeln!(f, "{line}");
                }
                tracker.observe(line);
                if let Some(note) = signals::narrate(line) {
                    log.line(&note);
                }
            }
            if clock.elapsed() >= deadline || signal.load(Ordering::Relaxed) {
                out_of_time = true;
            }
            !out_of_time && tracker.auth_failure.is_none()
        });
        report.turns = tracker.turns;
        report.cost_usd = tracker.cost_usd;
        if let Some(why) = signals::hook_stop(s.layout) {
            s.log.line(&format!(
                "stop: the hook stopped a command in the checkpoint turn: {why}"
            ));
        }
        signals::archive_hook_log(s.layout);
        if let Err(e) = code {
            return Err(format!("the checkpoint turn couldn't start: {e}"));
        }
        if out_of_time {
            return Err(format!(
                "the checkpoint turn was cut at {} s",
                self.turn_timeout.as_secs()
            ));
        }
        if let Some(why) = tracker.auth_failure {
            return Err(format!("the checkpoint turn hit an auth failure: {why}"));
        }
        let text = fs::read_to_string(&draft_path)
            .map_err(|_| "the agent wrote no checkpoint in its last turn".to_owned())?;
        checkpoint::validate(&text)
            .map_err(|e| format!("the agent's checkpoint is invalid: {e}"))?;
        Ok(text)
    }

    /// The WIP commit and push. Returns the branch pushed and what
    /// happened, for the log and the checkpoint.
    fn push(
        &self,
        s: &mut Stopping<'_>,
        reachable: bool,
        branch: &str,
    ) -> (Option<String>, String) {
        if !reachable {
            return (
                None,
                "Not pushed: /work couldn't be read (the container is gone).".to_owned(),
            );
        }
        let message = format!(
            "WIP: sandbox {} stopped ({})\n\n{}\n\nCommitted by the runner at the stop; checkpoint.md says what is next.",
            s.names.id,
            s.reason,
            s.state.detail.as_deref().unwrap_or("")
        );
        let mut problems = Vec::new();
        match wip::commit(s.rt, s.names, s.layout, s.env, &message) {
            Ok(true) => s.log.line("stop: committed the uncommitted work as WIP"),
            Ok(false) => {}
            Err(e) => problems.push(e),
        }
        let has_token = s.env.iter().any(|(n, _)| n == wip::TOKEN_VAR);
        let skip = if s.reason == StopReason::BlockedAuth && s.auth == Some(Service::Github) {
            Some("GitHub's credential failed (blocked_auth)")
        } else if !has_token {
            Some("no GitHub token (no GitHub login or App stored)")
        } else {
            None
        };
        if wip::on_origin(s.rt, s.names, s.layout, branch) {
            let note = format!("Nothing to push: `{branch}` is up to date on origin.");
            return (Some(branch.to_owned()), with(note, &problems));
        }
        let mut note = match skip {
            Some(why) => format!("Not pushed: {why}."),
            None => match self.push_now(s, branch) {
                Ok(()) => {
                    let note = format!("WIP pushed to `{branch}`.");
                    return (Some(branch.to_owned()), with(note, &problems));
                }
                Err(e) => format!("Push to `{branch}` failed: {e}."),
            },
        };
        note.push_str(match wip::bundle(s.rt, s.names, s.layout, s.base) {
            Some(_) => " The commits are saved in out/wip.bundle.",
            None => " No commits beyond the base to save.",
        });
        (None, with(note, &problems))
    }

    fn push_now(&self, s: &mut Stopping<'_>, branch: &str) -> Result<(), String> {
        let args = wip::push_args(branch);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let clock = s.clock;
        let deadline = clock.elapsed() + self.push_timeout;
        let mut go = || clock.elapsed() < deadline;
        match wip::git(s.rt, s.names, s.layout, s.env, &args, &mut go)? {
            (Some(0), _) => Ok(()),
            (None, _) => Err(format!("cut at {} s", self.push_timeout.as_secs())),
            (Some(code), _) => Err(format!(
                "exit {code}: {}",
                notes::tail(&s.layout.exec_stderr(), 2).join(" / ")
            )),
        }
    }
}

fn with(mut note: String, problems: &[String]) -> String {
    for p in problems {
        note.push(' ');
        note.push_str(p);
        note.push('.');
    }
    note
}
