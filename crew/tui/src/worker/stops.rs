//! A sandboxed worker stopped: crew notices it (a `sandbox` spool event,
//! or the watcher's poll of running workers, which also catches `killed`,
//! which sends no event) and acts by the design's table
//! (`crew/docs/design.md`, "Stop handling"):
//!
//! | Stop | Action |
//! |---|---|
//! | `done` | tell the lead (summary, PRs, checkpoint) |
//! | `blocked_auth`, `critical_command` | block the task for the user, tell the lead; never resumed |
//! | `killed` after `stop --all` | record only |
//! | a second `no_progress` on the task | block for the user, tell the lead |
//! | in `[workers.sandbox] auto_resume`, under `max_auto_resumes` | resume, tell the lead |
//! | in `auto_resume`, cap reached | block for the user, tell the lead |
//! | anything else | tell the lead (reason, summary, checkpoint); it decides |
//!
//! Each stop is handled once per (sandbox id, attempt). Every text from the
//! run is cleaned and cut before it reaches a pane or scout. The lead's
//! line is saved with the stop and typed only when the lead is free
//! (`tell.rs`).

use beagle_utils::events::Record;
use serde_json::json;

use super::{set_workers, task_key, used, workers, Worker, MAX_SUMMARY, RUNNING};
use crate::config::SandboxWorkers;
use crate::lead::{Crew, Report};
use crate::names::clean;
use crate::ports::SandboxRun;
use crate::system::valid_sandbox_id;

/// One settled stop of a run.
#[derive(Clone, Copy)]
struct Stop<'a> {
    run: &'a SandboxRun,
    attempt: u32,
    reason: &'a str,
}

/// What crew does about one stop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Nothing but the record (crew stopped it).
    Record,
    /// Tell the lead it finished.
    Done,
    /// Resume it, then tell the lead.
    AutoResume,
    /// Block the task for the user and tell the lead; `why` for both.
    Escalate {
        /// One line: why it can't go on without the user.
        why: String,
    },
    /// Tell the lead; it answers in `## Decisions` and resumes, or blocks.
    Lead,
}

/// The table: what to do about `w` stopping for `reason`. `all` is the
/// lead's workers with this stop already counted (`no_progress`).
pub fn decide(reason: &str, w: &Worker, all: &[Worker], cfg: &SandboxWorkers) -> Action {
    match reason {
        "done" => return Action::Done,
        "blocked_auth" => {
            return Action::Escalate {
                why: "a credential is missing or refused; crew never resumes this".to_owned(),
            }
        }
        "critical_command" => {
            return Action::Escalate {
                why: "it tried a forbidden command; crew never resumes this".to_owned(),
            }
        }
        "killed" if w.stop_requested.is_some() => return Action::Record,
        _ => {}
    }
    let key = task_key(&w.task);
    if reason == "no_progress" {
        let seen: u32 = all
            .iter()
            .filter(|o| task_key(&o.task) == key)
            .map(|o| o.no_progress)
            .sum();
        if seen >= 2 {
            return Action::Escalate {
                why: "a second no_progress on this task".to_owned(),
            };
        }
    }
    if cfg.auto_resume.iter().any(|r| r == reason) {
        let (resumes, _) = used(all, &w.task);
        if resumes >= cfg.max_auto_resumes {
            return Action::Escalate {
                why: format!(
                    "crew's cap is reached: {resumes} of {} resumes for task {key}",
                    cfg.max_auto_resumes
                ),
            };
        }
        return Action::AutoResume;
    }
    Action::Lead
}

/// The stop a run's `state.json` shows, once it has settled: `(attempt,
/// reason)`. A run still tearing down (`stopping`) isn't settled; one
/// whose runner is gone without a reason `crashed`; one that couldn't
/// start `failed`.
fn settled(run: &SandboxRun, pid_alive: impl Fn(u32) -> bool) -> Option<(u32, String)> {
    let reason = match (run.status.as_str(), &run.stop_reason) {
        ("stopped", Some(r)) => r.clone(),
        ("failed", _) => "failed".to_owned(),
        ("starting" | "running" | "stopping", _) if run.pid != 0 && !pid_alive(run.pid) => {
            "crashed".to_owned()
        }
        _ => return None,
    };
    Some((run.attempt, reason))
}

