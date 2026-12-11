//! Following the event spools (`$XDG_STATE_HOME/beagle/events/<tool>.jsonl`)
//! from where serve last stopped, with the cursor kept on disk. The
//! cursor logic is shared ([`beagle_utils::events::follow`]); serve adds
//! the age limit.

use std::path::PathBuf;
use std::time::Duration;

use beagle_utils::events::Record;
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

pub use beagle_utils::events::follow::Cursor;

/// Events older than this when serve reads them are dropped, so a Mac that
/// slept doesn't wake the phone with stale news.
pub const MAX_AGE: Duration = Duration::from_mins(10);

/// Reads new events from every tool's spool.
#[derive(Debug)]
pub struct Follower(beagle_utils::events::follow::Follower);

impl Follower {
    /// Follows `tools`' spools in `dir`, keeping the cursors in
    /// `cursor_path` (a missing or broken one starts at each file's end).
    #[must_use]
    pub fn new(dir: PathBuf, cursor_path: PathBuf, tools: Vec<String>) -> Self {
        Self(beagle_utils::events::follow::Follower::new(
            dir,
            cursor_path,
            tools,
        ))
    }

    /// The events written since the last poll, at most [`MAX_AGE`] old at
    /// `now`, oldest first. Lines that don't parse are skipped and
    /// reported in the second list.
    pub fn poll(&mut self, now: OffsetDateTime) -> (Vec<Record>, Vec<String>) {
        let (records, problems) = self.0.poll();
        (
            records.into_iter().filter(|r| fresh(r, now)).collect(),
            problems,
        )
    }
}

/// Whether `r` happened at most [`MAX_AGE`] before `now` (an unreadable
/// time counts as stale).
fn fresh(r: &Record, now: OffsetDateTime) -> bool {
    OffsetDateTime::parse(&r.time, &Rfc3339).is_ok_and(|t| now - t <= MAX_AGE)
}
