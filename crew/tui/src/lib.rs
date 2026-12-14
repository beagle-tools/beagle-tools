//! `beagle crew` — one manager chat, a lead per scout project, and workers,
//! all started and governed by crew under one set of rules
//! (`crew/docs/design.md`).
//!
//! In progress. Built so far: the config file, the tool rules, the role
//! prompts, a lead's lifecycle (start, lead, stop, ready), the manager
//! (`manager`) and the status report (no arguments).
//!
//! ```text
//! run ──▶ cli (parse, pure) ──▶ config check ──▶ config::load ──▶ resolved TOML, or every problem
//! rules::tool_rules(config, session) ──▶ ToolRules (beagle_utils::claude_tools, shared with agentd)
//! prompts::write_for_launch(state, role, Context) ──▶ <state>/prompts/<role>-<sha12>.md
//! start|lead|stop|ready|manager ──▶ lead::Crew (config, state, ports) ──▶ Rex, host, scout
//! stop --all|unstop ──▶ lead::Crew::{stop_all, unstop}   every action ──▶ audit.jsonl
//! audit ──▶ audit::query ──▶ audit::render
//!                                    (system::* for real, fakes/ in tests)   
//! (no arguments) ──▶ a terminal? tui (refresh thread: Crew::view) : status table
//! status [--json] ──▶ Crew::status ──▶ status::render::{table, json}
//! sweep ──▶ lead::Crew::sweep        watch ──▶ watch::Watcher::tick, once a second
//! brain write ──▶ lead::Crew::brain_write (brain/: own clone, lock, re-apply, gitleaks, push, outbox)
//! brain ls|show ──▶ lead::Crew::brain_read (brain/read.rs: the same clone and lock, fetched first)
//! watch install|uninstall|status ──▶ watch::service (launchd com.beagle.crew.watch)
//! setup [--check] ──▶ setup::Setup::run (config, claude, beagle, skill, gitleaks, Rex, watcher, trust)
//! skill install|status ──▶ skill (the embedded skills/crew → ~/.claude/skills/crew)
//! ```

pub mod audit;
mod authority;
pub mod brain;
mod cli;
pub mod config;
#[cfg(any(test, feature = "fakes"))]
pub mod fakes;
mod killswitch_cli;
pub mod lead;
pub mod names;
pub mod ports;
pub mod prompts;
pub mod repo_rules;
pub mod rules;
pub mod sandbox_plan;
pub mod setup;
pub mod skill;
pub mod state;
pub mod status;
pub mod system;
pub mod tui;
pub mod watch;
pub mod workdir;
pub mod worker;
pub mod worktrees;

#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use cli::Command;

/// One line for `beagle help`.
pub const ABOUT: &str = "one manager chat, a lead per scout project, and workers under rules";

/// Prefix for every error line.
const PROGRAM: &str = "beagle crew";

