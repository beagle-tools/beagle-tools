//! Server mode as `beagle serve` reports it at `GET /v1/server-mode`:
//! read from the state files only, never changing anything.
//!
//! The checklist is saved by `on` and `status` (the `checks` file: the
//! epoch second it ran, then one `ok|warn|fail <text>` line per check), so
//! the phone sees what the Mac last printed without re-running the checks.

use std::fmt::Write as _;
use std::path::Path;

use beagle_serve::api::server_mode::{Checks, ServerMode, Startup};

use crate::procs::{alive, Target};
use crate::report::{Line, Mark};
use crate::session::{now, Ctx};
use crate::state::StateDir;

/// The state file holding the last checklist.
const CHECKS: &str = "checks";

/// Saves `lines` as the last checklist; a failure only loses the phone's
/// copy, so it is ignored.
pub(crate) fn save_checks(dir: &StateDir, lines: &[Line]) {
    let mut text = now().to_string();
    for line in lines {
        let mark = match line.mark {
            Mark::Ok => "ok",
            Mark::Warn => "warn",
            Mark::Fail => "fail",
        };
        let _ = write!(text, "\n{mark} {}", line.text.replace('\n', " "));
    }
    let _ = dir.write(CHECKS, text);
}

/// The saved checklist, if any.
pub(crate) fn read_checks(dir: &StateDir) -> Option<Checks> {
    let text = dir.read(CHECKS)?;
    let mut lines = text.lines();
    let mut checks = Checks {
        checked_at: lines.next()?.trim().parse().ok()?,
        ..Checks::default()
    };
    for line in lines {
        match line.split_once(' ') {
            Some(("ok", _)) => checks.ok += 1,
            Some(("warn", text)) => checks.warnings.push(text.to_owned()),
            Some(("fail", text)) => checks.failures.push(text.to_owned()),
            _ => {}
        }
    }
    Some(checks)
}

impl Ctx {
    /// Server mode now: off unless a session's `caffeinate` is alive.
    pub(crate) fn snapshot(&self) -> ServerMode {
        let Some(dir) = self.active() else {
            return ServerMode::default();
        };
        let startup = dir.read("file").map(|file| Startup {
            file: Path::new(&file)
                .file_name()
                .map_or(file.clone(), |n| n.to_string_lossy().into_owned()),
            running: dir
                .read_pid("startup.pid")
                .is_some_and(|pid| alive(&self.progs, Target::Pid(pid))),
        });
        ServerMode {
            on: true,
            since: dir.read_i64("since"),
            until: dir.read_i64("until"),
            lid: dir.read("lid").is_some(),
            startup,
            checks: read_checks(dir),
        }
    }
}
