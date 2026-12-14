//! [`Crew::brain_write`] (a lead's `beagle crew brain write`) and
//! [`Crew::brain_retry_outbox`] (the watcher, after every sweep), with
//! their checks and audit lines: `brain.write`, `brain.refused`,
//! `brain.outbox`. Never in the audit: note text, titles or secrets.

use std::time::Duration;

use serde_json::{json, Value};

use super::land::{self, Job, Step};
use super::outbox::{self, Entry};
use super::scan::Scanner;
use super::{describe, validate, Change};
use crate::config::Brain;
use crate::lead::{Actor, Crew};
use crate::state::rfc3339;

/// How hard one write tries before it goes to the outbox.
#[derive(Debug, Clone, Copy)]
pub struct BrainTiming {
    /// Pushes before giving up.
    pub attempts: u32,
    /// The first pause after a rejected push; it doubles each time.
    pub base: Duration,
    /// The longest pause.
    pub cap: Duration,
    /// How long to wait for crew's clone while another write holds it.
    pub lock_wait: Duration,
}

impl BrainTiming {
    /// A lead's write: 10 pushes, 0.5 s doubling to 30 s, plus jitter
    /// (research found 8 short fixed pauses too few under load).
    pub fn write() -> Self {
        Self {
            attempts: 10,
            base: Duration::from_millis(500),
            cap: Duration::from_secs(30),
            lock_wait: Duration::from_secs(120),
        }
    }

    /// An outbox retry inside the watcher's round: short, so a dead remote
    /// can't hold the watcher up; the next sweep tries again.
    pub fn sweep() -> Self {
        Self {
            attempts: 3,
            base: Duration::from_millis(500),
            cap: Duration::from_secs(4),
            lock_wait: Duration::from_secs(5),
        }
    }
}

/// The lead asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    /// Its scout project.
    pub project: String,
    /// Its Claude session.
    pub session: Option<String>,
    /// Its current task (`03-add-retry`).
    pub task: Option<String>,
}

/// A write that didn't fail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Committed and pushed.
    Pushed {
        /// The commit.
        commit: String,
        /// Pushes it took.
        attempts: u32,
    },
    /// Upstream already had every change.
    AlreadyUpstream,
    /// Not landed yet: saved to the outbox, retried after every sweep.
    Queued {
        /// The outbox entry.
        id: String,
        /// Why it didn't land.
        reason: String,
    },
}

