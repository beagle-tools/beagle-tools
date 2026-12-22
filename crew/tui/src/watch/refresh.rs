//! The refresh queue after an upgrade: `<state>/refresh.json` lists every
//! session that runs the old rules, and the watcher moves them onto the
//! new ones one at a time, each when it is idle (`refresh_step.rs`), so
//! an upgrade needs nothing from the user.
//!
//! ```text
//! upgrade noted (run::tell_upgrade) ──▶ queue: every live lead, then the manager
//!     (stopped, retiring or dead leads, and leads whose project is closed
//!     or has every task closed, aren't queued); a second upgrade
//!     re-queues what the newer crew hasn't refreshed yet
//! refresh_step::step (every live check, never under STOP) ──▶ spawns
//!     `beagle crew refresh <p> | --manager` ──▶ lead::Crew::refresh_*
//!     ──▶ record(): done (with its crew version), busy (queued again),
//!         skipped or failed (why) ──▶ refresh.json
//! ```
//!
//! The file is read and written under `locks/_refresh.lock` (`_` starts no
//! project slug) and written atomically, so it survives the watcher's
//! restarts.

use std::fmt::Write as _;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::lead::{Crew, Refreshed, Report};
use crate::ports::ScoutRow;
use crate::state::{LeadState, Lock, StateDir};

/// The lock around `refresh.json`.
const LOCK: &str = "_refresh";

/// Where an item stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Waiting for its session to be idle.
    Queued,
    /// `beagle crew refresh` runs for it.
    Running,
    /// On a new session.
    Done,
    /// Not refreshed: [`Item::why`].
    Failed,
    /// Nothing to refresh any more (stopped, closed).
    Skipped,
}

/// One session to refresh.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    /// The lead's project; empty for the manager.
    pub project: String,
    /// Where it stands.
    pub status: Status,
    /// When it was queued (Unix seconds).
    pub queued_at: i64,
    /// The running `beagle crew refresh`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// When that started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
    /// The crew version that refreshed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Why it failed or was skipped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// The manager heard that it failed.
    #[serde(default)]
    pub told: bool,
}

impl Item {
    fn new(project: &str, now: i64) -> Self {
        Self {
            project: project.to_owned(),
            status: Status::Queued,
            queued_at: now,
            pid: None,
            started_at: None,
            version: None,
            why: None,
            told: false,
        }
    }

    /// Whether it is a lead's (not the manager's).
    pub fn is_lead(&self) -> bool {
        !self.project.is_empty()
    }

    /// Whether it still waits or runs.
    pub fn open(&self) -> bool {
        matches!(self.status, Status::Queued | Status::Running)
    }

    /// How it is named in a `[crew]` line.
    pub fn who(&self) -> String {
        if self.is_lead() {
            format!("{}'s lead", self.project)
        } else {
            "the manager".to_owned()
        }
    }
}

/// `refresh.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queue {
    /// Format version (1).
    pub v: u32,
    /// The crew version the sessions move onto.
    pub version: String,
    /// The version they ran before.
    pub from: String,
    /// When the upgrade was queued.
    pub queued_at: i64,
    /// The leads in order, then the manager.
    pub items: Vec<Item>,
    /// The manager heard the leads' summary.
    #[serde(default)]
    pub summary_told: bool,
    /// Every item is done and told: kept as the record of this upgrade,
    /// so it is never queued twice.
    #[serde(default)]
    pub finished: bool,
}

