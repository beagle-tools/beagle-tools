//! `checkpoint.md` (`sandbox/docs/design.md`, "Checkpoint format"):
//! checking the agent's draft, stamping the fields the runner owns, and
//! the runner's own checkpoint when the agent can't write one.
//!
//! ```text
//! +++                         runner-owned: sandbox attempt iteration time
//! sandbox = "…"               stop_reason branch head, and prs/stack once
//! +++                         sbx-pr opened any (the agent may add prs)
//! ## Done  ## In progress  ## Blocked by  ## Next  ## Learned
//! ```

use toml::{Table, Value};

use super::stack::StackPr;

/// The headings every checkpoint has, in order.
pub(crate) const HEADINGS: [&str; 5] = ["Done", "In progress", "Blocked by", "Next", "Learned"];

/// The format, for the checkpoint turn's prompt.
pub(crate) const TEMPLATE: &str = "+++\n\
sandbox = \"<id>\"\n\
iteration = <round>\n\
stop_reason = \"<reason>\"\n\
branch = \"<branch>\"\n\
+++\n\n\
## Done\n- What is finished, one line each, with the commit or PR.\n\n\
## In progress\n- What the current branch holds and what state it is in.\n\n\
## Blocked by\n- The exact blocker in plain words, and the evidence (command, error).\n\n\
## Next\n1. The exact first thing the next attempt should do.\n\n\
## Learned\n- Facts worth not rediscovering: commands that work, dead ends.\n";

/// What the runner writes into the frontmatter, over the agent's values.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Stamp {
    pub sandbox: String,
    pub attempt: u32,
    pub iteration: u32,
    pub time: String,
    pub stop_reason: String,
    pub branch: String,
    pub head: Option<String>,
    /// The opened draft PRs (`out/stack.json`), stack order.
    pub stack: Vec<StackPr>,
}

/// `prs = [numbers]` and `stack = [URLs]`, when sbx-pr opened any; an
/// empty stack leaves whatever `prs` the agent wrote.
fn put_stack(table: &mut Table, stack: &[StackPr]) {
    if stack.is_empty() {
        return;
    }
    let ints = stack
        .iter()
        .filter_map(|p| i64::try_from(p.number).ok())
        .map(Value::Integer)
        .collect();
    let urls = stack.iter().map(|p| Value::String(p.url.clone())).collect();
    table.insert("prs".into(), Value::Array(ints));
    table.insert("stack".into(), Value::Array(urls));
}

/// Splits `+++` TOML frontmatter from the body.
fn split(text: &str) -> Result<(Table, &str), String> {
    let rest = text
        .trim_start()
        .strip_prefix("+++")
        .ok_or("it doesn't start with `+++` frontmatter")?;
    let end = rest
        .find("\n+++")
        .ok_or("its frontmatter isn't closed by `+++`")?;
    let table: Table = rest[..end]
        .parse()
        .map_err(|e| format!("its frontmatter isn't TOML: {e}"))?;
    let body = rest[end + 4..].trim_start_matches(['\r', '\n']);
    Ok((table, body))
}

/// A string field of the frontmatter (`branch`, `head`), `None` when the
/// text has no frontmatter or no such string.
pub(crate) fn field(text: &str, key: &str) -> Option<String> {
    let (table, _) = split(text).ok()?;
    table
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .filter(|v| !v.is_empty())
}

/// The draft PRs the frontmatter's `prs` lists (numbers, stack order),
/// empty when it lists none.
pub(crate) fn prs(text: &str) -> Vec<u64> {
    let Ok((table, _)) = split(text) else {
        return Vec::new();
    };
    table
        .get("prs")
        .and_then(Value::as_array)
        .map(|prs| {
            prs.iter()
                .filter_map(Value::as_integer)
                .filter_map(|n| u64::try_from(n).ok())
                .filter(|n| *n > 0)
                .collect()
        })
        .unwrap_or_default()
}

/// Whether `body` has a `## <name>` line.
fn has_heading(body: &str, name: &str) -> bool {
    body.lines()
        .any(|l| l.trim_end().strip_prefix("## ").map(str::trim) == Some(name))
}

/// Checks a draft: the frontmatter parses and every heading is there.
pub(crate) fn validate(text: &str) -> Result<(), String> {
    let (_, body) = split(text)?;
    let missing: Vec<&str> = HEADINGS
        .iter()
        .copied()
        .filter(|h| !has_heading(body, h))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("it has no `## {}`", missing.join("`, `## ")))
    }
}

