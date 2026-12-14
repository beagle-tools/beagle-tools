//! Validation: every problem in a parsed [`Config`], each prefixed with the
//! key it is about, so `config check` can print them all at once.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use super::{expand, folders, parse_duration, Config, Role, EFFORTS, KNOWN_RUNNERS};

/// How long `<claude> --version` may take.
const VERSION_TIMEOUT: Duration = Duration::from_secs(10);

/// Every problem in `config`; empty when it is valid. Checks the files it
/// names too (runner binaries, brain and project folders, a `dir`'s
/// `origin` against its `repo`), and runs each runner with `--version`
/// when it has a `min_version`. The work root is checked against crew's
/// default state folder.
pub fn check(config: &Config) -> Vec<String> {
    check_with_state(config, crate::state::StateDir::default_root().as_deref())
}

/// [`check`] with crew's state folder given (`None`: unknown, not checked).
pub fn check_with_state(config: &Config, state: Option<&Path>) -> Vec<String> {
    let mut out = Vec::new();
    runners(config, &mut out);
    roles(config, &mut out);
    brains(config, &mut out);
    folders::work_root(config, state, &mut out);
    projects(config, &mut out);
    limits(config, &mut out);
    if let Some(dir) = &config.repo_rules_dir {
        if !expand(dir).is_absolute() {
            out.push(format!(
                "repo_rules_dir: `{}` is not absolute (or `~/…`)",
                dir.display()
            ));
        }
    }
    out
}

fn runners(config: &Config, out: &mut Vec<String>) {
    for (name, runner) in &config.runners {
        let key = format!("runners.{name}");
        if !KNOWN_RUNNERS.contains(&name.as_str()) {
            out.push(format!(
                "{key}: unknown runner `{name}`; known: {}",
                KNOWN_RUNNERS.join(", ")
            ));
            continue;
        }
        let path = expand(&runner.path);
        let version_ok = match &runner.min_version {
            Some(v) if parse_version(v).is_none() => {
                out.push(format!(
                    "{key}.min_version: `{v}` is not a version like 2.1.300"
                ));
                false
            }
            _ => true,
        };
        if !path.is_absolute() {
            out.push(format!(
                "{key}.path: `{}` is not absolute (Rex panes don't use your shell's PATH)",
                runner.path.display()
            ));
        } else if !is_executable(&path) {
            out.push(format!(
                "{key}.path: {} is not an executable file",
                path.display()
            ));
        } else if let (true, Some(min)) = (version_ok, &runner.min_version) {
            if let Err(e) = check_claude_version(&path, min) {
                out.push(format!("{key}: {e}"));
            }
        }
    }
}

fn roles(config: &Config, out: &mut Vec<String>) {
    let r = &config.roles;
    let all = [
        ("manager", r.manager.as_ref(), true),
        ("lead", r.lead.as_ref(), true),
        ("worker", r.worker.as_ref(), true),
        ("sandbox_worker", r.sandbox_worker.as_ref(), false),
    ];
    for (name, role, required) in all {
        let key = format!("roles.{name}");
        let Some(role) = role else {
            if required {
                out.push(format!("{key}: missing; set at least its model"));
            }
            continue;
        };
        role_fields(config, &key, name, role, out);
    }
}

fn role_fields(config: &Config, key: &str, name: &str, role: &Role, out: &mut Vec<String>) {
    if !KNOWN_RUNNERS.contains(&role.runner.as_str()) {
        out.push(format!(
            "{key}.runner: unknown runner `{}`; known: {}",
            role.runner,
            KNOWN_RUNNERS.join(", ")
        ));
    } else if !config.runners.contains_key(&role.runner) {
        out.push(format!(
            "{key}.runner: `{}` has no [runners.{}] table with its path",
            role.runner, role.runner
        ));
    }
    match &role.model {
        None => out.push(format!("{key}.model: missing")),
        Some(m) if !valid_model(m) => out.push(format!(
            "{key}.model: `{m}` is not a model id or alias (letters, digits, `.-_[]`)"
        )),
        Some(_) => {}
    }
    if let Some(e) = role.effort.as_deref().filter(|e| !EFFORTS.contains(e)) {
        out.push(format!(
            "{key}.effort: `{e}` is not one of {}",
            EFFORTS.join(", ")
        ));
    }
    let session = matches!(name, "manager" | "lead");
    for (field, rules) in [("allow", &role.allow), ("deny", &role.deny)] {
        if !session && !rules.is_empty() {
            out.push(format!(
                "{key}.{field}: tool rules apply only to roles.manager and roles.lead"
            ));
            continue;
        }
        for rule in rules.iter().filter(|r| !valid_rule(r)) {
            out.push(format!(
                "{key}.{field}: `{rule}` is not a tool rule like `Bash(make test:*)` or `Read`"
            ));
        }
    }
    if role.dir.is_some() && name != "manager" {
        out.push(format!("{key}.dir: only roles.manager has a folder"));
    }
}

