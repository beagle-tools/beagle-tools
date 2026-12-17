//! `beagle crew setup [--check]`: everything crew needs before its first
//! `beagle crew manager`, checked in order and, where it can, fixed after
//! asking. `--check` only reports (for scripts and `beagle doctor`). Every
//! step is idempotent: what is already in place is a `✓` line.
//!
//! ```text
//! crew.toml (offer a starter) ▶ claude ▶ beagle ▶ /crew skill ▶ gitleaks (offer brew)
//!   ▶ Rex ▶ watcher (offer install) ▶ gh login (warns of a repo with no gh_user)
//!   ▶ trust: manager folder, then each project
//!     (Claude Code's own prompt in this terminal, else in a crew window brought
//!      to the front; the user clicks, crew never does)
//!   ▶ summary + the next command
//! ```

mod clone;
mod env;
mod logins;
mod steps;

pub(crate) use env::run as run_cli;
pub use env::RealEnv;

use std::path::{Path, PathBuf};

use crate::lead::Timing;
use crate::ports::{Host, Rex, Scout};
use crate::state::StateDir;

/// What setup touches besides crew's own ports: the terminal, programs
/// on `PATH`, Homebrew, the `/crew` skill and the watcher service. Fakes
/// in tests.
pub trait SetupEnv {
    /// `$HOME`.
    fn home(&self) -> Option<PathBuf>;
    /// `program` on the login `PATH` (or the usual install folders).
    fn which(&self, program: &str) -> Option<PathBuf>;
    /// The `beagle` binary running this command ([`crate::system::own_beagle`]).
    fn own_beagle(&self) -> Option<PathBuf>;
    /// The first line `<program> --version` prints.
    fn version_of(&self, program: &Path) -> Option<String>;
    /// gitleaks, as brain writes find it.
    fn gitleaks(&self) -> Option<PathBuf>;
    /// Asks a yes/no question; Enter means yes.
    fn ask(&self, question: &str) -> bool;
    /// Prints one line.
    fn say(&self, line: &str);
    /// `brew install <formula>`.
    fn brew_install(&self, formula: &str) -> Result<(), String>;
    /// `beagle crew watch status`'s text.
    fn watcher_status(&self, state: &StateDir) -> Result<String, String>;
    /// `beagle crew watch install --config <config>`.
    fn install_watcher(&self, state: &StateDir, config: &Path) -> Result<String, String>;
    /// Whether the `/crew` skill in `home` matches this binary's.
    fn skill_current(&self, home: &Path) -> Result<bool, String>;
    /// `beagle crew skill install`.
    fn install_skill(&self, home: &Path) -> Result<(), String>;
}

/// Everything `setup` needs.
pub struct Setup<'a> {
    /// `--check`: report only, change nothing.
    pub check: bool,
    /// crew.toml.
    pub config_path: &'a Path,
    /// Crew's state folder.
    pub state: StateDir,
    /// Rex.
    pub rex: &'a dyn Rex,
    /// The machine.
    pub host: &'a dyn Host,
    /// Scout.
    pub scout: &'a dyn Scout,
    /// The crew Rex session's label.
    pub rex_label: String,
    /// Waits (the trust prompt's timeout).
    pub timing: Timing,
    /// The rest.
    pub env: &'a dyn SetupEnv,
}

impl std::fmt::Debug for Setup<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Setup")
            .field("check", &self.check)
            .field("config_path", &self.config_path)
            .finish_non_exhaustive()
    }
}

/// `beagle crew setup`'s arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    /// `--check`: report only.
    pub check: bool,
    /// `--config`.
    pub config: Option<std::ffi::OsString>,
}

/// Parses the arguments after `setup`.
pub(crate) fn parse(rest: &[std::ffi::OsString]) -> Result<crate::cli::Command, String> {
    let mut check = false;
    let config = crate::cli::flags_with_config("setup", rest, &mut [("--check", &mut check)])?;
    Ok(crate::cli::Command::Setup(Args { check, config }))
}

