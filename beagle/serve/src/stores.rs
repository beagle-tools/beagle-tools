//! Where each tool's store is, resolved once at startup the same way the
//! tool itself resolves it when run with no flags.
//!
//! A tool whose store cannot be resolved (a broken config file, no home
//! directory) does not stop the server: its endpoints answer `500` with
//! the reason, and every other tool keeps working.

use std::path::PathBuf;

/// A store's root, or why it could not be found.
pub type Source = Result<PathBuf, String>;

/// Every tool's store.
#[derive(Debug, Clone)]
pub struct Stores {
    /// `beagle scout`'s store root.
    pub scout: Source,
    /// `beagle rca`'s store root (the directory holding `rcas/`).
    pub rca: Source,
    /// `beagle recap`'s store root (the directory holding `recaps/`).
    pub recap: Source,
    /// `beagle standup`'s store root (the directory holding `standups/`).
    pub standup: Source,
    /// The Tandem review TUI's store: the SQLite file itself.
    pub tandem: Source,
    /// The event spools' directory (Rex's events are read from there).
    pub rex: Source,
    /// `beagle agent`'s state dir (holding `state.db`).
    pub agent: Source,
    /// agentd's investigations dir (`ui.yaml`), when one is set.
    pub agent_investigations: Option<PathBuf>,
    /// The home directory `beagle sandbox` keeps its run folders under
    /// (`~/.local/state/beagle/sandbox/<id>/`).
    pub sandbox: Source,
}

impl Stores {
    /// Resolves every store as its tool does.
    #[must_use]
    pub fn resolve() -> Self {
        Self {
            scout: beagle_scout::default_root().map_err(|e| e.to_string()),
            rca: beagle_rca::effective_root(None).map_err(|e| e.to_string()),
            recap: ::recap::config::root_for(None).map_err(|e| e.to_string()),
            standup: ::standup::config::root_for(None).map_err(|e| e.to_string()),
            tandem: tandem_tui::read::store_path().map_err(|e| e.to_string()),
            rex: beagle_utils::events::dir().ok_or_else(|| "no home directory".to_owned()),
            agent: agent_core::paths::state_dir().map_err(|e| e.to_string()),
            agent_investigations: agent_core::ui::UiConfig::load().investigations_dir(),
            sandbox: std::env::var_os("HOME")
                .filter(|h| !h.is_empty())
                .map(PathBuf::from)
                .ok_or_else(|| "HOME is not set".to_owned()),
        }
    }

    /// One line per store, for the startup log.
    #[must_use]
    pub fn describe(&self) -> Vec<String> {
        [
            ("scout", &self.scout),
            ("rca", &self.rca),
            ("recap", &self.recap),
            ("standup", &self.standup),
            ("tandem", &self.tandem),
            ("rex", &self.rex),
            ("agent", &self.agent),
            ("sandbox", &self.sandbox),
        ]
        .into_iter()
        .map(|(tool, source)| match source {
            // `sandbox` holds the home its runs are under; show the runs.
            Ok(home) if tool == "sandbox" => {
                format!("{tool}: {}", ::sandbox::view::runs_root(home).display())
            }
            Ok(path) => format!("{tool}: {}", path.display()),
            Err(e) => format!("{tool}: unavailable ({e})"),
        })
        .collect()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn banner_shows_the_sandbox_runs_folder_not_home() {
        let mut stores = crate::router::tests::unavailable();
        stores.sandbox = Ok(std::path::PathBuf::from("/h"));
        let lines = stores.describe();
        assert!(
            lines.contains(&"sandbox: /h/.local/state/beagle/sandbox".to_owned()),
            "{lines:?}"
        );
    }
}
