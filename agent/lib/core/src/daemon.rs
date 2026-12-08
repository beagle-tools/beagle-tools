//! Is agentd running?
//!
//! Nothing in the store says: a stopped daemon and an idle one leave the
//! same rows behind, so agenttop looked identical either way — and with the
//! daemon stopped nothing is scheduled, and a run you start sits Pending
//! forever. agentd now writes a heartbeat every tick, and every UI reads it
//! through [`status`]:
//!
//! ```text
//! ~/.local/state/agentd/agentd.heartbeat    <pid> <tick seconds> <unix time>
//! ```
//!
//! - process alive, beat recent       → [`DaemonStatus::Running`]
//! - process alive, beat stale        → [`DaemonStatus::Stalled`] (a hung tick)
//! - process gone                     → [`DaemonStatus::Stopped`]
//!
//! With no heartbeat file (a daemon from before it existed), a running
//! `agentd` process (or `beagle agent daemon run`) still counts as running.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use beagle_utils::process::output_with_timeout;

use chrono::{DateTime, TimeZone, Utc};

use crate::error::CoreError;
use crate::paths;

/// One heartbeat: who wrote it, how often it ticks, when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Beat {
    /// The daemon's process id.
    pub pid: u32,
    /// Its `--tick-seconds`: how stale a beat may be before it is stalled.
    pub tick_seconds: u64,
    /// When the beat was written, as a unix timestamp.
    pub at: i64,
}

/// What agentd is doing, read from its heartbeat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DaemonStatus {
    /// Ticking on schedule.
    Running,
    /// The process is there but has not ticked in a while.
    Stalled {
        /// Its last heartbeat.
        last: DateTime<Utc>,
    },
    /// No daemon: nothing is scheduled and nothing queued will start.
    /// `last` is its last heartbeat, when there was one.
    Stopped {
        /// Its last heartbeat, if it ever wrote one.
        last: Option<DateTime<Utc>>,
    },
}

impl DaemonStatus {
    /// True only for [`DaemonStatus::Running`].
    #[must_use]
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running)
    }

    /// One line for a header or `agentctl status`; `None` when running.
    #[must_use]
    pub fn banner(&self, now: DateTime<Utc>) -> Option<String> {
        let ago = |t: &DateTime<Utc>| {
            let secs = (now - *t).num_seconds().max(0);
            match secs {
                s if s < 120 => format!("{s}s"),
                s if s < 7200 => format!("{}m", s / 60),
                s if s < 172_800 => format!("{}h", s / 3600),
                s => format!("{}d", s / 86400),
            }
        };
        match self {
            Self::Running => None,
            Self::Stalled { last } => Some(format!(
                "agentd STALLED — no tick for {}; runs are not being started",
                ago(last)
            )),
            Self::Stopped { last } => Some(match last {
                Some(t) => format!(
                    "agentd STOPPED (last seen {} ago) — nothing scheduled, nothing starts",
                    ago(t)
                ),
                None => "agentd STOPPED — nothing scheduled, nothing starts".to_owned(),
            }),
        }
    }
}

/// `<state dir>/agentd.heartbeat`: `<pid> <tick seconds> <unix time>`.
pub fn heartbeat_path() -> Result<PathBuf, CoreError> {
    Ok(paths::state_dir()?.join("agentd.heartbeat"))
}

/// Written by agentd once per tick.
pub fn beat(tick_seconds: u64) -> Result<(), CoreError> {
    let line = format!(
        "{} {tick_seconds} {}\n",
        std::process::id(),
        Utc::now().timestamp()
    );
    let path = heartbeat_path()?;
    std::fs::write(&path, line).map_err(|e| CoreError::io(&path, e))
}

fn parse(text: &str) -> Option<Beat> {
    let mut it = text.split_whitespace();
    Some(Beat {
        pid: it.next()?.parse().ok()?,
        tick_seconds: it.next()?.parse().ok()?,
        at: it.next()?.parse().ok()?,
    })
}

/// The decision, pure: `alive` is whether the heartbeat's pid (or, with no
/// heartbeat, any `agentd` process) is running.
#[must_use]
pub fn classify(beat: Option<Beat>, alive: bool, now: DateTime<Utc>) -> DaemonStatus {
    let last = beat.and_then(|b| Utc.timestamp_opt(b.at, 0).single());
    match (beat, alive) {
        (_, false) => DaemonStatus::Stopped { last },
        (None, true) => DaemonStatus::Running,
        (Some(b), true) => {
            // Three missed ticks, and never less than a minute: a tick that
            // spawns a run or prunes retention can take a while.
            let grace = i64::try_from(b.tick_seconds.saturating_mul(3))
                .unwrap_or(i64::MAX)
                .max(60);
            if now.timestamp() - b.at <= grace {
                DaemonStatus::Running
            } else {
                DaemonStatus::Stalled {
                    last: last.unwrap_or(now),
                }
            }
        }
    }
}

