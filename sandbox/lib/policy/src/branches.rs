//! Which branch each stack PR goes on. By default it is
//! `sandbox/<id>/NN-slug`; a plan can name its own so the PRs look like
//! any other:
//!
//! ```text
//! +++
//! branch_prefix = "feature/retry"      ─▶ feature/retry/NN-slug for every line
//! +++
//! ## PRs
//! - 01-retry-policy: … -> branch fix/retry-policy   ─▶ exactly fix/retry-policy
//! ```
//!
//! A per-line `-> branch` wins over the prefix. The policy hook and
//! `sbx-pr` push only to these branches (and to `sandbox/<id>/…`), never
//! to the plan's base, `main` or `master`.

use crate::stack::{branch, valid_branch, Plan};

/// What marks a `## PRs` line's own branch.
const MARK: &str = "-> branch ";

/// Branches a plan may never name: pushes there would land on the
/// repo's main line.
const NEVER: &[&str] = &["main", "master", "HEAD"];

/// A `## PRs` line's text split into what it holds and its own branch
/// (`… -> branch <name>`), when it names one.
#[must_use]
pub fn split_branch(scope: &str) -> (String, Option<String>) {
    match scope.rsplit_once(MARK) {
        Some((what, b)) => (
            what.trim().to_owned(),
            Some(b.trim().trim_matches('`').to_owned()),
        ),
        None => (scope.trim().to_owned(), None),
    }
}

/// A string value of the plan's TOML frontmatter (`key = "value"` on one
/// line), read without a TOML parser; `plan check` has parsed it properly.
#[must_use]
pub fn front_value(text: &str, key: &str) -> Option<String> {
    let (front, _) = text.trim_start().strip_prefix("+++")?.split_once("\n+++")?;
    front.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == key).then(|| v.trim().trim_matches('"').to_owned())
    })
}

/// Why `b` can't be a stack branch for a plan on `base`, if it can't.
fn refuse(b: &str, base: &str) -> Option<String> {
    if !valid_branch(b) || b.starts_with("refs/") || b.to_ascii_lowercase().ends_with(".lock") {
        return Some(format!(
            "`{b}` is not a plain branch name (letters, digits, -_./)"
        ));
    }
    if b == base || NEVER.contains(&b) {
        return Some(format!(
            "`{b}` is the base or a main branch; stack PRs need their own branches"
        ));
    }
    None
}

impl Plan {
    /// The branch of entry `i`: its `-> branch`, else `<prefix>/NN-slug`,
    /// else `sandbox/<id>/NN-slug`.
    #[must_use]
    pub fn branch(&self, id: &str, i: usize) -> String {
        let e = &self.entries[i];
        match (&e.branch, &self.prefix) {
            (Some(b), _) => b.clone(),
            (None, Some(p)) => format!("{p}/{}", e.name),
            (None, None) => branch(id, &e.name),
        }
    }

    /// The branch of the entry named `name`, when it is one.
    #[must_use]
    pub fn branch_of(&self, id: &str, name: &str) -> Option<String> {
        self.index(name).map(|i| self.branch(id, i))
    }

    /// The entry whose branch is `b`.
    #[must_use]
    pub fn name_of(&self, id: &str, b: &str) -> Option<&str> {
        (0..self.entries.len())
            .find(|&i| self.branch(id, i) == b)
            .map(|i| self.entries[i].name.as_str())
    }

    /// Every stack branch, in order.
    #[must_use]
    pub fn branches(&self, id: &str) -> Vec<String> {
        (0..self.entries.len())
            .map(|i| self.branch(id, i))
            .collect()
    }

    /// The branches the plan names itself (by prefix or `-> branch`),
    /// which need no sandbox id.
    #[must_use]
    pub fn named_branches(&self) -> Vec<String> {
        if self.prefix.is_none() && self.entries.iter().all(|e| e.branch.is_none()) {
            return Vec::new();
        }
        self.branches("_")
            .into_iter()
            .zip(&self.entries)
            .filter(|(_, e)| e.branch.is_some() || self.prefix.is_some())
            .map(|(b, _)| b)
            .collect()
    }

    /// Checks the prefix and every named branch: plain names, none the
    /// base or a main branch, no two the same.
    ///
    /// # Errors
    /// The first problem, for `plan check` and `sbx-pr`.
    pub fn check_branches(&self) -> Result<(), String> {
        if let Some(p) = &self.prefix {
            if let Some(why) = refuse(p, &self.base) {
                return Err(format!("frontmatter `branch_prefix`: {why}"));
            }
        }
        let named = self.named_branches();
        for (i, b) in named.iter().enumerate() {
            if let Some(why) = refuse(b, &self.base) {
                return Err(format!("## PRs: branch {why}"));
            }
            if named[..i].contains(b) {
                return Err(format!(
                    "## PRs: two PRs on branch `{b}`; give each its own"
                ));
            }
        }
        Ok(())
    }
}

/// Whether a push to `b` is allowed: one of `named` (the plan's own
/// branches) and never the base or a main branch.
#[must_use]
pub fn plan_allows(b: &str, named: &[String], base: Option<&str>) -> bool {
    named.iter().any(|n| n == b) && !NEVER.contains(&b) && base != Some(b)
}
