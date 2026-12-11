//! `git` in crew's own clone of a brain repo (`brain/clone/<repo>/`).
//! Never the user's checkout: crew resets this clone hard on every
//! attempt, which is only safe because nobody else works in it.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// How long one git command may take (a fetch or push over a slow link).
const GIT_TIMEOUT: Duration = Duration::from_secs(120);

/// The branch crew writes to.
pub const BRANCH: &str = "main";

/// Variables that would point git at another repo or index.
const REPO_VARS: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
    "GIT_PREFIX",
];

/// What a git command printed, when it failed.
#[derive(Debug, Clone)]
pub struct GitError {
    /// stderr (and stdout), trimmed.
    pub text: String,
}

impl GitError {
    /// A push the remote turned down because it moved on (or a ref lock
    /// held by another push): worth another attempt after a pause.
    pub fn is_race(&self) -> bool {
        let t = self.text.to_ascii_lowercase();
        [
            "rejected",
            "fetch first",
            "non-fast-forward",
            "cannot lock ref",
            "failed to update ref",
            "failed to lock",
            "index.lock",
        ]
        .iter()
        .any(|m| t.contains(m))
    }
}

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let first: String = self.text.lines().take(3).collect::<Vec<_>>().join(" / ");
        f.write_str(&crate::names::clean(&first, 300))
    }
}

/// A clone crew owns.
#[derive(Debug, Clone)]
pub struct Clone {
    /// Its working tree.
    pub dir: PathBuf,
}

/// Runs git with no prompts, no editor, no pager and C messages, and
/// without the caller's git config and repo variables: a lead's session sets
/// `core.hooksPath` to crew's push guard through `GIT_CONFIG_*`, and that
/// guard (rightly) refuses pushes to `main`. Crew's own clone is the one
/// place crew pushes to `main` (`crew/docs/design.md`, Decisions 4).
pub fn git(dir: &Path, args: &[&str]) -> Result<String, GitError> {
    let mut cmd = beagle_utils::process::command("git");
    for (key, _) in std::env::vars_os() {
        let k = key.to_string_lossy();
        if k.starts_with("GIT_CONFIG") || REPO_VARS.contains(&k.as_ref()) {
            cmd.env_remove(&key);
        }
    }
    cmd.current_dir(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        .env("GIT_PAGER", "cat")
        .env("LC_ALL", "C");
    run(&mut cmd)
}

fn run(cmd: &mut Command) -> Result<String, GitError> {
    match beagle_utils::process::output_with_timeout(cmd, GIT_TIMEOUT) {
        Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).into_owned()),
        Ok(o) => Err(GitError {
            text: format!(
                "{}{}",
                String::from_utf8_lossy(&o.stderr).trim(),
                String::from_utf8_lossy(&o.stdout).trim()
            ),
        }),
        Err(e) => Err(GitError {
            text: format!("git: {e}"),
        }),
    }
}

impl Clone {
    /// Crew's clone of `remote` at `dir`: cloned when missing, its
    /// `origin` pointed at `remote` when crew.toml changed it.
    pub fn open(dir: PathBuf, remote: &str) -> Result<Self, GitError> {
        if !dir.join(".git").is_dir() {
            if dir.exists() {
                std::fs::remove_dir_all(&dir).map_err(|e| GitError {
                    text: format!("remove a broken clone at {}: {e}", dir.display()),
                })?;
            }
            let parent = dir.parent().unwrap_or(Path::new("/"));
            let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("clone");
            git(
                parent,
                &["clone", "--quiet", "--no-checkout", "--", remote, name],
            )?;
        }
        let clone = Self { dir };
        let url = git(&clone.dir, &["remote", "get-url", "origin"]).unwrap_or_default();
        if url.trim() != remote {
            clone.git(&["remote", "set-url", "origin", remote])?;
        }
        // Crew's commits need an author. Use the user's identity when git
        // has one; otherwise name crew, in this clone only.
        if clone.git(&["config", "user.email"]).is_err() {
            clone.git(&["config", "user.email", "beagle-crew@localhost"])?;
            clone.git(&["config", "user.name", "beagle crew"])?;
        }
        Ok(clone)
    }

    /// git in this clone.
    pub fn git(&self, args: &[&str]) -> Result<String, GitError> {
        git(&self.dir, args)
    }

    /// `fetch origin main`, then the working tree exactly as `origin/main`
    /// (nothing staged, nothing untracked).
    pub fn reset_to_origin(&self) -> Result<(), GitError> {
        self.git(&["fetch", "--quiet", "origin", BRANCH])?;
        self.clean()
    }

    /// Drops anything an attempt left: back to `origin/main`.
    pub fn clean(&self) -> Result<(), GitError> {
        let target = format!("origin/{BRANCH}");
        self.git(&["checkout", "--quiet", "-B", BRANCH, &target])?;
        self.git(&["reset", "--quiet", "--hard", &target])?;
        self.git(&["clean", "-qfdx"])?;
        Ok(())
    }

    /// Whether `paths` differ from `HEAD` (new files included).
    pub fn changed(&self, paths: &[String]) -> Result<bool, GitError> {
        let mut args = vec!["status", "--porcelain", "--untracked-files=all", "--"];
        args.extend(paths.iter().map(String::as_str));
        Ok(!self.git(&args)?.trim().is_empty())
    }

    /// `git add -- <paths>`: only what this write touched.
    pub fn stage(&self, paths: &[String]) -> Result<(), GitError> {
        let mut args = vec!["add", "--"];
        args.extend(paths.iter().map(String::as_str));
        self.git(&args).map(drop)
    }

    /// Commits `paths` (never `-a`). Returns the commit.
    pub fn commit(&self, message: &str, paths: &[String]) -> Result<String, GitError> {
        let mut args = vec!["commit", "--quiet", "-m", message, "--"];
        args.extend(paths.iter().map(String::as_str));
        self.git(&args)?;
        self.git(&["rev-parse", "HEAD"])
            .map(|s| s.trim().to_owned())
    }

    /// `push origin HEAD:main`.
    pub fn push(&self) -> Result<(), GitError> {
        self.git(&["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")])
            .map(drop)
    }
}