/// Puts a line at the top of the `## In progress` section.
fn note_in_progress(body: &str, note: &str) -> String {
    let mut out = String::new();
    let mut done = false;
    for line in body.lines() {
        out.push_str(line);
        out.push('\n');
        if !done && line.trim_end() == "## In progress" {
            out.push_str("- ");
            out.push_str(note);
            out.push('\n');
            done = true;
        }
    }
    out
}

/// A valid draft with the runner's fields set and `note` (what happened
/// to the push) at the top of `## In progress`.
pub(crate) fn stamp(text: &str, s: &Stamp, note: &str) -> Result<String, String> {
    validate(text)?;
    let (mut table, body) = split(text)?;
    let int = |n: u32| Value::Integer(i64::from(n));
    table.insert("sandbox".into(), Value::String(s.sandbox.clone()));
    table.insert("attempt".into(), int(s.attempt));
    table.insert("iteration".into(), int(s.iteration));
    table.insert("time".into(), Value::String(s.time.clone()));
    table.insert("stop_reason".into(), Value::String(s.stop_reason.clone()));
    table.insert("branch".into(), Value::String(s.branch.clone()));
    match &s.head {
        Some(h) => table.insert("head".into(), Value::String(h.clone())),
        None => table.remove("head"),
    };
    put_stack(&mut table, &s.stack);
    let front = toml::to_string(&table).map_err(|e| e.to_string())?;
    Ok(format!(
        "+++\n{front}+++\n\n{}",
        note_in_progress(body, note)
    ))
}

/// What the runner knows when it writes the checkpoint itself.
#[derive(Debug, Clone, Default)]
pub(crate) struct Facts {
    /// Rounds run, turns, spend, from `state.json`.
    pub summary: String,
    /// `state.json`'s `detail`: why it stopped.
    pub detail: String,
    /// The exact next step for this reason.
    pub next: String,
    /// What happened to the push.
    pub push_note: String,
    /// `git log --oneline` of the commits on top of the base.
    pub commits: Vec<String>,
    /// `git status --short` before the WIP commit.
    pub dirty: Vec<String>,
    /// The last policy-hook decisions that weren't `allow`.
    pub hook: Vec<String>,
    /// The tail of `runner.log`.
    pub log_tail: Vec<String>,
    /// Why the agent didn't write it.
    pub why_runner: String,
}

fn bullets(lines: &[String], empty: &str) -> String {
    if lines.is_empty() {
        return format!("- {empty}\n");
    }
    lines.iter().fold(String::new(), |mut out, l| {
        out.push_str("- `");
        out.push_str(l);
        out.push_str("`\n");
        out
    })
}

/// The runner's checkpoint, in the same format.
pub(crate) fn fallback(s: &Stamp, f: &Facts) -> String {
    let mut table = Table::new();
    let int = |n: u32| Value::Integer(i64::from(n));
    table.insert("sandbox".into(), Value::String(s.sandbox.clone()));
    table.insert("attempt".into(), int(s.attempt));
    table.insert("iteration".into(), int(s.iteration));
    table.insert("time".into(), Value::String(s.time.clone()));
    table.insert("stop_reason".into(), Value::String(s.stop_reason.clone()));
    table.insert("branch".into(), Value::String(s.branch.clone()));
    if let Some(h) = &s.head {
        table.insert("head".into(), Value::String(h.clone()));
    }
    put_stack(&mut table, &s.stack);
    table.insert("written_by".into(), Value::String("runner".into()));
    let front = toml::to_string(&table).unwrap_or_default();
    let mut hook = bullets(&f.hook, "No refused or stopped commands.");
    if !f.log_tail.is_empty() {
        hook.push_str("\nThe runner's last lines:\n\n```text\n");
        hook.push_str(&f.log_tail.join("\n"));
        hook.push_str("\n```\n");
    }
    format!(
        "+++\n{front}+++\n\n\
         ## Done\n{done}{stack}\n\
         ## In progress\n- {push}\n- {summary}\n{dirty}\n\
         ## Blocked by\n- {reason}: {detail}\n\n\
         ## Next\n1. {next}\n\n\
         ## Learned\n- The runner wrote this checkpoint: {why}.\n{hook}",
        done = bullets(&f.commits, "No commits on top of the base branch."),
        stack = if s.stack.is_empty() {
            String::new()
        } else {
            format!("- {}\n", super::stack::summary(&s.stack))
        },
        push = f.push_note,
        summary = f.summary,
        dirty = if f.dirty.is_empty() {
            String::new()
        } else {
            format!(
                "- Uncommitted when it stopped (now in the WIP commit):\n{}",
                bullets(&f.dirty, "")
            )
        },
        reason = s.stop_reason,
        detail = f.detail,
        next = f.next,
        why = f.why_runner,
    )
}
