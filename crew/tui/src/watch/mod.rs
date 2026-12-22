//! `beagle crew watch`: the one background process (launchd agent
//! `com.beagle.crew.watch`, see [`service`]). Each round ([`Watcher::tick`],
//! about once a second):
//!
//! ```text
//! STOP set? ──▶ log once, do nothing (the spool cursor doesn't move, so
//!               the events are handled once STOP is removed)
//! scout spool (from the saved cursor) ──▶ projects with a lead
//! a lead's scout log.md grew ──────────────▶ that project
//!     └▶ follow_project: closed → retire step; else window label
//! other spools (Hooks::tools) ──▶ Hooks::on_event          (sandbox: a worker stopped)
//! every 10 s   leads that should be running ──▶ recover (resume under the cap)
//!              ──▶ Hooks::on_live                          (sandbox: poll running workers)
//!              ──▶ relay::dialogs: a lead's permission prompt ──▶ manager, with a code;
//!                  a lead stuck on a login, limit or overload screen ──▶ manager
//! scout `blocked` (a lead's project) ──▶ needs_you: one `[crew] needs you`
//!     line typed into the manager's pane listing every open block, new
//!     ones marked (once per new block; held while the user is typing
//!     there; retried every live check)
//! relay ledger changed, or an answer waiting (every 2 s) ──▶ relay_pending
//!     (`relay::send`: the user's coded answer into its lead's pane)
//!              ──▶ reports: done, waiting and idle leads, a waiting PR merged or
//!                  green, one `[crew] status:` line
//!              ──▶ refresh_step: after an upgrade, the next idle session onto the
//!                  new rules (`beagle crew refresh`, detached)
//! every 60 s   every lead ──▶ follow_project (not every change writes an event)
//! every 5 min  sweep (no waiting) ──▶ Hooks::on_sweep      (brain outbox retry)
//! ```
//!
//! Scout appends a log line on every task status change, but writes a spool
//! event only for some (`waiting`, `todo` and `skipped` are silent), so the
//! watcher also checks each lead's `log.md` (one `stat` a round) and follows
//! the project when it changed: the window label then tracks every status
//! change within a second, not at the next minute's poll.
//!
//! Timings live in [`Every`]; tests drive `tick` with the fakes and a
//! made-up clock.

pub mod needs_you;
pub mod pr_state;
pub mod refresh;
pub mod refresh_step;
pub mod reports;
pub mod run;
pub mod service;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use beagle_utils::events::follow::Follower;
use beagle_utils::events::Record;

use crate::brain::scan::{Gitleaks, Scanner};
use crate::brain::BrainTiming;
use crate::lead::{Crew, Finding, Recovery, SweepOptions};
use crate::state::{LeadState, StateDir};

/// The spool scout writes.
pub const SCOUT_TOOL: &str = "scout";

/// Seconds between looks at an answer still waiting to be relayed.
const RELAY_RETRY: i64 = 2;

/// Where later tasks plug into the watcher. Every method has a do-nothing
/// default, so [`NoHooks`] is the whole of today's behaviour.
pub trait Hooks {
    /// Spools to follow besides scout's (task 13: `sandbox`).
    fn tools(&self) -> Vec<String> {
        Vec::new()
    }
    /// One event from a [`Hooks::tools`] spool (a sandbox worker
    /// stopped). Returns lines for the log.
    fn on_event(&mut self, _crew: &Crew<'_>, _event: &Record) -> Vec<String> {
        Vec::new()
    }
    /// Every live check (10 s): poll what has no event (a sandbox worker
    /// killed, or whose runner died). Returns lines for the log.
    fn on_live(&mut self, _crew: &Crew<'_>) -> Vec<String> {
        Vec::new()
    }
    /// After every sweep (the brain task: retry `brain/outbox/`). Returns
    /// lines for the log.
    fn on_sweep(&mut self, _crew: &Crew<'_>) -> Vec<String> {
        Vec::new()
    }
}

/// No hooks.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoHooks;

impl Hooks for NoHooks {}

/// The watcher's hooks today: retry the brain outbox after every sweep.
#[derive(Debug, Clone)]
pub struct BrainHooks<S: Scanner> {
    /// The secret scan (gitleaks; tests use their own).
    pub scanner: S,
    /// How hard each retry tries.
    pub timing: BrainTiming,
}

impl BrainHooks<Gitleaks> {
    /// gitleaks as installed, and short retries.
    pub fn real() -> Self {
        Self {
            scanner: Gitleaks::detect(),
            timing: BrainTiming::sweep(),
        }
    }
}

impl<S: Scanner> Hooks for BrainHooks<S> {
    fn on_sweep(&mut self, crew: &Crew<'_>) -> Vec<String> {
        crew.brain_retry_outbox(&self.scanner, self.timing)
    }
}

