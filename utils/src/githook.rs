//! The git push guard agent sessions run under: one hook dispatcher
//! (`githook.sh`) installed under every client hook name in a directory
//! that the session's git uses as `core.hooksPath`.
//!
//! Shared by `beagle agent` (agentd's runs: no push to main) and
//! `beagle crew` (leads: no push to main, no force push, no branch
//! delete). Claude Code's deny rules only match how a command starts, so
//! `git push origin x --force` slips past `Bash(git push --force:*)`; the
//! hook sees what git actually sends, however it was spelled.
//!
//! The policy is written into the hook file, never read from the session's
//! environment, which the session controls.

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// The dispatcher, with `__GUARD_*__` placeholders [`hook_body`] fills.
const DISPATCHER: &str = include_str!("githook.sh");

/// Every hook git can run on a client, bar `reference-transaction` (it
/// fires on every ref update and would only slow sessions down).
pub const HOOKS: &[&str] = &[
    "applypatch-msg",
    "pre-applypatch",
    "post-applypatch",
    "pre-commit",
    "pre-merge-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "pre-rebase",
    "post-checkout",
    "post-merge",
    "pre-push",
    "post-rewrite",
    "pre-auto-gc",
    "push-to-checkout",
];

/// What the pre-push hook refuses.
#[derive(Debug, Clone, Copy)]
pub struct PushPolicy<'a> {
    /// The tool named in refusals (`agentd`, `beagle crew`).
    pub who: &'a str,
    /// Orgs whose remotes are guarded; empty guards every remote.
    pub protected: &'a [String],
    /// Also refuse branch deletes and non-fast-forward pushes.
    pub refuse_force: bool,
}

/// The dispatcher with `policy` baked in. Anything but `[A-Za-z0-9._-]` is
/// dropped from an org name, and anything but `[A-Za-z0-9 ._-]` from
/// `who`, so config can never inject shell into the hook.
pub fn hook_body(policy: &PushPolicy<'_>) -> String {
    let clean = |s: &str, space: bool| -> String {
        s.chars()
            .filter(|c| {
                c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') || (space && *c == ' ')
            })
            .collect()
    };
    let orgs: Vec<String> = policy
        .protected
        .iter()
        .map(|o| clean(o, false))
        .filter(|o| !o.is_empty())
        .collect();
    let protected = if orgs.is_empty() {
        "*".to_owned()
    } else {
        orgs.join(" ")
    };
    DISPATCHER
        .replace("__GUARD_WHO__", &clean(policy.who, true))
        .replace("__GUARD_PROTECTED_ORGS__", &protected)
        .replace(
            "__GUARD_REFUSE_FORCE__",
            if policy.refuse_force { "1" } else { "0" },
        )
}

/// Writes `body` as every hook in [`HOOKS`] under `dir` (created if
/// missing), executable.
pub fn install(dir: &Path, body: &str) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for name in HOOKS {
        let path = dir.join(name);
        crate::fs::write_atomic(&path, body.as_bytes())?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests/githook.rs"]
mod tests;
