//! The loop (`sandbox/docs/design.md`, "Lifecycle"): bring the sandbox
//! up, clone, run rounds until a stop reason, tear down.
//!
//! ```text
//! up ─▶ clone ─▶ (resume: the last branch) ─▶ ┌▶ stop asked? signal? limits? ──yes──▶ finish(reason)
//!                │  refresh creds (Err ─▶ blocked_auth)
//!                │  podman exec claude -p ◀─ prompt (plan, checkpoint, rules)
//!                │    each line ─▶ logs/round-NNN.jsonl, Tracker, runner.log
//!                │  auth failure? hook.jsonl stop? stop.json? done-when checks?
//!                │  N rounds with no commit, scout or out/ change? (no_progress)
//!                └──────────────── no ◀──┘
//! finish: state stopping ─▶ OnStop (graceful: checkpoint, WIP push) ─▶ teardown
//!         ─▶ state stopped (+ checkpoint, push) ─▶ machine
//! ```

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::announce::Announce;
use super::creds::{env_of, refresh_all, Credential};
use super::engine;
use super::folder::{write_state, Layout, Log, State, Status};
use super::hooks::{Clock, OnStop, StopReport, Stopping};
use super::plan_info::{done_items, DoneItem, Repo};
use super::progress::{self, Progress};
use super::report::Reporter;
use super::{check, prompt, signals};
use crate::budget::{Limits, Tracker};
use crate::image::Runtime;
use crate::net::Names;
use crate::push::Event;
use crate::stop::StopReason;
use crate::stream::Service;

/// How a run ended.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Outcome {
    Stopped(StopReason),
    /// It never got going (podman, an image, the clone).
    Failed(String),
}

/// One run, wired up.
pub(crate) struct Runner<'a> {
    pub rt: &'a mut dyn Runtime,
    pub layout: Layout,
    pub names: Names,
    pub plan: String,
    pub repo: Repo,
    pub image: String,
    pub limits: Limits,
    pub max_rounds: u32,
    pub creds: Vec<Box<dyn Credential + 'a>>,
    pub clock: &'a dyn Clock,
    /// Set by SIGINT/SIGTERM/SIGHUP.
    pub signal: &'a AtomicBool,
    pub on_stop: &'a mut dyn OnStop,
    pub log: Log,
    pub state: State,
    /// Start the machine first, stop it after when idle.
    pub manage_machine: bool,
    pub check_timeout: Duration,
    /// The wait before a second clone attempt (doubled for a third).
    pub retry_wait: Duration,
    /// For a `blocked_auth`: whose credential failed, when known.
    pub auth: Option<Service>,
    /// The agent can't take a checkpoint turn (a signal, or Claude stops
    /// answering).
    pub hard: bool,
    /// `status.json` and the scout mirror.
    pub report: Reporter,
    /// The phone pushes' spool folder; `None` sends none.
    pub events: Option<PathBuf>,
}

