//! `auth check-github <owner/repo> [-- <command> …]`: mints a token the
//! way a run would and says what it got (never the token). With a command,
//! runs it on this Mac with the sandbox's `git`/`gh` environment, to prove
//! the rulesets hold: `-- git push origin HEAD:main` must be rejected.
//! In user mode ([`super::user`]) it checks the stored login instead.
//!
//! A command only runs in a checkout of the named repo: the current
//! folder's push URL for `origin` must be `https://github.com/<owner/repo>`
//! (optionally `.git`). Anywhere else `git push origin …` would act on a
//! different repo with the sandbox's credentials, so it is refused first.

use std::ffi::OsString;
use std::io::Write;
use std::path::Path;
use std::process::{Command, ExitCode};

use time::OffsetDateTime;

use super::user::{self, Gh};
use super::{env, load, token, Http, Minter, Repo, SecretStore};

/// What `auth check-github` was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckGithub {
    /// `owner/name`, as typed.
    pub repo: String,
    /// `--as <login>`: the stored login to check as, instead of the default.
    pub login: Option<String>,
    /// The command after `--`, if any.
    pub command: Vec<OsString>,
}

/// Reads the current folder's `origin` push URL (tests answer it).
pub type Origin<'a> = &'a dyn Fn() -> Result<String, String>;

/// `origin`'s push URL in `dir`, as git resolves it (`pushurl` and
/// `insteadOf` rewrites included).
///
/// # Errors
/// When `dir` is not a git checkout or has no `origin`.
pub fn push_origin(dir: &Path) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["remote", "get-url", "--push", "origin"])
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "this folder has no git remote `origin` ({})",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Whether `url` is `https://github.com/<repo>`, with or without `.git`
/// or a trailing `/` (GitHub names are case-insensitive).
#[must_use]
pub fn origin_is(url: &str, repo: &Repo) -> bool {
    let Some(path) = url
        .get(..19)
        .filter(|p| p.eq_ignore_ascii_case("https://github.com/"))
        .map(|_| &url[19..])
    else {
        return false;
    };
    let path = path.strip_suffix('/').unwrap_or(path);
    let path = path.strip_suffix(".git").unwrap_or(path);
    path.eq_ignore_ascii_case(&repo.to_string())
}

/// Refuses a command unless this folder is a checkout of `repo`.
fn guard(args: &CheckGithub, repo: &Repo, origin: Origin<'_>) -> Result<(), String> {
    if args.command.is_empty() {
        return Ok(());
    }
    let url = origin().map_err(|e| {
        format!("{e}; run the command from an HTTPS clone of {repo} (nothing was run)")
    })?;
    if origin_is(&url, repo) {
        return Ok(());
    }
    Err(format!(
        "this folder's origin is {url}, not https://github.com/{repo}; \
         run the command from an HTTPS clone of {repo} (nothing was run)"
    ))
}

/// Mints, reports, and runs the command with the sandbox environment.
/// `run` starts the command (tests record it); its exit code is ours.
/// With a command, it first requires `origin` to be the named repo.
#[allow(clippy::too_many_arguments)]
pub fn check_github(
    store: &dyn SecretStore,
    http: &dyn Http,
    args: &CheckGithub,
    now: OffsetDateTime,
    origin: Origin<'_>,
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
    if let Err(e) = guard(args, &repo, origin) {
        return fail(err, &e);
    }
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

/// User mode: fetches and checks the login's token the way a run would,
/// says who commits, and runs the command with that environment (only in
/// a checkout of the named repo, as above).
pub fn check_github_user(
    gh: &dyn Gh,
    login: &str,
    args: &CheckGithub,
    origin: Origin<'_>,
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
    if let Err(e) = guard(args, &repo, origin) {
        return fail(err, &e);
    }
    let grant = match user::grant(gh, login) {
        Ok(grant) => grant,
        Err(e) => return fail(err, &e),
    };
    let _ = writeln!(
        out,
        "github: as user {} (gh's token for that login; not limited to {}: the policy hook and the repo's rulesets are the limits)\n\
         github: commits by {} <{}>",
        grant.login,
        args.repo,
        grant.name,
        grant.email()
    );
    let Some((program, rest)) = args.command.split_first() else {
        return ExitCode::SUCCESS;
    };
    let mut command = Command::new(program);
    command.args(rest);
    command.envs(env::user_vars(&grant).iter().map(|(k, v)| (*k, v)));
    match run(&mut command) {
        Ok(Some(0)) => ExitCode::SUCCESS,
        Ok(Some(code)) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Ok(None) => ExitCode::FAILURE,
        Err(e) => fail(err, &format!("{}: {e}", program.to_string_lossy())),
    }
}