/// `beagle crew --help`.
const HELP: &str = "\
beagle crew — one manager chat, a lead per scout project, and workers.

  beagle crew setup [--check] [--config PATH]
      start here: checks crew.toml (offers a starter), claude, beagle, the
      /crew skill, gitleaks, Rex, the watcher and Claude Code's trust of
      every crew folder, fixing each after asking (trust: Claude's own
      prompt in a window, for you to click); --check only reports, exit 1
      while anything is left
  beagle crew [status] [--json] [--config PATH]
      every open scout project: its lead (alive, dead, stopped, retired,
      none), current task, status, and last log line with its age; then
      every blocked task's question and the window to answer it in.
      --json for the manager. Reads files; no model calls. With no
      arguments on a terminal: the live TUI (crew/docs/tui.md)
  beagle crew manager [--fresh | --stop] [--config PATH]
      open the manager chat (window `manager` in the Rex session `crew`,
      named crew-manager, [roles.manager] model, effort and dir), focus it
      when it runs, resume it when it died; never a second one. --stop
      stops it (/exit, then SIGTERM) and shows it as stopped
  beagle crew config check [--config PATH]
      validate crew.toml (default ~/.config/beagle/crew.toml) and the repo
      rules; print it with defaults filled in, or every problem (exit 1)
  beagle crew rules [<project>] [--config PATH]
      which repo rule file (~/.config/beagle/crew/repos/*.md) each lead
      gets, from its folder's origin, and the mode (never, when-ready, push-main)
  beagle crew start <project> [--dir D] [--config PATH]
      start the project's lead: claude in a Rex window of the session
      `crew`, in the project's folder, named lead-<project>. A live lead is
      focused, a dead one resumed; never a second one
  beagle crew lead <project> [--fresh] [--config PATH]
      focus a live lead, or resume a dead or stopped one; --fresh stops it
      and starts a new session (a changed role prompt needs one)
  beagle crew stop <project> [--now] [--config PATH]
      ask the lead for its handoff ([leads] stop_timeout), then /exit,
      SIGTERM, and close its window; --now skips the handoff
  beagle crew stop --all [--yes] [--config PATH]
      the kill switch: sets STOP first (nothing starts or resumes, the
      watcher idles), asks every lead for its handoff (one wait, at most
      60s), stops every lead and the manager, and stops sandbox runs crew
      started. Asks first unless --yes. Works with a broken crew.toml
  beagle crew unstop [--config PATH]
      clear STOP (the user's alone); stopped leads stay stopped
  beagle crew audit [--since DUR] [--project P] [--json]
      the audit log (<state>/audit.jsonl): every start, resume, stop,
      retire, rename, nudge, refusal, kill-switch change, worker run and
      brain write, who asked (user, manager, lead:<project>, watcher,
      sweep) and the result. DUR: 30m, 2h, 1d
  beagle crew ready <project>
      run by a lead: its handoff is written, stop may go on
  beagle crew sweep [--dry-run] [--json] [--config PATH]
      every lead against scout: retire leads of done/dropped projects
      (lessons + handoff, up to [leads] retire_timeout, then stop), resume
      crashed ones (at most [leads] max_restarts_per_day), and report
      records with no scout project and lead-*/crew-* sessions or crew
      windows crew has no record of (never touched); then retries the
      brain outbox (not with --dry-run)
  beagle crew watch [--config PATH]
      the background watcher: follows scout's events (window labels follow
      the task, closed projects retire), resumes crashed leads, tells
      leads when their sandboxed workers stop (and applies the
      [workers.sandbox] rules), sweeps every 5 minutes; SIGTERM stops it.
      STOP makes it idle
  beagle crew watch install [--config PATH] | uninstall | status
      the watcher as the launchd agent com.beagle.crew.watch (macOS; logs
      in <state>/logs)
  beagle crew brain write --brain <name> <changes.json | ->
      run by a lead: notes into a brain its project may write, through
      crew's own clone (gitleaks scan, push, retry); one that can't land
      waits in the outbox for the watcher. Format: `brain write --help`
  beagle crew brain ls --brain <name> [--query Q] | show --brain <name> <note>
      run by a lead: a brain its project may write, from crew's fetched
      copy: notes and hubs (or the ones matching Q), or one note's text
  beagle crew worker run <plan.md> [--task NN] | resume <id> [--plan P]
      run by a lead: a sandboxed worker on its task (`beagle sandbox run
      --detach`, model from [roles.sandbox_worker]), or resume its own
      stopped one within the [workers.sandbox] caps (past one: task blocked)
  beagle crew skill install | status
      copy the /crew skill to ~/.claude/skills/crew (a symlink there is
      replaced by the copy), or say whether it matches this binary's
  beagle crew version

crew.toml sets each role's runner, model and effort ([roles.manager],
[roles.lead], [roles.worker], [roles.sandbox_worker]), the brains
([[brains]]), project folders ([projects.<slug>]), and the limits. Crew
never writes it. State: ~/.local/state/beagle/crew ($BEAGLE_CREW_STATE);
a STOP file there (`stop --all`) refuses every start and resume until
`beagle crew unstop`. Limits crew enforces itself: [limits] max_leads on
every start and resume, [leads] max_restarts_per_day on automatic ones,
[limits] max_workers_per_lead and [workers.sandbox] caps on sandboxed
workers, and a lead may not start, resume or stop leads. The design:
crew/docs/design.md.
";