/// Sandboxed workers: their stops, from the `sandbox` spool and a poll
/// (`crate::worker`).
#[derive(Debug, Clone, Copy, Default)]
pub struct WorkerHooks;

/// The sandbox's spool.
pub const SANDBOX_TOOL: &str = "sandbox";

impl Hooks for WorkerHooks {
    fn tools(&self) -> Vec<String> {
        vec![SANDBOX_TOOL.to_owned()]
    }
    fn on_event(&mut self, crew: &Crew<'_>, event: &Record) -> Vec<String> {
        if event.tool == SANDBOX_TOOL {
            crew.worker_event(event)
        } else {
            Vec::new()
        }
    }
    fn on_live(&mut self, crew: &Crew<'_>) -> Vec<String> {
        crew.poll_workers()
    }
}

/// What `beagle crew watch` runs: workers' stops and the brain outbox.
#[derive(Debug, Clone)]
pub struct CrewHooks<S: Scanner> {
    /// Sandboxed workers.
    pub workers: WorkerHooks,
    /// The brain outbox.
    pub brain: BrainHooks<S>,
}

impl CrewHooks<Gitleaks> {
    /// The real ones.
    pub fn real() -> Self {
        Self {
            workers: WorkerHooks,
            brain: BrainHooks::real(),
        }
    }
}

impl<S: Scanner> Hooks for CrewHooks<S> {
    fn tools(&self) -> Vec<String> {
        self.workers.tools()
    }
    fn on_event(&mut self, crew: &Crew<'_>, event: &Record) -> Vec<String> {
        self.workers.on_event(crew, event)
    }
    fn on_live(&mut self, crew: &Crew<'_>) -> Vec<String> {
        self.workers.on_live(crew)
    }
    fn on_sweep(&mut self, crew: &Crew<'_>) -> Vec<String> {
        self.brain.on_sweep(crew)
    }
}

/// How often the watcher does each thing, in seconds.
#[derive(Debug, Clone, Copy)]
pub struct Every {
    /// Checks that running leads are still alive.
    pub live: i64,
    /// Re-reads every lead's project from scout.
    pub poll: i64,
    /// Sweeps.
    pub sweep: i64,
}

impl Default for Every {
    fn default() -> Self {
        Self {
            live: 10,
            poll: 60,
            sweep: 300,
        }
    }
}

/// The watcher's memory between rounds.
#[derive(Debug)]
pub struct Watcher<H: Hooks> {
    follower: Follower,
    hooks: H,
    every: Every,
    next_live: i64,
    next_poll: i64,
    next_sweep: i64,
    last_sweep: Vec<String>,
    idle_for_stop: bool,
    /// Each lead's scout `log.md` (learned at the poll) and how it looked
    /// last round.
    logs: BTreeMap<String, (PathBuf, Option<LogMark>)>,
    /// Blocks to tell the manager about.
    needs_you: needs_you::NeedsYou,
    /// The relay ledger as last seen, and when to look again for an
    /// answer still waiting (`relay::send`).
    relay: (Option<LogMark>, Option<i64>),
    /// Done, waiting and idle leads to tell the manager about.
    reports: reports::Reports,
    /// Leads' permission prompts (`relay::dialogs`).
    dialogs: crate::relay::dialogs::Dialogs,
}

/// A log file's size and modification time: it changed when either did.
type LogMark = (u64, Option<SystemTime>);

fn log_mark(path: &Path) -> Option<LogMark> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()))
}

impl<H: Hooks> Watcher<H> {
    /// Follows scout's spool (and the hooks') in `events`, keeping the
    /// cursor in `<state>/watch-cursor.json`. A first run starts at the
    /// spool's end; the first round's sweep catches up on the rest.
    pub fn new(state: &StateDir, events: PathBuf, hooks: H, every: Every) -> Self {
        let mut tools = vec![SCOUT_TOOL.to_owned()];
        tools.extend(hooks.tools());
        // The cursor lives in the state folder: make sure it exists, or
        // it would never be saved.
        let _ = state.dir("");
        let cursor = state.root().join("watch-cursor.json");
        Self {
            follower: Follower::new(events, cursor, tools),
            hooks,
            every,
            next_live: 0,
            next_poll: 0,
            next_sweep: 0,
            last_sweep: Vec::new(),
            idle_for_stop: false,
            logs: BTreeMap::new(),
            needs_you: needs_you::NeedsYou::default(),
            relay: (None, None),
            reports: reports::Reports::default(),
            dialogs: crate::relay::dialogs::Dialogs::default(),
        }
    }

    /// The hooks, as the watcher holds them.
    pub fn hooks(&self) -> &H {
        &self.hooks
    }

