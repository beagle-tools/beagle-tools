//! Recap as a phone push source: a PR of yours that merged or closed, new
//! comments on it, or a write-up an agent finished becomes one record in
//! `$XDG_STATE_HOME/beagle/events/recap.jsonl`, which `beagle serve`
//! follows and pushes to the Beagle app (`docs/serve-push.md` at the repo
//! root is the contract, section "Recap").
//!
//! The record carries the PR (`owner/repo#n`), its title, and one short
//! line: the new state, how many comments arrived, or the write-up's first
//! line. Never a comment's text or the diff. Writing it is best effort and
//! never fails or delays the command; `BEAGLE_EVENTS=0` turns it off.

use std::collections::HashSet;
use std::path::Path;

use beagle_utils::events::{self, Kind, Record};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use crate::comments::Thread;
use crate::model::{PrState, RecapId, RecapManifest};

/// The tool name in records and the spool's file name.
pub const TOOL: &str = "recap";

/// A PR of yours merged or closed.
pub const PR_CLOSED: &str = "pr_closed";

/// People left new comments on a PR of yours.
pub const NEW_COMMENTS: &str = "new_comments";

/// A recap's write-up is ready (`beagle recap done`).
pub const READY: &str = "ready";

/// Recap's events, in the order the app lists them.
pub const CATALOG: [Kind; 3] = [
    Kind {
        kind: PR_CLOSED,
        label: "Your PR merged or closed",
        default: true,
        sound: false,
    },
    Kind {
        kind: NEW_COMMENTS,
        label: "New comments on your PR",
        default: true,
        sound: false,
    },
    Kind {
        kind: READY,
        label: "A recap is ready",
        default: true,
        sound: false,
    },
];

/// A summary line longer than this is cut (with `…`).
pub const MAX_LINE_CHARS: usize = 240;

/// What happened to the recap's PR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event<'a> {
    /// The PR moved to `merged` or `closed` (any other state pushes
    /// nothing: see [`closed`]).
    Closed(PrState),
    /// `n` comments from people arrived since the last sync.
    NewComments(usize),
    /// The write-up is done; `line` is its first line ([`first_line`]).
    Ready {
        /// The summary's first line of prose.
        line: &'a str,
    },
}

/// The app link for a recap: `beagle://recap/<id>` (recap ids are
/// `<repo>-<n>`, already safe in a URL path).
#[must_use]
pub fn link(id: &RecapId) -> String {
    format!("beagle://recap/{id}")
}

/// The record for recap `id` (its PR described by `pr`) at `now`.
#[must_use]
pub fn record(id: &RecapId, pr: &RecapManifest, event: Event<'_>, now: OffsetDateTime) -> Record {
    let (kind, body) = match event {
        Event::Closed(PrState::Merged) => (PR_CLOSED, "✔ Merged".to_owned()),
        Event::Closed(_) => (PR_CLOSED, "✖ Closed without merging".to_owned()),
        Event::NewComments(1) => (NEW_COMMENTS, "1 new comment".to_owned()),
        Event::NewComments(n) => (NEW_COMMENTS, format!("{n} new comments")),
        Event::Ready { line } => (READY, cut(line.trim())),
    };
    let reference = format!("{}#{}", pr.repo, pr.number);
    let name = match pr.title.trim() {
        "" => reference.clone(),
        t => t.to_owned(),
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
        project: id.to_string(),
        project_title: name.clone(),
        task: None,
        task_title: None,
        title: format!("Recap · {reference}"),
        subtitle: name,
        body,
        link: link(id),
        rex: None,
    }
}

/// Whether a PR that was `before` and is now `after` pushes [`PR_CLOSED`]:
/// it just became merged or closed.
#[must_use]
pub fn closed(before: PrState, after: PrState) -> bool {
    before != after && matches!(after, PrState::Merged | PrState::Closed)
}

/// How many comments in `after` are new since `before`: ones that count
/// (not an ignored author's context) by someone other than `pr_author`,
/// whose id `before` doesn't have.
#[must_use]
pub fn new_comments(before: &[Thread], after: &[Thread], pr_author: &str) -> usize {
    let seen: HashSet<&str> = before
        .iter()
        .flat_map(|t| &t.comments)
        .map(|c| c.id.as_str())
        .collect();
    after
        .iter()
        .flat_map(|t| &t.comments)
        .filter(|c| !c.context && c.author != pr_author && !seen.contains(c.id.as_str()))
        .count()
}

/// The first line of prose in a `summary.md`: headings and blank lines
/// skipped, a leading list marker dropped. `None` when there is none (the
/// untouched template is only headings).
#[must_use]
pub fn first_line(summary: &str) -> Option<String> {
    summary
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("```"))
        .map(|l| {
            l.strip_prefix("- ")
                .or_else(|| l.strip_prefix("* "))
                .unwrap_or(l)
                .trim()
        })
        .find(|l| !l.is_empty())
        .map(cut)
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

/// `text` cut to [`MAX_LINE_CHARS`].
fn cut(text: &str) -> String {
    if text.chars().count() <= MAX_LINE_CHARS {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(MAX_LINE_CHARS).collect();
    out.push('…');
    out
}

#[cfg(test)]
#[path = "tests/push.rs"]
pub(crate) mod tests;