/// Runs `beagle crew` with the arguments after `crew`.
// `Crew::stop_all` as a path doesn't meet the higher-ranked closure bound.
#[allow(clippy::redundant_closure_for_method_calls)]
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
    let state = state::StateDir::default_root().map(state::StateDir::new);
    if let Err(e) = authority::authorize(&command, authority::caller(), state.as_ref()) {
        eprintln!("{PROGRAM}: {e}");
        return ExitCode::FAILURE;
    }
    match command {
        Command::Tui if tui::on_terminal() => tui::main(out, &mut err),
        Command::Tui => status(None, false, &mut out, &mut err),
        Command::Status { json, config } => status(config, json, &mut out, &mut err),
        Command::Manager {
            fresh,
            stop,
            config,
        } => lifecycle(config, &mut out, &mut err, |crew| {
            if stop {
                crew.stop_manager()
            } else {
                crew.manager(fresh)
            }
        }),
        Command::StopAll { yes, config } => {
            if !yes && !killswitch_cli::confirm(&mut out, &mut err) {
                return ExitCode::FAILURE;
            }
            killswitch_cli::killswitch(config, false, &mut out, &mut err, |crew| crew.stop_all())
        }
        Command::Unstop { config } => {
            killswitch_cli::killswitch(config, true, &mut out, &mut err, |crew| crew.unstop())
        }
        Command::Audit {
            since,
            project,
            json,
        } => killswitch_cli::audit(since, project, json, &mut out, &mut err),
        Command::Help => {
            let _ = out.write_all(HELP.as_bytes());
            ExitCode::SUCCESS
        }
        Command::Version => {
            let _ = writeln!(out, "{PROGRAM} {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Command::ConfigCheck { config } => {
            let Some(path) = config.map(PathBuf::from).or_else(config::default_path) else {
                let _ = writeln!(
                    err,
                    "{PROGRAM}: no config folder ($HOME is unset); pass --config"
                );
                return ExitCode::FAILURE;
            };
            config_check(&path, &mut out, &mut err)
        }
        Command::Rules(a) => repo_rules::cli::run(a, &mut out, &mut err),
        Command::Start {
            project,
            dir,
            config,
        } => lifecycle(config, &mut out, &mut err, |crew| {
            crew.start(&project, dir.as_deref().map(Path::new))
        }),
        Command::Lead {
            project,
            fresh,
            config,
        } => lifecycle(config, &mut out, &mut err, |crew| {
            crew.lead(&project, fresh)
        }),
        Command::Stop {
            project,
            now,
            config,
        } => lifecycle(config, &mut out, &mut err, |crew| crew.stop(&project, now)),
        Command::Sweep {
            dry_run,
            json,
            config,
        } => watch::run::sweep(config, dry_run, json, &mut out, &mut err),
        Command::Watch { config } => watch::run::watch(config, &mut out, &mut err),
        Command::WatchInstall { config } => watch::service::step(&mut out, &mut err, |state| {
            watch::service::install(state, config.as_deref().map(Path::new))
        }),
        Command::WatchUninstall => {
            watch::service::step(&mut out, &mut err, |_| watch::service::uninstall())
        }
        Command::WatchStatus => watch::service::step(&mut out, &mut err, watch::service::status),
        Command::Ready { project } => killswitch_cli::ready(&project, &mut out, &mut err),
        Command::Worker(w) => worker::cli::run(&w, &mut out, &mut err),
        Command::Brain(b) => brain::cli::run(&b, &mut out, &mut err),
        Command::Setup(a) => setup::run_cli(a.check, a.config, &mut err),
        Command::Skill(s) => skill::run(s, &mut out, &mut err),
    }
}

