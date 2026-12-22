//! Is agentd running?
//!
//! Nothing in the store says: a stopped daemon and an idle one leave the
//! same rows behind, so agenttop looked identical either way — and with the
//! daemon stopped nothing is scheduled, and a run you start sits Pending
//! forever. agentd now writes a heartbeat every tick, and every UI reads it
//! through [`status`]:
//!
//! ```text
//! ~/.local/state/agentd/agentd.heartbeat    <pid> <tick seconds> <unix time> <version>
//! ```
//!
//! The version (added later, so readers treat it as optional) is the
//! release of the binary running the daemon ([`set_version`]): after an upgrade an old daemon keeps
//! running until it restarts, and [`running_version`] lets the CLI say so.
//!
//! - process alive, beat recent       → [`DaemonStatus::Running`]
//! - process alive, beat stale        → [`DaemonStatus::Stalled`] (a hung tick)
//! - process gone                     → [`DaemonStatus::Stopped`]
//!
//! Only the heartbeat in the state dir in use counts: an `agentd` running
//! for another state dir (another `AGENTD_STATE_DIR` / `XDG_STATE_HOME`)
//! serves other runs, so finding one by process name would say "running"
//! while this dir's runs sit pending. No heartbeat means stopped.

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

static VERSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Records the version of the binary hosting the daemon (the unified
/// `beagle` sets its own; first call wins). Heartbeats carry it.
pub fn set_version(version: &str) {
    let _ = VERSION.set(version.to_owned());
}

/// The version heartbeats carry: the one [`set_version`] recorded, else
/// this crate's (the standalone binaries' release).
#[must_use]
pub fn version() -> &'static str {
    VERSION
        .get()
        .map_or(env!("CARGO_PKG_VERSION"), String::as_str)
}

/// Written by agentd once per tick.
pub fn beat(tick_seconds: u64) -> Result<(), CoreError> {
    let line = format!(
        "{} {tick_seconds} {} {}\n",
        std::process::id(),
        Utc::now().timestamp(),
        version()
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

/// The version a heartbeat names: its fourth field, absent in beats from
/// daemons that predate it.
fn parse_version(text: &str) -> Option<String> {
    text.split_whitespace().nth(3).map(str::to_owned)
}

/// The version of the daemon serving the state dir in use, while it runs:
/// `None` when it is not running or its heartbeat predates versions.
#[must_use]
pub fn running_version() -> Option<String> {
    let path = heartbeat_path().ok()?;
    let (_, status) = status_at(&path, Utc::now());
    if !status.is_running() {
        return None;
    }
    parse_version(&std::fs::read_to_string(&path).ok()?)
}

/// The decision, pure: `alive` is whether the heartbeat's pid is running.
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

/// Bound on the `kill -0` liveness probe.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

fn pid_alive(pid: u32) -> bool {
    output_with_timeout(
        Command::new("kill").args(["-0", &pid.to_string()]),
        PROBE_TIMEOUT,
    )
    .is_ok_and(|o| o.status.success())
}

/// The status of the daemon serving the state dir in use. Cheap: one file
/// read and one `kill -0`.
#[must_use]
pub fn status() -> DaemonStatus {
    heartbeat_path().map_or(DaemonStatus::Stopped { last: None }, |path| {
        status_at(&path, Utc::now()).1
    })
}

/// The daemon's status from the heartbeat file at `path`, with the beat
/// itself. With no heartbeat the daemon counts as stopped. For readers
/// that are handed a state dir rather than resolving one (`beagle serve`).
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
        assert_eq!(parse("123 5 1700000000 0.37.0\n").unwrap().pid, 123);
        assert_eq!(
            parse_version("123 5 1700000000 0.37.0\n").as_deref(),
            Some("0.37.0")
        );
        assert_eq!(parse_version("123 5 1700000000\n"), None);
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
        // Alive but silent for minutes: stalled, not running.
        std::fs::write(
            &path,
            format!("{} 5 {}\n", std::process::id(), now.timestamp() - 600),
        )
        .unwrap();
        assert!(matches!(
            status_at(&path, now).1,
            DaemonStatus::Stalled { .. }
        ));
        // A beat whose daemon is gone: stopped, with when it was last seen.
        std::fs::write(&path, format!("{} 5 {}\n", u32::MAX - 1, now.timestamp())).unwrap();
        assert!(matches!(
            status_at(&path, now).1,
            DaemonStatus::Stopped { last: Some(_) }
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn banners_say_how_long_ago_in_the_largest_fitting_unit() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let ago = |secs: i64| Utc.timestamp_opt(1_700_000_000 - secs, 0).unwrap();
        let stopped = |secs| {
            DaemonStatus::Stopped {
                last: Some(ago(secs)),
            }
            .banner(now)
            .unwrap()
        };
        assert_eq!(
            stopped(30),
            "agentd STOPPED (last seen 30s ago) — nothing scheduled, nothing starts"
        );
        assert!(stopped(600).contains("last seen 10m ago"));
        assert!(stopped(3 * 3600).contains("last seen 3h ago"));
        assert!(stopped(5 * 86400).contains("last seen 5d ago"));
        // A beat from the future reads as just now.
        assert!(stopped(-60).contains("last seen 0s ago"));
        assert_eq!(
            DaemonStatus::Stalled { last: ago(300) }
                .banner(now)
                .unwrap(),
            "agentd STALLED — no tick for 5m; runs are not being started"
        );
        assert!(!DaemonStatus::Stalled { last: now }.is_running());
    }
}