/// What setup found: what's left for the user, and how much it fixed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Each thing still to do: the step and what to run.
    pub todo: Vec<(String, String)>,
    /// Steps fixed in this run.
    pub fixed: usize,
}

/// The starter crew.toml: Claude Code's model aliases (always the
/// current models), no projects, no brains, every limit at its default.
pub fn starter_toml(claude: &Path) -> String {
    format!(
        "# crew.toml, written by `beagle crew setup`. Crew reads it and never changes it;\n\
         # every key: crew/README.md, \"Write crew.toml\". Check it: beagle crew config check\n\
         \n\
         # Absolute path: Rex windows don't use your interactive shell's PATH.\n\
         [runners.claude]\n\
         path = \"{}\"\n\
         \n\
         [roles.manager]   # the chat you talk to\n\
         model = \"sonnet\"\n\
         effort = \"medium\"\n\
         \n\
         [roles.lead]      # one per open scout project\n\
         model = \"opus\"\n\
         effort = \"high\"\n\
         \n\
         [roles.worker]    # a lead's subagents\n\
         model = \"haiku\"\n\
         \n\
         # A folder per scout project its lead runs in (otherwise: beagle crew start <p> --dir D):\n\
         # [projects.my-project]\n\
         # dir = \"~/code/my-project\"\n",
        claude.display()
    )
}

impl Setup<'_> {
    /// Runs every step in order; lines go to [`SetupEnv::say`].
    pub fn run(&self) -> Summary {
        let mut sum = Summary::default();
        let config = self.config_step(&mut sum);
        if let Some(config) = &config {
            self.claude_step(config, &mut sum);
        }
        self.beagle_step(&mut sum);
        self.skill_step(&mut sum);
        self.gitleaks_step(&mut sum);
        let rex = self.rex_step(&mut sum);
        if let Some(config) = &config {
            self.watcher_step(&mut sum);
            self.gh_login_step(config);
        }
        match (&config, rex) {
            (Some(config), true) => self.trust_steps(config, &mut sum),
            _ => self.say_skip("trust", "needs a valid crew.toml and Rex"),
        }
        self.summary(&sum);
        sum
    }

    pub(super) fn ok_line(&self, step: &str, text: &str) {
        self.env.say(&format!("✓ {step}: {text}"));
    }

    pub(super) fn fixed(&self, step: &str, text: &str, sum: &mut Summary) {
        self.env.say(&format!("✓ {step}: {text}"));
        sum.fixed += 1;
    }

    pub(super) fn todo(&self, step: &str, text: String, sum: &mut Summary) {
        self.env.say(&format!("✗ {step}: {text}"));
        sum.todo.push((step.to_owned(), text));
    }

    /// A warning: worth fixing, but nothing stops crew running.
    pub(super) fn warn(&self, step: &str, text: &str) {
        self.env.say(&format!("! {step}: {text}"));
    }

    pub(super) fn say_skip(&self, step: &str, why: &str) {
        self.env.say(&format!("· {step}: skipped ({why})"));
    }

    /// Asks, unless `--check` (then the answer is no).
    pub(super) fn offer(&self, question: &str) -> bool {
        !self.check && self.env.ask(question)
    }

    fn summary(&self, sum: &Summary) {
        self.env.say("");
        if sum.todo.is_empty() {
            let fixed = match sum.fixed {
                0 => "everything was already in place".to_owned(),
                n => format!("fixed {n} thing(s)"),
            };
            self.env.say(&format!(
                "Ready ({fixed}). Next: `beagle crew manager{}`",
                self.config_flag()
            ));
        } else {
            let n = sum.todo.len();
            self.env.say(&format!(
                "{n} thing(s) left, each with its command above; then `beagle crew setup{}` again",
                self.config_flag()
            ));
        }
    }
}
