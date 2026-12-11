//! A crew session's Claude Code tool rules (`crew/docs/design.md`, "Roles"):
//! the role's built-in allow and deny rules, the GitHub write guard shared
//! with agentd ([`beagle_utils::claude_tools`]), then `[roles.*] allow` and
//! `deny` from crew.toml. Config only ever adds: no key removes a built-in
//! deny, and deny wins over allow in Claude Code.
//!
//! Prefix rules match how a command starts, so they are a first line, not
//! the whole guard: `git push origin feature --force` slips past
//! `Bash(git push --force:*)`. The push guard crew sets as a lead's git
//! `core.hooksPath` ([`beagle_utils::githook`], refusing force pushes,
//! deletes and main) and branch protection back them up.

use std::path::Path;

use beagle_utils::claude_tools::{ToolRules, GH_MERGE_DENY, GH_WRITE_DENY};

use crate::config::Config;

/// A crew session that gets tool rules. Workers have none of their own:
/// light workers inherit the lead's, sandboxed workers get the sandbox's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Session<'a> {
    /// The manager chat.
    Manager,
    /// The lead of this scout project.
    Lead(&'a str),
}

/// What every session may run without asking.
pub const BASE_ALLOW: &[&str] = &["Bash(beagle scout:*)"];

/// Also allowed for the manager: crew's own commands (it starts, resumes
/// and stops leads; [`BASE_DENY`] still refuses `stop --all`).
pub const MANAGER_ALLOW: &[&str] = &["Bash(beagle crew:*)"];

/// Also allowed for leads: saying their handoff is written when crew
/// stops them.
pub const LEAD_ALLOW: &[&str] = &["Bash(beagle crew ready:*)"];

/// Denied to every session, besides the GitHub write guard.
pub const BASE_DENY: &[&str] = &[
    "Bash(git push --force:*)",
    "Bash(git push --force-with-lease:*)",
    "Bash(git push -f:*)",
    "Bash(git push origin main:*)",
    "Bash(git push origin master:*)",
    "Bash(git push origin HEAD:main:*)",
    "Bash(git push origin HEAD:master:*)",
    "Bash(beagle sandbox run:*)",
    "Bash(beagle sandbox resume:*)",
    "Bash(beagle crew stop --all:*)",
    "Bash(beagle crew unstop:*)",
    "Edit(~/.claude/settings*)",
    "Write(~/.claude/settings*)",
    "Edit(**/.claude/settings*)",
    "Write(**/.claude/settings*)",
    "Edit(~/.config/beagle/crew.toml)",
    "Write(~/.config/beagle/crew.toml)",
];

/// Denied to leads only: starting leads is the manager's job.
pub const LEAD_DENY: &[&str] = &["Bash(beagle crew start:*)"];

/// Denied to the manager only: it edits no files at all. Claude Code's deny
/// rules can't carve an exception out of a path, and crew writes its own
/// state through `beagle crew` commands, so "no edits outside crew state"
/// is simply "no edits".
pub const MANAGER_DENY: &[&str] = &["Edit", "Write", "NotebookEdit"];

/// The rules `session` starts with. `config_path` is the crew.toml crew
/// loaded, denied to edits by absolute path too (it may not be the default).
pub fn tool_rules(config: &Config, session: Session<'_>, config_path: &Path) -> ToolRules {
    let (role, merge_ok) = match session {
        Session::Manager => (config.roles.manager.as_ref(), false),
        Session::Lead(project) => (config.roles.lead.as_ref(), config.merge_on_green(project)),
    };
    let mut allow: Vec<String> = Vec::new();
    let mut deny: Vec<String> = Vec::new();
    push_all(&mut allow, BASE_ALLOW.iter().copied());
    push_all(
        &mut deny,
        GH_WRITE_DENY
            .iter()
            .copied()
            .filter(|r| !(merge_ok && *r == GH_MERGE_DENY)),
    );
    push_all(&mut deny, BASE_DENY.iter().copied());
    match session {
        Session::Manager => {
            push_all(&mut allow, MANAGER_ALLOW.iter().copied());
            push_all(&mut deny, MANAGER_DENY.iter().copied());
        }
        Session::Lead(_) => {
            push_all(&mut allow, LEAD_ALLOW.iter().copied());
            push_all(&mut deny, LEAD_DENY.iter().copied());
        }
    }
    let abs = crate::config::expand(config_path);
    if abs.is_absolute() {
        // `//` starts an absolute path in a Claude Code rule.
        let p = format!("/{}", abs.display());
        push_all(&mut deny, [format!("Edit({p})"), format!("Write({p})")]);
    }
    if let Some(role) = role {
        push_all(&mut allow, role.allow.iter().cloned());
        push_all(&mut deny, role.deny.iter().cloned());
    }
    ToolRules { allow, deny }
}

/// Appends what `list` doesn't hold yet, keeping order.
fn push_all<S: Into<String>>(list: &mut Vec<String>, items: impl IntoIterator<Item = S>) {
    for item in items {
        let item = item.into();
        if !list.contains(&item) {
            list.push(item);
        }
    }
}
