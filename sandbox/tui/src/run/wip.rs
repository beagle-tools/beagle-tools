//! The work in `/work` at a stop: what git says, the WIP commit and the
//! push (`sandbox/docs/design.md`, "Stacked draft PRs").
//!
//! ```text
//! branch sandbox/<id>/NN-…  ─▶ push HEAD there        (the current stack PR)
//! anything else (the base)  ─▶ push HEAD to sandbox/<id>/wip
//! no GitHub token, or blocked_auth on GitHub ─▶ skip; out/wip.bundle keeps it
//! origin/<branch> is already HEAD            ─▶ nothing to push or bundle
//! ```
//!
//! The push is `git push origin HEAD:refs/heads/<branch>`: no force, one
//! branch under `sandbox/<id>/`, which the policy hook allows.

use super::creds::env_args;
use super::engine::{exec_args, OUT, PODMAN};
use super::folder::Layout;
use crate::image::{Exec, Runtime};
use crate::net::Names;

/// The token git's credential helper reads (`github::env`).
pub(crate) const TOKEN_VAR: &str = "GH_TOKEN";

/// Who commits when the GitHub App's identity isn't in the env (its
/// `GIT_AUTHOR_*`/`GIT_COMMITTER_*` win over these).
const FALLBACK_NAME: &str = "user.name=beagle-sandbox";
const FALLBACK_EMAIL: &str = "user.email=sandbox@localhost";

/// Runs `git …` in `/work` in the agent container. `keep_going` is asked
/// about once a second; `false` kills it. Returns the exit and stdout.
pub(crate) fn git(
    rt: &mut dyn Runtime,
    names: &Names,
    layout: &Layout,
    env: &[(String, String)],
    args: &[&str],
    keep_going: &mut dyn FnMut() -> bool,
) -> Result<(Option<i32>, String), String> {
    let mut cmd = vec!["git"];
    cmd.extend_from_slice(args);
    let exec = Exec {
        args: exec_args(names, &env_args(env), &cmd),
        env: env.to_vec(),
        stdin: String::new(),
        stderr: Some(layout.exec_stderr()),
    };
    let mut out = String::new();
    let code = rt
        .stream(PODMAN, &exec, &mut |line| {
            if let Some(line) = line {
                out.push_str(line);
                out.push('\n');
            }
            keep_going()
        })
        .map_err(|e| format!("run podman: {e}"))?;
    Ok((code, out))
}

/// What git says about `/work`.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct GitState {
    /// The checked-out branch, `None` when detached or unreadable.
    pub branch: Option<String>,
    /// `HEAD`, short.
    pub head: Option<String>,
    /// `git status --short`.
    pub dirty: Vec<String>,
    /// Commits on top of `origin/<base>`, `--oneline`.
    pub commits: Vec<String>,
}

fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Reads `/work`'s state. `Err` when git can't be asked (the container is
/// gone, or the clone never happened).
pub(crate) fn read(
    rt: &mut dyn Runtime,
    names: &Names,
    layout: &Layout,
    base: &str,
) -> Result<GitState, String> {
    let mut go = || true;
    let mut ask = |rt: &mut dyn Runtime, args: &[&str]| -> Result<String, String> {
        match git(rt, names, layout, &[], args, &mut go)? {
            (Some(0), out) => Ok(out),
            (code, _) => Err(format!(
                "`git {}` {}",
                args.join(" "),
                code.map_or_else(|| "was killed".to_owned(), |c| format!("exited {c}"))
            )),
        }
    };
    let branch = ask(rt, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    let branch = Some(branch.trim().to_owned()).filter(|b| !b.is_empty() && b != "HEAD");
    let head = ask(rt, &["rev-parse", "--short", "HEAD"])
        .ok()
        .map(|h| h.trim().to_owned())
        .filter(|h| !h.is_empty());
    let dirty = lines(&ask(rt, &["status", "--short"]).unwrap_or_default());
    let range = format!("origin/{base}..HEAD");
    let commits = lines(&ask(rt, &["log", "--oneline", "-20", &range]).unwrap_or_default());
    Ok(GitState {
        branch,
        head,
        dirty,
        commits,
    })
}

/// Where the WIP goes: the current stack branch (`sandbox/<id>/NN-…`,
/// or one of `named`, the branches the plan names), else
/// `sandbox/<id>/wip`. Never the base branch.
pub(crate) fn branch_for(id: &str, current: Option<&str>, base: &str, named: &[String]) -> String {
    let prefix = format!("sandbox/{id}/");
    match current {
        Some(b) if b != base && b.len() > prefix.len() && b.starts_with(&prefix) => b.to_owned(),
        Some(b) if beagle_sandbox_policy::branches::plan_allows(b, named, Some(base)) => {
            b.to_owned()
        }
        _ => format!("{prefix}wip"),
    }
}

/// The push command's arguments (after `git`), checked against the policy
/// hook in the tests.
pub(crate) fn push_args(branch: &str) -> Vec<String> {
    ["push", "--no-verify", "origin"]
        .iter()
        .map(|s| (*s).to_owned())
        .chain([format!("HEAD:refs/heads/{branch}")])
        .collect()
}

/// Whether `origin/<branch>`, as last fetched or pushed, is `HEAD`: then
/// origin already has everything, and there is nothing to push or bundle.
pub(crate) fn on_origin(
    rt: &mut dyn Runtime,
    names: &Names,
    layout: &Layout,
    branch: &str,
) -> bool {
    let tracking = format!("refs/remotes/origin/{branch}");
    let mut go = || true;
    match git(
        rt,
        names,
        layout,
        &[],
        &["rev-parse", "HEAD", &tracking],
        &mut go,
    ) {
        Ok((Some(0), out)) => match lines(&out).as_slice() {
            [head, theirs] => head == theirs,
            _ => false,
        },
        _ => false,
    }
}

/// Commits everything uncommitted as one WIP commit. `Ok(false)` when
/// there was nothing to commit.
pub(crate) fn commit(
    rt: &mut dyn Runtime,
    names: &Names,
    layout: &Layout,
    env: &[(String, String)],
    message: &str,
) -> Result<bool, String> {
    let mut go = || true;
    let (code, status) = git(rt, names, layout, &[], &["status", "--porcelain"], &mut go)?;
    if code != Some(0) {
        return Err("`git status` failed (see logs/exec-stderr.log)".to_owned());
    }
    if status.trim().is_empty() {
        return Ok(false);
    }
    let (code, _) = git(rt, names, layout, &[], &["add", "--all"], &mut go)?;
    if code != Some(0) {
        return Err("`git add --all` failed (see logs/exec-stderr.log)".to_owned());
    }
    let args = [
        "-c",
        FALLBACK_NAME,
        "-c",
        FALLBACK_EMAIL,
        "commit",
        "--no-verify",
        "--quiet",
        "-m",
        message,
    ];
    match git(rt, names, layout, env, &args, &mut go)? {
        (Some(0), _) => Ok(true),
        (code, _) => Err(format!(
            "the WIP commit failed ({}; see logs/exec-stderr.log)",
            code.map_or_else(|| "killed".to_owned(), |c| format!("exit {c}"))
        )),
    }
}

/// Saves the commits on top of the base to `out/wip.bundle` (in the run
/// folder after teardown), for when they can't be pushed.
pub(crate) fn bundle(
    rt: &mut dyn Runtime,
    names: &Names,
    layout: &Layout,
    base: &str,
) -> Option<String> {
    let file = format!("{OUT}/wip.bundle");
    let range = format!("origin/{base}..HEAD");
    let mut go = || true;
    match git(
        rt,
        names,
        layout,
        &[],
        &["bundle", "create", "--quiet", &file, &range],
        &mut go,
    ) {
        Ok((Some(0), _)) => Some("out/wip.bundle".to_owned()),
        _ => None,
    }
}
