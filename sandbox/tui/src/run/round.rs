//! One `claude -p` round and the clone, for [`super::runner`].

use std::fs::File;
use std::io::Write;
use std::sync::atomic::Ordering;

use super::creds::{env_args, env_of};
use super::engine::{self, exec_args, PODMAN};
use super::runner::Runner;
use super::signals;
use crate::budget::Tracker;
use crate::image::Exec;
use crate::stop::StopReason;
use crate::stream::Service;

impl Runner<'_> {
    /// Records the plan's model and effort in `state.json` and logs them;
    /// a resume whose edited plan changed them says so.
    pub(super) fn choose_claude(&mut self) {
        let choice = crate::plan::claude(&self.plan);
        let before = crate::plan::Claude {
            model: self.state.model.take(),
            effort: self.state.effort.take(),
        };
        if self.state.attempt > 1 && before != choice {
            self.log.line(&format!(
                "claude: the plan changed {} to {}",
                before.describe(),
                choice.describe()
            ));
        } else {
            self.log.line(&format!("claude: {}", choice.describe()));
        }
        self.state.model = choice.model;
        self.state.effort = choice.effort;
    }

    /// Clones the repo, trying three times: right after the proxy starts,
    /// its first CONNECT can fail before squid's DNS is ready.
    pub(super) fn clone_repo(&mut self) -> Result<(), String> {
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

    /// Runs one `claude -p` round. Returns its exit and, when the runner
    /// cut it short, why.
    pub(super) fn stream_round(
        &mut self,
        round: u32,
        prompt: &str,
        tracker: &mut Tracker,
    ) -> (Option<i32>, Option<(StopReason, String)>) {
        let env = env_of(&self.creds);
        let cmd = engine::claude_cmd(&crate::plan::claude(&self.plan));
        let cmd: Vec<&str> = cmd.iter().map(String::as_str).collect();
        let exec = Exec {
            args: exec_args(&self.names, &env_args(&env), &cmd),
            env,
            stdin: prompt.to_owned(),
            stderr: Some(self.layout.exec_stderr()),
        };
        let mut file = File::create(self.layout.round_log(round)).ok();
        let mut cut: Option<(StopReason, String)> = None;
        let (signal, layout, clock, log) = (self.signal, &self.layout, self.clock, &self.log);
        let (report, state) = (&mut self.report, &self.state);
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
            report.beat(layout, state, log, clock.elapsed());
            if signal.load(Ordering::Relaxed) || signals::stop_requested(layout) {
                cut = Some((StopReason::Killed, "asked to stop".to_owned()));
            } else if let Some(why) = &tracker.auth_failure {
                // Claude Code retries a 401 for minutes, and a failed
                // credential won't come back mid-run.
                let service = tracker.auth_service.unwrap_or(Service::Claude);
                cut = Some((
                    StopReason::BlockedAuth,
                    format!("{}: {why}", service.as_str()),
                ));
            } else if clock.elapsed() >= wall {
                cut = Some((StopReason::Timeout, "the wall clock ran out".to_owned()));
            }
            cut.is_none()
        });
        (code.ok().flatten(), cut)
    }
}
