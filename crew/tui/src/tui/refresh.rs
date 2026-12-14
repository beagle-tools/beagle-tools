//! The TUI's background refresh: one thread builds the view every
//! [`EVERY`], or at once when the UI pokes it (after an action), and hands
//! each build to the UI over a channel.
//!
//! ```text
//! UI ── poke() ──▶ refresh thread: build ▶ send ──▶ UI: latest()
//!                  wait EVERY or a poke; ends once the UI drops the Refresher
//! ```
//!
//! Dropping the [`Refresher`] doesn't wait for a build in flight (one can
//! take seconds while Rex answers): the thread ends after it, unseen.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use super::CrewView;
use crate::lead::{Actor, Crew, Timing};
use crate::state::StateDir;
use crate::{authority, names, status, system};

/// How often the view is rebuilt.
pub const EVERY: Duration = Duration::from_secs(2);

/// The UI's end of the refresh thread.
#[derive(Debug)]
pub struct Refresher<T> {
    views: Receiver<T>,
    poke: Sender<()>,
}

impl<T: Send + 'static> Refresher<T> {
    /// Starts the thread: `build` runs at once, then every `every` or when
    /// poked.
    pub fn spawn(every: Duration, mut build: impl FnMut() -> T + Send + 'static) -> Self {
        let (tx, views) = mpsc::channel();
        let (poke, pokes) = mpsc::channel::<()>();
        std::thread::spawn(move || loop {
            if tx.send(build()).is_err() {
                return;
            }
            match pokes.recv_timeout(every) {
                // Pokes that came in during the build are one refresh.
                Ok(()) => while pokes.try_recv().is_ok() {},
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        });
        Self { views, poke }
    }

    /// The newest build since the last call, if any (older ones are
    /// dropped).
    pub fn latest(&self) -> Option<T> {
        self.views.try_iter().last()
    }

    /// Asks for a build now, without waiting for it.
    pub fn poke(&self) {
        let _ = self.poke.send(());
    }
}

/// The refresher on the real ports, with crew.toml at `config_path`
/// (re-read each build, so a fix shows up without a restart).
pub fn spawn_real(config_path: PathBuf) -> Refresher<Result<CrewView, String>> {
    let actor = authority::caller();
    Refresher::spawn(EVERY, move || build_real(&config_path, actor))
}

/// One view on the real ports, as `beagle crew status` builds its report.
// A method path is not general over Crew's lifetime.
#[allow(clippy::redundant_closure_for_method_calls)]
fn build_real(path: &Path, actor: Actor) -> Result<CrewView, String> {
    let (view, problem) = on_real_crew(path, actor, &system::RealHost, |crew| crew.view())?;
    let mut view = view?;
    view.status.warnings.extend(problem);
    Ok(view)
}

/// Runs `f` on a [`Crew`] with the real Rex and scout, `host`, and
/// crew.toml at `path` (its defaults when it doesn't load, with one line on
/// why).
pub(crate) fn on_real_crew<R>(
    path: &Path,
    actor: Actor,
    host: &dyn crate::ports::Host,
    f: impl FnOnce(&Crew<'_>) -> R,
) -> Result<(R, Option<String>), String> {
    let root = StateDir::default_root().ok_or("no state folder ($HOME is unset)")?;
    let (config, problem) = status::load_config(path);
    let (rex, scout) = (system::RexCli::default(), system::ScoutCli::default());
    let crew = Crew {
        config: &config,
        config_path: path,
        state: StateDir::new(root),
        rex: &rex,
        host,
        scout: &scout,
        rex_label: names::rex_session(),
        actor,
        timing: Timing::default(),
    };
    Ok((f(&crew), problem))
}
