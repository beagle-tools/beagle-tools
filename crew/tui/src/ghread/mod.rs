//! `beagle crew gh <pr view|pr checks|…> [--repo OWNER/REPO] [args…]`:
//! gh's read commands, run as the repo's GitHub login. The rule files are
//! the one map from an org to a login; a session's own `gh` runs as one
//! login (a lead's, or whatever is active for the manager), so reading a
//! repo of another org through it fails. Crew picks the login per repo.
//!
//! This file is the allowlist and the command line, pure: the words after
//! `gh` in, an allowed [`Read`] or a refusal out. `run.rs` runs it.
//!
//! ```text
//! words ─▶ --repo R (crew's own flag, taken out)
//!       ─▶ <group> <verb> in READS?           no ─▶ refused, with what is allowed
//!       ─▶ each arg: -R, --web/-w, --hostname, --watch, -abc clusters,
//!          URLs (another repo's PR)            ─▶ refused
//!       ─▶ Read { sub, args } ─▶ argv: gh <sub> <args…> --repo R
//!                                (repo view: gh repo view R <args…>)
//! ```

mod run;

use std::io::Write;
use std::process::ExitCode;

use crate::cli::Command;

/// The read commands crew runs, as `<group> <verb>`.
pub const READS: [&str; 10] = [
    "pr view",
    "pr checks",
    "pr diff",
    "pr list",
    "pr status",
    "run view",
    "run list",
    "issue view",
    "issue list",
    "repo view",
];

/// `beagle crew gh --help`.
pub(crate) const HELP: &str = "\
beagle crew gh <command> [--repo OWNER/REPO] [gh arguments…]

Run by a lead or the manager to read a repo through gh as that repo's
GitHub login (its rule file's gh_user; plain gh when none names one).
A lead may leave out --repo for its own repo; anyone else gives it.
Crew passes --repo to gh itself. Commands:

  pr view, pr checks, pr diff, pr list, pr status,
  run view, run list, issue view, issue list, repo view

Refused: every other command (merge, create, comment, review, rerun, …),
-R (give --repo to crew), --web/-w, --hostname, --watch, a URL in place
of a number, and short flags run together (write `-L 5`, not `-L5`).
`beagle crew gh api …` is the GitHub API (`gh api --help`).
";

/// `beagle crew gh <command> …`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    /// `--repo`: the repo to read.
    pub repo: Option<String>,
    /// The words after `gh`, without crew's `--repo`.
    pub words: Vec<String>,
    /// `--help`.
    pub help: bool,
}

/// An allowed read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    /// One of [`READS`].
    pub sub: &'static str,
    /// gh's arguments after the command.
    pub args: Vec<String>,
}

/// The words after `gh` (not `api`): crew's `--repo` (anywhere, once)
/// taken out; the rest is checked when it runs, so refusals are audited.
pub(crate) fn parse(words: &[String]) -> Result<Command, String> {
    if words.is_empty() {
        return Err(
            "gh: give a read (e.g. `gh pr view 12 --repo acme/widgets`) or `gh api …`".to_owned(),
        );
    }
    if let [one] = words {
        if one == "--help" || one == "-h" {
            return Ok(Command::GhRead(Args {
                repo: None,
                words: Vec::new(),
                help: true,
            }));
        }
    }
    let mut repo = None;
    let mut rest = Vec::new();
    let mut it = words.iter();
    while let Some(w) = it.next() {
        let value = if w == "--repo" {
            it.next().ok_or("--repo: needs OWNER/REPO")?.clone()
        } else if let Some(v) = w.strip_prefix("--repo=") {
            v.to_owned()
        } else {
            rest.push(w.clone());
            continue;
        };
        if repo.replace(value).is_some() {
            return Err("--repo: given twice".to_owned());
        }
    }
    Ok(Command::GhRead(Args {
        repo,
        words: rest,
        help: false,
    }))
}

