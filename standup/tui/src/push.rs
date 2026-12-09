//! Standup as a phone push source: `beagle standup done [DATE]` marks a
//! report written and appends one `ready` record to
//! `$XDG_STATE_HOME/beagle/events/standup.jsonl`, which `beagle serve`
//! follows and pushes to the Beagle app (`docs/serve-push.md` at the repo
//! root is the contract, section "Standup").
//!
//! An agent writes the report's files, so nothing else knows when it is
//! finished: `done` is that moment. The record carries the report's date,
//! its headline and the overview's first line (or the ticket count): never
//! a ticket's write-up. Writing it is best effort; `BEAGLE_EVENTS=0` turns
//! it off.

use std::path::Path;

use beagle_utils::events::{self, Kind, Record};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use crate::error::Result;
use crate::model::ReportDate;
use crate::store::{Report, Store};

/// The tool name in records and the spool's file name.
pub const TOOL: &str = "standup";

/// A report was marked written.
pub const READY: &str = "ready";

/// Standup's events, in the order the app lists them.
pub const CATALOG: [Kind; 1] = [Kind {
    kind: READY,
    label: "Your standup is ready",
    default: true,
    sound: false,
}];

/// A body longer than this is cut (with `…`).
pub const MAX_BODY_CHARS: usize = 240;

/// What a freshly scaffolded `overview.md` says until it is written.
const PLACEHOLDER: &str = "> Waiting for the write-up…";

/// The app link for a report: `beagle://standup/<date>`.
#[must_use]
pub fn link(date: ReportDate) -> String {
    format!("beagle://standup/{date}")
}

/// The push body: the overview's first line of prose (headings, code
/// fences and the scaffold's placeholder skipped), else the ticket count.
#[must_use]
pub fn body(report: &Report) -> String {
    let mut fenced = false;
    let line = report.overview.lines().map(str::trim).find(|l| {
        if l.starts_with("```") {
            fenced = !fenced;
            return false;
        }
        !fenced && !l.is_empty() && !l.starts_with('#') && *l != PLACEHOLDER
    });
    match line {
        Some(l) => cut(l),
        None => match report.tickets.len() {
            0 => "No tickets".to_owned(),
            1 => "1 ticket".to_owned(),
            n => format!("{n} tickets"),
        },
    }
}

/// The `ready` record for `report` at `now`.
#[must_use]
pub fn record(report: &Report, now: OffsetDateTime) -> Record {
    let date = report.date.to_string();
    let headline = report
        .manifest
        .title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty());
    Record {
        v: events::VERSION,
        id: uuid::Uuid::new_v4().to_string(),
        time: now
            .replace_nanosecond(0)
            .ok()
            .and_then(|t| t.format(&Rfc3339).ok())
            .unwrap_or_default(),
        tool: TOOL.to_owned(),
        kind: READY.to_owned(),
        project: date.clone(),
        project_title: headline.unwrap_or(&date).to_owned(),
        task: None,
        task_title: None,
        title: format!("Standup · {date}"),
        subtitle: headline.unwrap_or_default().to_owned(),
        body: body(report),
        link: link(report.date),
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

/// `beagle standup done`: loads the report for `date` and writes its
/// `ready` record to the spool in `dir` (`None`: nowhere).
///
/// # Errors
/// [`crate::Error::NoSuchReport`] when there is no report for `date`.
pub fn done(
    store: &Store,
    date: ReportDate,
    dir: Option<&Path>,
    now: OffsetDateTime,
) -> Result<Record> {
    let record = record(&store.load(date)?, now);
    emit(dir, &record);
    Ok(record)
}

/// `text` cut to [`MAX_BODY_CHARS`].
fn cut(text: &str) -> String {
    if text.chars().count() <= MAX_BODY_CHARS {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(MAX_BODY_CHARS).collect();
    out.push('…');
    out
}

#[cfg(test)]
#[path = "tests/push.rs"]
mod tests;
