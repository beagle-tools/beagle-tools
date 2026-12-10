//! `beagle sandbox run <plan> [--detach]` and the commands around a run:
//! `ls`, `logs`, `stop`, `doctor` (`sandbox/docs/design.md`).
//!
//! ```text
//! run <plan> ──▶ plan check, repo, budget, Claude token (missing ─▶ exit 10)
//!            ──▶ id <slug>-<4hex>, run folder, run.toml, state.json
//!            ├─▶ foreground: Runner::run ─▶ exit code of the stop reason
//!            └─▶ --detach: tmux new-session -d -s beagle-sandbox-<id>
//!                            beagle sandbox runner <id>   (same Runner)
//! stop <id> ──▶ stop.request ─▶ the runner ends the round and tears down
//! ```
//!
//! The runner owns everything on the host side: the limits, the stop
//! reason, the graceful stop ([`graceful`]: checkpoint, WIP push) and the
//! teardown. Credentials come from [`creds::Credential`]
//! providers; only Claude's is wired so far (AWS and GitHub plug in the
//! same way).

mod check;
mod checkpoint;
pub(crate) mod control;
pub(crate) mod creds;
pub(crate) mod engine;
#[cfg(test)]
mod fake;
pub(crate) mod folder;
mod graceful;
pub(crate) mod hooks;
mod notes;
pub(crate) mod plan_info;
mod progress;
pub(crate) mod prompt;
pub(crate) mod providers;
mod round;
pub(crate) mod runner;
pub(crate) mod signals;
mod wip;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_loop;
#[cfg(test)]
mod tests_reasons;
#[cfg(test)]
mod tests_stop;

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

use folder::{Layout, Log, RunToml, State};
use graceful::Graceful;
use hooks::WallClock;
use runner::{Outcome, Runner};

use crate::budget::Limits;
use crate::image::{self, Variant};
use crate::net::Names;
use crate::{auth, plan, PROGRAM};

/// The run commands, parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Cmd {
    /// `run <plan> [--detach] [--max-rounds N]`.
    Run {
        plan: OsString,
        detach: bool,
        max_rounds: Option<u32>,
    },
    /// `runner <id>` (hidden): the detached runner, started by tmux.
    Runner { id: String },
    /// `ls`.
    Ls,
    /// `logs <id> [-f]`.
    Logs { id: String, follow: bool },
    /// `stop <id>`.
    Stop { id: String },
    /// `doctor`.
    Doctor,
}

/// Parses `run|runner|ls|logs|stop|doctor …`; `None` for other commands.
pub(crate) fn parse(args: &[OsString]) -> Option<Result<Cmd, String>> {
    let words: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let id = |id: &str| {
        if plan::valid_name(id) {
            Ok(id.to_owned())
        } else {
            Err(format!("`{id}` is not a sandbox id"))
        }
    };
    Some(match words.as_slice() {
        ["run", rest @ ..] => parse_run(args, rest),
        ["runner", one] => id(one).map(|id| Cmd::Runner { id }),
        ["ls"] => Ok(Cmd::Ls),
        ["logs", one] => id(one).map(|id| Cmd::Logs { id, follow: false }),
        ["logs", one, "-f" | "--follow"] | ["logs", "-f" | "--follow", one] => {
            id(one).map(|id| Cmd::Logs { id, follow: true })
        }
        ["stop", one] => id(one).map(|id| Cmd::Stop { id }),
        ["doctor"] => Ok(Cmd::Doctor),
        ["ls" | "logs" | "stop" | "doctor" | "runner", ..] => Err(format!(
            "expected `ls`, `logs <id> [-f]`, `stop <id>` or `doctor`, got `{}`",
            words.join(" ")
        )),
        _ => return None,
    })
}

fn parse_run(args: &[OsString], rest: &[&str]) -> Result<Cmd, String> {
    let (mut plan, mut detach, mut max_rounds) = (None, false, None);
    let mut i = 0;
    while i < rest.len() {
        match rest[i] {
            "--detach" | "-d" => detach = true,
            "--max-rounds" => {
                i += 1;
                let n: u32 = rest
                    .get(i)
                    .and_then(|n| n.parse().ok())
                    .filter(|n| *n > 0)
                    .ok_or("run: --max-rounds takes a number of rounds, at least 1")?;
                max_rounds = Some(n);
            }
            flag if flag.starts_with('-') => return Err(format!("run: unknown flag `{flag}`")),
            _ if plan.is_none() => plan = args.get(i + 1).cloned(),
            other => return Err(format!("run: one plan only; `{other}` is extra")),
        }
        i += 1;
    }
    let plan = plan.ok_or("run: give the plan file, e.g. `run fix-retry.md`")?;
    Ok(Cmd::Run {
        plan,
        detach,
        max_rounds,
    })
}

