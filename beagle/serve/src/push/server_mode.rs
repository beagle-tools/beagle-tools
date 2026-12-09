//! Server mode as a push source: "server mode ends in 15 min", so the
//! phone can extend it (`POST /v1/server-mode/extend`) before the Mac
//! sleeps (`docs/serve-push.md`, "Server mode"). `beagle server-mode`
//! itself writes the other two kinds, [`stopped`] and [`not_ready`], with
//! the builders here.
//!
//! Server mode has no process of its own that could send it, so serve
//! does: every [`CHECK_EVERY`] the push thread reads server mode through
//! the same [`Reader`] as `GET /v1/server-mode`. When a timed session has
//! [`WARN_BEFORE`] or less left, it writes one record to
//! `events/server-mode.jsonl`, and the spool follower delivers it like
//! any other tool's.
//!
//! Exactly one push per session end: what was sent (the session's `since`
//! and the `until` it warned about) is kept in `server-mode-alert.json`
//! next to `devices.json`, written before the record, so a restarted serve
//! never sends it twice. An extend re-arms it once the end is more than
//! [`WARN_BEFORE`] away again (seen on a check, or the end moved by more
//! than that while serve was down).

use std::path::PathBuf;
use std::time::Duration;

use beagle_utils::events::{Kind, Record, VERSION};
use serde::{Deserialize, Serialize};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use crate::api::server_mode::Reader;
use crate::error::{Error, Result};

/// The tool name in records and the spool's file name.
pub const TOOL: &str = "server-mode";

/// Server mode's events: `ending_soon` (written by serve), `stopped` and
/// `not_ready` (written by `beagle server-mode`).
pub const CATALOG: [Kind; 3] = [
    Kind {
        kind: "ending_soon",
        label: "Server mode is about to end",
        default: true,
        sound: true,
    },
    Kind {
        kind: STOPPED,
        label: "Server mode stopped",
        default: true,
        sound: false,
    },
    Kind {
        kind: NOT_READY,
        label: "Server mode started with problems",
        default: true,
        sound: true,
    },
];

/// `beagle server-mode off` ran (by hand or the timer).
pub const STOPPED: &str = "stopped";

/// `beagle server-mode on` finished with ✗ lines.
pub const NOT_READY: &str = "not_ready";

/// How long before the end the push goes out, in seconds.
pub const WARN_BEFORE: i64 = 15 * 60;

/// How often server mode is read.
pub const CHECK_EVERY: Duration = Duration::from_secs(30);

/// Where tapping the push goes: the app's server-mode card, with its
/// extend sheet open.
pub const LINK: &str = "beagle://server-mode/extend";

/// Where tapping [`stopped`] and [`not_ready`] goes: the server-mode card.
pub const CARD_LINK: &str = "beagle://server-mode";

/// The record's `project` (one thread on the phone).
pub const PROJECT: &str = "session";

/// The file next to `devices.json` remembering the last push.
pub const MARKER: &str = "server-mode-alert.json";

/// The last push: for the session that started at `since`, ending at
/// `until` (both epoch seconds).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    /// The session's start.
    pub since: i64,
    /// The end it warned about.
    pub until: i64,
}

/// `HH:MM` in the Mac's local time for an epoch second.
pub type Clock = fn(i64) -> String;

/// Checks server mode and writes the push when a session is about to end.
#[derive(Debug)]
pub struct Alert {
    read: Reader,
    marker: PathBuf,
    events: PathBuf,
    clock: Clock,
    next: i64,
}

impl Alert {
    /// Reads through `read`, remembers in `marker`, writes `events`'
    /// `server-mode.jsonl`, shows the end time with `clock`.
    #[must_use]
    pub fn new(read: Reader, marker: PathBuf, events: PathBuf, clock: Clock) -> Self {
        Self {
            read,
            marker,
            events,
            clock,
            next: i64::MIN,
        }
    }

    /// The real one: serve's state dir, the events dir, local time.
    ///
    /// # Errors
    /// [`Error::NoConfigDir`] without a home directory.
    pub fn system(read: Reader) -> Result<Self> {
        let events = beagle_utils::events::dir().ok_or(Error::NoConfigDir)?;
        let marker = super::state_dir()?.join(MARKER);
        Ok(Self::new(read, marker, events, local_clock))
    }

    /// [`Alert::check`], at most once per [`CHECK_EVERY`].
    pub fn poll(&mut self, now: OffsetDateTime) -> Option<Record> {
        let at = now.unix_timestamp();
        if at < self.next {
            return None;
        }
        self.next = at.saturating_add(i64::try_from(CHECK_EVERY.as_secs()).unwrap_or(30));
        self.check(now)
    }

