//! `beagle crew setup`'s clone step for a `repo` project with no folder yet.

use std::path::Path;

use super::{Setup, Summary};
use crate::lead::Crew;

impl Setup<'_> {
    /// For a `repo` project (no `dir`): checks its folder in the work root
    /// is that repo's clone, or offers to clone it. Whether its folder is
    /// there to trust.
    pub(super) fn clone_step(
        &self,
        crew: &Crew<'_>,
        slug: &str,
        dir: &Path,
        again: &str,
        sum: &mut Summary,
    ) -> bool {
        let Some(repo) = crew.config.clone_repo(slug) else {
            return true;
        };
        let step = format!("clone {slug}");
        if dir.exists() {
            return match crate::workdir::is_clone_of(dir, repo) {
                Ok(()) => true,
                Err(why) => {
                    self.todo(
                        &step,
                        format!(
                            "{} {why}; crew never overwrites it: move it away, or set \
                             [projects.{slug}] dir to it",
                            dir.display()
                        ),
                        sum,
                    );
                    false
                }
            };
        }
        let url = crate::workdir::clone_url(repo).unwrap_or_else(|| repo.to_owned());
        if !self.offer(&format!("Clone {url} into {}?", dir.display())) {
            self.todo(
                &step,
                format!(
                    "{} isn't cloned yet; `{again}` or `beagle crew start {slug}` clones {repo} \
                     there",
                    dir.display()
                ),
                sum,
            );
            return false;
        }
        match crew.clone_project(slug) {
            Ok(_) => {
                self.fixed(&step, &format!("cloned {url} into {}", dir.display()), sum);
                true
            }
            Err(e) => {
                self.todo(&step, e, sum);
                false
            }
        }
    }
}
