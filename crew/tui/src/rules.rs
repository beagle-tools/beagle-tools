//! A crew session's Claude Code tool rules (`crew/docs/design.md`, "Roles"):
//! the role's built-in allow and deny rules, the GitHub write guard shared
//! with agentd ([`beagle_utils::claude_tools`]), then `[roles.*] allow` and
//! `deny` from crew.toml. Config only ever adds: no key removes a built-in
//! deny, and deny wins over allow in Claude Code.
//!
//! Prefix rules match how a command starts, so they are a first line, not
//! the whole guard: `git push origin feature --force` slips past
//! `Bash(git push --force:*)`. What backs them up (`crew/docs/design.md`,
//! "What the deny rules can't catch"):
//!
//! - the push guard crew sets as a session's git `core.hooksPath`
//!   ([`beagle_utils::githook`]: no push to main, no force push, no branch
//!   delete, however the command was spelled);
//! - crew's own role checks, which take the caller's role from its process
//!   ancestry as well as `BEAGLE_CREW_ROLE`, so neither can raise it
//!   (`lead/limits.rs`);
//! - anything not allowed asks in the pane, where the user answers;
//! - the forge's branch protection.
//!
//! A lead's merge and push rules come from the user's repo rule file
//! ([`crate::repo_rules`]): `when-ready` lifts [`GH_MERGE_DENY`] for the
//! lead's own repo only (adding [`MERGE_ELSEWHERE_DENY`], and
//! [`ADMIN_DENY`] unless `admin = true`), `push-main` lifts
//! [`PUSH_MAIN_DENY`].

use std::path::Path;

use beagle_utils::claude_tools::{ToolRules, GH_MERGE_DENY, GH_WRITE_DENY};

use crate::config::Config;
use crate::repo_rules::Policy;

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
/// stops them, reading and writing brains through crew (which checks the
/// project's allowlist and scans every write), running sandboxed
/// workers through crew (which applies the caps), GitHub API calls
/// through crew (which allows a short list in the lead's own repo),
/// gh reads of any repo as its login (`beagle crew gh pr view …`) and
/// a rule file's body with the user's relayed approval (`rules apply`).
pub const LEAD_ALLOW: &[&str] = &[
    "Bash(beagle crew ready:*)",
    "Bash(beagle crew relay check:*)",
    "Bash(beagle crew brain ls:*)",
    "Bash(beagle crew brain show:*)",
    "Bash(beagle crew brain write:*)",
    "Bash(beagle crew worker run:*)",
    "Bash(beagle crew worker resume:*)",
    "Bash(beagle crew gh:*)",
    "Bash(beagle crew rules apply:*)",
];

/// Denied to every session, besides the GitHub write guard.
pub const BASE_DENY: &[&str] = &[
    "Bash(git push --force:*)",
    "Bash(git push --force-with-lease:*)",
    "Bash(git push -f:*)",
    "Bash(git push origin main:*)",
    "Bash(git push origin master:*)",
    "Bash(git push origin HEAD:main:*)",
    "Bash(git push origin HEAD:master:*)",
    // Deleting a branch, and skipping or replacing the push guard.
    "Bash(git push --delete:*)",
    "Bash(git push -d:*)",
    "Bash(git push origin --delete:*)",
    "Bash(git push origin -d:*)",
    "Bash(git push --no-verify:*)",
    "Bash(git -c core.hooksPath:*)",
    "Bash(git -c core.hookspath:*)",
    "Bash(beagle sandbox run:*)",
    "Bash(beagle sandbox resume:*)",
    "Bash(beagle crew stop --all:*)",
    "Bash(beagle crew unstop:*)",
    "Bash(beagle crew refresh:*)",
    "Bash(beagle crew manager --stop:*)",
    "Bash(beagle crew watch install:*)",
    "Bash(beagle crew watch uninstall:*)",
    // Typing into another pane looks exactly like the user typing there
    // (`crew/docs/design.md`, "Relay"): only crew types into panes.
    "Bash(rex send:*)",
    "Bash(rex send-key:*)",
    "Bash(rex do:*)",
    "Bash(rex api:*)",
    "Bash(rex * send *)",
    "Bash(rex * send-key *)",
    "Bash(rex * do *)",
    "Bash(rex * api *)",
    // `gh api` writes have too many spellings for prefix rules (`-XPUT`,
    // `-X` after the path, `-f` implying POST): crew sessions read GitHub
    // through `gh pr view|checks|diff`, and call the API through `beagle
    // crew gh api`, which parses the call and allows a short list.
    "Bash(gh api:*)",
    // `gh pr review <n> --approve` puts the number first, past the shared
    // `gh pr review --approve` rule: approving is the user's.
    "Bash(gh pr review:*)",
    // A path rule for file writes is spelled `Edit(…)`: it covers Write
    // too, and Claude Code (2.1.306) warns that `Write(<path>)` never matches.
    "Edit(~/.claude/settings*)",
    "Edit(**/.claude/settings*)",
    "Edit(~/.config/beagle/crew.toml)",
    "Edit(~/.config/beagle/crew/repos/**)",
];

