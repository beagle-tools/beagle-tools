//! Cleaning a lead's clone (`crew/docs/design.md`, "Working copies",
//! Cleanup): which of its worktrees can go without losing work, removing
//! those, and whether the clone itself has anything left to lose.
//!
//! ```text
//! git fetch origin (best effort) ─▶ git worktree list --porcelain
//!   each linked worktree ─▶ outside .claude/worktrees/? locked? dirty?
//!                           commits not on origin and not merged? ─▶ keep (why)
//!                         ─▶ else git worktree remove (never --force)
//! git worktree prune
//! ```
//!
//! "Nothing to lose" means: no uncommitted or untracked file, and every
//! commit is on an `origin` ref, or merging the branch into origin's
//! default branch would change nothing (a squash-merged PR). When in doubt
//! a worktree stays: a failed git call never counts as safe.

use std::path::{Path, PathBuf};

use crate::workdir::{run, WORKTREES};

/// One linked worktree from `git worktree list --porcelain`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    /// Its folder.
    pub path: PathBuf,
    /// Its branch (`refs/heads/` stripped); `None` when detached.
    pub branch: Option<String>,
    /// `git worktree lock`ed.
    pub locked: bool,
    /// Its folder is gone (`git worktree prune` drops it).
    pub prunable: bool,
}

/// What to do with one worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Clean, and everything on it is on `origin` or merged.
    Remove,
    /// Kept, and why (a phrase: `has uncommitted or untracked changes`).
    Keep(String),
}

/// The linked worktrees of `clone` (its main checkout left out).
pub fn list(clone: &Path) -> Result<Vec<Worktree>, String> {
    let text = run(clone, &["worktree", "list", "--porcelain"])?;
    Ok(parse_list(&text).into_iter().skip(1).collect())
}

/// Parses `git worktree list --porcelain`: blank-line-separated records.
pub fn parse_list(text: &str) -> Vec<Worktree> {
    let mut out = Vec::new();
    for block in text.split("\n\n") {
        let mut wt: Option<Worktree> = None;
        for line in block.lines() {
            let (key, value) = line.split_once(' ').unwrap_or((line, ""));
            match (key, wt.as_mut()) {
                ("worktree", _) => {
                    wt = Some(Worktree {
                        path: PathBuf::from(value),
                        branch: None,
                        locked: false,
                        prunable: false,
                    });
                }
                ("branch", Some(w)) => {
                    w.branch = Some(
                        value
                            .strip_prefix("refs/heads/")
                            .unwrap_or(value)
                            .to_owned(),
                    );
                }
                ("locked", Some(w)) => w.locked = true,
                ("prunable", Some(w)) => w.prunable = true,
                _ => {}
            }
        }
        out.extend(wt);
    }
    out
}

/// `path` resolved (symlinks, `/tmp` → `/private/tmp`), or as given.
pub fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Whether `path` sits under `<clone>/.claude/worktrees/`.
pub fn is_crews(clone: &Path, path: &Path) -> bool {
    let root = real(&clone.join(WORKTREES));
    let path = real(path);
    path != root && path.starts_with(&root)
}

/// `git fetch --quiet origin`, best effort (no `--prune`: a remote branch
/// crew still sees counts as pushed). `Err` with git's last line.
pub fn fetch(clone: &Path) -> Result<(), String> {
    run(clone, &["fetch", "--quiet", "origin"]).map(|_| ())
}

/// What to do with `wt`, a linked worktree of `clone`.
pub fn verdict(clone: &Path, wt: &Worktree) -> Verdict {
    if !is_crews(clone, &wt.path) {
        return Verdict::Keep(format!(
            "is outside {}; crew never touches a copy it didn't make",
            clone.join(WORKTREES).display()
        ));
    }
    if wt.locked {
        return Verdict::Keep("is locked (`git worktree unlock` it first)".to_owned());
    }
    match run(&wt.path, &["status", "--porcelain"]) {
        Err(e) => return Verdict::Keep(format!("could not be checked (git status: {e})")),
        Ok(s) if !s.trim().is_empty() => {
            let n = s.lines().count();
            return Verdict::Keep(format!(
                "has uncommitted or untracked changes ({n} file{})",
                if n == 1 { "" } else { "s" }
            ));
        }
        Ok(_) => {}
    }
    match unpushed(clone, "HEAD", Some(&wt.path)) {
        Ok(None) => Verdict::Remove,
        Ok(Some(why)) => Verdict::Keep(why),
        Err(e) => Verdict::Keep(format!("could not be checked ({e})")),
    }
}

