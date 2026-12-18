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
//! refresh ──▶ Crew::refresh_cmd (run by the watcher after an upgrade: watch/refresh.rs)
//! brain write ──▶ lead::Crew::brain_write (brain/: own clone, lock, re-apply, gitleaks, push, outbox)
//! brain ls|show ──▶ lead::Crew::brain_read (brain/read.rs: the same clone and lock, fetched first)
//! watch install|uninstall|status ──▶ watch::service (launchd com.beagle.crew.watch)
//! setup [--check] ──▶ setup::Setup::run (config, claude, beagle, skill, gitleaks, Rex, watcher, trust)
//! skill install|status ──▶ skill (the embedded skills/crew → ~/.claude/skills/crew)
//! gh api ──▶ ghapi (allowlist, own repo, the repo's login) ──▶ gh api, audited
//! gh pr view|… ──▶ ghread (read commands, any repo, the repo's login) ──▶ gh, audited
//! project add|set|unset|show ──▶ project_cli (checked, crew.toml loaded first, audited)
//! rules apply ──▶ repo_rules::apply (the user's relayed yes, authority keys kept, backup, audited)
//! ```

pub mod audit;
mod authority;
pub mod brain;
mod cli;
pub mod config;
#[cfg(any(test, feature = "fakes"))]
pub mod fakes;
pub mod ghapi;
pub mod ghread;
mod help;
mod killswitch_cli;
pub mod lead;
pub mod names;
pub mod ports;
mod project_cli;
pub mod prompts;
pub mod relay;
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
use help::HELP;

/// One line for `beagle help`.
pub const ABOUT: &str = "one manager chat, a lead per scout project, and workers under rules";

/// Prefix for every error line.
const PROGRAM: &str = "beagle crew";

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
        Command::ConfigCheck { config } => config_check_at(config, &mut out, &mut err),
        Command::Rules(a) => repo_rules::cli::run(a, &mut out, &mut err),
        Command::RulesApply(a) => repo_rules::apply::run(&a, &mut out, &mut err),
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
        Command::Refresh { project } => lifecycle(None, &mut out, &mut err, |crew| {
            crew.refresh_cmd(project.as_deref())
        }),
        Command::Worker(w) => worker::cli::run(&w, &mut out, &mut err),
        Command::Brain(b) => brain::cli::run(&b, &mut out, &mut err),
        Command::Setup(a) => setup::run_cli(a.check, a.config, &mut err),
        Command::Skill(s) => skill::run(s, &mut out, &mut err),
        Command::Relay(r) => relay_cmd(r, &mut out, &mut err),
        Command::GhApi(a) => ghapi::cli::run(&a, &mut out, &mut err),
        Command::GhRead(a) => ghread::run_cli(&a, &mut out, &mut err),
        Command::Project(a) => project_cli::run(a, &mut out, &mut err),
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

/// `beagle crew hook prompt` notes the prompt on stdin (`relay::hook`)
/// and prints the manager's context; it exits 0 whatever happens, so a
/// crew problem never holds up the user's prompt (problems go to stderr).
/// `beagle crew relay check <code>` reads the ledger.
fn relay_cmd(r: relay::cli::Relay, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    let state = state::StateDir::default_root().map(state::StateDir::new);
    if let relay::cli::Relay::Check { code } = r {
        let found = state.is_some_and(|s| relay::cli::check(&s, &code, out));
        return if found {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    let noted = relay::hook::Input::read(io::stdin().lock()).and_then(|input| {
        let path = config::default_path().ok_or("no config folder ($HOME is unset)")?;
        let loaded = config::load(&path).map_err(|p| p.join("; "))?;
        let mut result = Ok(None);
        with_crew(&loaded, &path, err, |crew, _| {
            result = crew.note_prompt(&input).map(|e| {
                let watching = relay::hook::watching(&crew.state, crew.host.now());
                e.and_then(|n| relay::context::context(&n, watching))
            });
            ExitCode::SUCCESS
        });
        result
    });
    match noted {
        Ok(Some(context)) => {
            let _ = writeln!(out, "{}", relay::hook::output(&context));
        }
        Ok(None) => {}
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: hook prompt: {e}");
        }
    }
    ExitCode::SUCCESS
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
fn config_check_at(config: Option<OsString>, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    let Some(path) = config.map(PathBuf::from).or_else(config::default_path) else {
        let _ = writeln!(
            err,
            "{PROGRAM}: no config folder ($HOME is unset); pass --config"
        );
        return ExitCode::FAILURE;
    };
    config_check(&path, out, err)
}

/// [`config_check_at`] on the crew.toml at `path`.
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
