//! The RCA agent as a phone push source: an RCA whose fix PR the agent
//! opened, or that the agent gave up on, becomes one record in
//! `$XDG_STATE_HOME/beagle/events/rca.jsonl`, which `beagle serve` follows
//! and pushes to the Beagle app (`docs/serve-push.md` at the repo root is
//! the contract, section "RCA").
//!
//! The record carries the RCA's id and title, the PR URL or the last error
//! (cut short), and a link to the RCA: never the session's log, prompt or
//! `remediation.md`. Writing it is best effort and never fails or delays the
//! job; `BEAGLE_EVENTS=0` turns it off.

use std::path::Path;

use beagle_utils::events::{self, Kind, Record};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

/// The tool name in records and the spool's file name.
pub const TOOL: &str = "rca";

/// The agent opened a fix PR for an RCA.
pub const FIX_PR_OPENED: &str = "fix_pr_opened";

/// The agent gave up on an RCA at its attempt cap.
pub const GAVE_UP: &str = "gave_up";

/// The RCA agent's events, in the order the app lists them.
pub const CATALOG: [Kind; 2] = [
    Kind {
        kind: FIX_PR_OPENED,
        label: "An RCA fix PR is open",
        default: true,
        sound: false,
    },
    Kind {
        kind: GAVE_UP,
        label: "The RCA agent gave up",
        default: true,
        sound: true,
    },
];

/// An error longer than this is cut (with `…`).
pub const MAX_ERROR_CHARS: usize = 240;

/// What happened to the RCA's job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome<'a> {
    /// A fix PR is open at `pr_url`.
    FixPrOpened {
        /// The opened PR's URL.
        pr_url: &'a str,
    },
    /// The job failed `attempts` times and was marked failed.
    GaveUp {
        /// How many attempts it made.
        attempts: u32,
        /// Why the last attempt failed.
        error: &'a str,
    },
}

/// The app link for an RCA: `beagle://rca/<id>` (RCA ids are
/// `YYYY-MM-DD-slug`, already safe in a URL path).
#[must_use]
pub fn link(id: &str) -> String {
    format!("beagle://rca/{id}")
}

/// The record for the RCA `id` (titled `title`, when known) ending in
/// `outcome` at `now`.
#[must_use]
pub fn record(id: &str, title: Option<&str>, outcome: Outcome<'_>, now: OffsetDateTime) -> Record {
    let name = title.map(str::trim).filter(|t| !t.is_empty()).unwrap_or(id);
    let (kind, subtitle, body) = match outcome {
        Outcome::FixPrOpened { pr_url } => (
            FIX_PR_OPENED,
            "✔ Fix PR opened".to_owned(),
            pr_url.to_owned(),
        ),
        Outcome::GaveUp { attempts, error } => {
            let tries = if attempts == 1 { "attempt" } else { "attempts" };
            let body = match error.trim() {
                "" => "It stopped without saying why.".to_owned(),
                e => cut(e),
            };
            (GAVE_UP, format!("✖ Gave up after {attempts} {tries}"), body)
        }
    };
    Record {
        v: events::VERSION,
        id: uuid::Uuid::new_v4().to_string(),
        time: now
            .replace_nanosecond(0)
            .ok()
            .and_then(|t| t.format(&Rfc3339).ok())
            .unwrap_or_default(),
        tool: TOOL.to_owned(),
        kind: kind.to_owned(),
        project: id.to_owned(),
        project_title: name.to_owned(),
        task: None,
        task_title: None,
        title: format!("RCA · {name}"),
        subtitle,
        body,
        link: link(id),
        rex: None,
    }
}

/// Appends `record` to its spool in `dir`, fire and forget: off with
/// `BEAGLE_EVENTS=0` or without a `dir`, and every failure is silent.
pub fn emit(dir: Option<&Path>, record: &Record) {
    if !events::enabled() {
        return;
    }
    if let Some(dir) = dir {
        let _ = events::append(dir, record);
    }
}

/// `text` cut to [`MAX_ERROR_CHARS`].
fn cut(text: &str) -> String {
    if text.chars().count() <= MAX_ERROR_CHARS {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(MAX_ERROR_CHARS).collect();
    out.push('…');
    out
}

#[cfg(test)]
#[path = "tests/push.rs"]
mod tests;