/// The [`BASE_DENY`] rules a `push-main` lead goes without: pushing its
/// branch to the default branch by name. The force and delete denies stay,
/// and the push guard still refuses a non-fast-forward push.
pub const PUSH_MAIN_DENY: &[&str] = &[
    "Bash(git push origin main:*)",
    "Bash(git push origin master:*)",
    "Bash(git push origin HEAD:main:*)",
    "Bash(git push origin HEAD:master:*)",
];

/// Added for a lead that may merge but not with `--admin`. A prefix rule
/// only catches `--admin` written first; the second relies on Claude
/// Code's any-position `*`. Other spellings are the residual
/// (`crew/docs/design.md`, "Repo rules").
pub const ADMIN_DENY: &[&str] = &["Bash(gh pr merge --admin:*)", "Bash(gh pr merge *--admin*)"];

/// Added for every lead that may merge: `gh pr merge` aimed at another
/// repo (`-R`/`--repo`, or a pull request URL). The rule file grants
/// merging in the lead's own repo, where its clone's `gh pr merge <n>`
/// lands; without these a `when-ready` (or `admin = true`) lead could
/// merge in any repo its login can. `GH_REPO=… gh pr merge` and the other
/// prefixed spellings are not on the allow list, so they ask in the pane.
pub const MERGE_ELSEWHERE_DENY: &[&str] = &[
    "Bash(gh pr merge -R*)",
    "Bash(gh pr merge * -R*)",
    "Bash(gh pr merge --repo*)",
    "Bash(gh pr merge * --repo*)",
    "Bash(gh pr merge *://*)",
    "Bash(gh pr merge */pull/*)",
];

/// Denied to leads only: starting, resuming and replacing sessions is the
/// manager's or the user's job, and asking the user is a scout block.
pub const LEAD_DENY: &[&str] = &[
    "Bash(beagle crew start:*)",
    "Bash(beagle crew lead:*)",
    "Bash(beagle crew manager:*)",
    // Changing crew.toml's projects is the manager's or the user's.
    "Bash(beagle crew project:*)",
    // A question goes to the user as a scout block, which reaches them
    // through the manager; a dialog in the lead's own pane reaches no one.
    "AskUserQuestion",
    "EnterPlanMode",
    "ExitPlanMode",
];

/// Denied to the manager only: it edits no files at all. Claude Code's deny
/// rules can't carve an exception out of a path, and crew writes its own
/// state through `beagle crew` commands, so "no edits outside crew state"
/// is simply "no edits".
pub const MANAGER_DENY: &[&str] = &["Edit", "Write", "NotebookEdit"];

