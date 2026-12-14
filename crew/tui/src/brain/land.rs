//! One write, landed: lock crew's clone, then fetch, reset, re-apply,
//! scan, commit and push until the push goes through, the remote stops
//! answering, or the attempts run out (`crew/docs/research/brains.md`,
//! "The loop").

use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::apply::{self, Applied};
use super::git::Clone;
use super::scan::{Hit, Scanner};
use super::write::{BrainTiming, Caller, Outcome};
use super::Change;
use crate::config::Brain;
use crate::state::StateDir;

/// How one write ended, before it is audited.
#[derive(Debug)]
pub(super) enum Step {
    /// Landed, or upstream already had it.
    Done(Outcome),
    /// Not landed; worth retrying later (outbox). `attempts` used.
    GiveUp { reason: String, attempts: u32 },
    /// The scan found something; nothing kept.
    Secret(Vec<Hit>),
    /// The scan could not run; nothing written.
    ScanFailed(String),
    /// The lead must re-read and resend. `note`: the note's path in the
    /// brain, for `brain show`.
    Conflict { message: String, note: String },
    /// Something in the brain is not what a write may touch.
    Invalid(String),
}

/// `<name>-<sha8>` for a remote: the clone's folder and lock name.
pub(super) fn repo_key(remote: &str) -> String {
    let trimmed = remote.trim_end_matches('/').trim_end_matches(".git");
    let name: String = trimmed
        .rsplit(['/', ':'])
        .next()
        .unwrap_or("brain")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(40)
        .collect();
    let hash: String = crate::prompts::sha256_hex(remote).chars().take(8).collect();
    format!("{}-{hash}", if name.is_empty() { "brain" } else { &name })
}

/// Holds `brain/<repo>.lock` (flock) until dropped.
pub(super) struct RepoLock(#[allow(dead_code)] File);

pub(super) fn lock(
    state: &StateDir,
    key: &str,
    wait: Duration,
) -> Result<Option<RepoLock>, String> {
    let path = state
        .dir("brain")
        .map_err(|e| format!("state folder: {e}"))?
        .join(format!("{key}.lock"));
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(&path)
        .map_err(|e| format!("lock {}: {e}", path.display()))?;
    let deadline = Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(RepoLock(file))),
            Err(std::fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(std::fs::TryLockError::Error(e)) => return Err(format!("lock: {e}")),
        }
    }
}

/// The pause after the `attempt`-th rejected push: base × 2^(attempt-1),
/// capped, plus up to one base of random jitter.
pub(super) fn backoff(timing: &BrainTiming, attempt: u32) -> Duration {
    let exp = timing
        .base
        .saturating_mul(1_u32 << attempt.saturating_sub(1).min(16));
    let jitter_ms = u64::from(uuid::Uuid::new_v4().as_bytes()[0]) * 4;
    let base_ms = u64::try_from(timing.base.as_millis())
        .unwrap_or(u64::MAX)
        .max(1);
    exp.min(timing.cap) + Duration::from_millis(jitter_ms % base_ms)
}

/// Everything [`land`] needs.
pub(super) struct Job<'a> {
    pub state: &'a StateDir,
    pub brain: &'a Brain,
    pub changes: &'a [Change],
    pub caller: &'a Caller,
    pub scanner: &'a dyn Scanner,
    pub email_allowlist: &'a [String],
    pub today: String,
    pub timing: BrainTiming,
}

/// Lands one write.
pub(super) fn land(job: &Job<'_>) -> Step {
    let key = repo_key(&job.brain.remote);
    let held = match lock(job.state, &key, job.timing.lock_wait) {
        Ok(Some(l)) => l,
        Ok(None) => {
            return Step::GiveUp {
                reason: format!(
                    "another write held crew's clone of the brain repo for {}s",
                    job.timing.lock_wait.as_secs()
                ),
                attempts: 0,
            }
        }
        Err(e) => return give_up(e, 0),
    };
    let dir = match job.state.dir("brain/clone") {
        Ok(d) => d.join(&key),
        Err(e) => return give_up(format!("state folder: {e}"), 0),
    };
    let clone = match Clone::open(dir, &job.brain.remote) {
        Ok(c) => c,
        Err(e) => return give_up(format!("clone the brain repo: {e}"), 0),
    };
    let step = attempts(job, &clone);
    if !matches!(step, Step::Done(_)) {
        let _ = clone.clean();
    }
    drop(held);
    step
}

fn give_up(reason: String, attempts: u32) -> Step {
    Step::GiveUp { reason, attempts }
}

