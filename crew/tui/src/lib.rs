//! `beagle crew` — one manager chat, a lead per scout project, and workers,
//! all started and governed by crew under one set of rules
//! (`crew/docs/design.md`).
//!
//! In progress. Built so far: the config file, the tool rules and the role
//! prompts.
//!
//! ```text
//! run ──▶ cli (parse, pure) ──▶ config check ──▶ config::load ──▶ resolved TOML, or every problem
//! rules::tool_rules(config, session) ──▶ ToolRules (beagle_utils::claude_tools, shared with agentd)
//! prompts::write_for_launch(state, role, Context) ──▶ <state>/prompts/<role>-<sha12>.md
//! ```

mod cli;
pub mod config;
pub mod prompts;
pub mod rules;

#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use cli::Command;

/// One line for `beagle help`.
pub const ABOUT: &str = "a manager, a lead per scout project, and workers (in progress: config)";

/// Prefix for every error line.
const PROGRAM: &str = "beagle crew";

/// `beagle crew --help`.
const HELP: &str = "\
beagle crew — one manager chat, a lead per scout project, and workers.

  beagle crew config check [--config PATH]
      validate crew.toml (default ~/.config/beagle/crew.toml) and print it
      with every default filled in, or every problem; exit 1 if any
  beagle crew version

crew.toml sets each role's runner, model and effort ([roles.manager],
[roles.lead], [roles.worker], [roles.sandbox_worker]), the brains
([[brains]]), project folders ([projects.<slug>]), and the limits. Crew
never writes it. In progress: starting leads comes later. The design:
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
