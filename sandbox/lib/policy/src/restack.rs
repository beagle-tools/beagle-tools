//! `sbx-pr restack`: after an earlier stack branch changed, rebase each
//! later one onto the one before it, then push the branches that moved
//! with `--force-with-lease` (the policy allows that on `sandbox/<id>/…`
//! only).

use beagle_sandbox_policy::stack::branch;

use crate::Ctx;

impl Ctx {
    pub(crate) fn restack(&mut self) -> Result<(), String> {
        if !self
            .git(&["status", "--porcelain", "--untracked-files=no"])?
            .is_empty()
        {
            return Err("commit or stash your changes first".to_owned());
        }
        let back = self
            .git(&["symbolic-ref", "--quiet", "--short", "HEAD"])
            .ok();
        let result = self.rebase_all();
        if let Some(b) = &back {
            let _ = self.git(&["checkout", "--quiet", b]);
        }
        self.save()?;
        let moved = result?;
        let mut pushed = Vec::new();
        for e in &self.plan.entries {
            let b = branch(&self.id, &e.name);
            if !self.local(&b) || !self.remote(&b) {
                continue;
            }
            if self.sha(&b)? == self.sha(&format!("origin/{b}"))? {
                continue;
            }
            self.git(&[
                "push",
                "--quiet",
                &format!("--force-with-lease={b}"),
                "origin",
                &format!("{b}:refs/heads/{b}"),
            ])?;
            pushed.push(b);
        }
        println!(
            "restacked {} branch(es); pushed {}",
            moved,
            if pushed.is_empty() {
                "nothing".to_owned()
            } else {
                pushed.join(", ")
            }
        );
        Ok(())
    }

    /// Rebases each later branch onto the one before it; how many moved.
    fn rebase_all(&mut self) -> Result<usize, String> {
        let mut moved = 0;
        for i in 1..self.plan.entries.len() {
            let name = self.plan.entries[i].name.clone();
            let (b, prev) = (
                branch(&self.id, &name),
                branch(&self.id, &self.plan.entries[i - 1].name),
            );
            if !self.local(&b) || !self.local(&prev) {
                continue;
            }
            let onto = self.sha(&prev)?;
            if !self.git_ok(&["merge-base", "--is-ancestor", &onto, &b]) {
                let old = match self.record.get(&name).and_then(|p| p.base_sha.clone()) {
                    Some(s) if self.git_ok(&["merge-base", "--is-ancestor", &s, &b]) => s,
                    _ => self.git(&["merge-base", &b, &prev])?,
                };
                if let Err(e) = self.git(&["rebase", "--quiet", "--onto", &onto, &old, &b]) {
                    let _ = self.git(&["rebase", "--abort"]);
                    return Err(format!(
                        "rebasing {b} onto {prev} conflicts; nothing was pushed. Resolve it by \
                         hand (`git checkout {b} && git rebase --onto {prev} {old}`, fix, `git \
                         rebase --continue`), then run `sbx-pr restack` again.\n{e}"
                    ));
                }
                moved += 1;
            }
            self.record.entry(&self.plan, &self.id, &name).base_sha = Some(onto);
        }
        Ok(moved)
    }
}