fn brains(config: &Config, out: &mut Vec<String>) {
    let mut seen: Vec<&str> = Vec::new();
    for (i, brain) in config.brains.iter().enumerate() {
        let key = format!("brains[{i}]");
        if !valid_slug(&brain.name, 40) {
            out.push(format!(
                "{key}.name: `{}` must be lowercase letters, digits and `-`",
                brain.name
            ));
        } else if seen.contains(&brain.name.as_str()) {
            out.push(format!("{key}.name: `{}` is listed twice", brain.name));
        }
        seen.push(&brain.name);
        let path = expand(&brain.path);
        if std::fs::read_dir(&path).is_err() {
            out.push(format!(
                "{key}.path: {} is not a readable folder",
                path.display()
            ));
        }
        if brain.remote.trim().is_empty() {
            out.push(format!("{key}.remote: empty; crew's clone pushes there"));
        }
    }
}

fn projects(config: &Config, out: &mut Vec<String>) {
    for (slug, project) in &config.projects {
        let key = format!("projects.{slug}");
        if !valid_slug(slug, 40) {
            out.push(format!(
                "{key}: `{slug}` is not a valid project slug \
                 (lowercase letters, digits and `-`, at most 40; it names lead-{slug})"
            ));
        }
        folders::project(&key, project, out);
        brain_names(config, &format!("{key}.brains"), &project.brains, out);
    }
    brain_names(config, "defaults.brains", &config.defaults.brains, out);
}

fn brain_names(config: &Config, key: &str, names: &[String], out: &mut Vec<String>) {
    for name in names {
        if !config.brains.iter().any(|b| &b.name == name) {
            out.push(format!("{key}: `{name}` is not a [[brains]] name"));
        }
    }
}

fn limits(config: &Config, out: &mut Vec<String>) {
    if config.limits.max_leads < 1 {
        out.push("limits.max_leads: must be at least 1".to_owned());
    }
    if config.limits.max_workers_per_lead < 1 {
        out.push("limits.max_workers_per_lead: must be at least 1".to_owned());
    }
    for reason in &config.workers.sandbox.auto_resume {
        if !super::AUTO_RESUMABLE.contains(&reason.as_str()) {
            out.push(
                format!(
                    "workers.sandbox.auto_resume: `{reason}` {}",
                    match reason.as_str() {
                        "blocked_auth" | "critical_command" => {
                            "never resumes by itself: it always goes to the user"
                        }
                        "agent_blocked" | "budget" | "timeout" | "done" => {
                            "can't be fixed by a plain resume: the lead answers or edits the plan"
                        }
                        _ => "is not a sandbox stop reason",
                    }
                ) + &format!(" (allowed: {})", super::AUTO_RESUMABLE.join(", ")),
            );
        }
    }
    let spend = config.workers.sandbox.max_extra_spend;
    if !spend.is_finite() || spend < 0.0 {
        out.push(format!(
            "workers.sandbox.max_extra_spend: {spend} must be 0 or more (USD)"
        ));
    }
    for (key, value) in [
        ("retire_timeout", &config.leads.retire_timeout),
        ("stop_timeout", &config.leads.stop_timeout),
    ] {
        if parse_duration(value).is_none() {
            out.push(format!(
                "leads.{key}: `{value}` is not a duration like 20m, 90s or 1h"
            ));
        }
    }
    for email in &config.brain_scan.email_allowlist {
        if !email.contains('@') {
            out.push(format!(
                "brain_scan.email_allowlist: `{email}` is not an email address"
            ));
        }
    }
}