fn attempts(job: &Job<'_>, clone: &Clone) -> Step {
    let mut last = String::new();
    // One more round than pushes allowed: it only checks whether the last
    // "failed" push landed after all (research, P3).
    for attempt in 1..=job.timing.attempts + 1 {
        if let Err(e) = clone.reset_to_origin() {
            return give_up(format!("fetch from the brain repo: {e}"), attempt);
        }
        let touched = match apply_all(job, clone) {
            Ok(t) => t,
            Err(step) => return step,
        };
        let changed = match clone.changed(&touched) {
            Ok(c) => c,
            Err(e) => return give_up(format!("git status: {e}"), attempt),
        };
        if touched.is_empty() || !changed {
            return Step::Done(Outcome::AlreadyUpstream);
        }
        if attempt > job.timing.attempts {
            break;
        }
        if let Err(e) = clone.stage(&touched) {
            return give_up(format!("git add: {e}"), attempt);
        }
        match job
            .scanner
            .scan(&clone.dir, job.email_allowlist, job.state.root())
        {
            Ok(hits) if hits.is_empty() => {}
            Ok(hits) => {
                forget(clone);
                return Step::Secret(hits);
            }
            Err(e) => {
                forget(clone);
                return Step::ScanFailed(e);
            }
        }
        let commit = match clone.commit(&message(job), &touched) {
            Ok(c) => c,
            Err(e) => return give_up(format!("git commit: {e}"), attempt),
        };
        match clone.push() {
            Ok(()) => {
                return Step::Done(Outcome::Pushed {
                    commit,
                    attempts: attempt,
                })
            }
            Err(e) if e.is_race() => {
                last = e.to_string();
                std::thread::sleep(backoff(&job.timing, attempt));
            }
            Err(e) => return give_up(format!("push: {e}"), attempt),
        }
    }
    give_up(
        format!(
            "the brain repo moved on before each of {} pushes ({last})",
            job.timing.attempts
        ),
        job.timing.attempts,
    )
}

/// After a scan hit: the working tree back to upstream, and the blobs
/// `git add` stored for the refused text pruned, so nothing is kept.
fn forget(clone: &Clone) {
    let _ = clone.clean();
    let _ = clone.git(&["prune", "--expire=now"]);
}

fn message(job: &Job<'_>) -> String {
    let c = job.caller;
    let lead = match c.task.as_deref().and_then(|t| t.split('-').next()) {
        Some(n) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => {
            format!("{}/{n}", c.project)
        }
        _ => c.project.clone(),
    };
    let mut text = format!(
        "{}\n\ncrew-lead: {lead}\n",
        super::subject(&job.brain.name, job.changes)
    );
    if let Some(s) = &c.session {
        let _ = writeln!(text, "crew-session: {}", crate::names::clean(s, 80));
    }
    text
}

/// The brain's folder in the clone, refusing a symlinked or missing one.
fn brain_root(job: &Job<'_>, clone: &Clone) -> Result<(PathBuf, String), Step> {
    brain_dir(job.brain, clone).map_err(Step::Invalid)
}

/// The brain's folder in `clone` and its path prefix in the repo
/// (`<subdir>/`, or empty), refusing a symlinked or missing one.
pub(super) fn brain_dir(brain: &Brain, clone: &Clone) -> Result<(PathBuf, String), String> {
    let sub = brain.subdir.as_deref().unwrap_or("").trim_matches('/');
    if sub.split('/').any(|p| p == "..") {
        return Err(format!("[[brains]] `{}` subdir has `..`", brain.name));
    }
    let root = if sub.is_empty() {
        clone.dir.clone()
    } else {
        clone.dir.join(sub)
    };
    no_symlinks(&clone.dir, sub)?;
    if !root.is_dir() {
        return Err(format!(
            "the brain `{}` has no folder `{sub}` in its repo",
            brain.name
        ));
    }
    let prefix = if sub.is_empty() {
        String::new()
    } else {
        format!("{sub}/")
    };
    Ok((root, prefix))
}

/// Refuses when any existing part of `rel` under `base` is a symlink.
fn no_symlinks(base: &Path, rel: &str) -> Result<(), String> {
    let mut p = base.to_path_buf();
    for part in rel.split('/').filter(|s| !s.is_empty()) {
        p.push(part);
        if std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(format!(
                "`{rel}` goes through a symlink in the brain; crew never writes through one"
            ));
        }
    }
    Ok(())
}

fn read_note(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("read {}: {e}", path.display())),
    }
}

fn write_note(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir: {e}"))?;
    }
    std::fs::write(path, text).map_err(|e| format!("write {}: {e}", path.display()))
}

/// Re-applies every change to the fresh tree. Returns the touched paths,
/// relative to the clone.
fn apply_all(job: &Job<'_>, clone: &Clone) -> Result<Vec<String>, Step> {
    let (root, prefix) = brain_root(job, clone)?;
    let mut touched: Vec<String> = Vec::new();
    let mut touch = |rel: &str| {
        let full = format!("{prefix}{rel}");
        if !touched.contains(&full) {
            touched.push(full);
        }
    };
    for c in job.changes {
        no_symlinks(&root, &c.path).map_err(Step::Invalid)?;
        let file = root.join(&c.path);
        let upstream = read_note(&file).map_err(Step::Invalid)?;
        match apply::apply_change(c, upstream.as_deref(), &job.today) {
            Applied::Write(text) => {
                write_note(&file, &text).map_err(Step::Invalid)?;
                touch(&c.path);
            }
            Applied::Same => {}
            Applied::Conflict(message) => {
                return Err(Step::Conflict {
                    message,
                    note: c.path.clone(),
                })
            }
        }
        for h in &c.hubs {
            no_symlinks(&root, &h.hub).map_err(Step::Invalid)?;
            let hub = root.join(&h.hub);
            let Some(text) = read_note(&hub).map_err(Step::Invalid)? else {
                return Err(Step::Invalid(format!(
                    "hub `{}` is not in the brain; link an existing hub",
                    h.hub
                )));
            };
            if let Some(next) =
                apply::add_hub_link(&text, apply::stem(&c.path), &h.summary, &job.today)
            {
                write_note(&hub, &next).map_err(Step::Invalid)?;
                touch(&h.hub);
            }
        }
    }
    Ok(touched)
}
