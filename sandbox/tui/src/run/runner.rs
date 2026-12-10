//! The loop (`sandbox/docs/design.md`, "Lifecycle"): bring the sandbox
//! up, clone, run rounds until a stop reason, tear down.
//!
//! ```text
//! up ─▶ clone ─▶ ┌▶ stop asked? signal? limits? ──yes──▶ finish(reason)
//!                │  refresh creds (Err ─▶ blocked_auth)
//!                │  podman exec claude -p ◀─ prompt (plan, checkpoint, rules)
//!                │    each line ─▶ logs/round-NNN.jsonl, Tracker, runner.log
//!                │  auth failure? hook.jsonl stop? stop.json? done-when checks?
//!                └──────────────── no ◀──┘
//! finish: state stopping ─▶ OnStop (task 14) ─▶ teardown ─▶ state stopped ─▶ machine
//! ```

use std::fs::File;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::creds::{env_args, env_of, refresh_all, Credential};
use super::engine::{self, exec_args, PODMAN};
use super::folder::{write_state, Layout, Log, State, Status};
use super::hooks::{Clock, OnStop, Stopping};
use super::plan_info::{done_items, DoneItem, Repo};
use super::{check, prompt, signals};
use crate::budget::{Limits, Tracker};
use crate::image::{Exec, Runtime};
use crate::net::Names;
use crate::stop::StopReason;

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
}

