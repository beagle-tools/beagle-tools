//! `extend`: a timed session's end, moved later without stopping it.
//!
//! A new `caffeinate -t` and timer start first, then the old ones stop, so
//! the Mac is never without its power assertion. `beagle serve`, the
//! startup file and the `--lid` watchdog keep running: the watchdog
//! re-reads `caffeinate.pid` ([`crate::lid::WATCHDOG`]), and state files
//! are written atomically, so it never sees a missing pid mid-swap.

use std::io::{self, Write};

use crate::cli::{MAX_HOURS, MAX_SECS};
use crate::procs::{stop, Target};
use crate::session::{io_err, now, Ctx, Res};

/// Why `extend` didn't.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Extend {
    /// Nothing to extend: server mode is off, has no timer (a session from
    /// an older beagle), would end more than [`MAX_HOURS`] from now, or
    /// can't be extended safely (the old script's session, an old `--lid` one).
    Refused(String),
    /// Starting the new `caffeinate` or timer, or writing state, failed.
    Failed(String),
}

impl Extend {
    pub(crate) fn into_message(self) -> String {
        match self {
            Self::Refused(m) | Self::Failed(m) => m,
        }
    }
}

impl Ctx {
    /// `extend`: moves the running session's end to `max(until, now) +
    /// secs`, refused when that is more than [`MAX_HOURS`] from now. A new `caffeinate -t` and timer start first, then the old
    /// ones stop, so the Mac is never without its assertion; serve, the
    /// startup file and the `--lid` watchdog (which follows
    /// `caffeinate.pid`) keep running. Returns the new end, epoch seconds.
    pub(crate) fn extend_session(&self, secs: u64) -> Result<i64, Extend> {
        let dir = self
            .active()
            .ok_or_else(|| Extend::Refused("server mode is off — nothing to extend".into()))?;
        if dir != &self.state {
            return Err(Extend::Refused(
                "this session was started by the old server-mode script — \
                 run 'beagle server-mode off', then 'beagle server-mode on -t <hours>'"
                    .into(),
            ));
        }
        let Some(until) = dir.read_i64("until") else {
            return Err(Extend::Refused(
                "this session has no end time (started by an older beagle) — run \
                 'beagle server-mode off', then 'beagle server-mode on' to get a timed session"
                    .into(),
            ));
        };
        if dir
            .read("lid")
            .is_some_and(|v| v != crate::lid::LID_FOLLOWS)
        {
            return Err(Extend::Refused(
                "this --lid session started before extend existed: its lid watchdog \
                 follows the first caffeinate, so extending would turn lid sleep back on — \
                 run 'beagle server-mode off', then 'on -t <hours> --lid'"
                    .into(),
            ));
        }
        let now = now();
        let new_until = until
            .max(now)
            .saturating_add(i64::try_from(secs).unwrap_or(i64::MAX));
        let max = i64::try_from(MAX_SECS).unwrap_or(i64::MAX);
        if new_until - now > max {
            let room = (now + max - until.max(now)).max(0);
            return Err(Extend::Refused(format!(
                "that would end it in {}, and server mode ends at most {MAX_HOURS}h from now — \
                 it ends in {} and can be extended by at most {} more",
                crate::state::fmt_dur(new_until - now),
                crate::state::fmt_dur(until - now),
                crate::state::fmt_dur(room)
            )));
        }
        let left = u64::try_from(new_until - now).unwrap_or(1).max(1);
        let old_caf = dir.read_pid("caffeinate.pid");
        let old_timer = dir.read_pid("timer.pid");
        let failed = |e: String| Extend::Failed(format!("{e} — the session is unchanged"));

        let caf = self.spawn_caffeinate(left).map_err(failed)?;
        let timer = match self.spawn_timer(left) {
            Ok(pid) => pid,
            Err(e) => {
                stop(&self.progs, Target::Pid(caf));
                return Err(failed(e));
            }
        };
        let write = || -> io::Result<()> {
            dir.write("caffeinate.pid", caf)?;
            dir.write("timer.pid", timer)?;
            dir.write("until", new_until)
        };
        if let Err(e) = write() {
            // Put the old session's files back and drop the new processes.
            if let Some(p) = old_caf {
                let _ = dir.write("caffeinate.pid", p);
            }
            if let Some(p) = old_timer {
                let _ = dir.write("timer.pid", p);
            }
            let _ = dir.write("until", until);
            stop(&self.progs, Target::Pid(timer));
            stop(&self.progs, Target::Pid(caf));
            return Err(failed(format!("write state: {e}")));
        }
        if let Some(tp) = old_timer.filter(|&p| p != std::process::id()) {
            stop(&self.progs, Target::Pid(tp));
        }
        if let Some(cp) = old_caf {
            stop(&self.progs, Target::Pid(cp));
        }
        Ok(new_until)
    }

    /// `extend <hours>` in a terminal.
    pub(crate) fn extend(&self, hours: &str, secs: u64, out: &mut dyn Write) -> Res {
        let until = self.extend_session(secs).map_err(Extend::into_message)?;
        let clock = self
            .clock(until)
            .map(|c| format!(" ({c})"))
            .unwrap_or_default();
        writeln!(
            out,
            "server mode extended by {hours}h — ends in {}{clock}",
            crate::state::fmt_dur(until - now())
        )
        .map_err(io_err("write"))
    }
}
