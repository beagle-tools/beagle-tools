//! Noticing that the `beagle` binary was upgraded under a running serve.
//!
//! Homebrew installs each version in its own Cellar folder, relinks
//! `/opt/homebrew/bin/beagle` to it and deletes the old folder. A serve
//! started before that keeps running from the deleted file, and the macOS
//! application firewall (which allows incoming connections per binary)
//! then drops every connection to it: TCP connects, the TLS handshake
//! never gets an answer. So serve checks the binary it was started as
//! every [`INTERVAL`] and exits when it changed; launchd's `KeepAlive`
//! starts the new one.
//!
//! ```text
//! started as /opt/homebrew/bin/beagle ─▶ Cellar/beagle/0.28.0/bin/beagle  (stamp)
//!   brew upgrade ─▶ link now ─▶ Cellar/beagle/0.29.0/bin/beagle  (differs: exit)
//! ```

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How often the binary is checked.
pub const INTERVAL: Duration = Duration::from_secs(30);

/// The exit code after an upgrade (`EX_TEMPFAIL`): non-zero, so launchd
/// restarts serve under any `KeepAlive` setting.
pub const EXIT_UPGRADED: i32 = 75;

/// Which file a path resolved to, and that file's size and mtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    /// `path` resolved through its symlinks, or `None` when it is gone.
    #[must_use]
    pub fn of(path: &Path) -> Option<Self> {
        let path = std::fs::canonicalize(path).ok()?;
        let meta = std::fs::metadata(&path).ok()?;
        Some(Self {
            path,
            len: meta.len(),
            modified: meta.modified().ok(),
        })
    }
}

/// Why `launched` (the path serve was started as) no longer runs the
/// binary stamped as `started`; `None` while it still does.
#[must_use]
pub fn replaced(started: &Stamp, launched: &Path) -> Option<String> {
    match Stamp::of(launched) {
        None => Some(format!("{} is gone", launched.display())),
        Some(now) if now.path != started.path => Some(format!(
            "{} now runs {}, not {}",
            launched.display(),
            now.path.display(),
            started.path.display()
        )),
        Some(now) if now != *started => Some(format!("{} was rewritten", now.path.display())),
        Some(_) => None,
    }
}

/// The path this process was started as: `argv[0]` when it is absolute
/// (launchd's `ProgramArguments`, often a symlink), else the executable.
fn launched_as() -> Option<PathBuf> {
    std::env::args_os()
        .next()
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::current_exe().ok())
}

/// Starts the background check. Exits the process with
/// [`EXIT_UPGRADED`] once the binary changed. Does nothing when the
/// binary can't be found (serving goes on, unwatched).
pub fn spawn_watch() {
    let Some(launched) = launched_as() else {
        return;
    };
    let Some(started) = Stamp::of(&launched) else {
        return;
    };
    let spawned = std::thread::Builder::new()
        .name("serve-upgrade".into())
        .spawn(move || loop {
            std::thread::sleep(INTERVAL);
            if let Some(why) = replaced(&started, &launched) {
                eprintln!(
                    "beagle serve: the beagle binary changed ({why}); exiting so launchd \
                     starts the new one (started by hand? run `beagle serve` again)"
                );
                std::process::exit(EXIT_UPGRADED);
            }
        });
    if let Err(e) = spawned {
        eprintln!("beagle serve:   upgrade watch: could not start: {e}");
    }
}

#[cfg(all(test, unix))]
#[path = "tests/upgrade.rs"]
mod tests;
