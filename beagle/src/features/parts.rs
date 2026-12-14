//! Each tool's background parts: what `beagle features off` stops or moves
//! aside and `on` brings back. Units (launchd/systemd agents) are removed
//! and reinstalled through the tool's own commands; skills are moved, never
//! deleted; scout's Claude Code hooks go through `beagle scout hook`.
//!
//! Only detection lives here (pure reads under a [`Paths`]); acting on it
//! is `steps.rs`.

use std::path::{Path, PathBuf};

use beagle_rca::skill as rca_skill;
use beagle_scout::skill as scout_skill;

/// Where a switch looks, resolved once (a temp dir in tests).
#[derive(Debug, Clone)]
pub struct Paths {
    /// `$HOME`.
    pub home: PathBuf,
    /// `$XDG_CONFIG_HOME`, else `~/.config` (systemd user units).
    pub config: PathBuf,
    /// `beagle_utils::features::state_dir()`: `<tool>.json`, `parked/`.
    pub state: PathBuf,
}

impl Paths {
    /// The paths for this process's environment; `None` without a home.
    #[must_use]
    pub fn from_env(state: PathBuf) -> Option<Self> {
        let home = beagle_utils::paths::home_dir()?;
        let config = beagle_utils::paths::xdg_config_home()?;
        Some(Self {
            home,
            config,
            state,
        })
    }

    /// `<state>/parked/<tool>`, where `off` moves a tool's skills.
    #[must_use]
    pub fn parked(&self, tool: &str) -> PathBuf {
        self.state.join("parked").join(tool)
    }

    /// `<state>/<tool>.json`, what `off` did so `on` undoes exactly that.
    #[must_use]
    pub fn record(&self, tool: &str) -> PathBuf {
        self.state.join(format!("{tool}.json"))
    }
}

/// Which base a unit file is under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Base {
    Home,
    Config,
}

/// A service a tool installs with its own command.
#[derive(Debug, PartialEq, Eq)]
pub struct Unit {
    /// The tool whose command manages it.
    pub tool: &'static str,
    /// The launchd label (what the record keeps and the report names).
    pub label: &'static str,
    /// Its unit files; any one present means installed.
    files: &'static [(Base, &'static str)],
    /// `beagle <tool> …` that removes it (bootout + delete the plist).
    pub uninstall: &'static [&'static str],
    /// `beagle <tool> …` that writes a fresh one for this `beagle` and loads it.
    pub install: &'static [&'static str],
}

impl Unit {
    /// Whether any of its unit files exists.
    #[must_use]
    pub fn installed(&self, paths: &Paths) -> bool {
        self.files.iter().any(|(base, rel)| {
            let dir = match base {
                Base::Home => &paths.home,
                Base::Config => &paths.config,
            };
            dir.join(rel).is_file()
        })
    }
}

/// Every unit a switch manages.
pub const UNITS: &[Unit] = &[
    Unit {
        tool: "agent",
        label: "com.agentd.daemon",
        files: &[(Base::Home, "Library/LaunchAgents/com.agentd.daemon.plist")],
        uninstall: &["daemon", "uninstall"],
        install: &["daemon", "install"],
    },
    Unit {
        tool: "crew",
        label: "com.beagle.crew.watch",
        files: &[(
            Base::Home,
            "Library/LaunchAgents/com.beagle.crew.watch.plist",
        )],
        uninstall: &["watch", "uninstall"],
        install: &["watch", "install"],
    },
    Unit {
        tool: "rca",
        label: "com.beagle.agentd",
        files: &[
            (Base::Home, "Library/LaunchAgents/com.beagle.agentd.plist"),
            (Base::Config, "systemd/user/beagle-agentd.service"),
        ],
        uninstall: &["agent", "uninstall"],
        install: &["agent", "install"],
    },
];

/// The units `tool` installs.
pub fn units(tool: &str) -> impl Iterator<Item = &'static Unit> + '_ {
    UNITS.iter().filter(move |u| u.tool == tool)
}

/// The unit with launchd label `label`.
#[must_use]
pub fn unit(label: &str) -> Option<&'static Unit> {
    UNITS.iter().find(|u| u.label == label)
}

/// Whether `tool` has Claude Code hooks a switch manages (scout's).
#[must_use]
pub fn has_hooks(tool: &str) -> bool {
    tool == "scout"
}

/// Whether any of scout's hooks is in Claude Code's settings under `home`.
#[must_use]
pub fn hooks_installed(home: &Path) -> bool {
    beagle_scout::hooks::load(&beagle_scout::hooks::settings_path(home)).is_ok_and(|s| {
        beagle_scout::hooks::status(&s)
            .iter()
            .any(|(_, c)| c.is_some())
    })
}

/// The skill folders and prompt files `tool` installs under `home` (every
/// agent it installs to), whether or not they are there now. The user's
/// own skills are never in this list.
///
/// `/beagle-review-pr` drives tandem's pr-review job, and the design gives
/// it to tandem, but `beagle rca skill install` (and so `beagle setup`)
/// installs it with rca's skills; until rca's installer can leave it out,
/// it is parked with rca so an `on` never fights an install.
#[must_use]
pub fn skills(tool: &str, home: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = match tool {
        "rca" => rca_skill::Agent::ALL
            .into_iter()
            .flat_map(|a| rca_skill::Skill::ALL.map(|s| a.skill_path(s, home)))
            .collect(),
        "scout" => scout_skill::Agent::ALL
            .into_iter()
            .flat_map(|a| scout_skill::Skill::ALL.map(|s| a.path(s, home)))
            .collect(),
        "crew" => vec![crew::skill::dir(home)],
        _ => Vec::new(),
    };
    // A Claude Code skill is its folder, not the SKILL.md inside it.
    for path in &mut out {
        if path.file_name().is_some_and(|n| n == "SKILL.md") {
            path.pop();
        }
    }
    out
}

/// Whether something (a file, a folder, a symlink, even a broken one) is
/// at `path`.
#[must_use]
pub fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}