impl Runner<'_> {
    /// Runs the sandbox to the end.
    pub(crate) fn run(mut self) -> Outcome {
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
                let reason = self.because(StopReason::BlockedAuth, &e);
                return self.finish(reason);
            }
        }
        if let Err(e) = self.clone_repo() {
            return self.fail(&e);
        }
        self.state.status = Status::Running;
        self.save();
        let reason = self.rounds();
        self.finish(reason)
    }

    /// Clones the repo, trying three times: right after the proxy starts,
    /// its first CONNECT can fail before squid's DNS is ready.
    fn clone_repo(&mut self) -> Result<(), String> {
        let env = env_of(&self.creds);
        let cmd = engine::clone_cmd(&self.repo.clone_url(), &self.repo.base);
        let cmd: Vec<&str> = cmd.iter().map(String::as_str).collect();
        let exec = Exec {
            args: exec_args(&self.names, &env_args(&env), &cmd),
            env,
            stdin: String::new(),
            stderr: Some(self.layout.exec_stderr()),
        };
        let mut why = String::new();
        for attempt in 1..=3 {
            if attempt > 1 {
                self.log
                    .line(&format!("clone failed ({why}); trying again"));
                std::thread::sleep(self.retry_wait * (attempt - 1));
            }
            why = match self.rt.stream(PODMAN, &exec, &mut |_| true) {
                Ok(Some(0)) => return Ok(()),
                Ok(code) => code.map_or_else(|| "was killed".to_owned(), |c| format!("exited {c}")),
                Err(e) => return Err(format!("run podman: {e}")),
            };
        }
        Err(format!(
            "git clone of {} {why} (see logs/exec-stderr.log); is the repo public, or the GitHub identity set up?",
            self.repo.full()
        ))
    }

    /// A stop asked for from outside: a signal or `beagle sandbox stop`.
    fn interrupted(&self) -> bool {
        self.signal.load(Ordering::Relaxed) || signals::stop_requested(&self.layout)
    }

    fn rounds(&mut self) -> StopReason {
        let mut tracker = Tracker::resume(
            self.limits.clone(),
            0,
            self.state.turns,
            self.state.cost_usd,
        );
        let items = done_items(&self.plan);
        let mut note: Option<String> = None;
        let mut without_result = 0;
        loop {
            if self.interrupted() {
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
                Err(e) => return self.because(StopReason::BlockedAuth, &e),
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
                return self.because(reason, &why);
            }
            if let Some(why) = tracker.auth_failure.clone() {
                return self.because(StopReason::BlockedAuth, &format!("claude: {why}"));
            }
            if tracker.iterations == results_before {
                without_result += 1;
                if without_result >= 2 {
                    let why = "claude ended two rounds in a row without a result (see logs/exec-stderr.log)";
                    return self.because(StopReason::Killed, why);
                }
            } else {
                without_result = 0;
            }
            if let Some(reason) = self.after_round(round, &items, &mut note) {
                return reason;
            }
        }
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
            Ok(Some(s)) => return Some(self.because(s.reason, &s.summary)),
            Ok(None) => {}
            Err(e) => {
                self.log.line(&format!("ignored: {e}"));
                signals::clear_agent_stop(&self.layout);
            }
        }
        None
    }

    /// Runs one `claude -p` round. Returns its exit and, when the runner
    /// cut it short, why.
    fn stream_round(
        &mut self,
        round: u32,
        prompt: &str,
        tracker: &mut Tracker,
    ) -> (Option<i32>, Option<(StopReason, String)>) {
        let env = env_of(&self.creds);
        let exec = Exec {
            args: exec_args(&self.names, &env_args(&env), engine::CLAUDE),
            env,
            stdin: prompt.to_owned(),
            stderr: Some(self.layout.exec_stderr()),
        };
        let mut file = File::create(self.layout.round_log(round)).ok();
        let mut cut: Option<(StopReason, String)> = None;
        let (signal, layout, clock, log) = (self.signal, &self.layout, self.clock, &self.log);
        let wall = self.limits.wall_clock;
        let code = self.rt.stream(PODMAN, &exec, &mut |line| {
            if let Some(line) = line {
                if let Some(f) = file.as_mut() {
                    let _ = writeln!(f, "{line}");
                }
                tracker.observe(line);
                if let Some(note) = signals::narrate(line) {
                    log.line(&note);
                }
            }
            if signal.load(Ordering::Relaxed) || signals::stop_requested(layout) {
                cut = Some((StopReason::Killed, "asked to stop".to_owned()));
            } else if let Some(why) = &tracker.auth_failure {
                // Claude Code retries a 401 for minutes; nothing will work.
                cut = Some((StopReason::BlockedAuth, format!("claude: {why}")));
            } else if clock.elapsed() >= wall {
                cut = Some((StopReason::Timeout, "the wall clock ran out".to_owned()));
            }
            cut.is_none()
        });
        (code.ok().flatten(), cut)
    }

    fn because(&mut self, reason: StopReason, why: &str) -> StopReason {
        self.state.detail = Some(why.to_owned());
        reason
    }

    fn save(&mut self) {
        if let Err(e) = write_state(&self.layout, &mut self.state) {
            self.log.line(&format!("couldn't write state.json: {e}"));
        }
    }

    fn finish(mut self, reason: StopReason) -> Outcome {
        self.state.status = Status::Stopping;
        self.state.stop_reason = Some(reason.as_str().to_owned());
        self.save();
        let detail = self.state.detail.clone().unwrap_or_default();
        self.log.line(&format!("stopping: {reason} ({detail})"));
        let env = env_of(&self.creds);
        self.on_stop.on_stop(Stopping {
            rt: self.rt,
            names: &self.names,
            layout: &self.layout,
            reason,
            env: &env,
            log: &self.log,
        });
        self.teardown();
        self.state.status = Status::Stopped;
        self.state.exit_code = Some(reason.exit_code());
        self.save();
        self.log
            .line(&format!("stopped: {reason} (exit {})", reason.exit_code()));
        self.after();
        Outcome::Stopped(reason)
    }

    fn fail(mut self, why: &str) -> Outcome {
        self.log.line(&format!("failed: {why}"));
        self.teardown();
        self.state.status = Status::Failed;
        self.state.detail = Some(why.to_owned());
        self.state.exit_code = Some(1);
        self.save();
        self.after();
        Outcome::Failed(why.to_owned())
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
