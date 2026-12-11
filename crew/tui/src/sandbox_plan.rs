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
