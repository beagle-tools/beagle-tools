//! `beagle crew gh api [--repo OWNER/REPO] <gh api arguments…>` on the
//! command line: its arguments, and the run on the real ports. Every other
//! `beagle crew gh …` is a read (`ghread/`).

use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;

use crate::cli::Command;

/// `beagle crew gh api --help`.
pub(crate) const HELP: &str = "\
beagle crew gh api [--repo OWNER/REPO] <gh api arguments…>

Run by a lead or the manager in place of `gh api`, which crew sessions may
not run: the same arguments, checked by crew and run as the repo's GitHub
login (its rule file's gh_user). A lead's repo is its folder's origin;
anyone else gives --repo, the repo of one of crew's leads. Allowed:

  GraphQL queries (any repo)
  one of resolveReviewThread, unresolveReviewThread or
      addPullRequestReviewThreadReply, on a review thread in the repo
  GET repos/OWNER/REPO/…
  POST repos/OWNER/REPO/pulls/<n>/comments            -f body -F in_reply_to
  POST repos/OWNER/REPO/pulls/<n>/comments/<id>/replies  -f body
  POST repos/OWNER/REPO/pulls/comments/<id>/reactions    -f content

Flags: -X, -f, -F (no @file), -q/--jq, -t, --paginate, --slurp, -i,
--silent. Everything else is refused and audited.
";

/// `beagle crew gh api …`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    /// `--repo`: the repo the call is for.
    pub repo: Option<String>,
    /// gh api's own arguments.
    pub args: Vec<String>,
    /// `--help`.
    pub help: bool,
}

/// `gh api [--repo R] <args…>`, else a read (`gh <sub> …`, [`crate::ghread`])
/// (the words after `gh`).
pub(crate) fn parse(rest: &[OsString]) -> Result<Command, String> {
    let words = rest
        .iter()
        .map(|a| a.to_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .ok_or("gh: arguments must be UTF-8")?;
    let Some(("api", mut args)) = words.split_first().map(|(v, a)| (v.as_str(), a)) else {
        return crate::ghread::parse(&words);
    };
    if let [one] = args {
        if one == "--help" || one == "-h" {
            return Ok(Command::GhApi(Args {
                repo: None,
                args: Vec::new(),
                help: true,
            }));
        }
    }
    let mut repo = None;
    if let Some(r) = args.first().and_then(|a| a.strip_prefix("--repo=")) {
        repo = Some(r.to_owned());
        args = &args[1..];
    } else if args.first().is_some_and(|a| a == "--repo") {
        repo = Some(args.get(1).ok_or("--repo: needs OWNER/REPO")?.clone());
        args = &args[2..];
    }
    if args.is_empty() {
        return Err("gh api: give gh api's arguments, e.g. `gh api repos/acme/widgets`".into());
    }
    Ok(Command::GhApi(Args {
        repo,
        args: args.to_vec(),
        help: false,
    }))
}

/// Runs it as whoever runs this command ([`crate::lead::Crew::gh_api`]);
/// the exit code is gh's.
pub(crate) fn run(a: &Args, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    if a.help {
        let _ = out.write_all(HELP.as_bytes());
        return ExitCode::SUCCESS;
    }
    let mut code = None;
    let done = crate::lifecycle(None, out, err, |crew| {
        code = Some(crew.gh_api(a.repo.as_deref(), &a.args)?);
        Ok(Vec::new())
    });
    exit_code(code, done)
}

/// gh's exit code when it ran, else `done` (crew's own failure).
pub(crate) fn exit_code(code: Option<i32>, done: ExitCode) -> ExitCode {
    match code {
        Some(0) => ExitCode::SUCCESS,
        Some(c) => ExitCode::from(u8::try_from(c).unwrap_or(1).max(1)),
        None => done,
    }
}