impl Runner<'_> {
    /// Runs the sandbox to the end.
    pub(crate) fn run(mut self) -> Outcome {
        self.choose_claude();
        self.save();
        if self.manage_machine {
            match engine::ensure_machine(self.rt) {
                Ok(true) => self.log.line("started the podman machine"),
                Ok(false) => {}
                Err(e) => return self.fail(&e),
            }
        }
        self.log.line(&format!(
            "bringing up {} ({})",
            self.names.pod(),
            self.image
        ));
        let (plan, image) = (self.plan.clone(), self.image.clone());
        if let Err(e) = engine::up(
            self.rt,
            &self.names,
            &self.layout,
            &plan,
            &image,
            &self.limits,
        ) {
            return self.fail(&e);
        }
        self.log.line(&format!(
            "cloning {} (base {}) into {}",
            self.repo.full(),
            self.repo.base,
            engine::WORK
        ));
        let wall = self.limits.wall_clock;
        match refresh_all(&mut self.creds, self.clock.now(), wall) {
            Ok(minted) if !minted.is_empty() => {
                self.log
                    .line(&format!("credentials: {}", minted.join(", ")));
            }
            Ok(_) => {}
            Err(e) => {
                let reason = self.auth_failed(&e);
                return self.finish(reason);
            }
        }
        if let Err(e) = self.clone_repo() {
            return self.fail(&e);
        }
        let seed = match self.restore() {
            Ok(seed) => seed,
            Err(e) => return self.fail(&e),
        };
        self.state.status = Status::Running;
        self.save();
        self.announce().send(Event::Started);
        let reason = self.rounds(seed);
        self.finish(reason)
    }

    /// A stop asked for from outside: a signal or `beagle sandbox stop`.
    fn interrupted(&self) -> bool {
        self.signal.load(Ordering::Relaxed) || signals::stop_requested(&self.layout)
    }

    /// The loop; `seed` is the first prompt's note (a resume's).
    fn rounds(&mut self, seed: Option<String>) -> StopReason {
        let mut tracker = Tracker::resume(
            self.limits.clone(),
            0,
            self.state.turns,
            self.state.cost_usd,
        );
        let items = done_items(&self.plan);
        let mut note = seed;
        let mut without_result = 0;
        let first = progress::mark(self.rt, &self.names, &self.layout);
        let mut progress = Progress::new(first, self.limits.no_progress);
        loop {
            if self.interrupted() {
                self.hard = self.signal.load(Ordering::Relaxed);
                return self.because(StopReason::Killed, "asked to stop");
            }
            if self.state.round >= self.max_rounds {
                let why = format!("{} rounds run, the limit", self.state.round);
                return self.because(StopReason::Budget, &why);
            }
            if let Some(reason) = tracker.check(self.clock.elapsed()) {
                let why = match reason {
                    StopReason::Timeout => "the wall clock ran out".to_owned(),
                    _ => format!("${:.2} of ${:.2} spent", tracker.cost_usd, self.limits.usd),
                };
                return self.because(reason, &why);
            }
            let wall_left = self.limits.wall_clock.saturating_sub(self.clock.elapsed());
            match refresh_all(&mut self.creds, self.clock.now(), wall_left) {
                Ok(minted) if !minted.is_empty() => {
                    self.log
                        .line(&format!("refreshed credentials: {}", minted.join(", ")));
                }
                Ok(_) => {}
                Err(e) => return self.auth_failed(&e),
            }
            self.state.round += 1;
            self.save();
            let round = self.state.round;
            self.log.line(&format!("round {round} started"));
            let checkpoint = signals::checkpoint(&self.layout);
            let text = prompt::build(&prompt::Inputs {
                id: &self.names.id,
                round,
                max_rounds: self.max_rounds,
                usd_left: tracker.usd_left(),
                time_left: wall_left,
                plan: &self.plan,
                checkpoint: checkpoint.as_deref(),
                note: note.take().as_deref(),
            });
            let results_before = tracker.iterations;
            let (code, cut) = self.stream_round(round, &text, &mut tracker);
            self.state.turns = tracker.turns;
            self.state.cost_usd = tracker.cost_usd;
            self.save();
            self.log.line(&format!(
                "round {round} ended ({}): {} turns, ${:.2} so far",
                code.map_or_else(|| "killed".to_owned(), |c| format!("exit {c}")),
                tracker.turns,
                tracker.cost_usd
            ));
            if let Some((reason, why)) = cut {
                self.hard = self.signal.load(Ordering::Relaxed);
                if reason == StopReason::BlockedAuth {
                    return self.auth_failed(&why);
                }
                return self.because(reason, &why);
            }
            if let Some(why) = tracker.auth_failure.clone() {
                let service = tracker.auth_service.unwrap_or(Service::Claude);
                return self.auth_failed(&format!("{}: {why}", service.as_str()));
            }
            if tracker.iterations == results_before {
                without_result += 1;
                if without_result >= 2 {
                    let why = "claude ended two rounds in a row without a result (see logs/exec-stderr.log)";
                    self.hard = true;
                    return self.because(StopReason::Killed, why);
                }
            } else {
                without_result = 0;
            }
            if let Some(reason) = self.after_round(round, &items, &mut note) {
                return reason;
            }
            let now = progress::mark(self.rt, &self.names, &self.layout);
            if let Some(n) = progress.after_round(now) {
                let why =
                    format!("{n} rounds in a row without a new commit, scout change or out/ file");
                return self.because(StopReason::NoProgress, &why);
            }
        }
    }

    /// A credential error `name: why` as `blocked_auth`, noting whose.
    fn auth_failed(&mut self, why: &str) -> StopReason {
        self.auth = Service::from_prefix(why);
        self.because(StopReason::BlockedAuth, why)
    }

    /// What the round left behind: the checkpoint, a hook stop, the
    /// agent's `stop.json` (a done claim is checked here). `None` to go on;
    /// `note` gets what the next prompt should say.
    fn after_round(
        &mut self,
        round: u32,
        items: &[DoneItem],
        note: &mut Option<String>,
    ) -> Option<StopReason> {
        if signals::take_checkpoint(&self.layout, round) {
            self.log.line(&format!("checkpoint {round:03} saved"));
        }
        if let Some(why) = signals::hook_stop(&self.layout) {
            signals::archive_hook_log(&self.layout);
            return Some(self.because(StopReason::CriticalCommand, &why));
        }
        signals::archive_hook_log(&self.layout);
        match signals::agent_stop(&self.layout) {
            Ok(Some(s)) if s.reason == StopReason::Done => {
                let env = env_of(&self.creds);
                let timeout = self.check_timeout;
                match check::run(self.rt, &self.names, &self.layout, &env, items, timeout) {
                    Ok(n) => {
                        let why = format!("{n} Done-when command(s) pass; {}", s.summary);
                        return Some(self.because(StopReason::Done, &why));
                    }
                    Err(why) => {
                        self.log.line(&format!("done claimed, but {why}"));
                        signals::clear_agent_stop(&self.layout);
                        *note = Some(format!(
                            "You declared done, but the runner's check failed: {why}\n\
                             Fix it, then declare done again."
                        ));
                    }
                }
            }
            Ok(Some(s)) => {
                let s = signals::denied::recheck(&self.layout, &self.names.id, s);
                return Some(self.because(s.reason, &s.summary));
            }
            Ok(None) => {}
            Err(e) => {
                self.log.line(&format!("ignored: {e}"));
                signals::clear_agent_stop(&self.layout);
            }
        }
        None
    }

    fn because(&mut self, reason: StopReason, why: &str) -> StopReason {
        self.state.detail = Some(why.to_owned());
        reason
    }

    fn save(&mut self) {
        if let Err(e) = write_state(&self.layout, &mut self.state) {
            self.log.line(&format!("couldn't write state.json: {e}"));
        }
        self.report.saved(&self.layout, &self.state, &self.log);
    }

    fn finish(mut self, reason: StopReason) -> Outcome {
        self.state.status = Status::Stopping;
        self.state.stop_reason = Some(reason.as_str().to_owned());
        self.save();
        let detail = self.state.detail.clone().unwrap_or_default();
        self.log.line(&format!("stopping: {reason} ({detail})"));
        let env = env_of(&self.creds);
        let state = self.state.clone();
        let repo = self.repo.full();
        let claude = crate::plan::claude(&self.plan);
        let stopping = Stopping {
            rt: self.rt,
            names: &self.names,
            layout: &self.layout,
            reason,
            state: &state,
            base: &self.repo.base,
            repo: &repo,
            claude: &claude,
            env: &env,
            auth: self.auth,
            hard: self.hard,
            clock: self.clock,
            signal: self.signal,
            log: &self.log,
        };
        let on_stop = &mut *self.on_stop;
        // Teardown runs whatever the stop does, even a bug in it.
        match catch_unwind(AssertUnwindSafe(|| on_stop.on_stop(stopping))) {
            Ok(report) => self.record(report),
            Err(_) => self
                .log
                .line("stop: the graceful stop failed; tearing down anyway"),
        }
        self.announce().stopped(&self.state, reason);
        self.teardown();
        self.state.status = Status::Stopped;
        self.state.exit_code = Some(reason.exit_code());
        self.save();
        self.log
            .line(&format!("stopped: {reason} (exit {})", reason.exit_code()));
        self.after();
        Outcome::Stopped(reason)
    }

    /// The stop's results into `state.json`.
    fn record(&mut self, report: StopReport) {
        self.state.turns += report.turns;
        self.state.cost_usd += report.cost_usd;
        self.state.checkpoint = report.checkpoint;
        self.state.checkpoint_by = report.checkpoint_by.map(str::to_owned);
        self.state.pushed = report.pushed;
        self.state.push = report.push_note;
        self.state.stack = report.stack;
        self.save();
    }

    fn fail(mut self, why: &str) -> Outcome {
        self.log.line(&format!("failed: {why}"));
        self.teardown();
        self.state.status = Status::Failed;
        self.state.detail = Some(why.to_owned());
        self.state.exit_code = Some(1);
        self.save();
        self.announce().send(Event::Crashed { summary: Some(why) });
        self.after();
        Outcome::Failed(why.to_owned())
    }

    /// The phone push for this run ([`super::announce`]).
    fn announce(&self) -> Announce<'_> {
        Announce {
            dir: self.events.as_deref(),
            layout: &self.layout,
            id: &self.names.id,
            plan: &self.plan,
            repo: &self.repo,
        }
    }

    fn teardown(&mut self) {
        for e in engine::down(self.rt, &self.names) {
            self.log.line(&format!("teardown: {e}"));
        }
        self.log.line(&format!("removed {}", self.names.pod()));
    }

    fn after(&mut self) {
        if self.manage_machine {
            let note = engine::stop_machine_if_idle(self.rt);
            self.log.line(&note);
        }
    }
}
