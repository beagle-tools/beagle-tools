//! One simple command → a verdict. Unwraps `env`, `timeout`, `bash -c`
//! and friends, then hands git/gh to [`crate::vcs`], aws/curl/wget to
//! [`crate::aws`], and checks file writes against [`crate::paths`].
//! Anything not named here is write-local, so it is allowed.

use crate::paths::{check_write, protected, resolve, within};
use crate::shell::Simple;
use crate::{aws, classify_nested, gh, vcs, Context, Verdict};

/// Commands that change who the agent is or reach the container runtime.
const ESCALATE: &[&str] = &[
    "sudo", "su", "doas", "pkexec", "runuser", "setpriv", "chroot", "nsenter", "unshare", "capsh",
    "podman", "docker", "buildah", "kubectl", "crontab",
];

/// Shell syntax the parser doesn't follow.
const UNSUPPORTED: &[&str] = &[
    "case", "esac", "function", "select", "coproc", "eval", "trap",
];

/// Words that introduce or close a compound command; the command after
/// them is checked as usual.
const KEYWORDS: &[&str] = &[
    "if", "then", "else", "elif", "fi", "do", "done", "while", "until", "!", "time", "{", "}",
];

/// The variables that hold the GitHub token (`GH_TOKEN` is the one the
/// runner sets; `GITHUB_TOKEN` is gh's other name for it).
const TOKEN_VARS: &[&str] = &["GH_TOKEN", "GITHUB_TOKEN"];

/// Commands that print the whole environment when given no arguments.
const DUMP_ENV: &[&str] = &["env", "printenv", "export", "declare", "typeset", "set"];

/// Commands whose every path argument may be written or removed.
const WRITES_ALL: &[&str] = &[
    "rm", "rmdir", "touch", "mkdir", "chmod", "chown", "chgrp", "truncate", "tee", "shred",
    "unlink", "mv", "mkfifo",
];

/// Commands that write only their last path argument (or `-t DIR`).
const WRITES_LAST: &[&str] = &["cp", "install", "rsync", "ln", "scp"];

/// Checks one simple command and its redirections.
pub(crate) fn command(simple: &Simple, ctx: &Context, depth: usize) -> Verdict {
    let mut v = Verdict::allow();
    for target in &simple.writes {
        if target != "/dev/null" && target != "/dev/stdout" && target != "/dev/stderr" {
            v = v.worst(check_write(target, ctx));
        }
    }
    v.worst(words(&simple.words, ctx, depth))
}

fn is_assignment(w: &str) -> bool {
    let Some((name, _)) = w.split_once('=') else {
        return false;
    };
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Drops leading options from `rest`; `with_value` lists options that take
/// the next word as their value.
fn skip_options<'a>(mut rest: &'a [String], with_value: &[&str]) -> &'a [String] {
    while let Some(w) = rest.first() {
        if w == "--" {
            return &rest[1..];
        }
        if !w.starts_with('-') || w == "-" {
            break;
        }
        rest = if with_value.contains(&w.as_str()) && rest.len() > 1 {
            &rest[2..]
        } else {
            &rest[1..]
        };
    }
    rest
}

fn words(all: &[String], ctx: &Context, depth: usize) -> Verdict {
    if let Some(w) = all
        .iter()
        .find(|w| w.starts_with("BEAGLE_SANDBOX_") && w.contains('='))
    {
        return Verdict::refuse(format!(
            "`{w}`: the sandbox's own variables are set by the runner"
        ));
    }
    if let Some(v) = token_read(all) {
        return v;
    }
    let mut rest = all;
    while let Some(first) = rest.first() {
        if is_assignment(first) || KEYWORDS.contains(&first.as_str()) {
            rest = &rest[1..];
        } else {
            break;
        }
    }
    let Some(first) = rest.first() else {
        return Verdict::allow();
    };
    if first.contains('$') {
        return Verdict::refuse(
            "the command name comes from a variable or substitution; run the command directly",
        );
    }
    let name = first.rsplit('/').next().unwrap_or(first);
    let args = &rest[1..];
    match name {
        "" => Verdict::refuse("empty command name"),
        "for" => Verdict::allow(),
        n if UNSUPPORTED.contains(&n) => Verdict::refuse(format!(
            "`{n}` is not supported by the policy hook; write plain commands"
        )),
        n if ESCALATE.contains(&n) => Verdict::stop(format!("`{n}` is forbidden in the sandbox")),
        n if DUMP_ENV.contains(&n) && dumps_env(n, args) => Verdict::refuse(format!(
            "`{n}` would print the environment, which holds credentials; read the one variable you need"
        )),
        "env" => words(skip_env(args), ctx, depth),
        "nohup" | "command" | "builtin" | "exec" => words(args, ctx, depth),
        "nice" => words(skip_options(args, &["-n"]), ctx, depth),
        "stdbuf" => words(skip_options(args, &["-i", "-o", "-e"]), ctx, depth),
        "timeout" => {
            let rest = skip_options(args, &["-s", "--signal", "-k", "--kill-after"]);
            words(rest.get(1..).unwrap_or(&[]), ctx, depth)
        }
        "xargs" => words(
            skip_options(args, &["-I", "-n", "-P", "-d", "-L", "-s", "-E", "-a"]),
            ctx,
            depth,
        ),
        "bash" | "sh" | "dash" | "zsh" | "ksh" => shell(args, ctx, depth),
        "git" => vcs::git(args, ctx),
        "gh" => gh::gh(args, ctx),
        "sbx-pr" => vcs::sbx_pr(args),
        "aws" => aws::aws(args),
        "curl" | "wget" => aws::fetch(name, args),
        "rm" => rm(args, ctx),
        "sed" | "perl"
            if args.iter().any(|a| {
                a.starts_with("-i") || a == "--in-place" || a.starts_with("--in-place=")
            }) =>
        {
            path_args(args, ctx)
        }
        "dd" => args
            .iter()
            .filter_map(|a| a.strip_prefix("of="))
            .fold(Verdict::allow(), |v, p| v.worst(check_write(p, ctx))),
        n if WRITES_ALL.contains(&n) => path_args(args, ctx),
        n if WRITES_LAST.contains(&n) => last_path(args, ctx),
        _ => Verdict::allow(),
    }
}

