//! `auth check-github <owner/repo> [-- <command> …]`: mints a token the
//! way a run would and says what it got (never the token). With a command,
//! runs it on this Mac with the sandbox's `git`/`gh` environment, to prove
//! the rulesets hold: `-- git push origin HEAD:main` must be rejected.

use std::ffi::OsString;
use std::io::Write;
use std::process::{Command, ExitCode};

use time::OffsetDateTime;

use super::{env, load, token, Http, Minter, Repo, SecretStore};

/// What `auth check-github` was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckGithub {
    /// `owner/name`, as typed.
    pub repo: String,
    /// The command after `--`, if any.
    pub command: Vec<OsString>,
}

/// Mints, reports, and runs the command with the sandbox environment.
/// `run` starts the command (tests record it); its exit code is ours.
pub fn check_github(
    store: &dyn SecretStore,
    http: &dyn Http,
    args: &CheckGithub,
    now: OffsetDateTime,
    run: &mut dyn FnMut(&mut Command) -> std::io::Result<Option<i32>>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let fail = |err: &mut dyn Write, e: &str| {
        let _ = writeln!(err, "{}: auth check-github: {e}", crate::PROGRAM);
        ExitCode::FAILURE
    };
    let repo = match Repo::parse(&args.repo) {
        Ok(repo) => repo,
        Err(e) => return fail(err, &e),
    };
    let creds = match load(store) {
        Ok(creds) => creds,
        Err(e) => return fail(err, &e),
    };
    let mut minter = Minter::new(http, creds, repo.clone());
    let grant = match minter.current(now) {
        Ok(grant) => grant,
        Err(e) => return fail(err, &e),
    };
    let left = (grant.token.expires_at - now).whole_minutes();
    let scopes: Vec<String> = token::PERMISSIONS
        .iter()
        .map(|(n, l)| format!("{n}: {l}"))
        .collect();
    let _ = writeln!(
        out,
        "github: token for {repo} only ({}), expires in {left} min\n\
         github: commits by {} <{}>",
        scopes.join(", "),
        grant.identity.name(),
        grant.identity.email()
    );
    let Some((program, rest)) = args.command.split_first() else {
        return ExitCode::SUCCESS;
    };
    let mut command = Command::new(program);
    command.args(rest);
    command.envs(env::vars(grant).iter().map(|(k, v)| (*k, v)));
    match run(&mut command) {
        Ok(Some(0)) => ExitCode::SUCCESS,
        Ok(Some(code)) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Ok(None) => ExitCode::FAILURE,
        Err(e) => fail(err, &format!("{}: {e}", program.to_string_lossy())),
    }
}
