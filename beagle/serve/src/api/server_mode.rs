//! `GET /v1/server-mode`: whether `beagle server-mode` is keeping this Mac
//! awake as a server; `POST /v1/server-mode/extend`: give a timed session
//! more time.
//!
//! `beagle server-mode` depends on this crate (it starts and stops `beagle
//! serve`), so this crate can't read or change its state itself: the
//! `beagle` binary hands the server a [`Reader`] (`server_mode::snapshot`)
//! and an [`Extender`] (`server_mode::extend`) that do. The shapes are
//! defined here because this crate owns the API contract.

use serde::Deserialize;
use serde_json::{json, Value};
use time::OffsetDateTime;

use crate::api::{timestamp, ApiError, ApiResult};
use crate::http::Request;

/// Reads server mode's state files; `Err` says why it couldn't.
pub type Reader = fn() -> Result<ServerMode, String>;

/// Moves the running session's end `hours` later (`beagle server-mode
/// extend`), then reads server mode again.
pub type Extender = fn(f64) -> Result<ServerMode, ExtendError>;

/// The most hours one `POST /v1/server-mode/extend` may add.
pub const MAX_EXTEND_HOURS: f64 = 24.0;

/// Why an [`Extender`] didn't extend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtendError {
    /// Nothing to extend: server mode is off, the session has no timer, it
    /// would end more than 24 hours from now, or it can't be extended
    /// safely. `409`.
    Refused(String),
    /// Starting the new timer or writing the state failed. `500`.
    Failed(String),
}

/// What reads and changes server mode, handed in by the `beagle` binary.
#[derive(Debug, Clone, Copy)]
pub struct Hooks {
    /// `GET /v1/server-mode`, and the push for a session about to end.
    pub read: Reader,
    /// `POST /v1/server-mode/extend`.
    pub extend: Extender,
}

/// Server mode as its state files describe it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerMode {
    /// A session is running (its `caffeinate` is alive).
    pub on: bool,
    /// When it started, in epoch seconds.
    pub since: Option<i64>,
    /// When its timer ends it, in epoch seconds. Every session has one;
    /// `None` only for a session started by an older `beagle`.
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

/// The body of `POST /v1/server-mode/extend`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExtendBody {
    hours: f64,
}

/// `POST /v1/server-mode/extend` with `{"hours": <number>}`, through
/// `extender`; answers with the same JSON as [`get`].
///
/// # Errors
/// `415` for a body that isn't JSON, `400` for a bad body or hours outside
/// `0 < hours <= 24`, `404` without an extender, `409 not_extendable` when
/// there is nothing to extend, `500` when extending failed.
pub fn extend(extender: Option<Extender>, req: &Request, now: i64) -> ApiResult {
    let extender =
        extender.ok_or_else(|| ApiError::not_found("server mode can't be extended here"))?;
    if !req.is_json() {
        return Err(ApiError {
            status: 415,
            code: "unsupported_media_type",
            message: "send the body as Content-Type: application/json".into(),
        });
    }
    let bad =
        |e: String| ApiError::bad_request(format!("the body must be {{\"hours\": <number>}}: {e}"));
    let raw: Value = serde_json::from_slice(&req.body).map_err(|e| bad(e.to_string()))?;
    if !raw.is_object() {
        return Err(bad("not an object".into()));
    }
    let body: ExtendBody = serde_json::from_value(raw).map_err(|e| bad(e.to_string()))?;
    if !body.hours.is_finite() || body.hours <= 0.0 || body.hours > MAX_EXTEND_HOURS {
        return Err(ApiError::bad_request(format!(
            "hours must be more than 0 and at most {MAX_EXTEND_HOURS}, got {}",
            body.hours
        )));
    }
    match extender(body.hours) {
        Ok(mode) => Ok(mode.to_json(now)),
        Err(ExtendError::Refused(message)) => Err(ApiError {
            status: 409,
            code: "not_extendable",
            message,
        }),
        Err(ExtendError::Failed(message)) => Err(ApiError::internal(format!(
            "server mode: couldn't extend: {message}"
        ))),
    }
}