impl Queue {
    /// The item for `project` (empty: the manager).
    pub fn item_mut(&mut self, project: &str) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.project == project)
    }

    /// The leads' outcome in a few words: `2 leads (alpha, beta); not
    /// refreshed: gamma (why)`.
    pub fn summary(&self) -> String {
        let leads = || self.items.iter().filter(|i| i.is_lead());
        let done: Vec<&str> = leads()
            .filter(|i| i.status == Status::Done)
            .map(|i| i.project.as_str())
            .collect();
        let mut text = format!(
            "refreshed {} lead{}",
            done.len(),
            if done.len() == 1 { "" } else { "s" }
        );
        if !done.is_empty() {
            let _ = write!(text, " ({})", done.join(", "));
        }
        let failed: Vec<String> = leads()
            .filter(|i| i.status == Status::Failed)
            .map(|i| format!("{} ({})", i.project, i.why.as_deref().unwrap_or("?")))
            .collect();
        if !failed.is_empty() {
            let _ = write!(text, "; not refreshed: {}", failed.join("; "));
        }
        text
    }

    /// Typed into the new manager: it was restarted after an upgrade.
    pub fn manager_brief(&self) -> String {
        format!(
            "[crew] You are the manager, started fresh because crew was upgraded to {}, so \
             you run its new rules; crew {}. Nothing to tell the user about it: run `beagle \
             crew --json` and carry on as your rules say.",
            self.version,
            self.summary()
        )
    }
}

/// `<state>/refresh.json`.
pub fn path(state: &StateDir) -> PathBuf {
    state.root().join("refresh.json")
}

/// Takes `locks/_refresh.lock`.
pub fn lock(state: &StateDir) -> Result<Lock, String> {
    state.lock(LOCK).map_err(|e| format!("lock {LOCK}: {e}"))
}

