//! [`SetupEnv`] on this machine, and `beagle crew setup [--check]` itself.

use std::ffi::OsString;
use std::io::{BufRead as _, IsTerminal as _, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

use super::{Setup, SetupEnv};
use crate::state::StateDir;
use crate::{config, names, system, PROGRAM};

/// The real terminal, `PATH`, Homebrew, skill and launchd.
#[derive(Debug, Default)]
pub struct RealEnv;

impl SetupEnv for RealEnv {
    fn home(&self) -> Option<PathBuf> {
        beagle_utils::paths::home_dir()
    }

    fn which(&self, program: &str) -> Option<PathBuf> {
        beagle_utils::process::which(program)
    }

    fn own_beagle(&self) -> Option<PathBuf> {
        system::own_beagle()
    }

    fn version_of(&self, program: &Path) -> Option<String> {
        let out = beagle_utils::process::output_with_timeout(
            Command::new(program).arg("--version"),
            Duration::from_secs(10),
        )
        .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let line = text.lines().next()?.trim();
        (out.status.success() && !line.is_empty()).then(|| line.to_owned())
    }

    fn gitleaks(&self) -> Option<PathBuf> {
        crate::brain::scan::Gitleaks::detect().bin
    }

    fn ask(&self, question: &str) -> bool {
        print!("{question} [Y/n] ");
        let _ = std::io::stdout().flush();
        let mut answer = String::new();
        if std::io::stdin().lock().read_line(&mut answer).is_err() {
            return false;
        }
        matches!(
            answer.trim().to_ascii_lowercase().as_str(),
            "" | "y" | "yes"
        )
    }

    fn say(&self, line: &str) {
        println!("{line}");
    }

    fn brew_install(&self, formula: &str) -> Result<(), String> {
        let brew = self.which("brew").ok_or("Homebrew isn't installed")?;
        let status = Command::new(brew)
            .args(["install", formula])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(status.to_string())
        }
    }

    fn watcher_status(&self, state: &StateDir) -> Result<String, String> {
        crate::watch::service::status(state)
    }

    fn install_watcher(&self, state: &StateDir, config: &Path) -> Result<String, String> {
        let custom = (config::default_path().as_deref() != Some(config)).then_some(config);
        crate::watch::service::install(state, custom)
    }

    fn skill_current(&self, home: &Path) -> Result<bool, String> {
        Ok(crate::skill::status(home) == crate::skill::Status::Current)
    }

    fn install_skill(&self, home: &Path) -> Result<(), String> {
        crate::skill::install(home).map(drop)
    }
}

/// `beagle crew setup [--check] [--config PATH]`: exit 1 while anything
/// is left to do.
pub(crate) fn run(check: bool, config: Option<OsString>, err: &mut dyn Write) -> ExitCode {
    let Some(path) = config.map(PathBuf::from).or_else(config::default_path) else {
        let _ = writeln!(
            err,
            "{PROGRAM}: no config folder ($HOME is unset); pass --config"
        );
        return ExitCode::FAILURE;
    };
    if !check && !std::io::stdin().is_terminal() {
        let _ = writeln!(
            err,
            "{PROGRAM}: setup asks before each fix, and this isn't a terminal; \
             `beagle crew setup --check` only reports"
        );
        return ExitCode::from(2);
    }
    let Some(root) = StateDir::default_root() else {
        let _ = writeln!(err, "{PROGRAM}: no state folder ($HOME is unset)");
        return ExitCode::FAILURE;
    };
    let (rex, host, scout) = (
        system::RexCli::default(),
        system::RealHost,
        system::ScoutCli::default(),
    );
    let setup = Setup {
        check,
        config_path: &path,
        state: StateDir::new(root),
        rex: &rex,
        host: &host,
        scout: &scout,
        rex_label: names::rex_session(),
        timing: crate::lead::Timing::default(),
        env: &RealEnv,
    };
    if setup.run().todo.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
