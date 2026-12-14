//! Moving onto a new binary after an upgrade.
//!
//! `brew upgrade` relinks `beagle` to a new Cellar folder, but a running
//! daemon keeps the old code until it restarts, and the old code may not
//! know the new manifests (`deny_unknown_fields`: a new runner or field is
//! refused every tick). So the daemon watches the binary it was started
//! as ([`beagle_utils::binwatch`]) and, between ticks (never inside one,
//! and runs live on in tmux anyway), moves onto the new one:
//!
//! ```text
//! under launchd (com.agentd.daemon):
//!   tmux session agentd-upgrade ─▶ `<ctl> daemon restart`
//!     (bootout + bootstrap: a plain relaunch can fail with EX_CONFIG 78
//!      after an upgrade, re-registering the unit does not)
//!   this daemon stops ticking and waits to be stopped; if nothing
//!   stops it within HANDOFF_WAIT it goes back to work and tries again later
//! started some other way:
//!   exit 75 (EX_TEMPFAIL) so a service manager that restarts on failure
//!   starts the new binary; by hand, run it again
//! ```
//!
//! The restart runs in tmux, like every run, so stopping this daemon does
//! not stop it.

use std::path::Path;
use std::time::Duration;

use beagle_utils::binwatch::Watch;
use beagle_utils::shell::quote;
use tracing::{error, info, warn};

/// launchd's label for the daemon's unit (`agentctl daemon install`).
pub(crate) const LABEL: &str = "com.agentd.daemon";

/// The tmux session the restart runs in.
const SESSION: &str = "agentd-upgrade";

/// How long the old daemon waits for the restart to stop it.
const HANDOFF_WAIT: Duration = Duration::from_secs(120);

/// How long until the next try after a handoff that did not take.
const RETRY_AFTER: Duration = Duration::from_mins(30);

/// What to do once the binary changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Plan {
    /// Started by launchd: have `<argv> daemon restart` re-register the
    /// unit, from a tmux session.
    Handoff {
        /// The shell command the session runs.
        script: String,
    },
    /// Not under launchd: exit [`beagle_utils::binwatch::EXIT_UPGRADED`].
    Exit,
}

/// The plan for a daemon started by `xpc_service` (launchd's
/// `XPC_SERVICE_NAME`, the job's label) whose control command is
/// `ctl_argv`; the restart's output is appended to `log`.
pub(crate) fn plan(xpc_service: Option<&str>, ctl_argv: &[String], log: &Path) -> Plan {
    if xpc_service != Some(LABEL) || ctl_argv.is_empty() {
        return Plan::Exit;
    }
    let restart = ctl_argv
        .iter()
        .map(|w| quote(w))
        .chain(["daemon", "restart"].map(str::to_owned))
        .collect::<Vec<_>>()
        .join(" ");
    // A moment's pause so the old daemon is idle before it is stopped.
    Plan::Handoff {
        script: format!(
            "sleep 2; {{ date; {restart}; }} >> {} 2>&1",
            quote(&log.to_string_lossy())
        ),
    }
}

/// Watches the binary; [`Upgrade::between_ticks`] acts once it changed.
pub(crate) struct Upgrade {
    watch: Option<Watch>,
    ctl_argv: Vec<String>,
    /// Starts the restart's session: [`crate::tmux::new_session`]; a fake
    /// in tests.
    start: fn(&str, &Path, &str) -> anyhow::Result<()>,
    /// How long to wait to be stopped: [`HANDOFF_WAIT`].
    wait: Duration,
}

impl std::fmt::Debug for Upgrade {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Upgrade")
            .field("watch", &self.watch)
            .field("ctl_argv", &self.ctl_argv)
            .finish_non_exhaustive()
    }
}

/// What the loop does next.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Next {
    /// Keep ticking.
    Tick,
    /// Exit with [`beagle_utils::binwatch::EXIT_UPGRADED`].
    Exit,
}

impl Upgrade {
    /// Watches the binary this process was started as.
    pub(crate) fn new(ctl_argv: Vec<String>) -> Self {
        let watch = Watch::this_process();
        if watch.is_none() {
            warn!("cannot stamp the daemon's own binary; upgrades need `daemon restart`");
        }
        Self {
            watch,
            ctl_argv,
            start: crate::tmux::new_session,
            wait: HANDOFF_WAIT,
        }
    }

    /// Called between ticks: nothing until the binary changed, then the
    /// handoff (or [`Next::Exit`]). `beat` keeps the heartbeat fresh while
    /// the old daemon waits to be stopped. `service` is launchd's
    /// `XPC_SERVICE_NAME` for this process.
    pub(crate) fn between_ticks(&mut self, service: Option<&str>, beat: &dyn Fn()) -> Next {
        let Some(why) = self.watch.as_mut().and_then(Watch::poll) else {
            return Next::Tick;
        };
        let log = agent_core::paths::state_dir().map_or_else(
            |_| std::env::temp_dir().join("agentd-upgrade.log"),
            |d| d.join("logs/daemon-upgrade.log"),
        );
        match plan(service, &self.ctl_argv, &log) {
            Plan::Exit => {
                warn!(%why, "the daemon's binary changed; exiting so the new one starts (started by hand? run it again)");
                Next::Exit
            }
            Plan::Handoff { script } => {
                info!(%why, log = %log.display(), "the daemon's binary changed; restarting onto it");
                self.handoff(&script, beat);
                Next::Tick
            }
        }
    }

