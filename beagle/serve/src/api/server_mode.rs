//! `GET /v1/server-mode`: whether `beagle server-mode` is keeping this Mac
//! awake as a server.
//!
//! `beagle server-mode` depends on this crate (it starts and stops `beagle
//! serve`), so this crate can't read its state itself: the `beagle` binary
//! hands the server a [`Reader`] (`server_mode::snapshot`) that does. The
//! shape is defined here because this crate owns the API contract.

use serde_json::{json, Value};
use time::OffsetDateTime;

use crate::api::{timestamp, ApiError, ApiResult};

/// Reads server mode's state files; `Err` says why it couldn't.
pub type Reader = fn() -> Result<ServerMode, String>;

/// Server mode as its state files describe it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerMode {
    /// A session is running (its `caffeinate` is alive).
    pub on: bool,
    /// When it started, in epoch seconds.
    pub since: Option<i64>,
    /// When its timer ends it, in epoch seconds; `None` runs until `off`.
    pub until: Option<i64>,
    /// `--lid`: it stays awake with the lid closed.
    pub lid: bool,
    /// The `--start-up` file, when there is one.
    pub startup: Option<Startup>,
    /// The checklist as `on` or `status` last printed it.
    pub checks: Option<Checks>,
}

/// The startup file a session runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Startup {
    /// Its file name (never the full path).
    pub file: String,
    /// It is still running.
    pub running: bool,
}

/// The checklist's last result.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checks {
    /// When it was checked, in epoch seconds.
    pub checked_at: i64,
    /// How many lines passed.
    pub ok: u32,
    /// The `⚠` lines' text.
    pub warnings: Vec<String>,
    /// The `✗` lines' text.
    pub failures: Vec<String>,
}

fn at(epoch: Option<i64>) -> Value {
    timestamp(epoch.and_then(|e| OffsetDateTime::from_unix_timestamp(e).ok()))
}

impl ServerMode {
    /// The documented JSON, with `seconds_left` counted from `now` (epoch
    /// seconds) so the phone needn't trust its own clock.
    #[must_use]
    pub fn to_json(&self, now: i64) -> Value {
        let left = self
            .until
            .filter(|_| self.on)
            .map(|until| (until - now).max(0));
        json!({
            "on": self.on,
            "since": at(self.since.filter(|_| self.on)),
            "until": at(self.until.filter(|_| self.on)),
            "seconds_left": left,
            "lid": self.on && self.lid,
            "startup": self.startup.as_ref().filter(|_| self.on).map(|s| json!({
                "file": s.file,
                "running": s.running,
            })),
            "checks": self.checks.as_ref().filter(|_| self.on).map(|c| json!({
                "checked_at": at(Some(c.checked_at)),
                "ok": c.ok,
                "warnings": c.warnings,
                "failures": c.failures,
            })),
        })
    }
}

/// `GET /v1/server-mode`, read through `reader`.
///
/// # Errors
/// `500 internal` when the server has no reader or the state can't be read.
pub fn get(reader: Option<Reader>, now: i64) -> ApiResult {
    let reader = reader.ok_or_else(|| ApiError::internal("server mode isn't available here"))?;
    reader()
        .map(|mode| mode.to_json(now))
        .map_err(|e| ApiError::internal(format!("server mode: {e}")))
}
