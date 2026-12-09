//! Server mode's own pushes: `stopped` when `off` runs, `not_ready` when
//! `on` ends with ✗ lines. `beagle serve` writes the third, `ending_soon`,
//! itself. All three are built by `beagle_serve::push::server_mode`, so they
//! share a title and a thread on the phone (`docs/serve-push.md`).

use std::thread;
use std::time::{Duration, Instant};

use beagle_serve::push::server_mode;
use beagle_utils::events::Record;
use time::OffsetDateTime;

use crate::report::{Line, Mark};
use crate::session::{now, Ctx};
use crate::state::fmt_dur;

/// How long `off` gives `beagle serve` to send `stopped` before stopping
/// it: more than serve's 2 s spool poll, plus the APNs request.
pub(crate) const PUSH_WAIT: Duration = Duration::from_secs(5);

impl Ctx {
    /// Writes `stopped` for a session that started at `since`. Returns
    /// when it was written, for [`Ctx::let_serve_send`].
    pub(crate) fn push_stopped(&self, since: i64) -> Option<Instant> {
        let ran = fmt_dur(now().saturating_sub(since));
        self.push(&server_mode::stopped(OffsetDateTime::now_utc(), &ran))
    }

    /// Writes `not_ready` with the first ✗ line, if there is one.
    pub(crate) fn push_not_ready(&self, lines: &[Line]) {
        if let Some(line) = lines.iter().find(|l| l.mark == Mark::Fail) {
            let _ = self.push(&server_mode::not_ready(
                OffsetDateTime::now_utc(),
                &line.text,
            ));
        }
    }

    /// Sleeps until [`Ctx::push_wait`] has passed since `written`, so the
    /// push is sent before serve stops.
    pub(crate) fn let_serve_send(&self, written: Option<Instant>) {
        if let Some(at) = written {
            thread::sleep(self.push_wait.saturating_sub(at.elapsed()));
        }
    }

    /// Spools `record`; when, if it was written. A failure only costs the
    /// push, so it is said on stderr and never fails the command.
    fn push(&self, record: &Record) -> Option<Instant> {
        match self.host.spool(record) {
            Ok(true) => Some(Instant::now()),
            Ok(false) => None,
            Err(e) => {
                eprintln!("beagle server-mode: push: {e}");
                None
            }
        }
    }
}