    /// Reads server mode at `now`; when a timed session has
    /// [`WARN_BEFORE`] or less left and hasn't been warned about this end,
    /// records that it has, then writes the push to the spool. Returns the
    /// record written.
    pub fn check(&self, now: OffsetDateTime) -> Option<Record> {
        if !beagle_utils::events::enabled() {
            return None;
        }
        let mode = (self.read)().ok()?;
        let until = mode.until.filter(|_| mode.on)?;
        let since = mode.since.unwrap_or_default();
        let left = until - now.unix_timestamp();
        let sent = self.sent().filter(|s| s.since == since);
        if left > WARN_BEFORE {
            // Extended (or not there yet): the next approach warns again.
            if sent.is_some() {
                let _ = std::fs::remove_file(&self.marker);
            }
            return None;
        }
        if left <= 0 || sent.is_some_and(|s| until - s.until <= WARN_BEFORE) {
            return None;
        }
        // Remember first: a crash before the spool write loses one push,
        // never sends two.
        let marker = serde_json::to_vec(&Sent { since, until }).ok()?;
        if let Err(e) = beagle_utils::fs::write_atomic(&self.marker, &marker) {
            eprintln!(
                "beagle serve: push: server-mode: can't write {}: {e}",
                self.marker.display()
            );
            return None;
        }
        let record = record(now, until, &(self.clock)(until));
        if let Err(e) = beagle_utils::events::append(&self.events, &record) {
            eprintln!("beagle serve: push: server-mode: can't write the spool: {e}");
            return None;
        }
        Some(record)
    }

    /// The last push remembered, if any.
    fn sent(&self) -> Option<Sent> {
        let text = beagle_utils::fs::read_optional(&self.marker).ok()??;
        serde_json::from_str(&text).ok()
    }
}

/// The record for a session ending at `until` (shown as `clock`), at `now`.
#[must_use]
pub fn record(now: OffsetDateTime, until: i64, clock: &str) -> Record {
    let left = (until - now.unix_timestamp()).max(1);
    let minutes = (left + 59) / 60;
    build(
        now,
        CATALOG[0].kind,
        &format!("ends in {minutes} min"),
        format!("Mac sleeps at {clock} — tap to give it more time"),
        LINK,
    )
}

/// [`STOPPED`] at `now`, for a session that ran for `ran` (`8h00m`).
#[must_use]
pub fn stopped(now: OffsetDateTime, ran: &str) -> Record {
    build(
        now,
        STOPPED,
        "stopped",
        format!("Ran for {ran} — the Mac can sleep again"),
        CARD_LINK,
    )
}

/// [`NOT_READY`] at `now`; `problem` is the first ✗ line of `on`.
#[must_use]
pub fn not_ready(now: OffsetDateTime, problem: &str) -> Record {
    build(now, NOT_READY, "not ready", problem.to_owned(), CARD_LINK)
}

/// Every server-mode record: titled `Server mode · <what>`, one thread.
fn build(now: OffsetDateTime, kind: &str, what: &str, body: String, link: &str) -> Record {
    Record {
        v: VERSION,
        id: super::random_uuid(),
        time: now
            .replace_nanosecond(0)
            .ok()
            .and_then(|t| t.format(&Rfc3339).ok())
            .unwrap_or_default(),
        tool: TOOL.into(),
        kind: kind.into(),
        project: PROJECT.into(),
        project_title: "Server mode".into(),
        task: None,
        task_title: None,
        title: format!("Server mode · {what}"),
        subtitle: String::new(),
        body,
        link: link.into(),
        rex: None,
    }
}

/// `HH:MM` in local time through `date -r` (serve is multi-threaded, so
/// the `time` crate can't read the local offset), else `HH:MM UTC`.
fn local_clock(epoch: i64) -> String {
    let mut cmd = beagle_utils::process::command("date");
    cmd.args(["-r", &epoch.to_string(), "+%H:%M"]);
    beagle_utils::process::output_with_timeout(&mut cmd, Duration::from_secs(2))
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            OffsetDateTime::from_unix_timestamp(epoch).map_or_else(
                |_| "?".into(),
                |t| format!("{:02}:{:02} UTC", t.hour(), t.minute()),
            )
        })
}

#[cfg(test)]
#[path = "../tests/push_server_mode.rs"]
mod tests;
