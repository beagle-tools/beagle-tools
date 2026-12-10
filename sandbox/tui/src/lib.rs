//! `beagle sandbox` — run a Claude agent on one plan inside a locked
//! container, then walk away (`sandbox/docs/design.md`).
//!
//! In progress. Built so far: the plan file, the agent image and the
//! network. `plan new` writes the template, `plan check` lists everything
//! that would stop it from running, `image build` builds the agent image
//! with podman (and, with `--browser`, the Playwright variant plans opt
//! into with `browser = true`). The hidden `net up|down <id>` brings a
//! sandbox's network, proxy and agent pod up and down by hand until `run`
//! exists; `net <id>` watches its traffic and `net <id> block|allow`
//! changes what it may reach without a restart. `auth set-claude` keeps
//! Claude's token in the Keychain; the runner will inject it with
//! [`auth::Token::inject`] and stop on [`budget::Tracker::check`].
//! `auth set-github` stores the sandbox's GitHub App there too, and
//! [`github`] mints its one-repo installation tokens.
//!
//! ```text
//! run ──▶ cli (parse, pure) ──▶ plan new    ──▶ plan::template ──▶ <name>.md
//!                           ├─▶ plan check  ──▶ plan::check    ──▶ problems, exit 1
//!                           ├─▶ image build ──▶ image::build   ──▶ podman build
//!                           ├─▶ net up|down ──▶ net::podman    ──▶ podman network/run/pod
//!                           ├─▶ net <id>    ──▶ net::watch     ──▶ logs/proxy-access.log
//!                           ├─▶ net <id> block|allow|rules ──▶ net::rules ──▶ squid -k reconfigure
//!                           ├─▶ auth set-claude|set-aws|status ──▶ auth::keychain ──▶ macOS Keychain
//!                           └─▶ auth set-github|check-github ──▶ github ──▶ Keychain, api.github.com
//! ```

pub mod auth;
pub mod aws;
pub mod budget;
mod cli;
pub mod github;
mod image;
mod net;
pub mod plan;
pub mod stop;
pub mod stream;

#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use cli::Command;

/// One line for `beagle help`.
pub const ABOUT: &str =
    "run an agent on one plan in a locked container (in progress: plans, image)";

/// Prefix for every error line.
pub(crate) const PROGRAM: &str = "beagle sandbox";

/// `beagle sandbox --help`.
const HELP: &str = "\
beagle sandbox — run a Claude agent on one plan inside a locked container.

  beagle sandbox plan new <name>     write <name>.md, the plan template
  beagle sandbox plan check <file>   list missing, empty and placeholder
                                     sections; exit 1 if there are any
  beagle sandbox image build         build the agent image with podman,
                                     tagged beagle-sandbox:<version>
  beagle sandbox image build --browser
                                     also build beagle-sandbox-browser:<version>
                                     (Playwright + headless Chromium) on it
  beagle sandbox net <id> [--follow|--no-follow] [--json]
                                     a running sandbox's traffic: time, method,
                                     host, status, bytes, allowed/DENIED
                                     (follows by default on a terminal)
  beagle sandbox net <id> block <domain>
  beagle sandbox net <id> allow <domain>
                                     refuse / allow a domain right away, no
                                     restart; `.example.com` covers subdomains
  beagle sandbox net <id> rules      the sandbox's allow and block lists
  beagle sandbox auth set-claude     store Claude's token (from `claude
                                     setup-token`, read from stdin) in the
                                     Keychain
  beagle sandbox auth status         which credentials are stored (never
                                     prints them)
  beagle sandbox auth set-github --app-id <n> --installation-id <n> --key <file.pem>
                                     store the sandbox's GitHub App in the
                                     Keychain (sandbox/docs/github-setup.md);
                                     then delete the .pem
  beagle sandbox auth set-aws        store the AWS assumer key, piped from `aws iam
                                     create-access-key` (sandbox/docs/aws-setup.md)
  beagle sandbox auth aws [--region <r>] <aws args…>
                                     run one aws command as the read-only role
  beagle sandbox auth check-github <owner/repo> [-- <command> …]
                                     mint a token for that repo only and show
                                     what it can do; with a command, run it
                                     with the sandbox's git/gh credentials
  beagle sandbox version

A plan is Markdown: TOML frontmatter (`title`, and `browser = true` to
run in the browser image) between `+++` lines, then
these `##` sections, each filled in: Goal, Repo, Context, Done when, May,
May not, Stop when, PRs, Network, Budget. The template puts a one-line
example in each, inside <…>; `plan check` fails until every one is
replaced. In progress: running a plan comes later. The design:
sandbox/docs/design.md; a filled plan: sandbox/examples/plan.md.