/// The queue, if any (the caller holds [`lock`]).
pub fn read(state: &StateDir) -> Result<Option<Queue>, String> {
    let path = path(state);
    match beagle_utils::fs::read_optional(&path) {
        Ok(None) => Ok(None),
        Ok(Some(text)) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Writes the queue atomically; the caller holds [`lock`].
pub fn write(state: &StateDir, queue: &Queue) -> Result<(), String> {
    let path = path(state);
    state.dir("").map_err(|e| format!("state folder: {e}"))?;
    let mut text = serde_json::to_string_pretty(queue).map_err(|e| e.to_string())?;
    text.push('\n');
    beagle_utils::fs::write_atomic_with_mode(&path, text.as_bytes(), 0o600)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Queues every live lead, then a live manager, to move from `from` onto
/// `version`. Nothing when a queue for `version` exists. A queue for an
/// older version keeps what runs and what this version already
/// refreshed, and queues the rest again. A lead whose project is finished
/// ([`crate::ports::ScoutRow::finished`]) isn't queued: a new session would
/// have nothing to do (when scout can't be read, every live lead is).
/// Audited `refresh.queued`.
pub fn queue(crew: &Crew<'_>, from: &str, version: &str) -> Vec<String> {
    let mut log = Vec::new();
    let Ok(_lock) = lock(&crew.state).map_err(|e| log.push(format!("refresh: {e}"))) else {
        return log;
    };
    let old = match read(&crew.state) {
        Ok(q) => q,
        Err(e) => {
            log.push(format!("refresh: {e}; queueing afresh"));
            None
        }
    };
    if old.as_ref().is_some_and(|q| q.version == version) {
        return log;
    }
    let now = crew.host.now();
    let finished: Vec<String> = crew
        .scout
        .list()
        .unwrap_or_default()
        .into_iter()
        .filter(ScoutRow::finished)
        .map(|r| r.id)
        .collect();
    let mut live: Vec<String> = crew
        .state
        .lead_projects()
        .into_iter()
        .filter(|p| {
            crew.state.read_lead(p).ok().flatten().is_some_and(|r| {
                matches!(r.state, LeadState::Alive | LeadState::Starting)
                    && crew.alive(&r).is_some()
            })
        })
        .collect();
    for p in live.iter().filter(|p| finished.contains(p)) {
        log.push(format!(
            "refresh: {p}'s project has no open tasks; its lead isn't queued"
        ));
    }
    live.retain(|p| !finished.contains(p));
    if let Ok(Some(m)) = crew.state.read_manager() {
        if crew.alive(&m).is_some() {
            live.push(String::new());
        }
    }
    let items: Vec<Item> = live
        .iter()
        .map(|p| {
            let kept = old
                .as_ref()
                .and_then(|q| q.items.iter().find(|i| &i.project == p))
                .filter(|i| {
                    i.status == Status::Running
                        || (i.status == Status::Done && i.version.as_deref() == Some(version))
                });
            kept.cloned().unwrap_or_else(|| Item::new(p, now))
        })
        .collect();
    let leads: Vec<&str> = items
        .iter()
        .filter(|i| i.is_lead())
        .map(|i| i.project.as_str())
        .collect();
    let manager = items.iter().any(|i| !i.is_lead());
    crew.audit(
        "refresh.queued",
        "",
        None,
        "ok",
        json!({ "from": from, "to": version, "leads": leads, "manager": manager }),
    );
    log.push(format!(
        "refresh: queued {} lead(s){} to move onto crew {version}",
        leads.len(),
        if manager { " and the manager" } else { "" }
    ));
    let queue = Queue {
        v: 1,
        version: version.to_owned(),
        from: from.to_owned(),
        queued_at: now,
        finished: items.is_empty(),
        items,
        summary_told: false,
    };
    if let Err(e) = write(&crew.state, &queue) {
        log.push(format!("refresh: {e}"));
    }
    log
}

/// Changes `project`'s item (empty: the manager), if a queue holds one.
fn update(state: &StateDir, project: &str, f: impl FnOnce(&mut Item, &str)) {
    let Ok(_lock) = lock(state) else {
        return;
    };
    let Ok(Some(mut q)) = read(state) else {
        return;
    };
    let version = q.version.clone();
    if let Some(item) = q.item_mut(project) {
        f(item, &version);
        let _ = write(state, &q);
    }
}

impl Crew<'_> {
    /// `beagle crew refresh <project> | --manager` (`project` `None`): one
    /// refresh, its result recorded in the queue. `Err` when it failed.
    pub fn refresh_cmd(&self, project: Option<&str>) -> Result<Report, String> {
        let key = project.unwrap_or("");
        let own = std::process::id();
        let mut done_already = None;
        let mut brief = None;
        update(&self.state, key, |item, _| {
            let version = env!("CARGO_PKG_VERSION");
            if item.status == Status::Done && item.version.as_deref() == Some(version) {
                done_already = Some(version.to_owned());
            } else if item.pid.is_none() {
                (item.status, item.pid) = (Status::Running, Some(own));
                item.started_at = Some(self.host.now());
            }
        });
        if let Some(v) = done_already {
            return Ok(vec![format!("already refreshed onto crew {v}")]);
        }
        if project.is_none() {
            if let Ok(_lock) = lock(&self.state) {
                brief = read(&self.state).ok().flatten().map(|q| q.manager_brief());
            }
        }
        let done = match project {
            Some(p) => self.refresh_lead(p),
            None => self.refresh_manager(&brief.unwrap_or_else(|| {
                "[crew] You are the manager, started fresh by `beagle crew refresh`.".to_owned()
            })),
        };
        update(&self.state, key, |item, _| record(item, &done));
        let who = project.map_or_else(|| "the manager".to_owned(), |p| format!("{p}: lead"));
        match done {
            Refreshed::Done(lines) => Ok(lines),
            Refreshed::Busy(why) => Ok(vec![format!("{who} not refreshed now ({why})")]),
            Refreshed::Skipped(why) => Ok(vec![format!("{who} not refreshed: {why}")]),
            Refreshed::Failed(why) => Err(format!("{who} not refreshed: {why}")),
        }
    }
}

/// `done` into `item`: busy goes back in the queue.
fn record(item: &mut Item, done: &Refreshed) {
    (item.pid, item.started_at) = (None, None);
    match done {
        Refreshed::Done(_) => {
            item.status = Status::Done;
            item.version = Some(env!("CARGO_PKG_VERSION").to_owned());
            item.why = None;
        }
        Refreshed::Busy(_) => item.status = Status::Queued,
        Refreshed::Skipped(why) => {
            item.status = Status::Skipped;
            item.why = Some(why.clone());
        }
        Refreshed::Failed(why) => {
            item.status = Status::Failed;
            item.why = Some(why.clone());
            item.told = false;
        }
    }
}
