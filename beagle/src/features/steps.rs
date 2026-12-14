//! What `off` and `on` do to a tool's background parts (`parts.rs`), as
//! steps worked out first (so `--dry-run` can say them) and then applied.
//!
//! `off` records in `<state>/<tool>.json` what it stopped or moved, and
//! `on` undoes exactly that: a unit that was never installed is never
//! installed by `on`. Nothing is deleted: plists are removed by the tool's
//! own uninstall and rewritten by its install, skills are moved to
//! `<state>/parked/<tool>/` and back (a symlink stays a symlink).

use std::path::{Path, PathBuf};

use beagle_utils::features::Action;
use serde::{Deserialize, Serialize};

use super::parts::{self, Paths, Unit};

/// Runs a tool's own command (`beagle <tool> <args>`); the real one is a
/// child `beagle` (`host.rs`), tests use a fake.
pub trait Host {
    /// Runs it; its output on success, a message on failure.
    ///
    /// # Errors
    /// The command failed or couldn't run.
    fn run(&mut self, tool: &str, args: &[&str]) -> Result<String, String>;
}

/// What `off` did to one tool, so `on` can undo it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// Labels of the units it uninstalled.
    #[serde(default)]
    pub units: Vec<String>,
    /// Whether it removed scout's hooks.
    #[serde(default)]
    pub hooks: bool,
    /// The skills it moved aside.
    #[serde(default)]
    pub parked: Vec<Parked>,
}

/// One skill moved aside.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parked {
    /// Where it was (and goes back to).
    pub from: PathBuf,
    /// Where it is now, under `<state>/parked/<tool>/`.
    pub to: PathBuf,
}

