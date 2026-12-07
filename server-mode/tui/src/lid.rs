//! `--lid`: keep serving with the lid closed (`pmset -a disablesleep 1`),
//! and make sure it is always undone.
//!
//! `on --lid` runs one `sudo sh -c` ([`WATCHDOG`]) that sets
//! `disablesleep 1` and leaves a root watchdog behind: it polls the
//! session's `caffeinate` and sets `disablesleep 0` the moment it is gone.
//! So `off`, the timer, `caffeinate -t`'s backstop and a crash all restore
//! lid sleep without needing sudo again. `off` also checks, and restores it
//! itself (`sudo -n`, then sudo with a prompt) if it is still on. A reboot
//! kills the watchdog but not the setting, so `on`, `status` and `beagle
//! doctor` look for a leftover `SleepDisabled 1` and offer to fix it.

use std::io::Write;
use std::thread;
use std::time::{Duration, Instant};

use crate::report::Line;
use crate::session::{io_err, Ctx, Res};

/// Run as root by `sudo sh -c WATCHDOG _ <pmset> <caffeinate pid> <secs>`:
/// lid sleep off now, back on once that pid is gone (polled every `secs`).
pub(crate) const WATCHDOG: &str = r#""$1" -a disablesleep 1 || exit 1
( trap '' HUP; while kill -0 "$2" 2>/dev/null; do sleep "$3"; done; "$1" -a disablesleep 0 ) </dev/null >/dev/null 2>&1 &"#;

/// How often the watchdog looks at the session.
pub(crate) const WATCH_SECS: u64 = 5;

/// How long `off` waits for the watchdog before restoring it itself.
pub(crate) const LID_WAIT: Duration = Duration::from_secs(12);

/// The manual fix, for messages.
const FIX: &str = "sudo pmset -a disablesleep 0";

/// `SleepDisabled` from `pmset -g` output, if it is listed.
pub(crate) fn parse_sleep_disabled(text: &str) -> Option<bool> {
    text.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        (words.next()? == "SleepDisabled").then(|| words.next() == Some("1"))
    })
}

/// The warning for lid sleep left disabled while server mode is off (a
/// reboot during a `--lid` session, or someone else's `pmset`).
pub(crate) fn leftover(sleep_disabled: Option<bool>, server_on: bool) -> Option<String> {
    (sleep_disabled == Some(true) && !server_on).then(|| {
        format!(
            "lid sleep is disabled (pmset SleepDisabled 1) but server mode is off — \
             this Mac never sleeps, even closed in a bag; fix: `{FIX}` \
             (or `beagle server-mode status` in a terminal)"
        )
    })
}

impl Ctx {
    /// `on --lid`, once `caffeinate` runs as `caf`: explains, asks sudo
    /// (password in the terminal), records it. A refusal (no admin
    /// rights, a managed Mac, no terminal) is a warning: `on` carries on
    /// without it.
    pub(crate) fn lid_on(&self, caf: u32, out: &mut dyn Write) -> Result<Line, String> {
        let w = io_err("write");
        writeln!(
            out,
            "  --lid: keeping the Mac awake with the lid closed (sudo pmset -a disablesleep 1);\n  \
             it is undone by `off`, the timer, or when server mode stops — sudo may ask for your password"
        )
        .map_err(&w)?;
        out.flush().map_err(&w)?;
        if let Err(e) = self.host.lid_disable_sleep(caf) {
            return Ok(Line::warn(format!(
                "lid: couldn't disable lid sleep ({e}) — carrying on without --lid; \
                 closing the lid will sleep the Mac"
            )));
        }
        self.state.write("lid", 1).map_err(io_err("write state"))?;
        if self.host.on_battery() {
            return Ok(Line::warn(
                "lid: awake with the lid closed, on battery — it drains and can get hot in a bag; plug in",
            ));
        }
        Ok(Line::ok("lid: awake with the lid closed"))
    }

    /// `status` while on: what the lid does.
    pub(crate) fn lid_line(&self, recorded: bool) -> Option<Line> {
        let disabled = self.host.sleep_disabled();
        match (recorded, disabled) {
            (true, Some(true)) => Some(Line::ok("lid: awake with the lid closed")),
            (true, _) => Some(Line::warn(
                "lid: --lid was set but lid sleep is back on — closing the lid will sleep the Mac",
            )),
            (false, Some(true)) => Some(Line::warn(
                "lid: lid sleep is disabled, not by this session — `off` restores it",
            )),
            (false, _) => None,
        }
    }

    /// After `off` stopped the session: lid sleep must be back. Waits for
    /// the watchdog when this session set it, then restores it itself.
    pub(crate) fn lid_off(&self, recorded: bool, out: &mut dyn Write) -> Res {
        if recorded {
            let end = Instant::now() + self.lid_wait;
            while self.host.sleep_disabled() == Some(true) && Instant::now() < end {
                thread::sleep(Duration::from_millis(200));
            }
        }
        match self.host.sleep_disabled() {
            Some(true) => self.lid_fix(false, out),
            _ if recorded => writeln!(out, "  lid sleep restored").map_err(io_err("write")),
            _ => Ok(()),
        }
    }

    /// When server mode is off and lid sleep is still disabled: warns and
    /// restores it (`sudo -n`, else sudo with a prompt in a terminal —
    /// asking first when `ask`). Never leaves it on silently.
    pub(crate) fn lid_fix(&self, ask: bool, out: &mut dyn Write) -> Res {
        let w = io_err("write");
        let Some(warning) = leftover(self.host.sleep_disabled(), false) else {
            return Ok(());
        };
        writeln!(out, "  ⚠ {warning}").map_err(&w)?;
        let mut done = self.host.lid_restore(false).is_ok();
        if !done && self.host.interactive() {
            if ask {
                write!(
                    out,
                    "  restore normal lid sleep now (sudo may ask for your password)? [Y/n] "
                )
                .map_err(&w)?;
                out.flush().map_err(&w)?;
            }
            if !ask || self.host.ask_yes() {
                done = self.host.lid_restore(true).is_ok();
            }
        }
        if done && self.host.sleep_disabled() != Some(true) {
            writeln!(out, "  ✓ lid sleep restored").map_err(&w)
        } else {
            writeln!(
                out,
                "  ✗ lid sleep is still disabled — run `{FIX}` (sudo refused or no terminal)"
            )
            .map_err(&w)
        }
    }

    /// For `beagle doctor`: [`leftover`] for this Mac.
    pub(crate) fn lid_warning(&self) -> Option<String> {
        leftover(self.host.sleep_disabled(), self.active().is_some())
    }
}