/// The rules `session` starts with, with no repo rule file: a lead's
/// merge rule is crew.toml's legacy `merge_on_green` alone. See
/// [`tool_rules_for`].
pub fn tool_rules(
    config: &Config,
    session: Session<'_>,
    config_path: &Path,
    state: Option<&Path>,
) -> ToolRules {
    let policy = match session {
        Session::Manager => Policy::default(),
        Session::Lead(project) => Policy::legacy(config, project),
    };
    tool_rules_for(config, session, &policy, config_path, state)
}

/// The rules `session` starts with. `policy` is a lead's repo rules
/// (ignored for the manager). `config_path` is the crew.toml crew loaded,
/// denied to edits by absolute path too (it may not be the default), as is
/// the repo rules folder. `state` is crew's state folder: no session edits
/// it (its records, the STOP latch, the audit log and the push guard live
/// there).
pub fn tool_rules_for(
    config: &Config,
    session: Session<'_>,
    policy: &Policy,
    config_path: &Path,
    state: Option<&Path>,
) -> ToolRules {
    let (role, merge_ok, admin_ok, push_main) = match session {
        Session::Manager => (config.roles.manager.as_ref(), false, false, false),
        Session::Lead(_) => (
            config.roles.lead.as_ref(),
            policy.may_merge(),
            policy.may_merge() && policy.admin,
            policy.push_main(),
        ),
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
    if merge_ok {
        push_all(&mut deny, MERGE_ELSEWHERE_DENY.iter().copied());
    }
    if merge_ok && !admin_ok {
        push_all(&mut deny, ADMIN_DENY.iter().copied());
    }
    push_all(
        &mut deny,
        BASE_DENY
            .iter()
            .copied()
            .filter(|r| !(push_main && PUSH_MAIN_DENY.contains(r))),
    );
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
        push_all(&mut deny, [format!("Edit({p})")]);
    }
    let rules_dir = crate::repo_rules::dir(config, config_path);
    if rules_dir.is_absolute() {
        let p = format!("/{}/**", rules_dir.display());
        push_all(&mut deny, [format!("Edit({p})")]);
    }
    if let Some(state) = state.map(crate::config::expand).filter(|s| s.is_absolute()) {
        let p = format!("/{}/**", state.display());
        push_all(&mut deny, [format!("Edit({p})")]);
    }
    if let Some(role) = role {
        push_all(&mut allow, role.allow.iter().cloned());
        push_all(&mut deny, role.deny.iter().cloned());
    }
    ToolRules { allow, deny }
}

/// Crew's own `beagle` as sessions should type it: its absolute path, when
/// that is a plain path (letters, digits, `/._+-@`) that reads the same in
/// a shell command and a prefix rule. `None` (no own binary, or a path
/// with spaces or shell characters): sessions run plain `beagle`.
pub fn pinned_beagle(bin: Option<&Path>) -> Option<String> {
    let text = bin?.to_str()?;
    let plain = text.starts_with('/')
        && text.len() <= 200
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._+-@".contains(&b));
    plain.then(|| text.to_owned())
}

/// `rules` with every `Bash(beagle …)` rule also spelled with `beagle`,
/// crew's own binary's absolute path ([`pinned_beagle`]), right after it:
/// sessions are told to run that path (Claude Code's Bash tool rebuilds
/// `PATH` from the login shell, so plain `beagle` may be another version),
/// and prefix rules match the command as typed. Plain `beagle` rules stay.
/// `beagle` = `"beagle"` changes nothing.
#[must_use]
pub fn pin(rules: ToolRules, beagle: &str) -> ToolRules {
    if beagle == "beagle" {
        return rules;
    }
    let twin = |list: Vec<String>| {
        let mut out = Vec::with_capacity(list.len() * 2);
        for rule in list {
            let pinned = rule
                .strip_prefix("Bash(beagle ")
                .map(|rest| format!("Bash({beagle} {rest}"));
            push_all(&mut out, std::iter::once(rule).chain(pinned));
        }
        out
    };
    ToolRules {
        allow: twin(rules.allow),
        deny: twin(rules.deny),
    }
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