/// Whether `words` (after `gh`, without `--repo`) are a read crew runs.
pub fn check(words: &[String]) -> Result<Read, String> {
    let sub = match words {
        [group, verb, ..] => READS
            .iter()
            .copied()
            .find(|r| r.split_once(' ') == Some((group.as_str(), verb.as_str()))),
        _ => None,
    };
    let Some(sub) = sub else {
        return Err(format!(
            "crew runs only these gh commands: {}",
            READS.join(", ")
        ));
    };
    let args = &words[2..];
    for a in args {
        check_arg(a)?;
    }
    if sub == "repo view" {
        no_repository(args)?;
    }
    Ok(Read {
        sub,
        args: args.to_vec(),
    })
}

/// One argument; the reasons never quote it (they are audited).
fn check_arg(a: &str) -> Result<(), String> {
    if a.contains("://") || a.starts_with("github.com/") || a.starts_with("www.github.com/") {
        return Err("give a number and --repo, not a URL".to_owned());
    }
    if let Some(long) = a.strip_prefix("--") {
        let name = long.split_once('=').map_or(long, |(n, _)| n);
        return match name {
            "web" => Err("--web opens a browser; crew only reads".to_owned()),
            "hostname" => Err("--hostname is not allowed: crew reads github.com".to_owned()),
            "watch" => Err("--watch waits for the checks; run `pr checks` again later".to_owned()),
            _ => Ok(()),
        };
    }
    let Some(short) = a.strip_prefix('-') else {
        return Ok(());
    };
    match short {
        "" => Ok(()),
        "w" => Err("-w (--web) opens a browser; crew only reads".to_owned()),
        s if s.starts_with('R') => Err("-R is crew's: give `--repo OWNER/REPO` to crew".to_owned()),
        s if s.chars().count() > 1 => Err(
            "give short flags one at a time, each value as its own argument (`-L 5`, not `-L5`)"
                .to_owned(),
        ),
        _ => Ok(()),
    }
}

/// `repo view` takes the repo as its one positional argument, and crew
/// gives it: refuses any other (`-b`, `--json`, `-q` and `-t` take values).
fn no_repository(args: &[String]) -> Result<(), String> {
    const VALUED: [&str; 7] = ["-b", "--branch", "--json", "-q", "--jq", "-t", "--template"];
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if VALUED.contains(&a.as_str()) {
            it.next();
        } else if !a.starts_with('-') {
            return Err("repo view: crew names the repo; give it with --repo".to_owned());
        }
    }
    Ok(())
}

/// `owner/repo`, lower-cased, when `repo` is one.
pub fn repo_name(repo: &str) -> Option<String> {
    let (owner, name) = repo.split_once('/')?;
    let ok = |s: &str| {
        !s.is_empty()
            && !s.starts_with(['-', '.'])
            && s.len() <= 100
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    (ok(owner) && ok(name)).then(|| repo.to_ascii_lowercase())
}

/// gh's command line for `read` on `repo`, with crew's `--repo` (for
/// `repo view`, the repo as its argument).
pub fn argv(gh: &str, read: &Read, repo: &str) -> Vec<String> {
    let mut out = vec![gh.to_owned()];
    out.extend(read.sub.split(' ').map(str::to_owned));
    if read.sub == "repo view" {
        out.push(repo.to_owned());
        out.extend(read.args.iter().cloned());
    } else {
        out.extend(read.args.iter().cloned());
        out.extend(["--repo".to_owned(), repo.to_owned()]);
    }
    out
}

/// Runs it as whoever runs this command ([`crate::lead::Crew::gh_read`]);
/// the exit code is gh's.
pub(crate) fn run_cli(a: &Args, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    if a.help {
        let _ = out.write_all(HELP.as_bytes());
        return ExitCode::SUCCESS;
    }
    let mut code = None;
    let done = crate::lifecycle(None, out, err, |crew| {
        code = Some(crew.gh_read(a.repo.as_deref(), &a.words)?);
        Ok(Vec::new())
    });
    crate::ghapi::cli::exit_code(code, done)
}
