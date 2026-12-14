//! Noticing that the binary a long-running process was started from was
//! upgraded under it.
//!
//! Homebrew installs each version in its own Cellar folder, relinks
//! `/opt/homebrew/bin/beagle` to it and deletes the old folder. A daemon
//! started before that keeps running the old code from the deleted file
//! until it restarts. `beagle serve` and both agent daemons stamp the
//! binary they were started as and compare it now and then:
//!
//! ```text
//! started as /opt/homebrew/bin/beagle ─▶ Cellar/beagle/0.28.0/bin/beagle  (stamp)
//!   brew upgrade ─▶ link now ─▶ Cellar/beagle/0.29.0/bin/beagle  (differs)
//! ```

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// How often a [`Watch`] looks at the binary.
pub const INTERVAL: Duration = Duration::from_secs(30);

/// The exit code a daemon uses after an upgrade (`EX_TEMPFAIL`):
/// non-zero, so a service manager that restarts on failure starts it again.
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

/// Why `launched` (the path a process was started as) no longer runs the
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
#[must_use]
pub fn launched_as() -> Option<PathBuf> {
    std::env::args_os()
        .next()
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::current_exe().ok())
}

/// A binary stamped at start, checked at most every `every`.
#[derive(Debug, Clone)]
pub struct Watch {
    launched: PathBuf,
    started: Stamp,
    every: Duration,
    next: Instant,
}

impl Watch {
    /// Watches `launched` from now on; `None` when it can't be stamped
    /// (the process then just runs unwatched).
    #[must_use]
    pub fn new(launched: PathBuf, every: Duration) -> Option<Self> {
        let started = Stamp::of(&launched)?;
        Some(Self {
            launched,
            started,
            every,
            next: Instant::now() + every,
        })
    }

    /// Watches the binary this process was started as ([`launched_as`]),
    /// every [`INTERVAL`].
    #[must_use]
    pub fn this_process() -> Option<Self> {
        Self::new(launched_as()?, INTERVAL)
    }

    /// The path being watched.
    #[must_use]
    pub fn launched(&self) -> &Path {
        &self.launched
    }

    /// Pushes the next check `by` from now (after a failed handover).
    pub fn defer(&mut self, by: Duration) {
        self.next = Instant::now() + by;
    }

    /// Checks the binary when a check is due: `Some(why)` once it was
    /// replaced. Cheap to call on every loop pass.
    pub fn poll(&mut self) -> Option<String> {
        let now = Instant::now();
        if now < self.next {
            return None;
        }
        self.next = now + self.every;
        replaced(&self.started, &self.launched)
    }
}

#[cfg(all(test, unix))]
#[path = "tests/binwatch.rs"]
mod tests;