/// Runs a parsed run command.
pub(crate) fn main(cmd: Cmd, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        let _ = writeln!(err, "{PROGRAM}: HOME is not set");
        return ExitCode::FAILURE;
    };
    let mut rt = image::System;
    match cmd {
        Cmd::Run {
            plan,
            detach,
            max_rounds,
        } => start(&home, Path::new(&plan), detach, max_rounds, out, err),
        Cmd::Runner { id } => code(run_id(&home, &id, false, err)),
        Cmd::Ls => control::ls(&home, out),
        Cmd::Logs { id, follow } => control::logs(&home, &id, follow, out, err),
        Cmd::Stop { id } => control::stop(&mut rt, &home, &id, out, err),
        Cmd::Doctor => control::doctor(&mut rt, &home, out),
    }
}

fn code(n: u8) -> ExitCode {
    ExitCode::from(n)
}

/// What `run` checked before creating anything.
#[derive(Debug)]
pub(crate) struct Checked {
    pub text: String,
    pub repo: plan_info::Repo,
    pub limits: Limits,
    pub slug: String,
}

/// Reads and checks the plan; `Err` lines to print.
pub(crate) fn check_plan(file: &Path) -> Result<Checked, Vec<String>> {
    let text =
        std::fs::read_to_string(file).map_err(|e| vec![format!("read {}: {e}", file.display())])?;
    let problems = plan::check(&text);
    if !problems.is_empty() {
        let mut lines: Vec<String> = problems
            .iter()
            .map(|p| format!("{}: {p}", file.display()))
            .collect();
        lines.push(format!(
            "{}: fix the plan first (`beagle sandbox plan check`)",
            file.display()
        ));
        return Err(lines);
    }
    let repo = plan_info::Repo::from_plan(&text).map_err(|e| vec![e])?;
    let budget = plan::section(&text, "Budget")
        .unwrap_or_default()
        .join("\n");
    let limits = Limits::parse(&budget).map_err(|e| vec![format!("## Budget: {e}")])?;
    let slug = plan_info::slug(&text, file);
    Ok(Checked {
        text,
        repo,
        limits,
        slug,
    })
}