    /// Where each lead's scout log is, from `beagle scout list` (a project
    /// whose folder moved starts over).
    fn learn_logs(&mut self, crew: &Crew<'_>, leads: &BTreeSet<String>) {
        let Ok(rows) = crew.scout.list() else {
            return;
        };
        self.logs.retain(|project, _| leads.contains(project));
        for row in rows
            .into_iter()
            .filter(|r| leads.contains(&r.id) && !r.dir.as_os_str().is_empty())
        {
            let path = row.dir.join("log.md");
            if self.logs.get(&row.id).map(|(p, _)| p) != Some(&path) {
                let mark = log_mark(&path);
                self.logs.insert(row.id, (path, mark));
            }
        }
    }

    /// One round at `now` (Unix seconds); lines for the log.
    pub fn tick(&mut self, crew: &Crew<'_>, now: i64) -> Vec<String> {
        let mut log = Vec::new();
        if crew.state.stop_latched() {
            if !self.idle_for_stop {
                self.idle_for_stop = true;
                log.push("STOP is set: doing nothing until it is removed".to_owned());
            }
            return log;
        }
        if self.idle_for_stop {
            self.idle_for_stop = false;
            log.push("STOP removed: watching again".to_owned());
        }
        let leads: BTreeSet<String> = crew.state.lead_projects().into_iter().collect();
        let (events, problems) = self.follower.poll();
        log.extend(problems);
        let mut touched = BTreeSet::new();
        for event in &events {
            if event.tool == SCOUT_TOOL {
                if leads.contains(&event.project) {
                    touched.insert(event.project.clone());
                }
                self.needs_you.note(event, &leads, now);
            } else {
                log.extend(self.hooks.on_event(crew, event));
            }
        }
        for (project, (path, mark)) in &mut self.logs {
            let seen = log_mark(path);
            if *mark != seen {
                *mark = seen;
                if leads.contains(project) {
                    touched.insert(project.clone());
                }
            }
        }
        if now >= self.next_poll {
            self.next_poll = now + self.every.poll;
            touched.extend(leads.iter().cloned());
            self.learn_logs(crew, &leads);
        }
        for project in &touched {
            log.extend(crew.follow_project(project));
        }
        // After follow_project, so the window named is the blocked task's.
        // A new block is told at once; one held for a busy manager is
        // retried at the live check.
        let retry = now >= self.next_live;
        if self.needs_you.has_pending() && (retry || !events.is_empty()) {
            log.extend(self.needs_you.flush(crew, &leads, now));
        }
        let ledger = log_mark(&crate::relay::ledger::path(&crew.state));
        if ledger != self.relay.0 || self.relay.1.is_some_and(|at| now >= at) {
            let (lines, waiting) = crew.relay_pending(now);
            log.extend(lines);
            self.relay = (ledger, waiting.then_some(now + RELAY_RETRY));
        }
        if now >= self.next_live {
            self.next_live = now + self.every.live;
            for project in leads.difference(&touched) {
                log.extend(check_alive(crew, project));
            }
            if let Ok(rows) = crew.scout.list() {
                log.extend(self.reports.check(crew, &rows, &leads, now));
            }
            log.extend(self.dialogs.check(crew, &leads, now));
            log.extend(refresh_step::step(crew, now));
            log.extend(self.hooks.on_live(crew));
        }
        if now >= self.next_sweep {
            self.next_sweep = now + self.every.sweep;
            let lines = report_lines(&crew.sweep(SweepOptions::default()));
            // A steady state (a lead left dead at the cap) is logged once.
            if lines != self.last_sweep {
                log.extend(lines.iter().map(|l| format!("sweep: {l}")));
                self.last_sweep = lines;
            }
            log.extend(self.hooks.on_sweep(crew));
        }
        log
    }
}

/// A lead that should be running: is it? Brings a crashed one back.
fn check_alive(crew: &Crew<'_>, project: &str) -> Vec<String> {
    match crew.state.read_lead(project) {
        Ok(Some(rec)) if matches!(rec.state, LeadState::Alive | LeadState::Starting) => {}
        Ok(_) => return Vec::new(),
        Err(e) => return vec![e],
    }
    match crew.recover(project) {
        Ok(Recovery::Resumed(lines)) => lines,
        Ok(Recovery::Stopped(line) | Recovery::Dead(line)) => vec![line],
        Ok(Recovery::Alive(_) | Recovery::Busy | Recovery::Skipped) => Vec::new(),
        Err(e) => vec![format!("{project}: {e}")],
    }
}

/// The sweep report as lines: `<subject>  <kind>  <detail>`. Healthy
/// leads are left out of the watcher's log.
pub fn report_lines(findings: &[Finding]) -> Vec<String> {
    findings
        .iter()
        .filter(|f| f.kind != "alive" || f.detail.contains("renamed"))
        .map(|f| format!("{}  {}  {}", f.subject, f.kind, f.detail))
        .collect()
}
