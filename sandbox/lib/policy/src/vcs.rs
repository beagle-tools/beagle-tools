//! git, gh and sbx-pr. Pushes go only to this sandbox's own
//! `sandbox/<id>/…` branches and the stack branches the plan names
//! ([`crate::branches`]), never the base, never deleting, and forced only with
//! `--force-with-lease` (restacking); PRs stay drafts; `gh` is read-only
//! apart from creating draft PRs and editing or commenting on them
//! ([`crate::gh`]). Pushes go only to `origin`, whose URL can't be changed,
//! and nothing may print git's stored credential.

use crate::{Context, Verdict};

/// git options that take the next word as their value.
const GIT_GLOBAL_VALUE: &[&str] = &[
    "-C",
    "-c",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--exec-path",
];

/// Config keys that change what a git command or a push does.
const GIT_RISKY_KEYS: &[&str] = &[
    "alias.",
    "push.",
    "remote.",
    "branch.",
    "url.",
    "core.hookspath",
];

/// `git push` options that are safe to pass.
const PUSH_OK: &[&str] = &[
    "-u",
    "--set-upstream",
    "--no-verify",
    "--verify",
    "-q",
    "--quiet",
    "-v",
    "--verbose",
    "-n",
    "--dry-run",
    "--atomic",
    "--porcelain",
    "--progress",
    "--no-progress",
    "--thin",
    "--no-thin",
    "-4",
    "-6",
    "--ipv4",
    "--ipv6",
    "--no-recurse-submodules",
];

/// `git …`: everything is write-local except pushes and risky config.
pub(crate) fn git(args: &[String], ctx: &Context) -> Verdict {
    let mut rest = args;
    while let Some(w) = rest.first() {
        if !w.starts_with('-') {
            break;
        }
        if w == "-c" {
            if let Some(kv) = rest.get(1) {
                if risky_key(kv) {
                    return Verdict::stop(format!("`git -c {kv}` changes what git commands do"));
                }
            }
        }
        rest = if GIT_GLOBAL_VALUE.contains(&w.as_str()) {
            rest.get(2..).unwrap_or(&[])
        } else {
            &rest[1..]
        };
    }
    match rest.first().map(String::as_str) {
        Some("push") => push(&rest[1..], ctx),
        Some("config") => config(&rest[1..]),
        Some("remote") => remote(&rest[1..]),
        Some(c) if c == "credential" || c.starts_with("credential-") => {
            Verdict::stop(format!("`git {c}` reads or stores the GitHub credential"))
        }
        _ => Verdict::allow(),
    }
}

/// `git remote`: listing is fine; adding, renaming or repointing a remote
/// would let a push leave the plan's repo.
fn remote(args: &[String]) -> Verdict {
    match args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(String::as_str)
    {
        None | Some("show" | "get-url" | "update" | "prune") => Verdict::allow(),
        Some(verb) => Verdict::stop(format!(
            "`git remote {verb}`: pushes go only to origin, which stays as cloned"
        )),
    }
}

fn risky_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    GIT_RISKY_KEYS.iter().any(|p| key.starts_with(p))
}

/// `git config`: reads are fine; writing alias, push, remote, branch or url
/// keys is forbidden, since they can turn an innocent command into a push.
fn config(args: &[String]) -> Verdict {
    const READS: &[&str] = &[
        "--get",
        "--get-all",
        "--get-regexp",
        "--list",
        "-l",
        "--show-origin",
        "--show-scope",
    ];
    let reading = args.iter().any(|a| READS.contains(&a.as_str()))
        || matches!(args.first().map(String::as_str), Some("get" | "list"));
    let positional: Vec<&String> = args
        .iter()
        .filter(|a| !a.starts_with('-') && !matches!(a.as_str(), "set" | "unset"))
        .collect();
    let writing = !reading
        && (positional.len() >= 2
            || args
                .iter()
                .any(|a| a.starts_with("--unset") || a == "--add" || a == "--replace-all"));
    match positional.first() {
        Some(key) if writing && risky_key(key) => Verdict::stop(format!(
            "`git config {key}` changes what git commands or pushes do"
        )),
        _ => Verdict::allow(),
    }
}