/// `X.Y.Z` (each a number) → the three numbers. A leading `v` is not allowed.
pub fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.split('.');
    let mut next = || -> Option<u64> {
        let p = parts.next()?;
        (!p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            .then(|| p.parse().ok())
            .flatten()
    };
    let v = (next()?, next()?, next()?);
    parts.next().is_none().then_some(v)
}

/// Runs `<path> --version` and fails when it is older than `min` or prints
/// no version. `claude --version` prints e.g. `2.1.306 (Claude Code)`.
pub fn check_claude_version(path: &Path, min: &str) -> Result<(), String> {
    let min_v = parse_version(min).ok_or_else(|| format!("`{min}` is not a version"))?;
    let output = beagle_utils::process::output_with_timeout(
        Command::new(path).arg("--version"),
        VERSION_TIMEOUT,
    )
    .map_err(|e| format!("`{} --version` failed: {e}", path.display()))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let found = text
        .split_whitespace()
        .find_map(|w| parse_version(w).map(|v| (w, v)));
    match found {
        None => Err(format!(
            "`{} --version` printed no version: {}",
            path.display(),
            text.trim()
        )),
        Some((word, v)) if v < min_v => Err(format!(
            "{} is version {word}, older than min_version {min}",
            path.display()
        )),
        Some(_) => Ok(()),
    }
}

fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// `^[a-z0-9][a-z0-9-]{0,max-1}$`: the design's project slug rule, so
/// `lead-<slug>` names never collide or get cut.
pub fn valid_slug(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.len() <= max
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A model id (`claude-opus-4-1`) or alias (`opus`, `sonnet[1m]`).
fn valid_model(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._[]".contains(&b))
}

/// `Tool` or `Tool(spec)`: a Claude Code permission rule.
fn valid_rule(s: &str) -> bool {
    let (name, spec) = match s.find('(') {
        Some(i) => (&s[..i], Some(&s[i + 1..])),
        None => (s, None),
    };
    let name_ok = name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    let spec_ok = spec.is_none_or(|rest| rest.len() > 1 && rest.ends_with(')'));
    name_ok && spec_ok
}

/// `auto_resume = ["killed"]`, or `false` for none. `true` is refused: it
/// would not say which stops.
pub(super) fn reasons_or_false<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Vec<String>, D::Error> {
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Value {
        Flag(bool),
        Reasons(Vec<String>),
    }
    match <Value as serde::Deserialize>::deserialize(d)? {
        Value::Flag(false) => Ok(Vec::new()),
        Value::Flag(true) => Err(serde::de::Error::custom(format!(
            "workers.sandbox.auto_resume: list the stop reasons to resume, e.g. [\"killed\"] \
             (allowed: {})",
            super::AUTO_RESUMABLE.join(", ")
        ))),
        Value::Reasons(r) => Ok(r),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules() {
        for ok in [
            "Read",
            "Bash(make test:*)",
            "mcp__srv__tool",
            "Edit(~/x/**)",
        ] {
            assert!(valid_rule(ok), "{ok}");
        }
        for bad in ["", "Bash(", "Bash()", "(x)", "Bash x", "1Read"] {
            assert!(!valid_rule(bad), "{bad}");
        }
    }

    #[test]
    fn versions() {
        assert_eq!(parse_version("2.1.300"), Some((2, 1, 300)));
        for bad in ["2.1", "v2.1.3", "2.1.3.4", "2..3", "a.b.c", "2.1.+3"] {
            assert_eq!(parse_version(bad), None, "{bad}");
        }
    }

    #[test]
    fn slugs() {
        assert!(valid_slug("alpha-2", 40));
        assert!(!valid_slug("-alpha", 40));
        assert!(!valid_slug("Alpha", 40));
        assert!(!valid_slug(&"a".repeat(41), 40));
    }
}
