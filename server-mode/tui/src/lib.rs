//! `beagle server-mode` — get a Mac ready to serve the Beagle phone app,
//! and keep it awake while the screen locks.
//!
//! `on` runs the user's `[[before]]` steps from `server-mode.toml` (e.g.
//! connect a VPN), starts `beagle serve` (its launchd agent) and waits for
//! its health check, holds a `caffeinate -i -s` power assertion (no idle
//! sleep, and no system sleep on AC power; the display still sleeps and the
//! screen still locks), optionally ends it after `-t <hours>`, optionally
//! runs a startup file in its own process group, checks the certificate,
//! agentd and exposure, locks the screen and prints one ready summary.
//! `off` (or the timer) stops all of it, stops `beagle serve`, and runs the
//! `--on-stop` file and the `[[after]]` steps. State is one value per file
//! under `$XDG_STATE_HOME/beagle/server-mode/` (default
//! `~/.local/state/beagle/server-mode/`); `status`, `off` and `log` also
//! understand a session the old standalone script started in
//! `~/.local/state/server-mode/`.
//!
//! ```text
//! run ──▶ cli (parse) ──▶ session (on/off) · report (status/log/lock)
//!                              ├──▶ config (server-mode.toml) · steps (sh -c)
//!                              ├──▶ extend (a timed session's end, later)
//!                              ├──▶ lid (--lid: pmset disablesleep, always undone)
//!                              ├──▶ host (power, lock, serve, agentd; faked in tests)
//!                              ├──▶ state (one value per file)
//!                              ├──▶ snapshot (state → `beagle serve`'s `/v1/server-mode`)
//!                              └──▶ procs (spawn detached, signal, stop)
//! ```

// Only macOS runs the commands; elsewhere they still build (and their
// tests run) but nothing calls them.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

mod cli;
#[cfg(unix)]
mod config;
#[cfg(unix)]
mod extend;
#[cfg(unix)]
mod host;
#[cfg(unix)]
mod lid;
#[cfg(unix)]
mod notify;
#[cfg(unix)]
mod procs;
#[cfg(unix)]
mod report;
#[cfg(unix)]
mod session;
#[cfg(unix)]
mod snapshot;
#[cfg(unix)]
mod state;
#[cfg(unix)]
mod steps;

#[cfg(all(test, unix))]
mod tests;

use std::ffi::OsString;
use std::process::ExitCode;

pub use beagle_serve::api::server_mode::ExtendError;

/// One line for `beagle help`.
pub const ABOUT: &str = "get this Mac ready to serve the phone app, awake and locked";

/// `beagle server-mode --help`.
const HELP: &str = "\
beagle server-mode — get this Mac ready to serve the Beagle phone app.

  beagle server-mode [on]                       ready + awake for 4 hours, then off
  beagle server-mode on -t 8                    for 8 hours (decimals ok, at most 24)
  beagle server-mode on --start-up -f run.sh    also run run.sh in the background
  beagle server-mode on --on-stop stop.sh       run stop.sh when server mode ends
  beagle server-mode on --new-pairing           rotate the pairing token, show the QR code
  beagle server-mode on --no-serve              don't start or stop beagle serve
  beagle server-mode on --no-lock               don't lock the screen now
  beagle server-mode on --lid                   stay awake with the lid closed (sudo)
  beagle server-mode extend 2                   end the session 2 hours later (decimals ok)
  beagle server-mode off                        let it sleep again, stop beagle serve
  beagle server-mode status                     on/off, time left, the checklist
  beagle server-mode log                        the steps' and startup file's output
  beagle server-mode lock                       lock the screen now

`on`, in order: the [[before]] steps in ~/.config/beagle/server-mode.toml
(each `sh -c`, must exit 0), start beagle serve and wait for its health
check, keep the Mac awake, check the certificate, agentd and exposure,
lock the screen, and print \"Ready — open Beagle on your phone\" (or what's
wrong). `off`, or the timer running out, stops beagle serve, the startup
file and everything it spawned, then runs --on-stop and the [[after]] steps.

