//! `beagle sandbox` — run a Claude agent on one plan inside a locked
//! container, then walk away (`sandbox/docs/design.md`).
//!
//! `run <plan>` is the runner ([`run`]): it checks the plan, brings up
//! the network, proxy and agent pod, clones the repo inside, and runs one
//! `claude -p` round after another until a stop reason, then tears
//! everything down; `ls`, `logs`, `stop` and `doctor` sit around it.
//! `plan new` writes the template, `plan check` lists everything that
//! would stop it from running, `image build` builds the agent image with
//! podman (and, with `--browser` / `--toolchains <list>`, the variants plans opt
//! into with `browser = true` / `toolchains = [...]`). `net <id>` watches a sandbox's traffic and
//! `net <id> block|allow` changes what it may reach without a restart.
//! `auth set-claude|set-github|set-aws` keep the credentials in the
//! Keychain; the runner hands them to each round. The hidden
//! `net up|down <id>` still brings a network up by hand. With no
//! arguments on a terminal, `tui` is a live view of every run.
//!
//! ```text
//! run ──▶ cli (parse, pure) ──▶ run|ls|logs|stop|doctor ──▶ run ──▶ podman, tmux, run folder
//!                           ├─▶ (no args, a TTY) ──▶ tui ──▶ run folders; spawns stop|resume|net
//!                           ├─▶ plan new    ──▶ plan::template ──▶ <name>.md
//!                           ├─▶ plan check  ──▶ plan::check    ──▶ problems, exit 1
//!                           ├─▶ image build ──▶ image::build   ──▶ podman build
//!                           ├─▶ net up|down ──▶ net::podman    ──▶ podman network/run/pod
//!                           ├─▶ net <id>    ──▶ net::watch     ──▶ logs/proxy-access.log
//!                           ├─▶ net <id> block|allow|rules ──▶ net::rules ──▶ net/*.txt, list-acl.sh check
//!                           ├─▶ auth set-claude|set-aws|status ──▶ auth::keychain ──▶ macOS Keychain
//!                           └─▶ auth set-github|check-github ──▶ github ──▶ Keychain, api.github.com
//! ```

pub mod auth;
pub mod aws;
pub mod budget;
mod cli;
pub mod github;
mod help;
mod host;
mod image;
mod net;
pub mod plan;
pub mod push;
mod run;
pub mod stop;
pub mod stream;
mod tui;
pub mod view;

#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use cli::Command;
use help::HELP;

/// One line for `beagle help`.
pub const ABOUT: &str = "run an agent on one plan in a locked container until it is done";

/// Prefix for every error line.
pub(crate) const PROGRAM: &str = "beagle sandbox";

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
        Command::Tui if io::stdout().is_terminal() && io::stdin().is_terminal() => {
            drop(out);
            tui::main(&mut err)
        }
        Command::Help | Command::Tui => {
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
        Command::PlanCheck { file } => {
            let code = plan_check(Path::new(&file), &mut out, &mut err);
            plan::account::plan_check_line(code, Path::new(&file), &mut out, &mut err)
        }
        Command::ImageBuild { image } => {
            image::build(&mut image::System, image, &mut out, &mut err)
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
        Command::AuthAws {
            region,
            profile,
            args,
        } => aws::check::cli(&region, profile.as_deref(), &args, &mut err),
        Command::NetUp { id, plan } => net_up(&id, plan.as_deref(), &mut out, &mut err),
        Command::AuthSetGithub(args) => {
            github::set_github(&github::keychain(), &args, &mut out, &mut err)
        }
        Command::AuthCheckGithub(args) => check_github(&args, &mut out, &mut err),
        Command::AuthSetGithubUser(change) => github::user::set_user(
            &github::keychain(),
            &github::user::GhCli,
            &change,
            &mut out,
            &mut err,
        ),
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
        Command::Run(cmd) => run::main(cmd, &mut out, &mut err),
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
    let mut spawn = |c: &mut std::process::Command| c.status().map(|s| s.code());
    let origin = || github::check::push_origin(Path::new("."));
    match github::logins::for_plan(&github::keychain(), args.login.as_deref()) {
        Ok(Some(login)) => {
            return github::check::check_github_user(
                &github::user::GhCli,
                &login,
                args,
                &origin,
                &mut spawn,
                out,
                err,
            );
        }
        Ok(None) => {}
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: auth check-github: {e}");
            return ExitCode::FAILURE;
        }
    }
    let http = match github::token::Reqwest::new() {
        Ok(http) => http,
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: {e}");
            return ExitCode::FAILURE;
        }
    };
    github::check::check_github(
        &github::keychain(),
        &http,
        args,
        time::OffsetDateTime::now_utc(),
        &origin,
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

/// `plan check`: prints `<file>: ok` (naming the variant image when the
/// plan asks for one), or every problem and exits 1.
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
        match image::Variant::for_plan(&text) {
            image::Variant::BASE => {
                let _ = writeln!(out, "{}: ok", file.display());
            }
            v => {
                let _ = writeln!(
                    out,
                    "{}: ok (runs in {}; build it with `{}`)",
                    file.display(),
                    v.tag(),
                    v.build_command()
                );
            }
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