/// Why `rev` (in `at`, else `clone`) would lose work: `None` when every
/// commit on it is on an `origin` ref or already merged into origin's
/// default branch.
fn unpushed(clone: &Path, rev: &str, at: Option<&Path>) -> Result<Option<String>, String> {
    let dir = at.unwrap_or(clone);
    let ahead = run(
        dir,
        &["rev-list", "--count", rev, "--not", "--remotes=origin"],
    )?;
    let ahead: u64 = ahead
        .trim()
        .parse()
        .map_err(|_| "git rev-list".to_owned())?;
    if ahead == 0 || merged(dir, rev) {
        return Ok(None);
    }
    Ok(Some(format!(
        "has {ahead} commit{} not on origin",
        if ahead == 1 { "" } else { "s" }
    )))
}

/// Whether merging `rev` into origin's default branch would change
/// nothing: its changes are already there (a squash or rebase merge).
fn merged(dir: &Path, rev: &str) -> bool {
    let Some(base) = default_branch(dir) else {
        return false;
    };
    let Ok(tree) = run(dir, &["rev-parse", &format!("{base}^{{tree}}")]) else {
        return false;
    };
    // Exits 1 on a conflict: not merged, kept.
    run(dir, &["merge-tree", "--write-tree", &base, rev])
        .is_ok_and(|out| out.lines().next().map(str::trim) == Some(tree.trim()))
}

/// `origin/HEAD`'s target, else `origin/main` or `origin/master`.
fn default_branch(dir: &Path) -> Option<String> {
    if let Ok(head) = run(
        dir,
        &["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"],
    ) {
        if let Some(b) = head.trim().strip_prefix("refs/remotes/") {
            return Some(b.to_owned());
        }
    }
    ["origin/main", "origin/master"].into_iter().find_map(|b| {
        run(
            dir,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("refs/remotes/{b}"),
            ],
        )
        .ok()
        .map(|_| b.to_owned())
    })
}

/// `git worktree remove <path>` (never `--force`: git itself refuses a
/// dirty one).
pub fn remove(clone: &Path, path: &Path) -> Result<(), String> {
    let path = path.to_string_lossy();
    run(clone, &["worktree", "remove", "--", &path]).map(|_| ())
}

/// `git worktree prune`, best effort.
pub fn prune(clone: &Path) {
    let _ = run(clone, &["worktree", "prune"]);
}

/// Why `clone` (its main checkout) can't be deleted: linked worktrees,
/// uncommitted or untracked files, a stash, or a local branch with
/// commits that are neither on `origin` nor merged. `None`: nothing to
/// lose. The reason reads as a clause (`it has a git stash`).
pub fn clone_keeps(clone: &Path) -> Option<String> {
    match list(clone) {
        Err(e) => return Some(format!("it could not be checked ({e})")),
        Ok(l) if !l.is_empty() => {
            return Some(format!("it still has {} worktree(s)", l.len()));
        }
        Ok(_) => {}
    }
    match run(clone, &["status", "--porcelain"]) {
        Err(e) => return Some(format!("it could not be checked ({e})")),
        Ok(s) if !s.trim().is_empty() => {
            return Some("it has uncommitted or untracked changes".to_owned())
        }
        Ok(_) => {}
    }
    match run(clone, &["stash", "list"]) {
        Err(e) => return Some(format!("it could not be checked ({e})")),
        Ok(s) if !s.trim().is_empty() => return Some("it has a git stash".to_owned()),
        Ok(_) => {}
    }
    match unpushed(clone, "HEAD", None) {
        Ok(None) => {}
        Ok(Some(why)) => return Some(format!("its checkout {why}")),
        Err(e) => return Some(format!("it could not be checked ({e})")),
    }
    let branches = match run(
        clone,
        &["for-each-ref", "--format=%(refname)", "refs/heads"],
    ) {
        Ok(b) => b,
        Err(e) => return Some(format!("it could not be checked ({e})")),
    };
    for branch in branches.lines().map(str::trim).filter(|b| !b.is_empty()) {
        let short = branch.strip_prefix("refs/heads/").unwrap_or(branch);
        match unpushed(clone, branch, None) {
            Ok(None) => {}
            Ok(Some(why)) => return Some(format!("branch {short} {why}")),
            Err(e) => return Some(format!("it could not be checked ({e})")),
        }
    }
    None
}
