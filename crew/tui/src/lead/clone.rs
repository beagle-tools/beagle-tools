//! A lead's folder: `--dir`, the project's `dir`, or its clone in the work
//! root, made on first start (`crew/docs/design.md`, "Working copies").

use std::path::{Path, PathBuf};

use serde_json::json;

use super::{Crew, Report};
use crate::workdir::{ensure_clone_as, Ensured};

impl Crew<'_> {
    /// The folder a new lead for `project` runs in, and whether crew.toml
    /// names it: `dir` (from `--dir`), else the project's folder, cloned
    /// first for a `repo` project (a line in `out` when it was).
    pub(super) fn lead_dir(
        &self,
        project: &str,
        dir: Option<&Path>,
        out: &mut Report,
    ) -> Result<(PathBuf, bool), String> {
        let configured = self.config.project_dir(project);
        match (dir, configured) {
            (Some(d), c) => Ok((d.to_path_buf(), c.is_some())),
            (None, Some(d)) => {
                out.extend(self.clone_project(project)?);
                Ok((d, true))
            }
            (None, None) => Err(format!(
                "no folder for `{project}`: add [projects.{project}] repo (crew clones it) or \
                 dir to crew.toml, or pass --dir"
            )),
        }
    }

    /// Clones a `repo` project (no `dir`) into `<work_root>/<project>` when
    /// that folder is missing; keeps it when it is already that repo's
    /// clone; refuses any other folder. A line for the report when it
    /// cloned; audits `project.clone` when it cloned or failed.
    pub fn clone_project(&self, project: &str) -> Result<Option<String>, String> {
        let (Some(repo), Some(dest)) = (
            self.config.clone_repo(project),
            self.config.project_dir(project),
        ) else {
            return Ok(None);
        };
        // The repo's mapped login (its rule file's gh_user), so a repo in
        // another org isn't "not found" to gh's active account.
        let login = match crate::workdir::clone_url(repo)
            .as_deref()
            .and_then(crate::repo_rules::repo_of_url)
        {
            Some(own) => self.repo_login(&own)?,
            None => None,
        };
        match ensure_clone_as(repo, &dest, login) {
            Ok(Ensured::Existing) => Ok(None),
            Ok(Ensured::Cloned(url)) => {
                self.audit(
                    "project.clone",
                    project,
                    None,
                    "ok",
                    json!({ "repo": repo, "url": url, "dir": dest.display().to_string() }),
                );
                Ok(Some(format!(
                    "{project}: cloned {url} into {}",
                    dest.display()
                )))
            }
            Err(e) => {
                self.audit(
                    "project.clone",
                    project,
                    None,
                    "error",
                    json!({
                        "repo": repo,
                        "dir": dest.display().to_string(),
                        "error": crate::audit::first_line(&e),
                    }),
                );
                Err(format!("{project}: {e}"))
            }
        }
    }
}
