//! Filling a sandbox plan's `model` and `effort` from crew.toml, so a
//! sandboxed worker runs on the model `[roles.sandbox_worker]` (else
//! `[roles.worker]`) names (`crew/docs/design.md`, "Workers").
//!
//! The plan's frontmatter is TOML between `+++` lines; `beagle sandbox`
//! passes its `model` and `effort` to every `claude -p` of the run.

use crate::config::{Config, RoleName};

/// The frontmatter fence.
const FENCE: &str = "+++";

/// `plan` with its frontmatter's `model` and `effort` set from the
/// sandbox worker's role ([`Config::role`] with [`RoleName::SandboxWorker`],
/// which falls back to `[roles.worker]`). A value the role sets replaces
/// the plan's own; one it leaves unset keeps the plan's (or none, Claude
/// Code's default). `Err` when the plan has no `+++` frontmatter or the
/// result isn't valid TOML.
pub fn with_sandbox_worker_model(plan: &str, config: &Config) -> Result<String, String> {
    let role = config.role(RoleName::SandboxWorker);
    let model = role.and_then(|r| r.model.as_deref());
    let effort = role.and_then(|r| r.effort.as_deref());
    set_frontmatter(plan, &[("model", model), ("effort", effort)])
}

/// `plan` run as the lead's repo identity: `login` written as `as <login>`
/// on its `## Repo` line (replacing any login the plan named) and
/// `author` (`Name <email>`) as its frontmatter's `author`. `Err` as
/// [`with_sandbox_worker_model`], or when there is no `## Repo` to name
/// the login on.
pub fn with_identity(
    plan: &str,
    login: Option<&str>,
    author: Option<&str>,
) -> Result<String, String> {
    let plan = set_frontmatter(plan, &[("author", author)])?;
    match login {
        Some(login) => repo_as(&plan, login),
        None => Ok(plan),
    }
}

/// `plan` with every `as <word>` taken out of its `## Repo` section and
/// `, as <login>` put at the end of the section's first line.
fn repo_as(plan: &str, login: &str) -> Result<String, String> {
    let mut lines: Vec<String> = plan.split_inclusive('\n').map(str::to_owned).collect();
    let heading = lines
        .iter()
        .position(|l| l.trim_end() == "## Repo")
        .ok_or("the plan has no `## Repo` to name the login on")?;
    let end = lines[heading + 1..]
        .iter()
        .position(|l| l.starts_with("## "))
        .map_or(lines.len(), |i| heading + 1 + i);
    let mut first = None;
    for (i, line) in lines.iter_mut().enumerate().take(end).skip(heading + 1) {
        let newline = &line[line.trim_end_matches(['\r', '\n']).len()..];
        let newline = newline.to_owned();
        let text = without_as(line.trim_end_matches(['\r', '\n']));
        *line = format!("{text}{newline}");
        if first.is_none() && !text.trim().is_empty() {
            first = Some(i);
        }
    }
    let i = first.ok_or("the plan's `## Repo` is empty")?;
    let newline = lines[i][lines[i].trim_end_matches(['\r', '\n']).len()..].to_owned();
    let text = lines[i]
        .trim_end_matches(['\r', '\n'])
        .trim_end()
        .to_owned();
    lines[i] = format!("{text}, as {login}{newline}");
    Ok(lines.concat())
}

/// `line` without any `as <word>` (any case), and without the `,` or
/// space left dangling before it.
fn without_as(line: &str) -> String {
    let words: Vec<&str> = line.split(' ').collect();
    let mut kept: Vec<&str> = Vec::new();
    let mut skip = false;
    for (i, w) in words.iter().enumerate() {
        if skip {
            skip = false;
            continue;
        }
        let bare = w.trim_matches(|c: char| matches!(c, ',' | '`' | '.' | ';' | '(' | ')'));
        if bare.eq_ignore_ascii_case("as") && i + 1 < words.len() {
            skip = true;
            continue;
        }
        kept.push(w);
    }
    kept.join(" ")
        .trim_end()
        .trim_end_matches(',')
        .trim_end()
        .to_owned()
}

/// `plan` with each `(key, Some(value))` set as a top-level string in its
/// frontmatter: an existing top-level `key = …` line is replaced, else the
/// line goes first. `None` leaves the key as it is.
fn set_frontmatter(plan: &str, pairs: &[(&str, Option<&str>)]) -> Result<String, String> {
    let lines: Vec<&str> = plan.split_inclusive('\n').collect();
    let is_fence = |l: &str| l.trim_end() == FENCE;
    if !lines.first().is_some_and(|l| is_fence(l)) {
        return Err("the plan has no `+++` frontmatter".to_owned());
    }
    let close = lines
        .iter()
        .skip(1)
        .position(|l| is_fence(l))
        .map(|i| i + 1)
        .ok_or("the plan's frontmatter has no closing `+++`")?;
    let newline = if lines[0].ends_with("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut body: Vec<String> = lines[1..close].iter().map(|l| (*l).to_owned()).collect();
    for (key, value) in pairs {
        let Some(value) = value else { continue };
        let line = format!(
            "{key} = {}{newline}",
            toml::Value::String((*value).to_owned())
        );
        // Keys before the first `[table]` header are top-level.
        let top = body
            .iter()
            .position(|l| l.trim_start().starts_with('['))
            .unwrap_or(body.len());
        let existing = body[..top].iter().position(|l| {
            l.trim_start()
                .strip_prefix(key)
                .is_some_and(|rest| rest.trim_start().starts_with('='))
        });
        match existing {
            Some(i) => body[i] = line,
            None => body.insert(0, line),
        }
    }
    body.concat()
        .parse::<toml::Table>()
        .map_err(|e| format!("the plan's frontmatter isn't valid TOML: {}", e.message()))?;
    let mut out = lines[0].to_owned();
    out.extend(body);
    out.extend(lines[close..].iter().copied());
    Ok(out)
}