impl Record {
    /// `<state>/<tool>.json`, or an empty record (none, or unreadable).
    #[must_use]
    pub fn load(paths: &Paths, tool: &str) -> Self {
        std::fs::read_to_string(paths.record(tool))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Writes it back, or removes the file once there is nothing to undo.
    ///
    /// # Errors
    /// Writing or removing the file failed.
    pub fn save(&self, paths: &Paths, tool: &str) -> Result<(), String> {
        let path = paths.record(tool);
        if *self == Self::default() {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    Err(format!("{}: {e}", path.display()))
                }
                _ => Ok(()),
            };
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())? + "\n";
        std::fs::create_dir_all(&paths.state).map_err(|e| e.to_string())?;
        beagle_utils::fs::write_atomic(&path, text.as_bytes())
            .map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// One thing a switch does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// `beagle <tool> <uninstall>` for an installed unit.
    Uninstall(&'static Unit),
    /// `beagle <tool> <install>` for a unit `off` removed.
    Install(&'static Unit),
    /// `beagle scout hook uninstall`.
    HooksOff,
    /// `beagle scout hook install`, when `off` removed them.
    HooksOn,
    /// Move a skill aside.
    Park(Parked),
    /// Move a parked skill back.
    Unpark(Parked),
}

/// The steps that turn `tool`'s background parts off: every installed
/// unit, scout's hooks if any are in, every skill of its that is there.
#[must_use]
pub fn plan_off(tool: &str, paths: &Paths) -> Vec<Step> {
    let mut steps: Vec<Step> = parts::units(tool)
        .filter(|u| u.installed(paths))
        .map(Step::Uninstall)
        .collect();
    if parts::has_hooks(tool) && parts::hooks_installed(&paths.home) {
        steps.push(Step::HooksOff);
    }
    for from in parts::skills(tool, &paths.home) {
        if parts::exists(&from) {
            let to = park_target(paths, tool, &from);
            steps.push(Step::Park(Parked { from, to }));
        }
    }
    steps
}

/// The steps that bring back what `record` says `off` stopped.
#[must_use]
pub fn plan_on(tool: &str, paths: &Paths, record: &Record) -> Vec<Step> {
    let mut steps: Vec<Step> = record
        .units
        .iter()
        .filter_map(|label| parts::unit(label))
        .filter(|u| u.tool == tool && !u.installed(paths))
        .map(Step::Install)
        .collect();
    if record.hooks && !parts::hooks_installed(&paths.home) {
        steps.push(Step::HooksOn);
    }
    steps.extend(record.parked.iter().map(|p| {
        Step::Unpark(Parked {
            from: p.to.clone(),
            to: p.from.clone(),
        })
    }));
    steps
}

/// `<state>/parked/<tool>/<path under home>`, with `.1`, `.2`, … added
/// when an earlier parked copy is still there.
fn park_target(paths: &Paths, tool: &str, from: &Path) -> PathBuf {
    let rel = from.strip_prefix(&paths.home).unwrap_or(from);
    let rel = rel.strip_prefix("/").unwrap_or(rel);
    let base = paths.parked(tool).join(rel);
    let mut target = base.clone();
    let mut n = 0;
    while parts::exists(&target) {
        n += 1;
        let mut name = base.as_os_str().to_owned();
        name.push(format!(".{n}"));
        target = PathBuf::from(name);
    }
    target
}

impl Step {
    /// What it does, for a person (`beagle rca agent uninstall`).
    #[must_use]
    pub fn describe(&self, home: &Path) -> String {
        let short = |p: &Path| match p.strip_prefix(home) {
            Ok(rel) => format!("~/{}", rel.display()),
            Err(_) => p.display().to_string(),
        };
        match self {
            Self::Uninstall(u) => {
                format!("beagle {} {} ({})", u.tool, u.uninstall.join(" "), u.label)
            }
            Self::Install(u) => format!("beagle {} {} ({})", u.tool, u.install.join(" "), u.label),
            Self::HooksOff => "beagle scout hook uninstall".to_owned(),
            Self::HooksOn => "beagle scout hook install".to_owned(),
            Self::Park(p) => format!("park {} → {}", short(&p.from), short(&p.to)),
            Self::Unpark(p) => format!("unpark {} → {}", short(&p.from), short(&p.to)),
        }
    }

    /// Does it, updating `record`; the action to report.
    pub fn apply(&self, host: &mut dyn Host, paths: &Paths, record: &mut Record) -> Action {
        let what = self.describe(&paths.home);
        let result = match self {
            Self::Uninstall(u) => {
                // It was installed: `on` puts it back even if this fails.
                if !record.units.iter().any(|l| l == u.label) {
                    record.units.push(u.label.to_owned());
                }
                host.run(u.tool, u.uninstall)
            }
            Self::Install(u) => host.run(u.tool, u.install).inspect(|_| {
                record.units.retain(|l| l != u.label);
            }),
            Self::HooksOff => {
                record.hooks = true;
                host.run("scout", &["hook", "uninstall"])
            }
            Self::HooksOn => host.run("scout", &["hook", "install"]).inspect(|_| {
                record.hooks = false;
            }),
            Self::Park(p) => move_path(&p.from, &p.to).inspect(|_| record.parked.push(p.clone())),
            Self::Unpark(p) => unpark(p).inspect(|_| record.parked.retain(|r| r.to != p.from)),
        };
        match result {
            Ok(message) => Action {
                what,
                ok: true,
                message,
            },
            Err(message) => Action {
                what,
                ok: false,
                message,
            },
        }
    }

    /// The action a dry run reports: what would happen.
    #[must_use]
    pub fn dry(&self, home: &Path) -> Action {
        Action {
            what: self.describe(home),
            ok: true,
            message: "would run (dry run)".to_owned(),
        }
    }
}

/// Moves a parked skill back, unless something is there again: then that
/// one is kept and the parked copy stays where it is.
fn unpark(p: &Parked) -> Result<String, String> {
    if !parts::exists(&p.from) {
        return Ok(format!("{} is gone; nothing to put back", p.from.display()));
    }
    if parts::exists(&p.to) {
        return Ok(format!(
            "kept the {} that is there now; the parked copy stays at {}",
            p.to.display(),
            p.from.display()
        ));
    }
    move_path(&p.from, &p.to)
}

/// `rename`, creating the parent: a symlink moves as a symlink, a folder
/// with everything in it.
fn move_path(from: &Path, to: &Path) -> Result<String, String> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::rename(from, to)
        .map(|()| format!("moved to {}", to.display()))
        .map_err(|e| format!("moving {} → {}: {e}", from.display(), to.display()))
}

#[cfg(test)]
#[path = "steps_tests.rs"]
mod tests;
