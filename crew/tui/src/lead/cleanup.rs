//! Cleaning a retired lead's clone (`crew/docs/design.md`, "Working
//! copies", Cleanup): remove the worktrees under its `.claude/worktrees/`
//! that have nothing to lose, keep and report the rest, and delete the
//! clone itself only for a `done` project with nothing left in it. Only
//! crew's own clones in the work root are ever touched; a project's `dir`
//! (the user's folder) never is.

use std::path::{Path, PathBuf};

use serde_json::json;

use super::{Actor, Crew, Report};
use crate::worktrees::{self, real, Verdict};

/// What [`Crew::clean_workdir`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cleanup {
    /// Lines for the retire or sweep report.
    pub lines: Report,
    /// Worktrees (and the clone) removed, or that would be (`dry`).
    pub removed: usize,
    /// Worktrees kept, plus a `done` project's clone when kept.
    pub kept: usize,
}

impl Crew<'_> {
    /// `dir` when it is crew's own clone of `project`: a `repo` project
    /// (no `dir` override) whose folder is `<work_root>/<project>`, a
    /// clone of that repo.
    pub(super) fn own_clone(&self, project: &str, dir: &Path) -> Option<PathBuf> {
        let repo = self.config.clone_repo(project)?;
        let expected = self.config.project_dir(project)?;
        let root = real(&self.config.work_root()?);
        let dir = real(dir);
        let own = dir == real(&expected)
            && dir.starts_with(&root)
            && dir != root
            && crate::workdir::is_clone_of(&dir, repo).is_ok();
        own.then_some(dir)
    }

    /// Cleans `project`'s folder `dir` after its lead retired. `done`: the
    /// scout project is done (not dropped), so the clone may go too.
    /// `dry`: report what would happen. `audit_kept`: audit what is kept
    /// (the watcher's sweep would repeat it every round).
    pub(super) fn clean_workdir(
        &self,
        project: &str,
        dir: &Path,
        done: bool,
        dry: bool,
        audit_kept: bool,
    ) -> Cleanup {
        let mut c = Cleanup::default();
        // A `dir` folder is the user's: never cleaned, nothing to say.
        let Some(clone) = self.own_clone(project, dir) else {
            return c;
        };
        if let Err(e) = worktrees::fetch(&clone) {
            c.lines.push(format!(
                "{project}: could not fetch origin ({e}); checked against what it fetched last"
            ));
        }
        let list = match worktrees::list(&clone) {
            Ok(l) => l,
            Err(e) => {
                c.lines.push(format!(
                    "{project}: could not list the worktrees of {} ({e}); nothing removed",
                    clone.display()
                ));
                return c;
            }
        };
        for wt in list.iter().filter(|w| !w.prunable) {
            let shown = wt.path.display().to_string();
            let branch = wt.branch.as_deref().unwrap_or("detached");
            let verdict = match worktrees::verdict(&clone, wt) {
                Verdict::Remove if dry => {
                    c.removed += 1;
                    c.lines.push(format!(
                        "{project}: would remove worktree {shown} ({branch}): clean, nothing \
                         unpushed"
                    ));
                    continue;
                }
                Verdict::Remove => match worktrees::remove(&clone, &wt.path) {
                    Ok(()) => Verdict::Remove,
                    Err(e) => Verdict::Keep(format!("could not be removed (git: {e})")),
                },
                keep @ Verdict::Keep(_) => keep,
            };
            match verdict {
                Verdict::Remove => {
                    c.removed += 1;
                    self.audit(
                        "worktree.removed",
                        project,
                        None,
                        "ok",
                        json!({ "path": shown, "branch": wt.branch }),
                    );
                    c.lines.push(format!(
                        "{project}: removed worktree {shown} ({branch}): clean, nothing unpushed"
                    ));
                }
                Verdict::Keep(why) => {
                    c.kept += 1;
                    if audit_kept && !dry {
                        self.audit(
                            "worktree.kept",
                            project,
                            None,
                            "ok",
                            json!({ "path": shown, "branch": wt.branch, "reason": why }),
                        );
                    }
                    c.lines.push(format!(
                        "{project}: kept worktree {shown} ({branch}): it {why}"
                    ));
                }
            }
        }
        if !dry {
            worktrees::prune(&clone);
        }
        self.clean_clone(project, &clone, done, dry, audit_kept, &mut c);
        c
    }

    /// The clone itself: deleted only for a `done` project with nothing
    /// to lose; otherwise named, with why it stays.
    fn clean_clone(
        &self,
        project: &str,
        clone: &Path,
        done: bool,
        dry: bool,
        audit_kept: bool,
        c: &mut Cleanup,
    ) {
        let shown = clone.display().to_string();
        let why = if done {
            worktrees::clone_keeps(clone)
        } else {
            Some(
                "the project was dropped, not done; remove it yourself when you no longer need it"
                    .to_owned(),
            )
        };
        let Some(why) = why else {
            c.removed += 1;
            if dry {
                c.lines
                    .push(format!("{project}: would remove its clone {shown}"));
                return;
            }
            match std::fs::remove_dir_all(clone) {
                Ok(()) => {
                    self.audit(
                        "clone.removed",
                        project,
                        None,
                        "ok",
                        json!({ "path": shown }),
                    );
                    c.lines.push(format!(
                        "{project}: removed its clone {shown} (project done, nothing \
                         uncommitted or unpushed, no worktrees left)"
                    ));
                }
                Err(e) => {
                    self.audit(
                        "clone.removed",
                        project,
                        None,
                        "error",
                        json!({ "path": shown, "error": e.to_string() }),
                    );
                    c.lines.push(format!(
                        "{project}: could not remove its clone {shown}: {e}"
                    ));
                }
            }
            return;
        };
        if done {
            c.kept += 1;
        }
        if audit_kept && !dry {
            self.audit(
                "clone.kept",
                project,
                None,
                "ok",
                json!({ "path": shown, "reason": why }),
            );
        }
        c.lines
            .push(format!("{project}: kept its clone {shown}: {why}"));
    }

    /// Sweep: cleans the clones of closed projects that have no lead record
    /// left (`skip`: projects the sweep just handled). A report line per
    /// project with something removed or kept.
    pub(super) fn sweep_clones(&self, skip: &[String], dry: bool) -> Vec<(String, bool, String)> {
        let mut out = Vec::new();
        for project in self.config.projects.keys() {
            if skip.contains(project) || self.config.clone_repo(project).is_none() {
                continue;
            }
            let Some(dir) = self.config.project_dir(project).filter(|d| d.is_dir()) else {
                continue;
            };
            if !matches!(self.state.read_lead(project), Ok(None)) {
                continue;
            }
            let Ok(Some(scout)) = self.scout.project(project) else {
                continue;
            };
            if !scout.is_closed() {
                continue;
            }
            let Ok(Some(_lock)) = self.try_lock(project) else {
                continue;
            };
            let audit_kept = self.actor != Actor::Watcher;
            let c = self.clean_workdir(project, &dir, scout.status == "done", dry, audit_kept);
            if c.removed + c.kept > 0 {
                out.push((project.clone(), c.removed > 0, c.lines.join("; ")));
            }
        }
        out
    }
}
