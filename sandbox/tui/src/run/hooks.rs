//! The runner's seams: its clock, and what happens between deciding to
//! stop and tearing down ([`super::graceful`] fills that in).

use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use time::OffsetDateTime;

use super::folder::{Layout, Log, State};
use super::stack::StackPr;
use crate::image::Runtime;
use crate::net::Names;
use crate::stop::StopReason;
use crate::stream::Service;

/// Time for the runner: real, or a fake in tests.
pub(crate) trait Clock {
    /// Since the run started.
    fn elapsed(&self) -> Duration;
    /// Now, for credential expiry.
    fn now(&self) -> OffsetDateTime {
        OffsetDateTime::now_utc()
    }
}

/// The real clock, from when the run started.
#[derive(Debug)]
pub(crate) struct WallClock(pub Instant);

impl Clock for WallClock {
    fn elapsed(&self) -> Duration {
        self.0.elapsed()
    }
}

/// What the runner has when it decides to stop, before teardown.
pub(crate) struct Stopping<'a> {
    pub rt: &'a mut dyn Runtime,
    pub names: &'a Names,
    pub layout: &'a Layout,
    pub reason: StopReason,
    /// `state.json` as recorded: round, spend, `detail`.
    pub state: &'a State,
    /// The plan's base branch: never pushed to.
    pub base: &'a str,
    /// The plan's `owner/name`: the stack's PR URLs must be on it.
    pub repo: &'a str,
    /// The plan's model and effort, for the checkpoint turn.
    pub claude: &'a crate::plan::Claude,
    /// The credentials' variables, for any last exec.
    pub env: &'a [(String, String)],
    /// For a `blocked_auth`, whose credential failed, when known.
    pub auth: Option<Service>,
    /// The agent can't take another turn: a signal, or Claude keeps
    /// ending rounds without a result.
    pub hard: bool,
    pub clock: &'a dyn Clock,
    /// Set by a signal; a second one cuts the checkpoint turn short.
    pub signal: &'a AtomicBool,
    pub log: &'a Log,
}

/// What the stop left behind, for `state.json`.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct StopReport {
    /// The saved `checkpoint.md`, when one was written.
    pub checkpoint: Option<String>,
    /// Who wrote it: `agent` or `runner`.
    pub checkpoint_by: Option<&'static str>,
    /// The branch the work was pushed to.
    pub pushed: Option<String>,
    /// What happened to the push, for a person.
    pub push_note: Option<String>,
    /// The draft PRs sbx-pr opened, stack order.
    pub stack: Vec<StackPr>,
    /// The checkpoint turn's turns and estimated spend.
    pub turns: u64,
    pub cost_usd: f64,
}

/// Runs after the stop reason is recorded and before the containers go
/// (the final checkpoint turn, the WIP push).
pub(crate) trait OnStop {
    fn on_stop(&mut self, stopping: Stopping<'_>) -> StopReport;
}
