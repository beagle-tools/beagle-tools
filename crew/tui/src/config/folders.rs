//! Where each project's lead runs: `work_root`, `[projects.X] repo` and
//! `dir` (`crew/docs/design.md`, "Working copies"), and their checks.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{expand, Config};

/// `[projects.<slug>]`: `repo`, `dir` or both. `repo` alone: the lead runs
/// in `<work_root>/<slug>/`, cloned on start. `dir` alone: the lead runs
/// there (it must exist). Both: the lead runs in `dir`, whose `origin` must
/// be `repo`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    /// The repo to clone: `<owner>/<name>` (GitHub) or a URL git accepts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// The folder the project's lead runs in, overriding the work root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<PathBuf>,
    /// Brains this project's lead may write (none by default).
    #[serde(default)]
    pub brains: Vec<String>,
    /// Legacy: lets the lead run `gh pr merge` once every check is green
    /// (a `when-ready` repo rule without `admin`); use a repo rule file.
    #[serde(default)]
    pub merge_on_green: bool,
}

impl Config {
    /// `work_root` with `~` expanded, else [`default_work_root`].
    pub fn work_root(&self) -> Option<PathBuf> {
        self.work_root
            .as_deref()
            .map(expand)
            .or_else(default_work_root)
    }

    /// The folder `project`'s lead runs in: its `dir`, else
    /// `<work_root>/<project>` when it has a `repo`; `None` when it isn't
    /// under `[projects]` (or names neither).
    pub fn project_dir(&self, project: &str) -> Option<PathBuf> {
        let p = self.projects.get(project)?;
        match (&p.dir, &p.repo) {
            (Some(dir), _) => Some(expand(dir)),
            (None, Some(_)) => Some(self.work_root()?.join(project)),
            (None, None) => None,
        }
    }

    /// The repo crew clones for `project` into the work root: set only for
    /// a project with `repo` and no `dir`.
    pub fn clone_repo(&self, project: &str) -> Option<&str> {
        let p = self.projects.get(project)?;
        p.dir.is_none().then_some(p.repo.as_deref()).flatten()
    }

    /// One `# <slug>: <folder> (<how>)` line per project under a heading,
    /// for `config check`; empty with no projects.
    pub fn folders_report(&self) -> String {
        let mut text = String::new();
        if !self.projects.is_empty() {
            text.push_str("# Each project's folder:\n");
        }
        for slug in self.projects.keys() {
            let Some(dir) = self.project_dir(slug) else {
                continue;
            };
            let how = match self.clone_repo(slug) {
                Some(repo) if dir.exists() => format!("clone of {repo}"),
                Some(repo) => format!("clone of {repo}; `beagle crew start {slug}` clones it"),
                None => "your folder".to_owned(),
            };
            let _ = writeln!(text, "# {slug}: {} ({how})", dir.display());
        }
        text
    }
}

/// `$XDG_DATA_HOME/beagle/crew-work` (`~/.local/share/beagle/crew-work`):
/// outside crew's state folder, which every session is denied edits to.
pub fn default_work_root() -> Option<PathBuf> {
    beagle_utils::paths::xdg_data_home().map(|d| d.join("beagle").join("crew-work"))
}

/// The work root must be outside the state folder (every session is denied
/// edits there, so a lead couldn't write its own files) and a folder crew
/// can make: not a file, nor under one.
pub(super) fn work_root(config: &Config, state: Option<&Path>, out: &mut Vec<String>) {
    let Some(root) = config.work_root() else {
        if config.projects.values().any(|p| p.dir.is_none()) {
            out.push("work_root: no default ($HOME is unset); set it".to_owned());
        }
        return;
    };
    if !root.is_absolute() {
        out.push(format!("work_root: `{}` is not absolute", root.display()));
        return;
    }
    if let Some(state) = state {
        if real_path(&root).starts_with(real_path(state)) {
            out.push(format!(
                "work_root: {} is inside crew's state folder {}, which every session is \
                 denied edits to; pick a folder outside it (default \
                 ~/.local/share/beagle/crew-work)",
                root.display(),
                state.display()
            ));
            return;
        }
    }
    let existing = root.ancestors().find(|a| a.exists());
    if existing.is_some_and(|a| !a.is_dir()) {
        out.push(format!(
            "work_root: {} is not a folder crew can make ({} is a file)",
            root.display(),
            existing.map_or_else(String::new, |a| a.display().to_string())
        ));
    }
}

/// `path` with its longest existing prefix resolved (symlinks, `..`), so
/// a folder not made yet still compares with one that exists.
fn real_path(path: &Path) -> std::path::PathBuf {
    let mut rest = Vec::new();
    let mut cur = path;
    loop {
        if let Ok(real) = std::fs::canonicalize(cur) {
            return rest.iter().rev().fold(real, |p, part| p.join(part));
        }
        match (cur.parent(), cur.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                cur = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// `[projects.<slug>]`'s `repo` and `dir`: a cloneable `repo`, at least
/// one of the two, an existing `dir`, and (both set) `dir`'s `origin`.
pub(super) fn project(key: &str, project: &Project, out: &mut Vec<String>) {
    let repo = project.repo.as_deref();
    if let Some(r) = repo.filter(|r| crate::workdir::clone_url(r).is_none()) {
        out.push(format!(
            "{key}.repo: `{r}` is not <owner>/<name> or a git URL crew can clone"
        ));
    }
    match (&project.dir, repo) {
        (None, None) => out.push(format!(
            "{key}: needs repo (crew clones it into the work root) or dir (your folder)"
        )),
        (None, Some(_)) => {}
        (Some(dir), repo) => {
            let dir = expand(dir);
            if !dir.is_dir() {
                out.push(format!("{key}.dir: {} is not a folder", dir.display()));
            } else if let Some(r) = repo.filter(|r| crate::workdir::clone_url(r).is_some()) {
                if let Err(why) = crate::workdir::origin_is(&dir, r) {
                    out.push(format!("{key}.dir: {} {why}", dir.display()));
                }
            }
        }
    }
}