/// Bound on the `kill -0` / `pgrep` liveness probes.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

fn pid_alive(pid: u32) -> bool {
    output_with_timeout(
        Command::new("kill").args(["-0", &pid.to_string()]),
        PROBE_TIMEOUT,
    )
    .is_ok_and(|o| o.status.success())
}

/// The `pgrep` arguments that find a daemon by process: the standalone
/// `agentd` binary by exact name, and the one hosted by the unified
/// `beagle` command, whose process is named `beagle`, by its command line.
const PGREP_QUERIES: [[&str; 2]; 2] = [["-x", "agentd"], ["-f", "beagle agent daemon run"]];

fn any_agentd() -> bool {
    PGREP_QUERIES.iter().any(|args| {
        output_with_timeout(Command::new("pgrep").args(args), PROBE_TIMEOUT)
            .is_ok_and(|o| o.status.success())
    })
}

/// The daemon's status now. Cheap: one file read and one `kill -0`.
#[must_use]
pub fn status() -> DaemonStatus {
    let beat = heartbeat_path()
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| parse(&t));
    let alive = match beat {
        Some(b) => pid_alive(b.pid),
        None => any_agentd(),
    };
    classify(beat, alive, Utc::now())
}

/// The daemon's status from the heartbeat file at `path`, with the beat
/// itself. Unlike [`status`] there is no process-table fallback: with no
/// heartbeat the daemon counts as stopped. For readers that are handed a
/// state dir rather than resolving one (`beagle serve`).
#[must_use]
pub fn status_at(path: &Path, now: DateTime<Utc>) -> (Option<Beat>, DaemonStatus) {
    let beat = std::fs::read_to_string(path).ok().and_then(|t| parse(&t));
    let alive = beat.is_some_and(|b| pid_alive(b.pid));
    (beat, classify(beat, alive, now))
}

#[cfg(test)]
// Tests should fail loudly on a broken fixture; unwrapping is the clearest way.
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn process_lookup_finds_standalone_and_hosted_daemons() {
        assert!(PGREP_QUERIES.contains(&["-x", "agentd"]));
        // Must match what `beagle agent daemon install` writes into the
        // launchd unit, or a heartbeat-less hosted daemon reads as stopped.
        assert!(PGREP_QUERIES.contains(&["-f", "beagle agent daemon run"]));
    }

    #[test]
    fn a_heartbeat_parses() {
        assert_eq!(
            parse("123 5 1700000000\n"),
            Some(Beat {
                pid: 123,
                tick_seconds: 5,
                at: 1_700_000_000
            })
        );
        assert_eq!(parse("garbage"), None);
    }

    #[test]
    fn running_stalled_and_stopped() {
        let now = Utc.timestamp_opt(1_700_000_100, 0).unwrap();
        let beat = |ago: i64| {
            Some(Beat {
                pid: 1,
                tick_seconds: 5,
                at: 1_700_000_100 - ago,
            })
        };
        assert_eq!(classify(beat(10), true, now), DaemonStatus::Running);
        assert!(matches!(
            classify(beat(300), true, now),
            DaemonStatus::Stalled { .. }
        ));
        assert!(matches!(
            classify(beat(10), false, now),
            DaemonStatus::Stopped { last: Some(_) }
        ));
        assert_eq!(classify(None, true, now), DaemonStatus::Running);
        assert_eq!(
            classify(None, false, now),
            DaemonStatus::Stopped { last: None }
        );
        assert!(DaemonStatus::Stopped { last: None }
            .banner(now)
            .unwrap()
            .contains("STOPPED"));
        assert_eq!(DaemonStatus::Running.banner(now), None);
    }

    #[test]
    fn status_at_reads_a_given_heartbeat_and_never_guesses_without_one() {
        let dir = std::env::temp_dir().join(format!("agent-core-beat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agentd.heartbeat");
        let now = Utc::now();
        assert_eq!(
            status_at(&path, now),
            (None, DaemonStatus::Stopped { last: None })
        );
        // This test's own process stands in for a live daemon.
        std::fs::write(
            &path,
            format!("{} 5 {}\n", std::process::id(), now.timestamp()),
        )
        .unwrap();
        let (beat, status) = status_at(&path, now);
        assert_eq!(beat.unwrap().tick_seconds, 5);
        assert_eq!(status, DaemonStatus::Running);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