    fn handoff(&mut self, script: &str, beat: &dyn Fn()) {
        let _ = crate::tmux::kill_session(SESSION);
        let home = beagle_utils::paths::home_dir().unwrap_or_else(|| "/".into());
        if let Err(e) = (self.start)(SESSION, &home, script) {
            error!(error = %format!("{e:#}"), "could not start the restart; still on the old binary — run `daemon restart`");
            self.retry_later();
            return;
        }
        // The restart stops this process; until then, no ticks.
        let deadline = std::time::Instant::now() + self.wait;
        loop {
            beat();
            if std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_secs(2).min(self.wait));
        }
        error!("the restart did not stop the old daemon; carrying on with the old binary — run `daemon restart` (or `daemon install`)");
        self.retry_later();
    }

    /// Looks again only after [`RETRY_AFTER`]; the stamp stays the old
    /// binary's, so the change is still seen then.
    fn retry_later(&mut self) {
        if let Some(watch) = self.watch.as_mut() {
            watch.defer(RETRY_AFTER);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn under_launchd_the_restart_runs_the_control_command() {
        let log = Path::new("/state/logs/daemon-upgrade.log");
        let script = match plan(
            Some(LABEL),
            &argv(&["/opt/homebrew/bin/beagle", "agent"]),
            log,
        ) {
            Plan::Handoff { script } => script,
            Plan::Exit => String::new(),
        };
        assert_eq!(
            script,
            "sleep 2; { date; '/opt/homebrew/bin/beagle' 'agent' daemon restart; } \
             >> '/state/logs/daemon-upgrade.log' 2>&1"
        );
    }

    #[test]
    fn anywhere_else_the_daemon_exits() {
        let log = Path::new("/l");
        let ctl = argv(&["/opt/homebrew/bin/beagle", "agent"]);
        assert_eq!(plan(None, &ctl, log), Plan::Exit);
        assert_eq!(plan(Some("com.other.job"), &ctl, log), Plan::Exit);
        assert_eq!(plan(Some(LABEL), &[], log), Plan::Exit);
    }

    #[test]
    fn an_unchanged_binary_keeps_ticking() {
        let mut upgrade = Upgrade::new(argv(&["agentctl"]));
        assert_eq!(upgrade.between_ticks(Some(LABEL), &|| {}), Next::Tick);
    }

    static STARTED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

    fn fake_start(session: &str, _: &Path, script: &str) -> anyhow::Result<()> {
        STARTED
            .lock()
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .push(format!("{session}: {script}"));
        Ok(())
    }

    /// An `Upgrade` watching `<dir>/bin/agentd` → `Cellar/1/agentd`, already
    /// relinked to `Cellar/2/agentd` (as `brew upgrade` does).
    fn upgraded(dir: &Path) -> Option<Upgrade> {
        let old = dir.join("Cellar/1/agentd");
        let new = dir.join("Cellar/2/agentd");
        let link = dir.join("bin/agentd");
        for exe in [&old, &new] {
            std::fs::create_dir_all(exe.parent()?).ok()?;
            std::fs::write(exe, exe.to_string_lossy().as_bytes()).ok()?;
        }
        std::fs::create_dir_all(link.parent()?).ok()?;
        std::os::unix::fs::symlink(&old, &link).ok()?;
        let watch = Watch::new(link.clone(), Duration::ZERO)?;
        std::fs::remove_file(&link).ok()?;
        std::os::unix::fs::symlink(&new, &link).ok()?;
        Some(Upgrade {
            watch: Some(watch),
            ctl_argv: argv(&["/x/beagle", "agent"]),
            start: fake_start,
            wait: Duration::ZERO,
        })
    }

    #[test]
    fn an_upgrade_by_hand_exits_and_under_launchd_hands_over_once() {
        let dir = std::env::temp_dir().join(format!("agentd-upgrade-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let by_hand = upgraded(&dir.join("hand")).map(|mut u| u.between_ticks(None, &|| {}));
        assert_eq!(by_hand, Some(Next::Exit));

        let beats = std::cell::Cell::new(0);
        let mut launchd = upgraded(&dir.join("launchd"));
        let next = launchd
            .as_mut()
            .map(|u| u.between_ticks(Some(LABEL), &|| beats.set(beats.get() + 1)));
        // Nothing stopped this process: it carries on, still beating.
        assert_eq!(next, Some(Next::Tick));
        assert!(beats.get() >= 1);
        let started = STARTED.lock().map(|s| s.clone()).unwrap_or_default();
        assert_eq!(started.len(), 1, "{started:?}");
        assert!(started[0]
            .starts_with("agentd-upgrade: sleep 2; { date; '/x/beagle' 'agent' daemon restart; }"));
        // The next try waits RETRY_AFTER, not the next tick.
        let again = launchd
            .as_mut()
            .map(|u| u.between_ticks(Some(LABEL), &|| {}));
        assert_eq!(again, Some(Next::Tick));
        assert_eq!(STARTED.lock().map(|s| s.len()).unwrap_or_default(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
