//! The GitHub CLI for a repo rule's identity (`crew/docs/design.md`, "Repo
//! identity"): which logins gh holds, and a login's user id. Every call
//! clears `GH_TOKEN`, `GITHUB_TOKEN` and `GH_HOST`, so a token in crew's own
//! environment never stands in for the login asked about. A token crew
//! reads stays in this process's memory: it goes to `gh api` in its
//! environment, never in an argument, a file or an error.

use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::Duration;

use beagle_utils::gh::{parse_status_json, parse_status_text, Account};

/// A bound on one `gh` call.
const CALL: Duration = Duration::from_secs(30);

/// The variables cleared for every call.
const CLEARED: [&str; 3] = ["GH_TOKEN", "GITHUB_TOKEN", "GH_HOST"];

/// `gh` on the augmented `PATH`.
pub fn path() -> Option<PathBuf> {
    beagle_utils::process::which("gh")
}

fn gh(args: &[&str]) -> Command {
    let mut cmd = beagle_utils::process::command(beagle_utils::gh::program());
    for v in CLEARED {
        cmd.env_remove(v);
    }
    cmd.args(args);
    cmd
}

/// Runs `cmd`; the error names `what`, never the command's environment.
fn output(mut cmd: Command, what: &str) -> Result<Output, String> {
    beagle_utils::process::output_with_timeout(&mut cmd, CALL).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!("can't run `gh` ({e}): is the GitHub CLI installed? (brew install gh)")
        } else {
            format!("`gh {what}`: {e}")
        }
    })
}

fn failed(out: &Output, what: &str) -> String {
    let err = String::from_utf8_lossy(&out.stderr);
    let first = err.lines().map(str::trim).find(|l| !l.is_empty());
    format!("`gh {what}`: {}", first.unwrap_or("failed"))
}

/// The github.com logins in `gh auth status` (JSON, else the text of an
/// older gh); read whatever the exit status, which is non-zero when any
/// account has a problem.
pub fn logins() -> Result<Vec<String>, String> {
    let out = output(gh(&["auth", "status", "--json", "hosts"]), "auth status")?;
    if let Some(accounts) = parse_status_json(&String::from_utf8_lossy(&out.stdout)) {
        return Ok(accounts.into_iter().map(|a| a.login).collect());
    }
    let out = output(gh(&["auth", "status"]), "auth status")?;
    Ok(logins_in(&format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )))
}

/// The logins in `gh auth status` text or JSON output.
pub fn logins_in(text: &str) -> Vec<String> {
    parse_status_json(text)
        .unwrap_or_else(|| parse_status_text(text))
        .into_iter()
        .map(|a: Account| a.login)
        .collect()
}

/// `login`'s user id, asked as `login`.
pub fn user_id(login: &str) -> Result<u64, String> {
    let out = output(
        gh(&["auth", "token", "--hostname", "github.com", "--user", login]),
        "auth token",
    )?;
    if !out.status.success() {
        return Err(failed(&out, &format!("auth token --user {login}")));
    }
    let token = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if token.is_empty() {
        return Err(format!("`gh auth token --user {login}` printed no token"));
    }
    let what = format!("api users/{login}");
    let mut cmd = gh(&["api", &format!("users/{login}"), "--jq", ".id"]);
    cmd.env("GH_TOKEN", token);
    let out = output(cmd, &what)?;
    if !out.status.success() {
        return Err(failed(&out, &what));
    }
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .map_err(|_| format!("`gh {what}` gave no user id"))
}

/// [`crate::ports::Host::run_gh`]: `argv` with the cleared variables;
/// `capture` (bounded like every other call) keeps the output, else gh
/// shares crew's stdout and stderr and runs as long as it needs.
pub fn run(argv: &[String], capture: bool) -> Result<crate::ports::GhRun, String> {
    let (program, rest) = argv.split_first().ok_or("nothing to run")?;
    let mut cmd = beagle_utils::process::command(program);
    for v in CLEARED {
        cmd.env_remove(v);
    }
    cmd.args(rest);
    if capture {
        let out = output(cmd, "api")?;
        return Ok(crate::ports::GhRun {
            code: out.status.code().unwrap_or(1),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        });
    }
    let status = cmd.status().map_err(|e| {
        format!("can't run `gh` ({e}): is the GitHub CLI installed? (brew install gh)")
    })?;
    Ok(crate::ports::GhRun {
        code: status.code().unwrap_or(1),
        ..crate::ports::GhRun::default()
    })
}