impl Crew<'_> {
    /// The lead running this command: the lead session among its parent
    /// processes, else `BEAGLE_CREW_PROJECT` and `CLAUDE_CODE_SESSION_ID`.
    pub fn brain_caller(&self) -> Result<Caller, String> {
        let ancestors = self.host.ancestors();
        let from_tree = self
            .host
            .presences()
            .into_iter()
            .filter(|p| ancestors.contains(&p.pid) && self.host.pid_alive(p.pid))
            .find_map(|p| {
                self.state
                    .lead_projects()
                    .into_iter()
                    .filter_map(|l| self.state.read_lead(&l).ok().flatten())
                    .find(|r| r.session_id == p.session_id)
            });
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let (project, session) = match from_tree {
            Some(r) => (r.project, Some(r.session_id)),
            None => (
                env("BEAGLE_CREW_PROJECT").ok_or(
                    "no lead found: `beagle crew brain write` runs inside a lead's session \
                     (BEAGLE_CREW_PROJECT is unset)",
                )?,
                env("CLAUDE_CODE_SESSION_ID"),
            ),
        };
        crate::names::check_slug(&project)?;
        let task = self
            .scout
            .project(&project)
            .ok()
            .flatten()
            .and_then(|p| p.current_task);
        Ok(Caller {
            project,
            session,
            task,
        })
    }

    /// `beagle crew brain write --brain <name>`: lands `changes` in the
    /// brain, or queues them in the outbox. `Err`: refused or a conflict,
    /// with what the lead should do.
    pub fn brain_write(
        &self,
        brain: &str,
        changes: &[Change],
        caller: &Caller,
        scanner: &dyn Scanner,
        timing: BrainTiming,
    ) -> Result<Outcome, String> {
        let refuse = |reason: &str, message: String| {
            self.brain_refused(caller, brain, reason, Value::Null);
            Err(format!("brain_refused: {message}"))
        };
        if self.actor != Actor::Lead {
            return refuse(
                "role",
                format!(
                    "only a lead writes brains (from its own session); a {} may not",
                    self.actor.as_str()
                ),
            );
        }
        if let Err(e) = validate(changes) {
            return refuse("invalid", e);
        }
        let Some(target) = self.writable(&caller.project, brain) else {
            return refuse(
                "allowlist",
                format!(
                    "project `{}` may not write the brain `{brain}` (crew.toml [projects.{}] \
                     brains); put the lesson in the task's Outcome instead",
                    caller.project, caller.project
                ),
            );
        };
        if let Err(e) = scanner.ready() {
            return refuse("no_scanner", e);
        }
        let step = self.land(target, changes, caller, scanner, timing);
        self.settle(target, changes, caller, step, None)
    }

    /// Retries every outbox entry once (the watcher, after a sweep).
    /// Lines for the watcher's log.
    pub fn brain_retry_outbox(&self, scanner: &dyn Scanner, timing: BrainTiming) -> Vec<String> {
        let (entries, mut log) = outbox::list(&self.state);
        if entries.is_empty() {
            return log;
        }
        if let Err(e) = scanner.ready() {
            log.push(format!(
                "brain outbox: {} write(s) waiting; {e}",
                entries.len()
            ));
            return log;
        }
        for entry in entries {
            let caller = Caller {
                project: entry.project.clone(),
                session: entry.session.clone(),
                task: entry.task.clone(),
            };
            let Some(target) = self.writable(&entry.project, &entry.brain) else {
                outbox::remove(&self.state, &entry.id);
                self.brain_refused(&caller, &entry.brain, "allowlist", json!(entry.id));
                log.push(format!(
                    "brain outbox {}: `{}` may no longer write `{}`; dropped",
                    entry.id, entry.project, entry.brain
                ));
                continue;
            };
            let changes = entry.changes.clone();
            let step = self.land(target, &changes, &caller, scanner, timing);
            let line = match self.settle(target, &changes, &caller, step, Some(entry)) {
                Ok(o) => format!("brain outbox: {}", describe(&o)),
                Err(e) => format!("brain outbox: {e}"),
            };
            log.push(line);
        }
        log
    }

    fn writable(&self, project: &str, brain: &str) -> Option<&Brain> {
        self.config
            .writable_brains(project)
            .into_iter()
            .find(|b| b.name == brain)
    }

    fn land(
        &self,
        brain: &Brain,
        changes: &[Change],
        caller: &Caller,
        scanner: &dyn Scanner,
        timing: BrainTiming,
    ) -> Step {
        let today: String = rfc3339(self.host.now()).chars().take(10).collect();
        land::land(&Job {
            state: &self.state,
            brain,
            changes,
            caller,
            scanner,
            email_allowlist: &self.config.brain_scan.email_allowlist,
            today,
            timing,
        })
    }

    /// Audits how a write ended and keeps or drops its outbox entry.
    /// `queued`: the entry being retried, if any.
    fn settle(
        &self,
        brain: &Brain,
        changes: &[Change],
        caller: &Caller,
        step: Step,
        queued: Option<Entry>,
    ) -> Result<Outcome, String> {
        let from = queued.as_ref().map(|e| e.id.clone());
        let name = brain.name.as_str();
        let drop_queued = || {
            if let Some(id) = &from {
                outbox::remove(&self.state, id);
            }
        };
        match step {
            Step::Done(outcome) => {
                drop_queued();
                let (commit, attempts) = match &outcome {
                    Outcome::Pushed { commit, attempts } => (Some(commit.clone()), *attempts),
                    _ => (None, 0),
                };
                self.audit(
                    "brain.write",
                    &caller.project,
                    caller.session.as_deref(),
                    "ok",
                    json!({ "brain": name, "notes": changes.len(), "commit": commit,
                            "attempts": attempts, "from_outbox": from }),
                );
                Ok(outcome)
            }
            Step::GiveUp { reason, attempts } => {
                self.queue(name, changes, caller, queued, &reason, attempts)
            }
            Step::Secret(hits) => {
                drop_queued();
                let rules: Vec<&str> = hits.iter().map(|h| h.rule.as_str()).collect();
                let files: Vec<&str> = hits.iter().map(|h| h.file.as_str()).collect();
                self.brain_refused(
                    caller,
                    name,
                    "secret",
                    json!({ "rules": rules, "hits": hits.len() }),
                );
                Err(format!(
                    "brain_refused: the secret scan (gitleaks) found {} possible secret(s) \
                     (rules: {}) in {}; nothing was written or kept. Take the secret out (name \
                     where it lives instead) and write again; if it is a false positive, block \
                     your task and ask the user",
                    hits.len(),
                    rules.join(", "),
                    crate::names::clean(&files.join(", "), 300)
                ))
            }
            Step::ScanFailed(e) => {
                // A queued write stays queued: the scan may run next time.
                if let Some(mut entry) = queued {
                    entry.last_error = format!("secret scan: {e}");
                    let _ = outbox::save(&self.state, &entry);
                    return Err(format!(
                        "{}: the secret scan could not run ({e}); kept",
                        entry.id
                    ));
                }
                self.brain_refused(caller, name, "scan_failed", Value::Null);
                Err(format!(
                    "brain_refused: the secret scan could not run ({e}); nothing was written"
                ))
            }
            Step::Conflict { message, note } => {
                drop_queued();
                self.brain_refused(caller, name, "conflict", Value::Null);
                Err(format!(
                    "brain_conflict: {message}. Read the current text with `{} crew brain show \
                     --brain {name} \"{}\"`, rewrite your change on top of it and write again",
                    self.beagle(),
                    crate::names::clean(&note, 240)
                ))
            }
            Step::Invalid(e) => {
                drop_queued();
                self.brain_refused(caller, name, "invalid", Value::Null);
                Err(format!("brain_refused: {e}"))
            }
        }
    }

    /// Saves a write that didn't land to the outbox (a new entry, or the
    /// retried one with its count and error updated).
    fn queue(
        &self,
        name: &str,
        changes: &[Change],
        caller: &Caller,
        queued: Option<Entry>,
        reason: &str,
        attempts: u32,
    ) -> Result<Outcome, String> {
        let retry = queued.is_some();
        let mut entry = queued.unwrap_or_else(|| Entry {
            v: 1,
            id: uuid::Uuid::new_v4().to_string(),
            brain: name.to_owned(),
            project: caller.project.clone(),
            task: caller.task.clone(),
            session: caller.session.clone(),
            queued_at: self.host.now(),
            attempts: 0,
            last_error: String::new(),
            changes: changes.to_vec(),
        });
        entry.attempts += attempts;
        reason.clone_into(&mut entry.last_error);
        let id = entry.id.clone();
        if let Err(e) = outbox::save(&self.state, &entry) {
            return Err(format!("brain write failed ({reason}) and {e}"));
        }
        if !retry {
            self.audit(
                "brain.outbox",
                &caller.project,
                caller.session.as_deref(),
                "queued",
                json!({ "brain": name, "id": id, "notes": changes.len(), "attempts": attempts }),
            );
        }
        Ok(Outcome::Queued {
            id,
            reason: reason.to_owned(),
        })
    }

    fn brain_refused(&self, caller: &Caller, brain: &str, reason: &str, extra: Value) {
        let mut detail = json!({ "brain": crate::names::clean(brain, 40), "reason": reason });
        if !extra.is_null() {
            detail["extra"] = extra;
        }
        self.audit(
            "brain.refused",
            &caller.project,
            caller.session.as_deref(),
            "refused",
            detail,
        );
    }
}