Every session ends: after -t hours (or `hours` in server-mode.toml), 4
by default, never more than 24. `extend <hours>` moves the end to the
later of its end and now, plus <hours>: a new caffeinate -t and timer
start, then the old ones stop; beagle serve, the startup file and --lid
keep running. It refuses an end more than 24 hours from now. The phone
app does the same through beagle serve (POST /v1/server-mode/extend).

Awake is `caffeinate -i -s`: no idle sleep (and no system sleep on AC), but
the display still sleeps and the screen locks. Closing the lid still sleeps
the Mac unless it is on power with an external display, or `--lid` (or
`lid = true`) is given: that runs `sudo pmset -a disablesleep 1`, and a root
watchdog sets it back to 0 as soon as server mode stops (`off`, the timer,
a crash). After a reboot, `on`, `status` and `beagle doctor` flag a
leftover and offer to fix it. Flags override
server-mode.toml (keys: serve, new_pairing, lock, lid, hours, start_up, on_stop,
[[before]], [[after]]; see server-mode/README.md). macOS only.
";

/// Prefix for every error line.
const PROGRAM: &str = "beagle server-mode";

/// For `beagle doctor`: a warning when lid sleep is disabled (`pmset`
/// `SleepDisabled 1`) while server mode is off, so the Mac never sleeps.
/// `None` when all is well, or off macOS.
#[must_use]
pub fn lid_warning() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        session::Ctx::system().ok()?.lid_warning()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// For `beagle serve`'s `GET /v1/server-mode`: on/off, since, until, the
/// lid flag, the startup file and the last checklist, read from the state
/// files without changing anything. Always off where server mode can't run.
///
/// # Errors
/// When there is no home directory to find the state in.
pub fn snapshot() -> Result<beagle_serve::api::server_mode::ServerMode, String> {
    #[cfg(unix)]
    {
        session::Ctx::system().map(|ctx| ctx.snapshot())
    }
    #[cfg(not(unix))]
    {
        Ok(beagle_serve::api::server_mode::ServerMode::default())
    }
}

/// For `beagle serve`'s `POST /v1/server-mode/extend`: moves the running
/// session's end `hours` later (as `beagle server-mode extend`), then
/// returns server mode as [`snapshot`] reads it.
///
/// # Errors
/// [`ExtendError::Refused`] when there is nothing to extend (off, no
/// timer, a session that can't be extended safely) or the new end would
/// be more than 24 hours from now, [`ExtendError::Failed`]
/// when starting the new timer or writing state failed.
pub fn extend(hours: f64) -> Result<beagle_serve::api::server_mode::ServerMode, ExtendError> {
    if !hours.is_finite() || hours <= 0.0 || hours > 1.0e6 {
        return Err(ExtendError::Refused(format!(
            "hours must be a positive number, got {hours}"
        )));
    }
    #[cfg(target_os = "macos")]
    {
        // Bounded above, so the truncating cast is exact enough.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let secs = ((hours * 3600.0) as u64).max(1);
        let ctx = session::Ctx::system().map_err(ExtendError::Failed)?;
        ctx.extend_session(secs).map_err(|e| match e {
            extend::Extend::Refused(m) => ExtendError::Refused(m),
            extend::Extend::Failed(m) => ExtendError::Failed(m),
        })?;
        Ok(ctx.snapshot())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(ExtendError::Refused(
            "server mode runs on macOS only".into(),
        ))
    }
}

/// Runs `beagle server-mode` with the arguments after `server-mode`.
pub fn run(args: Vec<OsString>) -> ExitCode {
    let words: Vec<String> = args
        .into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let cmd = match cli::parse(&words) {
        Ok(cmd) => cmd,
        Err(e) => {
            eprintln!("{PROGRAM}: {e}");
            return ExitCode::from(2);
        }
    };
    if cmd == cli::Cmd::Help {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    execute(cmd)
}

#[cfg(target_os = "macos")]
fn execute(cmd: cli::Cmd) -> ExitCode {
    let result = session::Ctx::system().and_then(|ctx| {
        let mut out = std::io::stdout().lock();
        ctx.exec(cmd, &mut out)
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{PROGRAM}: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn execute(_cmd: cli::Cmd) -> ExitCode {
    eprintln!("{PROGRAM}: macOS only (it keeps a Mac awake with caffeinate)");
    ExitCode::FAILURE
}