impl Crew<'_> {
    /// A `sandbox` spool event: if it is about one of crew's workers,
    /// handle its stop. Lines for the watcher's log.
    pub fn worker_event(&self, event: &Record) -> Report {
        if event.kind == "started" || !valid_sandbox_id(&event.project) {
            return Vec::new();
        }
        let owner = self.state.lead_projects().into_iter().find(|p| {
            self.state
                .read_lead(p)
                .ok()
                .flatten()
                .is_some_and(|rec| workers(&rec).iter().any(|w| w.sandbox_id == event.project))
        });
        owner.map_or_else(Vec::new, |p| self.check_workers(&p, Some(&event.project)))
    }

    /// Every lead's running workers: handles stops the spool didn't carry
    /// (`killed`, a runner that died, an event read before teardown ended).
    pub fn poll_workers(&self) -> Report {
        self.state
            .lead_projects()
            .iter()
            .flat_map(|p| self.check_workers(p, None))
            .collect()
    }

    /// `project`'s running workers (or just `only`): any that stopped is
    /// handled. Skips a project whose lock is busy; the next poll retries.
    fn check_workers(&self, project: &str, only: Option<&str>) -> Report {
        let mut out = Vec::new();
        let Ok(Some(_lock)) = self.state.try_lock(project) else {
            return out;
        };
        let Ok(Some(mut rec)) = self.state.read_lead(project) else {
            return out;
        };
        let mut all = workers(&rec);
        for i in 0..all.len() {
            let w = &all[i];
            if w.status != RUNNING || only.is_some_and(|id| id != w.sandbox_id) {
                continue;
            }
            let Some(run) = self.host.sandbox_state(std::path::Path::new(&w.run_dir)) else {
                continue;
            };
            let Some((attempt, reason)) = settled(&run, |pid| self.host.pid_alive(pid)) else {
                continue;
            };
            if all[i].handled.contains(&attempt) {
                continue;
            }
            let stop = Stop {
                run: &run,
                attempt,
                reason: &reason,
            };
            let line = self.handle_stop(project, &mut all, i, &stop, &mut out);
            all[i].untold.extend(line);
            // Saved after each stop, with its line for the lead, so a
            // later failure can't repeat the stop or lose the line.
            set_workers(&mut rec, &all);
            if let Err(e) = self.state.write_lead(&rec) {
                out.push(format!("{project}: {e}"));
            }
        }
        self.tell_lead(&mut rec, &mut out);
        out
    }

    /// One stop: record it, then act by [`decide`]. Returns the line for
    /// the lead's pane, if any.
    fn handle_stop(
        &self,
        project: &str,
        all: &mut [Worker],
        i: usize,
        stop: &Stop<'_>,
        out: &mut Report,
    ) -> Option<String> {
        let Stop {
            run,
            attempt,
            reason,
        } = *stop;
        {
            let w = &mut all[i];
            w.handled.push(attempt);
            w.attempts = attempt;
            reason.clone_into(&mut w.status);
            if reason == "no_progress" {
                w.no_progress += 1;
            }
        }
        let w = all[i].clone();
        let id = &w.sandbox_id;
        self.audit(
            "worker.stop_seen",
            project,
            None,
            "ok",
            json!({ "sandbox_id": id, "attempt": attempt, "reason": reason, "task": w.task }),
        );
        out.push(format!(
            "{project}: worker sbx-{id} stopped: {reason} (attempt {attempt})"
        ));
        let summary = run
            .detail
            .as_deref()
            .map_or_else(|| "none".to_owned(), |d| clean(d, MAX_SUMMARY));
        let checkpoint = run
            .checkpoint
            .as_deref()
            .map_or_else(|| "none".to_owned(), |c| clean(c, 200));
        let line =
            match decide(reason, &w, all, &self.config.workers.sandbox) {
                Action::Record => return None,
                Action::Done => {
                    let prs: Vec<String> = run.prs.iter().take(5).map(|u| clean(u, 120)).collect();
                    format!(
                    "[crew] Worker sbx-{id} done: {summary}. PRs: {}. Checkpoint: {checkpoint}. \
                     Check the done-when and the draft PRs; marking them ready is the user's.",
                    if prs.is_empty() { "none".to_owned() } else { prs.join(" ") }
                )
                }
                Action::AutoResume => match self.auto_resume(project, &mut all[i], reason) {
                    Ok(n) => format!(
                        "[crew] Worker sbx-{id} stopped: {reason}. Crew resumed it ({n} of {} \
                     resumes for task {}). Summary: {summary}. Checkpoint: {checkpoint}.",
                        self.config.workers.sandbox.max_auto_resumes,
                        task_key(&w.task)
                    ),
                    Err(e) => {
                        self.escalate(project, &w, reason, &format!("the resume failed: {e}"), out)
                    }
                },
                Action::Escalate { why } => self.escalate(project, &w, reason, &why, out),
                Action::Lead => format!(
                    "[crew] Worker sbx-{id} stopped: {reason}. Summary: {summary}. Checkpoint: \
                 {checkpoint}. Answer in the plan's ## Decisions and run `beagle crew worker \
                 resume {id} --plan <edited plan>`, or block the task for the user."
                ),
            };
        Some(line)
    }

    /// Resumes `w` by itself (the watcher), counting it. Returns the
    /// task's resumes so far.
    fn auto_resume(&self, project: &str, w: &mut Worker, reason: &str) -> Result<u32, String> {
        let id = w.sandbox_id.clone();
        if self.state.stop_latched() {
            return Err("the kill switch (STOP) is on".to_owned());
        }
        let result = self.host.sandbox_resume(&id, None);
        self.audit(
            "worker.resume",
            project,
            None,
            if result.is_ok() { "ok" } else { "error" },
            json!({ "sandbox_id": id, "task": w.task, "reason": reason, "auto": true }),
        );
        result?;
        w.auto_resumes += 1;
        w.attempts += 1;
        RUNNING.clone_into(&mut w.status);
        Ok(w.auto_resumes + w.resumes)
    }

    /// Blocks `w`'s task with a one-line question for the user and returns
    /// the lead's line. Audited as `worker.escalated`.
    fn escalate(
        &self,
        project: &str,
        w: &Worker,
        reason: &str,
        why: &str,
        out: &mut Report,
    ) -> String {
        let id = &w.sandbox_id;
        let why = clean(why, 200);
        let question = clean(
            &format!(
                "Sandbox worker sbx-{id} stopped: {reason} ({why}). Fix what it needs, then \
                 resume it yourself (`beagle sandbox resume {id} --detach`, `--plan` for an \
                 edited plan), or tell the lead to drop it."
            ),
            300,
        );
        let blocked = self.scout.block(project, &w.task, &question);
        if let Err(e) = &blocked {
            out.push(format!("{project}: could not block task {}: {e}", w.task));
        }
        self.audit(
            "worker.escalated",
            project,
            None,
            if blocked.is_ok() { "ok" } else { "error" },
            json!({ "sandbox_id": id, "task": w.task, "reason": reason }),
        );
        format!(
            "[crew] Worker sbx-{id} stopped: {reason} ({why}). Crew blocked task {} for the \
             user; don't resume it yourself.",
            w.task
        )
    }
}