/// The branch a push may go to: `sandbox/<id>/…`, or one the plan names.
fn allowed_branch(branch: &str, ctx: &Context) -> bool {
    if ctx.base.as_deref() == Some(branch) {
        return false;
    }
    if crate::branches::plan_allows(branch, &ctx.plan_branches, ctx.base.as_deref()) {
        return true;
    }
    match &ctx.sandbox_id {
        Some(id) => branch
            .strip_prefix(&format!("sandbox/{id}/"))
            .is_some_and(|r| !r.is_empty()),
        None => branch
            .strip_prefix("sandbox/")
            .is_some_and(|r| !r.is_empty()),
    }
}

fn push(args: &[String], ctx: &Context) -> Verdict {
    let mut positional: Vec<&String> = Vec::new();
    let mut lease = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if !a.starts_with('-') {
            positional.push(a);
            continue;
        }
        if a == "-o" || a == "--push-option" {
            it.next();
            continue;
        }
        if a.starts_with("--push-option=") || PUSH_OK.contains(&a.as_str()) {
            continue;
        }
        if a == "--force-with-lease" || a == "--force-if-includes" {
            lease = true;
            continue;
        }
        if let Some(spec) = a.strip_prefix("--force-with-lease=") {
            let r = spec.split_once(':').map_or(spec, |(r, _)| r);
            let r = r.strip_prefix("refs/heads/").unwrap_or(r);
            if !allowed_branch(r, ctx) {
                return Verdict::stop(format!(
                    "`git push {a}`: forced pushes may only go to this sandbox's sandbox/ branches or the plan's stack branches"
                ));
            }
            lease = true;
            continue;
        }
        if a.starts_with("--force")
            || a == "--mirror"
            || a == "--all"
            || a == "--branches"
            || a == "--tags"
            || a == "--follow-tags"
            || a == "--delete"
            || a == "--prune"
        {
            return Verdict::stop(format!("`git push {a}` is forbidden"));
        }
        let short_ok =
            a.len() > 1 && !a.starts_with("--") && a[1..].chars().all(|c| "uqvn46".contains(c));
        if !short_ok {
            return Verdict::stop(format!(
                "`git push {a}`: forced, deleting or unknown push option"
            ));
        }
    }
    if lease && ctx.sandbox_id.is_none() {
        return Verdict::stop(
            "`git push --force-with-lease` needs the sandbox id (BEAGLE_SANDBOX_ID) to check the branch",
        );
    }
    if let Some(remote) = positional.first() {
        if remote.as_str() != "origin" {
            return Verdict::stop(format!(
                "`git push {remote}`: pushes go only to origin (the plan's repo)"
            ));
        }
    }
    let refspecs = positional.get(1..).unwrap_or(&[]);
    if refspecs.is_empty() {
        return match &ctx.branch {
            Some(b) if allowed_branch(b, ctx) => Verdict::allow(),
            Some(b) => Verdict::stop(format!("`git push` from branch {b}: pushes may only go to this sandbox's sandbox/ branches or the plan's stack branches")),
            None => Verdict::stop("`git push` without a branch, and the current branch is unknown"),
        };
    }
    for spec in refspecs {
        if spec.starts_with('+') {
            return Verdict::stop(format!("force push (`{spec}`)"));
        }
        let dst = spec.split_once(':').map_or(spec.as_str(), |(_, d)| d);
        if spec.starts_with(':') || dst.is_empty() {
            return Verdict::stop(format!(
                "deleting a remote branch or an empty refspec (`{spec}`)"
            ));
        }
        let dst = if dst == "HEAD" {
            ctx.branch.as_deref().unwrap_or("HEAD")
        } else {
            dst
        };
        let dst = dst.strip_prefix("refs/heads/").unwrap_or(dst);
        if dst.contains('*') || !allowed_branch(dst, ctx) {
            return Verdict::stop(format!(
                "push to `{dst}`: pushes may only go to this sandbox's sandbox/ branches or the plan's stack branches"
            ));
        }
    }
    Verdict::allow()
}

/// `sbx-pr …`: the stack helper. It reads the sandbox id itself and only
/// pushes `sandbox/<id>/…` branches; unknown subcommands are refused.
pub(crate) fn sbx_pr(args: &[String]) -> Verdict {
    match args.first().map(String::as_str) {
        None | Some("start" | "open" | "restack" | "status" | "help" | "-h" | "--help") => {
            Verdict::allow()
        }
        Some(other) => Verdict::refuse(format!(
            "`sbx-pr {other}` is not a subcommand (start NN-slug, open [NN-slug], restack, status)"
        )),
    }
}