/// `run`: checks everything it can before creating the run folder, then
/// runs in the foreground or hands over to tmux.
fn start(
    home: &Path,
    file: &Path,
    detach: bool,
    max_rounds: Option<u32>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let checked = match check_plan(file) {
        Ok(c) => c,
        Err(lines) => {
            for l in lines {
                let _ = writeln!(err, "{PROGRAM}: {l}");
            }
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = creds::Claude::load(&auth::keychain()) {
        let _ = writeln!(err, "{PROGRAM}: blocked_auth: {e}");
        return code(crate::stop::StopReason::BlockedAuth.exit_code());
    }
    let image = Variant::for_plan(plan::browser(&checked.text)).tag();
    let (id, layout) = loop {
        let id = folder::new_id(&checked.slug, &folder::random_hex4());
        let layout = Layout::new(home, &id);
        if !layout.root.exists() {
            break (id, layout);
        }
    };
    let run = RunToml {
        id: id.clone(),
        plan: file.display().to_string(),
        repo: checked.repo.full(),
        max_rounds,
        attempt: 1,
        image,
    };
    if let Err(e) = folder::create(&layout, &checked.text, &run) {
        let _ = writeln!(err, "{PROGRAM}: create {}: {e}", layout.root.display());
        return ExitCode::FAILURE;
    }
    let _ = writeln!(
        out,
        "sandbox {id}: {}\n  logs: beagle sandbox logs {id} -f\n  stop: beagle sandbox stop {id}",
        layout.root.display()
    );
    if !detach {
        return code(run_id(home, &id, true, err));
    }
    match control::spawn_tmux(&id) {
        Ok(session) => {
            let _ = writeln!(out, "  running detached in tmux session {session}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: {e}");
            let _ = std::fs::remove_dir_all(&layout.root);
            ExitCode::FAILURE
        }
    }
}

/// Runs sandbox `id` from its run folder (the foreground `run`, or tmux's
/// `runner <id>`). Returns the exit code.
fn run_id(home: &Path, id: &str, echo: bool, err: &mut dyn Write) -> u8 {
    let layout = Layout::new(home, id);
    let log = Log::new(&layout, echo);
    let prepared = folder::read_run_toml(&layout).and_then(|run| {
        let checked = check_plan(&layout.plan()).map_err(|l| l.join("; "))?;
        Ok((run, checked))
    });
    let (run, checked) = match prepared {
        Ok(p) => p,
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: {e}");
            log.line(&format!("failed: {e}"));
            return 1;
        }
    };
    let signal = Arc::new(AtomicBool::new(false));
    for sig in [
        signal_hook::consts::SIGINT,
        signal_hook::consts::SIGTERM,
        signal_hook::consts::SIGHUP,
    ] {
        let _ = signal_hook::flag::register(sig, Arc::clone(&signal));
    }
    let max_rounds = run.max_rounds.map_or(checked.limits.iterations, |m| {
        m.min(checked.limits.iterations)
    });
    let http = crate::github::token::Reqwest::new();
    let creds = match providers(&checked, id, http.as_ref().ok(), &log) {
        Ok(c) => c,
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: blocked_auth: {e}");
            log.line(&format!("blocked_auth: {e}"));
            let mut state = initial_state(id, max_rounds, &checked.limits);
            state.status = folder::Status::Stopped;
            state.stop_reason = Some("blocked_auth".to_owned());
            state.detail = Some(e);
            state.exit_code = Some(10);
            let _ = folder::write_state(&layout, &mut state);
            return 10;
        }
    };
    let clock = WallClock(Instant::now());
    let mut rt = image::System;
    let mut on_stop = Graceful::default();
    let runner = Runner {
        rt: &mut rt,
        names: Names::new(id),
        plan: checked.text,
        repo: checked.repo,
        image: run.image,
        max_rounds,
        state: initial_state(id, max_rounds, &checked.limits),
        limits: checked.limits,
        creds,
        clock: &clock,
        signal: &signal,
        on_stop: &mut on_stop,
        log,
        layout,
        manage_machine: true,
        check_timeout: check::CHECK_TIMEOUT,
        retry_wait: std::time::Duration::from_secs(3),
        auth: None,
        hard: false,
    };
    match runner.run() {
        Outcome::Stopped(reason) => reason.exit_code(),
        Outcome::Failed(why) => {
            let _ = writeln!(err, "{PROGRAM}: {why}");
            1
        }
    }
}

/// The run's credentials: Claude always; GitHub when its App is stored
/// (without it only public repos clone and nothing can be pushed); AWS
/// when the plan has an `AWS:` line. `Err` is a `blocked_auth` reason.
fn providers<'a>(
    checked: &Checked,
    id: &str,
    http: Option<&'a crate::github::token::Reqwest>,
    log: &Log,
) -> Result<Vec<Box<dyn creds::Credential + 'a>>, String> {
    let mut list: Vec<Box<dyn creds::Credential + 'a>> =
        vec![Box::new(creds::Claude::load(&auth::keychain())?)];
    match crate::github::load(&crate::github::keychain()) {
        Ok(app) => {
            let http = http.ok_or("github: can't start an HTTPS client")?;
            let repo = crate::github::Repo::parse(&checked.repo.full())?;
            let minter = crate::github::Minter::new(http, app, repo);
            list.push(Box::new(providers::Github::new(minter)));
        }
        Err(e) if e.starts_with("no GitHub App stored") => {
            log.line("no GitHub App stored: the agent can clone a public repo but not push");
        }
        Err(e) => return Err(format!("github: {e}")),
    }
    if let Some(access) = crate::aws::plan::access(&checked.text)? {
        let key = crate::aws::store::load(&crate::aws::store::keychain())
            .map_err(|e| format!("aws: {e}"))?;
        let sts: &'a crate::aws::sts::AwsCli = &crate::aws::sts::AwsCli;
        list.push(Box::new(providers::Aws::new(sts, key, id, access)));
    }
    Ok(list)
}

/// `state.json` before the first round.
pub(crate) fn initial_state(id: &str, max_rounds: u32, limits: &Limits) -> State {
    State {
        id: id.to_owned(),
        max_rounds,
        max_usd: limits.usd,
        started: crate::now_rfc3339(),
        pid: std::process::id(),
        ..State::default()
    }
}
