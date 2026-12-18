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
//! The runner owns the host side: the limits, the stop reason, the graceful
//! stop ([`graceful`]: checkpoint, WIP push, the PR [`stack`]) and teardown.
//! Credentials: [`creds::Credential`]; [`report`]: `status.json`, scout mirror.

mod announce;
mod args;
mod check;
mod checkpoint;
pub(crate) mod control;
pub(crate) mod creds;
pub(crate) mod engine;
#[cfg(test)]
mod fake;
#[cfg(test)]
mod fake_git;
pub(crate) mod folder;
pub(crate) mod forward;
mod graceful;
pub(crate) mod hooks;
pub(crate) mod mirror;
pub(crate) mod mirror_check;
mod notes;
pub(crate) mod plan_info;
mod preflight;
mod progress;
pub(crate) mod prompt;
pub(crate) mod providers;
pub(crate) mod report;
mod restore;
pub(crate) mod resume;
mod round;
pub(crate) mod runner;
pub(crate) mod signals;
pub(crate) mod stack;
pub(crate) mod target;
mod wip;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_loop;
#[cfg(test)]
mod tests_mirror;
#[cfg(test)]
mod tests_model;
#[cfg(test)]
mod tests_reasons;
#[cfg(test)]
mod tests_resume;
#[cfg(test)]
mod tests_stop;
#[cfg(test)]
mod tests_target;
#[cfg(test)]
mod tests_wip;

pub(crate) use folder::initial_state;

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

use folder::{Layout, Log, RunToml};
use graceful::Graceful;
use hooks::WallClock;
use runner::{Outcome, Runner};

use crate::budget::Limits;
use crate::image::{self, Variant};
use crate::net::Names;
use crate::{plan, PROGRAM};

/// The run commands, parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Cmd {
    /// `run <plan> [--detach] [--max-rounds N] [--scout-project P --scout-task T]`.
    Run {
        plan: OsString,
        detach: bool,
        max_rounds: Option<u32>,
        /// `(project, task)` from the scout flags ([`target`]).
        scout: Option<(String, String)>,
    },
    /// `resume <id> [--plan edited.md] [--max-rounds N] [--detach]
    /// [--scout-project P --scout-task T]`.
    Resume {
        id: String,
        plan: Option<OsString>,
        max_rounds: Option<u32>,
        detach: bool,
        scout: Option<(String, String)>,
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
        ["run", rest @ ..] => args::parse_run(args, rest),
        ["resume", rest @ ..] => resume::parse(args, rest),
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
            scout,
        } => {
            let opts = args::Start {
                detach,
                max_rounds,
                scout,
            };
            start(&home, Path::new(&plan), opts, out, err)
        }
        Cmd::Resume {
            id,
            plan,
            max_rounds,
            detach,
            scout,
        } => {
            let req = resume::Request {
                plan: plan.as_deref().map(Path::new),
                max_rounds,
                scout,
                target: None,
            };
            resume::main(&home, &id, req, detach, out, err)
        }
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
    opts: args::Start,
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
    let pick = match preflight::check(&checked.text, &checked.repo.full(), None, None) {
        Ok(pick) => pick,
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: blocked_auth: {e}");
            return code(crate::stop::StopReason::BlockedAuth.exit_code());
        }
    };
    let target = match target::for_run(opts.scout) {
        Ok(t) => t,
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let image = Variant::for_plan(&checked.text).tag();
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
        max_rounds: opts.max_rounds,
        attempt: 1,
        image,
        scout_project: target.as_ref().map(|t| t.project.clone()),
        scout_task: target.map(|t| t.task),
        github_why: pick.as_ref().map(|p| p.why.as_str().to_owned()),
        github_login: pick.map(|p| p.login),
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
    if !opts.detach {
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
    let max_rounds = resume::cap(run.max_rounds, checked.limits.iterations);
    let mut state = resume::state_for(&layout, run.attempt, max_rounds, &checked.limits);
    state.scout_project.clone_from(&run.scout_project);
    state.scout_task.clone_from(&run.scout_task);
    let http = crate::github::token::Reqwest::new();
    let pinned = run.pinned();
    let creds = match providers::for_run(&checked, pinned.as_ref(), id, http.as_ref().ok(), &log) {
        Ok(c) => c,
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: blocked_auth: {e}");
            log.line(&format!("blocked_auth: {e}"));
            announce::blocked_before_start(&layout, id, &checked, state, e);
            return 10;
        }
    };
    // A resume's wall clock goes on from the earlier attempts'.
    let before = std::time::Duration::from_secs(state.elapsed_before);
    let clock = WallClock(
        Instant::now()
            .checked_sub(before)
            .unwrap_or_else(Instant::now),
    );
    let mut rt = image::System;
    let mut on_stop = Graceful::default();
    let report = report::Reporter::for_run(&checked.text);
    let runner = Runner {
        rt: &mut rt,
        names: Names::new(id),
        plan: checked.text,
        repo: checked.repo,
        image: run.image,
        max_rounds,
        state,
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
        report,
        events: announce::spool_dir(),
    };
    match runner.run() {
        Outcome::Stopped(reason) => reason.exit_code(),
        Outcome::Failed(why) => {
            let _ = writeln!(err, "{PROGRAM}: {why}");
            1
        }
    }
}
