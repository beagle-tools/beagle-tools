//! The runner's phone pushes ([`crate::push`]): `started` once the loop
//! runs, one record at each stop (after the graceful stop's checkpoint and
//! WIP push), and `failed` when the runner gives up before a stop reason.
//!
//! ```text
//! loop starts ─▶ started (off by default)
//! finish(reason) ─▶ OnStop ─▶ record ─▶ blocked | done (N PRs, first PR) | failed | killed: nothing
//! fail(why) ─▶ failed ("The runner crashed")
//! ```
//!
//! Each kind goes out once per sandbox and attempt (`run.toml`'s
//! `attempt`, which `resume` bumps), so a stop that runs twice pushes once.

use std::fs;
use std::path::{Path, PathBuf};

use time::OffsetDateTime;

use super::checkpoint;
use super::folder::{self, Layout, State, Status};
use super::notes;
use super::plan_info::Repo;
use super::Checked;
use crate::plan;
use crate::push::{self, Event};
use crate::stop::StopReason;

/// The real spool's folder (`$XDG_STATE_HOME/beagle/events`).
pub(crate) fn spool_dir() -> Option<PathBuf> {
    beagle_utils::events::dir()
}

/// What a push needs to know about the run.
pub(crate) struct Announce<'a> {
    /// The spool's folder; `None` sends nothing.
    pub dir: Option<&'a Path>,
    pub layout: &'a Layout,
    /// The sandbox id.
    pub id: &'a str,
    /// The plan's text, for its `title`.
    pub plan: &'a str,
    pub repo: &'a Repo,
}

impl Announce<'_> {
    /// Writes `event` for this run to the spool. Best effort, like every
    /// push.
    pub(crate) fn send(&self, event: Event<'_>) {
        let Some(dir) = self.dir else { return };
        let title = plan::title(self.plan).unwrap_or_default();
        let repo = self.repo.full();
        let run = push::Run {
            id: self.id,
            attempt: notes::attempt(self.layout),
            plan_title: &title,
            repo: Some(&repo),
        };
        if let Some(record) = push::record(&run, event, OffsetDateTime::now_utc()) {
            push::emit(Some(dir), &record);
        }
    }

    /// The push for a stop: `state.detail` as the summary and the draft
    /// PRs the saved checkpoint lists (its `prs`), when it lists any.
    pub(crate) fn stopped(&self, state: &State, reason: StopReason) {
        let prs = state
            .checkpoint
            .as_ref()
            .and_then(|path| fs::read_to_string(path).ok())
            .map(|text| checkpoint::prs(&text))
            .unwrap_or_default();
        self.send(Event::Stopped {
            reason,
            summary: state.detail.as_deref(),
            prs: &prs,
        });
    }
}

/// Records a run whose credentials failed before the runner started
/// (`run_id`'s early `blocked_auth`, exit 10) in `state.json`, and pushes
/// it.
pub(crate) fn blocked_before_start(
    layout: &Layout,
    id: &str,
    checked: &Checked,
    mut state: State,
    why: String,
) {
    state.status = Status::Stopped;
    state.stop_reason = Some(StopReason::BlockedAuth.as_str().to_owned());
    state.detail = Some(why);
    state.exit_code = Some(StopReason::BlockedAuth.exit_code());
    let _ = folder::write_state(layout, &mut state);
    let dir = spool_dir();
    let announce = Announce {
        dir: dir.as_deref(),
        layout,
        id,
        plan: &checked.text,
        repo: &checked.repo,
    };
    announce.stopped(&state, StopReason::BlockedAuth);
}

#[cfg(test)]
#[path = "tests_push.rs"]
mod tests;