/// Loads the config, builds a [`lead::Crew`] on the real ports, runs `f`
/// and prints its report (stdout) or error (stderr, exit 1).
fn lifecycle(
    config: Option<OsString>,
    out: &mut dyn Write,
    err: &mut dyn Write,
    f: impl FnOnce(&lead::Crew<'_>) -> Result<lead::Report, String>,
) -> ExitCode {
    let Some(path) = config.map(PathBuf::from).or_else(config::default_path) else {
        let _ = writeln!(
            err,
            "{PROGRAM}: no config folder ($HOME is unset); pass --config"
        );
        return ExitCode::FAILURE;
    };
    let loaded = match config::load(&path) {
        Ok(c) => c,
        Err(problems) => {
            killswitch_cli::print_config_problems(&path, &problems, err);
            killswitch_cli::audit_invalid_config(&path, &problems);
            return ExitCode::FAILURE;
        }
    };
    with_crew(&loaded, &path, err, |crew, err| match f(crew) {
        Ok(lines) => {
            for l in lines {
                let _ = writeln!(out, "{l}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: {e}");
            ExitCode::FAILURE
        }
    })
}

/// Runs `f` with a [`lead::Crew`] on the real ports.
fn with_crew(
    config: &config::Config,
    path: &Path,
    err: &mut dyn Write,
    f: impl FnOnce(&lead::Crew<'_>, &mut dyn Write) -> ExitCode,
) -> ExitCode {
    let Some(root) = state::StateDir::default_root() else {
        let _ = writeln!(err, "{PROGRAM}: no state folder ($HOME is unset)");
        return ExitCode::FAILURE;
    };
    let (rex, host, scout) = (
        system::RexCli::default(),
        system::RealHost,
        system::ScoutCli::default(),
    );
    let crew = lead::Crew {
        config,
        config_path: path,
        state: state::StateDir::new(root),
        rex: &rex,
        host: &host,
        scout: &scout,
        rex_label: names::rex_session(),
        actor: authority::caller(),
        timing: lead::Timing::default(),
    };
    f(&crew, err)
}

/// `beagle crew [status] [--json]`. Works without a valid crew.toml (the
/// report reads only scout and crew state) and says so.
fn status(
    config: Option<OsString>,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let path = config
        .map(PathBuf::from)
        .or_else(config::default_path)
        .unwrap_or_default();
    let (loaded, problem) = status::load_config(&path);
    with_crew(&loaded, &path, err, |crew, err| match crew.status() {
        Ok(mut report) => {
            report.warnings.extend(problem);
            let text = if json {
                status::render::json(&report) + "\n"
            } else {
                status::render::table(&report)
            };
            let _ = out.write_all(text.as_bytes());
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: {e}");
            ExitCode::FAILURE
        }
    })
}

/// `config check`: the resolved config, each project's folder and repo
/// rules on stdout; or every problem on stderr and exit 1.
fn config_check(path: &Path, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    let shown = path.display();
    match config::load(path) {
        Ok(config) => match toml::to_string_pretty(&config.resolved()) {
            Ok(text) => {
                let Some(rules) = repo_rules::cli::check_report(&config, path, err) else {
                    return ExitCode::FAILURE;
                };
                let _ = writeln!(out, "# {shown}: ok (defaults filled in)\n\n{text}");
                let _ = write!(out, "{}{rules}", config.folders_report());
                ExitCode::SUCCESS
            }
            Err(e) => {
                let _ = writeln!(err, "{PROGRAM}: {shown}: print: {e}");
                ExitCode::FAILURE
            }
        },
        Err(problems) => {
            for p in &problems {
                let _ = writeln!(err, "{PROGRAM}: {shown}: {p}");
            }
            let n = problems.len();
            let _ = writeln!(
                err,
                "{PROGRAM}: {shown}: {n} problem{}; crew won't act until they are fixed",
                if n == 1 { "" } else { "s" }
            );
            ExitCode::FAILURE
        }
    }
}