`image build` needs podman with its machine running (`podman machine
start`). The image (sandbox/deploy/Containerfile) runs as user `agent`,
has no sudo and no credentials; the runner sets the proxy at run time.
";

/// Runs `beagle sandbox` with the arguments after `sandbox`.
pub fn run(args: Vec<OsString>) -> ExitCode {
    let command = match cli::parse(args) {
        Ok(command) => command,
        Err(message) => {
            eprintln!("{PROGRAM}: {message}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    let mut out = io::stdout().lock();
    let mut err = io::stderr().lock();
    match command {
        Command::Help => {
            let _ = out.write_all(HELP.as_bytes());
            ExitCode::SUCCESS
        }
        Command::Version => {
            let _ = writeln!(out, "{PROGRAM} {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Command::PlanNew { name } => {
            let created = now_rfc3339();
            plan_new(Path::new(&name), &created, &mut out, &mut err)
        }
        Command::PlanCheck { file } => plan_check(Path::new(&file), &mut out, &mut err),
        Command::ImageBuild { browser } => {
            image::build(&mut image::System, browser, &mut out, &mut err)
        }
        Command::AuthSetClaude => {
            let quiet = auth::NoEcho::new();
            let raw = auth::read_input(&mut io::stdin().lock(), quiet.interactive());
            drop(quiet);
            match raw {
                Ok(raw) => auth::set_claude(&auth::keychain(), &raw, &mut out, &mut err),
                Err(e) => {
                    let _ = writeln!(err, "{PROGRAM}: auth set-claude: read stdin: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        Command::AuthStatus => auth::status_all(&mut out),
        Command::AuthSetAws => aws::store::set_aws_stdin(&mut out, &mut err),
        Command::AuthAws { region, args } => aws::check::cli(&region, &args, &mut err),
        Command::NetUp { id, plan } => net_up(&id, plan.as_deref(), &mut out, &mut err),
        Command::AuthSetGithub(args) => {
            github::set_github(&github::keychain(), &args, &mut out, &mut err)
        }
        Command::AuthCheckGithub(args) => check_github(&args, &mut out, &mut err),
        Command::NetDown { id } => {
            if !plan::valid_name(&id) {
                let _ = writeln!(err, "{PROGRAM}: `{id}` is not a sandbox id");
                return ExitCode::from(2);
            }
            net::podman::down(&mut image::System, &id, &mut out, &mut err)
        }
        Command::NetWatch { id, follow, json } => {
            let opts = net::watch::Options {
                follow: follow.unwrap_or_else(|| io::stdout().is_terminal()),
                json,
            };
            net_watch(&id, opts, &mut out, &mut err)
        }
        Command::NetChange { id, action, domain } => match net_run_dir(&id, &mut err) {
            Ok(run) => {
                let change = net::rules::Change {
                    run: &run,
                    id: &id,
                    action,
                    input: &domain,
                };
                let settle = std::time::Duration::from_millis(1500);
                net::rules::change(&mut image::System, change, settle, &mut out, &mut err)
            }
            Err(code) => code,
        },
        Command::NetRules { id } => match net_run_dir(&id, &mut err) {
            Ok(run) => net::rules::rules(&run, &mut out, &mut err),
            Err(code) => code,
        },
    }
}

/// `auth check-github` against the real Keychain and GitHub.
fn check_github(
    args: &github::check::CheckGithub,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let http = match github::token::Reqwest::new() {
        Ok(http) => http,
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut spawn = |c: &mut std::process::Command| c.status().map(|s| s.code());
    github::check::check_github(
        &github::keychain(),
        &http,
        args,
        time::OffsetDateTime::now_utc(),
        &mut spawn,
        out,
        err,
    )
}

/// A sandbox's run folder, which must have its `net/` lists (`net up`
/// writes them); `Err` is the exit code after printing why.
fn net_run_dir(id: &str, err: &mut dyn Write) -> Result<PathBuf, ExitCode> {
    if !plan::valid_name(id) {
        let _ = writeln!(err, "{PROGRAM}: `{id}` is not a sandbox id");
        return Err(ExitCode::from(2));
    }
    let Some(home) = std::env::var_os("HOME") else {
        let _ = writeln!(err, "{PROGRAM}: HOME is not set");
        return Err(ExitCode::FAILURE);
    };
    let run = net::podman::run_dir(Path::new(&home), id);
    if !run.join("net").is_dir() {
        let _ = writeln!(
            err,
            "{PROGRAM}: no sandbox `{id}` ({} has no net/)",
            run.display()
        );
        return Err(ExitCode::FAILURE);
    }
    Ok(run)
}

/// `net <id>`: prints (and with `follow`, keeps printing) the access log.
fn net_watch(
    id: &str,
    opts: net::watch::Options,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let run = match net_run_dir(id, err) {
        Ok(run) => run,
        Err(code) => return code,
    };
    let log = run.join(net::watch::ACCESS_LOG);
    let mut wait = || {
        std::thread::sleep(std::time::Duration::from_millis(250));
        true
    };
    match net::watch::tail(&log, opts, out, &mut wait) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let _ = writeln!(
                err,
                "{PROGRAM}: no traffic yet ({} doesn't exist)",
                log.display()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: read {}: {e}", log.display());
            ExitCode::FAILURE
        }
    }
}

/// `net up <id> [<plan>]` (hidden; see [`net::podman`]).
fn net_up(
    id: &str,
    plan_file: Option<&std::ffi::OsStr>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    if !plan::valid_name(id) {
        let _ = writeln!(
            err,
            "{PROGRAM}: `{id}` is not a sandbox id: lowercase letters, digits and `-`"
        );
        return ExitCode::from(2);
    }
    let Some(home) = std::env::var_os("HOME") else {
        let _ = writeln!(err, "{PROGRAM}: HOME is not set");
        return ExitCode::FAILURE;
    };
    let text = match plan_file.map(fs::read_to_string).transpose() {
        Ok(text) => text,
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: read the plan: {e}");
            return ExitCode::FAILURE;
        }
    };
    net::podman::up(
        &mut image::System,
        Path::new(&home),
        id,
        text.as_deref(),
        out,
        err,
    )
}

/// `plan new`: writes the template to `<name>.md` (or `name` itself when it
/// already ends in `.md`). Refuses to overwrite.
fn plan_new(name: &Path, created: &str, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    let path = if name.extension().is_some_and(|e| e == "md") {
        name.to_path_buf()
    } else {
        name.with_extension("md")
    };
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    if !plan::valid_name(stem) {
        let _ = writeln!(
            err,
            "{PROGRAM}: `{stem}` is not a plan name: use lowercase letters, digits and `-` (at most 40), e.g. fix-retry"
        );
        return ExitCode::from(2);
    }
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path);
    let written = file.and_then(|mut f| f.write_all(plan::template(stem, created).as_bytes()));
    match written {
        Ok(()) => {
            let _ = writeln!(
                out,
                "wrote {}: fill in every section, then `beagle sandbox plan check {}`",
                path.display(),
                path.display()
            );
            ExitCode::SUCCESS
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            let _ = writeln!(
                err,
                "{PROGRAM}: {} already exists; not overwriting it",
                path.display()
            );
            ExitCode::FAILURE
        }
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: write {}: {e}", path.display());
            ExitCode::FAILURE
        }
    }
}

/// `plan check`: prints `<file>: ok` (naming the browser image when the
/// plan asks for it), or every problem and exits 1.
fn plan_check(file: &Path, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: read {}: {e}", file.display());
            return ExitCode::FAILURE;
        }
    };
    let problems = plan::check(&text);
    if problems.is_empty() {
        if plan::browser(&text) {
            let tag = image::Variant::for_plan(true).tag();
            let _ = writeln!(out, "{}: ok (runs in {tag})", file.display());
        } else {
            let _ = writeln!(out, "{}: ok", file.display());
        }
        return ExitCode::SUCCESS;
    }
    for p in &problems {
        let _ = writeln!(err, "{}: {p}", file.display());
    }
    let _ = writeln!(
        err,
        "{}: {} problem{}; the plan can't run until they are fixed",
        file.display(),
        problems.len(),
        if problems.len() == 1 { "" } else { "s" }
    );
    ExitCode::FAILURE
}

/// Now, as RFC 3339 UTC to the second.
pub(crate) fn now_rfc3339() -> String {
    let now = time::OffsetDateTime::now_utc();
    let now = now.replace_nanosecond(0).unwrap_or(now);
    now.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}