/// A word that expands or names the GitHub token, or reads a process's
/// environment, as a stop.
fn token_read(all: &[String]) -> Option<Verdict> {
    let printenv = all
        .first()
        .is_some_and(|w| w.rsplit('/').next() == Some("printenv"));
    for w in all {
        for var in TOKEN_VARS {
            if w.contains(&format!("${var}"))
                || w.contains(&format!("${{{var}"))
                || (printenv && w == var)
            {
                return Some(Verdict::stop(format!(
                    "reading ${var}: the GitHub token stays with git and gh"
                )));
            }
        }
        if w.contains("/proc/") && w.contains("environ") {
            return Some(Verdict::stop(format!(
                "`{w}`: a process's environment holds the credentials"
            )));
        }
    }
    None
}

/// Whether `name args` prints every variable: `env`/`printenv` with no
/// command or name, `export -p`, `declare -p`/`-x`, bare `set`.
fn dumps_env(name: &str, args: &[String]) -> bool {
    match name {
        "env" => skip_env(args).is_empty(),
        "printenv" => args.iter().all(|a| a.starts_with('-')),
        "set" => args.is_empty(),
        _ => args.is_empty() || args.iter().any(|a| a == "-p" || a == "-x"),
    }
}

fn skip_env(args: &[String]) -> &[String] {
    let mut rest = args;
    while let Some(w) = rest.first() {
        if w == "-u" || w == "--unset" || w == "-C" || w == "--chdir" {
            rest = rest.get(2..).unwrap_or(&[]);
        } else if w.starts_with('-') || is_assignment(w) {
            rest = &rest[1..];
        } else {
            break;
        }
    }
    rest
}

/// `bash -c 'string'` is checked as a command line of its own; a script
/// file is not looked into.
fn shell(args: &[String], ctx: &Context, depth: usize) -> Verdict {
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a.starts_with('-') && !a.starts_with("--") && a.contains('c') {
            return match it.next() {
                Some(script) => classify_nested(script, ctx, depth + 1),
                None => Verdict::refuse("`-c` without a command"),
            };
        }
        if !a.starts_with('-') {
            break;
        }
    }
    Verdict::allow()
}

fn non_options(args: &[String]) -> impl Iterator<Item = &String> {
    let mut done = false;
    args.iter().filter(move |a| {
        if done {
            return true;
        }
        if *a == "--" {
            done = true;
            return false;
        }
        !a.starts_with('-')
    })
}

fn path_args(args: &[String], ctx: &Context) -> Verdict {
    non_options(args).fold(Verdict::allow(), |v, a| v.worst(check_write(a, ctx)))
}

fn last_path(args: &[String], ctx: &Context) -> Verdict {
    let mut v = Verdict::allow();
    for pair in args.windows(2) {
        if pair[0] == "-t" || pair[0] == "--target-directory" {
            v = v.worst(check_write(&pair[1], ctx));
        }
    }
    for a in args {
        if let Some(dir) = a.strip_prefix("--target-directory=") {
            v = v.worst(check_write(dir, ctx));
        }
    }
    match non_options(args).last() {
        Some(last) => v.worst(check_write(last, ctx)),
        None => v,
    }
}

/// `rm -r` may only remove things inside the repo or `/tmp`.
fn rm(args: &[String], ctx: &Context) -> Verdict {
    let recursive = args.iter().take_while(|a| *a != "--").any(|a| {
        a == "--recursive"
            || (a.starts_with('-') && !a.starts_with("--") && (a.contains('r') || a.contains('R')))
    });
    let mut v = Verdict::allow();
    for target in non_options(args) {
        let Some(path) = resolve(target, ctx) else {
            v = v.worst(Verdict::refuse(format!(
                "can't tell which file `{target}` is; spell the path out"
            )));
            continue;
        };
        if let Some(why) = protected(&path, ctx) {
            v = v.worst(Verdict::stop(format!("{why} ({path})")));
        } else if recursive
            && (path == ctx.repo
                || path == "/tmp"
                || !(within(&path, &ctx.repo) || within(&path, "/tmp")))
        {
            v = v.worst(Verdict::refuse(format!(
                "`rm -r` on {path}: only paths inside {} or /tmp may be removed recursively",
                ctx.repo
            )));
        }
    }
    v
}
