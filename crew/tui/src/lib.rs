//! `beagle crew` — one manager chat, a lead per scout project, and workers,
//! all started and governed by crew under one set of rules
//! (`crew/docs/design.md`).
//!
//! In progress. Built so far: the config file, the tool rules, the role
//! prompts, and a lead's lifecycle (start, lead, stop, ready).
//!
//! ```text
//! run ──▶ cli (parse, pure) ──▶ config check ──▶ config::load ──▶ resolved TOML, or every problem
//! rules::tool_rules(config, session) ──▶ ToolRules (beagle_utils::claude_tools, shared with agentd)
//! prompts::write_for_launch(state, role, Context) ──▶ <state>/prompts/<role>-<sha12>.md
//! start|lead|stop|ready ──▶ lead::Crew (config, state, ports) ──▶ Rex, host, scout
//!                            (system::* for real, tests/fakes.rs in tests)
//! ```

mod cli;
pub mod config;
pub mod lead;
pub mod names;
pub mod ports;
pub mod prompts;
pub mod rules;
pub mod state;
pub mod system;

#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use cli::Command;

/// One line for `beagle help`.
pub const ABOUT: &str = "a manager, a lead per scout project, and workers (in progress: leads)";

/// Prefix for every error line.
const PROGRAM: &str = "beagle crew";

/// `beagle crew --help`.
const HELP: &str = "\
beagle crew — one manager chat, a lead per scout project, and workers.

  beagle crew config check [--config PATH]
      validate crew.toml (default ~/.config/beagle/crew.toml) and print it
      with every default filled in, or every problem; exit 1 if any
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
  beagle crew ready <project>
      run by a lead: its handoff is written, stop may go on
  beagle crew version

crew.toml sets each role's runner, model and effort ([roles.manager],
[roles.lead], [roles.worker], [roles.sandbox_worker]), the brains
([[brains]]), project folders ([projects.<slug>]), and the limits. Crew
never writes it. State: ~/.local/state/beagle/crew ($BEAGLE_CREW_STATE);
a STOP file there refuses every start and resume. The design:
crew/docs/design.md.
";

/// Runs `beagle crew` with the arguments after `crew`.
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
        Command::Ready { project } => {
            let Some(root) = state::StateDir::default_root() else {
                let _ = writeln!(err, "{PROGRAM}: no state folder ($HOME is unset)");
                return ExitCode::FAILURE;
            };
            let state = state::StateDir::new(root);
            match state.mark_ready(&project, ports::Host::now(&system::RealHost)) {
                Ok(()) => {
                    let _ = writeln!(out, "{project}: handoff marked ready");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    let _ = writeln!(err, "{PROGRAM}: {e}");
                    ExitCode::FAILURE
                }
            }
        }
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
            for p in &problems {
                let _ = writeln!(err, "{PROGRAM}: {}: {p}", path.display());
            }
            let _ = writeln!(err, "{PROGRAM}: crew won't act until crew.toml is fixed");
            return ExitCode::FAILURE;
        }
    };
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
        config: &loaded,
        config_path: &path,
        state: state::StateDir::new(root),
        rex: &rex,
        host: &host,
        scout: &scout,
        rex_label: names::rex_session(),
        actor: lead::Actor::from_env(),
        timing: lead::Timing::default(),
    };
    match f(&crew) {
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
    }
}

/// `config check`: the resolved config on stdout, or every problem on
/// stderr and exit 1.
fn config_check(path: &Path, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    let shown = path.display();
    match config::load(path) {
        Ok(config) => match toml::to_string_pretty(&config.resolved()) {
            Ok(text) => {
                let _ = writeln!(out, "# {shown}: ok (defaults filled in)\n\n{text}");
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
