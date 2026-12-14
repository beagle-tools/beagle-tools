//! `beagle-policy-hook`: Claude Code's `PreToolUse` hook in the sandbox
//! image, registered in the root-owned `/etc/claude-code/managed-settings.json`.
//!
//! Reads the hook input on stdin and exits:
//! * 0: allowed;
//! * 2 with the reason on stderr: refused (Claude Code shows the reason to
//!   the model). A forbidden command also writes `stop.json`
//!   (`{"reason":"critical_command",…}`) to the run's `out/` folder.
//!
//! Every decision is appended to `out/hook.jsonl`. Input it can't read is
//! refused: the hook fails closed.
//!
//! Environment (set by the runner on `podman run`): `BEAGLE_SANDBOX_OUT`
//! (default `/sandbox/out`), `BEAGLE_SANDBOX_ID`, `BEAGLE_SANDBOX_REPO`
//! (default `/work`), `BEAGLE_SANDBOX_PLAN` (default `/sandbox/plan.md`,
//! read for the repo `gh` may write to
//! and the stack branches it names), `HOME`.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

use beagle_sandbox_policy::json::{self, quote, Value};
use beagle_sandbox_policy::{classify_tool, Context, Outcome, Verdict};

fn main() -> ExitCode {
    let mut input = String::new();
    if let Err(e) = std::io::stdin().read_to_string(&mut input) {
        eprintln!("beagle sandbox policy: can't read the hook input ({e}); refused");
        return ExitCode::from(2);
    }
    let parsed = json::parse(&input);
    let mut ctx = context(parsed.as_ref().ok());
    let (tool, subject, verdict) = match &parsed {
        Err(e) => (
            String::new(),
            String::new(),
            Verdict::refuse(format!("the hook input is not valid JSON ({e})")),
        ),
        Ok(v) => {
            let tool = v
                .get("tool_name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let empty = Value::Null;
            let tool_input = v.get("tool_input").unwrap_or(&empty);
            let subject = ["command", "file_path", "notebook_path"]
                .iter()
                .find_map(|k| tool_input.get(k).and_then(Value::as_str))
                .unwrap_or_default()
                .to_owned();
            if tool == "Bash" && subject.contains("push") {
                ctx.branch = current_branch(&ctx.cwd);
            }
            let verdict = classify_tool(&tool, tool_input, &ctx);
            (tool, subject, verdict)
        }
    };
    let out = Path::new(&ctx.out);
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    log(out, time, &tool, &subject, &verdict);
    match verdict.outcome {
        Outcome::Allow => ExitCode::SUCCESS,
        Outcome::Refuse => {
            eprintln!(
                "beagle sandbox policy: refused: {}. Rewrite it as plain commands within the sandbox's rules and carry on.",
                verdict.reason
            );
            ExitCode::from(2)
        }
        Outcome::Stop => {
            let wrote = write_stop(out, time, &tool, &subject, &verdict.reason);
            let note = if wrote {
                format!("{} records the stop", out.join("stop.json").display())
            } else {
                format!(
                    "write {} with reason critical_command yourself",
                    out.join("stop.json").display()
                )
            };
            eprintln!(
                "beagle sandbox policy: refused, and this run must stop (critical_command): {}. Do not retry or work \
                 around it; {note}. Write your checkpoint now and end your turn.",
                verdict.reason
            );
            ExitCode::from(2)
        }
    }
}

fn context(input: Option<&Value>) -> Context {
    let mut ctx = Context::default();
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    if let Some(home) = var("HOME") {
        ctx.home = home;
    }
    if let Some(out) = var("BEAGLE_SANDBOX_OUT") {
        ctx.out = out;
    }
    if let Some(repo) = var("BEAGLE_SANDBOX_REPO") {
        ctx.repo.clone_from(&repo);
        ctx.cwd = repo;
    }
    ctx.sandbox_id = var("BEAGLE_SANDBOX_ID");
    let plan = var("BEAGLE_SANDBOX_PLAN").unwrap_or_else(|| "/sandbox/plan.md".to_owned());
    let text = std::fs::read_to_string(plan).ok();
    ctx.gh_repo = text
        .as_deref()
        .and_then(beagle_sandbox_policy::stack::plan_repo);
    if let Some(plan) = text
        .as_deref()
        .and_then(|t| beagle_sandbox_policy::stack::Plan::parse(t).ok())
    {
        ctx.plan_branches = plan.named_branches();
        ctx.base = Some(plan.base);
    }
    if let Some(cwd) = input
        .and_then(|v| v.get("cwd"))
        .and_then(Value::as_str)
        .filter(|c| c.starts_with('/'))
    {
        cwd.clone_into(&mut ctx.cwd);
    }
    ctx
}

/// The branch checked out in `cwd`, if any.
fn current_branch(cwd: &str) -> Option<String> {
    let out = Command::new("git")
        .args(["-C", cwd, "symbolic-ref", "--short", "-q", "HEAD"])
        .output()
        .ok()?;
    let branch = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (out.status.success() && !branch.is_empty()).then_some(branch)
}

fn log(out: &Path, time: u64, tool: &str, subject: &str, verdict: &Verdict) {
    let line = format!(
        "{{\"time\":{time},\"tool\":{},\"decision\":{},\"reason\":{},\"input\":{}}}\n",
        quote(tool),
        quote(verdict.outcome.as_str()),
        quote(&verdict.reason),
        quote(subject)
    );
    if let Ok(mut f) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(out.join("hook.jsonl"))
    {
        let _ = f.write_all(line.as_bytes());
    }
}

/// Writes `stop.json` unless the run already has one (the first stop is
/// the one that counts). `false` when it can't be written.
fn write_stop(out: &Path, time: u64, tool: &str, subject: &str, reason: &str) -> bool {
    let path = out.join("stop.json");
    if path.exists() {
        return true;
    }
    let body = format!(
        "{{\"reason\":\"critical_command\",\"summary\":{},\"tool\":{},\"command\":{},\"time\":{time}}}\n",
        quote(&format!("policy hook refused a forbidden command: {reason}")),
        quote(tool),
        quote(subject)
    );
    fs::write(path, body).is_ok()
}
