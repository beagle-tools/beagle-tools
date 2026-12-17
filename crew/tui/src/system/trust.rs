//! Claude Code's folder trust in `~/.claude.json`: reading it, and
//! granting it for a folder crew created (decision D4, 2026-12-16).
//!
//! ```text
//! folder_trusted_in(json, dir) ─▶ the folder or one above it within its repo,
//!                                 or a linked worktree's main checkout
//! trust_in_file(path, dir) ─▶ lock ─▶ read ─▶ projects[dir].hasTrustDialogAccepted = true
//!                          ─▶ write a temp file beside it ─▶ rename (every other key kept)
//! ```
//!
//! Claude Code rewrites `~/.claude.json` from memory while it runs, so a
//! running session can drop the entry again; crew checks after writing
//! and falls back to Claude Code's own prompt when it is gone.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// Where Claude Code keeps per-folder state (trust): `.claude.json` in
/// `$CLAUDE_CONFIG_DIR`, else in `$HOME`.
pub(super) fn claude_json() -> Option<PathBuf> {
    beagle_utils::paths::env_path("CLAUDE_CONFIG_DIR")
        .or_else(beagle_utils::paths::home_dir)
        .map(|d| d.join(".claude.json"))
}

/// Whether `projects["<dir or a folder above it>"].hasTrustDialogAccepted`
/// is true in `claude_json` text. Claude Code honours trust given to a
/// parent folder, but not past the git repository `real_dir` is in: inside
/// `repo_root` it still shows the dialog when only a folder above the repo
/// is trusted (checked live with Claude Code 2.1.306), so the walk stops
/// there.
pub fn trusted_in(claude_json: &str, real_dir: &Path, repo_root: Option<&Path>) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(claude_json) else {
        return false;
    };
    let Some(projects) = v.get("projects").and_then(Value::as_object) else {
        return false;
    };
    let mut seen_root = false;
    real_dir.ancestors().any(|d| {
        if seen_root {
            return false;
        }
        seen_root = repo_root == Some(d);
        projects
            .get(&d.display().to_string())
            .and_then(|p| p.get("hasTrustDialogAccepted"))
            .and_then(Value::as_bool)
            == Some(true)
    })
}

/// Whether Claude Code trusts `real_dir` by `claude_json`: the folder or
/// one above it within its git repository ([`trusted_in`]), or, in a linked
/// worktree, its main checkout ([`main_worktree`]).
pub fn folder_trusted_in(claude_json: &str, real_dir: &Path) -> bool {
    let root = repo_root(real_dir);
    trusted_in(claude_json, real_dir, root)
        || root
            .and_then(main_worktree)
            .is_some_and(|main| trusted_in(claude_json, &main, Some(&main)))
}

/// The git repository `dir` is in: the nearest folder holding `.git`.
fn repo_root(dir: &Path) -> Option<&Path> {
    dir.ancestors().find(|d| d.join(".git").exists())
}

/// The main checkout of the linked `git worktree` at `repo_root`, when it
/// is one: Claude Code keys a worktree's trust by its main repository (a
/// worktree of a trusted checkout shows no prompt and gets no entry of
/// its own). Read from the files git keeps, never by running git: the
/// worktree's `.git` file names its git dir, whose `commondir` is the main
/// `.git`. A submodule (no `commondir`) or a bare repository is `None`.
pub fn main_worktree(repo_root: &Path) -> Option<PathBuf> {
    let dot_git = std::fs::read_to_string(repo_root.join(".git")).ok()?;
    let gitdir = repo_root.join(dot_git.trim().strip_prefix("gitdir:")?.trim());
    let common = std::fs::read_to_string(gitdir.join("commondir")).ok()?;
    let common = std::fs::canonicalize(gitdir.join(common.trim())).ok()?;
    if common.file_name()? != ".git" {
        return None;
    }
    common.parent().map(Path::to_path_buf)
}

/// Marks `real_dir` trusted in the `~/.claude.json` at `path`: sets
/// `projects["<real_dir>"].hasTrustDialogAccepted` and keeps everything
/// else. Written to a temp file in the same folder and renamed over, under
/// a lock beside it, so a reader never sees half a file. A missing file is
/// created; a file that isn't a JSON object is left alone (`Err`).
pub fn trust_in_file(path: &Path, real_dir: &Path) -> Result<(), String> {
    use std::fs::OpenOptions;
    use std::io::Write as _;
    let shown = path.display();
    let lock_path = path.with_extension("json.crew-lock");
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(|e| format!("{}: {e}", lock_path.display()))?;
    lock.lock()
        .map_err(|e| format!("{}: {e}", lock_path.display()))?;
    let mut root: Value = match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| format!("{shown}: {e}"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Object(Map::new()),
        Err(e) => return Err(format!("{shown}: {e}")),
    };
    let obj = root
        .as_object_mut()
        .ok_or_else(|| format!("{shown}: not a JSON object"))?;
    let projects = obj
        .entry("projects")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(|| format!("{shown}: `projects` is not an object"))?;
    let entry = projects
        .entry(real_dir.display().to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    let entry = entry
        .as_object_mut()
        .ok_or_else(|| format!("{shown}: the folder's entry is not an object"))?;
    entry.insert("hasTrustDialogAccepted".to_owned(), Value::Bool(true));
    let text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    let tmp: PathBuf = path.with_extension(format!("json.crew-{}", std::process::id()));
    let mode = std::fs::metadata(path).map_or(0o600, |m| {
        use std::os::unix::fs::PermissionsExt;
        m.permissions().mode() & 0o777
    });
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(mode)
            .open(&tmp)
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
        f.write_all(text.as_bytes())
            .and_then(|()| f.sync_all())
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{shown}: {e}")
    })
}
