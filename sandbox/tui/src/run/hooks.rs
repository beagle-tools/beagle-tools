//! The runner's seams: its clock, and what happens between deciding to
//! stop and tearing down (task 14 fills that in).

use std::time::{Duration, Instant};

use time::OffsetDateTime;

use super::folder::{Layout, Log};
use crate::image::Runtime;
use crate::net::Names;
use crate::stop::StopReason;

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
#[expect(
    dead_code,
    reason = "read by task 14's graceful stop (final checkpoint turn, WIP push)"
)]
pub(crate) struct Stopping<'a> {
    pub rt: &'a mut dyn Runtime,
    pub names: &'a Names,
    pub layout: &'a Layout,
    pub reason: StopReason,
    /// The credentials' variables, for any last exec.
    pub env: &'a [(String, String)],
    pub log: &'a Log,
}

/// Task 14's seam: runs after the stop reason is recorded and before the
/// containers go (the final checkpoint turn, the WIP push).
pub(crate) trait OnStop {
    fn on_stop(&mut self, stopping: Stopping<'_>);
}

/// Today's stop handling: the reason is recorded and the run torn down.
#[derive(Debug)]
pub(crate) struct RecordOnly;

impl OnStop for RecordOnly {
    fn on_stop(&mut self, _: Stopping<'_>) {}
}
