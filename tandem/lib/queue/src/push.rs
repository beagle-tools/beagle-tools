//! The review queue as a phone push source: a queued review that is ready
//! or says LGTM (`ingest`) or that failed (`fail`) becomes one record in
//! `$XDG_STATE_HOME/beagle/events/tandem.jsonl`, which `beagle serve`
//! follows and pushes to the Beagle app (`docs/serve-push.md` at the repo
//! root is the contract, section "Tandem").
//!
//! The record carries the PR (`owner/repo#n`), the run id and agent, the
//! verdict and comment count or the error's first line (cut short), and a
//! link to the PR: never the review's comments, summary or context. Writing
//! it is best effort and never fails or delays the command;
//! `BEAGLE_EVENTS=0` turns it off.

use std::path::Path;

use beagle_utils::events::{self, Kind, Record};
use chrono::{DateTime, SecondsFormat, Utc};

/// The tool name in records and the spool's file name.
pub const TOOL: &str = "tandem";

/// A queued review was loaded (`ingest`).
pub const REVIEW_READY: &str = "review_ready";

/// A queued review loaded as an LGTM (`ingest`): `mergeable`, nothing
/// above `info`, so it went straight to done.
pub const REVIEW_LGTM: &str = "review_lgtm";

/// A queued review was marked failed (`fail`).
pub const REVIEW_FAILED: &str = "review_failed";

/// The review queue's events, in the order the app lists them.
pub const CATALOG: [Kind; 3] = [
    Kind {
        kind: REVIEW_READY,
        label: "A review is ready",
        default: true,
        sound: false,
    },
    Kind {
        kind: REVIEW_LGTM,
        label: "A review says LGTM",
        default: true,
        sound: false,
    },
    Kind {
        kind: REVIEW_FAILED,
        label: "A review failed",
        default: true,
        sound: false,
    },
];

/// An error longer than this is cut (with `…`).
pub const MAX_ERROR_CHARS: usize = 240;

/// How the review ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome<'a> {
    /// The review loaded.
    Ready {
        /// The verdict, as the TUI shows it (`Mergeable`, …).
        verdict: &'a str,
        /// How many comments it left.
        comments: usize,
    },
    /// The review loaded as an LGTM and is already done.
    Lgtm {
        /// How many (`info`) comments it left.
        comments: usize,
    },
    /// The run was marked failed.
    Failed {
        /// Why, as the reviewer reported it.
        error: &'a str,
    },
}

/// The PR a review is for, and the run that reviewed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Review<'a> {
    /// `owner/repo`.
    pub repo: &'a str,
    /// The PR number.
    pub number: u64,
    /// The run id `claim` printed.
    pub run_id: &'a str,
    /// The agent recorded on the run.
    pub agent: &'a str,
}

/// The app link for a PR: `beagle://tandem/<owner>/<repo>/<n>` (GitHub
/// owner and repo names are already safe in a URL path).
#[must_use]
pub fn link(repo: &str, number: u64) -> String {
    format!("beagle://tandem/{repo}/{number}")
}

/// The record for `review` ending in `outcome` at `now`.
#[must_use]
pub fn record(review: Review<'_>, outcome: Outcome<'_>, now: DateTime<Utc>) -> Record {
    let pr = format!("{}#{}", review.repo, review.number);
    let (kind, subtitle, body) = match outcome {
        Outcome::Ready { verdict, comments } => {
            let noun = if comments == 1 { "comment" } else { "comments" };
            let body = match verdict.trim() {
                "" => format!("{comments} {noun}"),
                v => format!("{v} · {comments} {noun}"),
            };
            (REVIEW_READY, "✔ Review ready", body)
        }
        Outcome::Lgtm { comments } => {
            let body = match comments {
                0 => "Mergeable · nothing to review".to_owned(),
                1 => "Mergeable · 1 info note".to_owned(),
                n => format!("Mergeable · {n} info notes"),
            };
            (REVIEW_LGTM, "✔ LGTM", body)
        }
        Outcome::Failed { error } => {
            let first = error.lines().map(str::trim).find(|l| !l.is_empty());
            let body = first.map_or_else(|| "It stopped without saying why.".to_owned(), cut);
            (REVIEW_FAILED, "✖ Review failed", body)
        }
    };
    let agent = review.agent.trim();
    Record {
        v: events::VERSION,
        id: uuid::Uuid::new_v4().to_string(),
        time: now.to_rfc3339_opts(SecondsFormat::Secs, true),
        tool: TOOL.to_owned(),
        kind: kind.to_owned(),
        project: pr.clone(),
        project_title: pr.clone(),
        task: Some(review.run_id.to_owned()),
        task_title: (!agent.is_empty()).then(|| agent.to_owned()),
        title: format!("Tandem · {pr}"),
        subtitle: subtitle.to_owned(),
        body,
        link: link(review.repo, review.number),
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
#[path = "push_tests.rs"]
mod tests;
