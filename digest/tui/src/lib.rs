//! `beagle digest` — day-based docs any agent job writes into.
//!
//! The store holds **collections** (one per job, e.g. `acme`); a
//! collection holds one **doc per day** (`<root>/acme/2026-12-22/`). A doc
//! is an `overview.md` plus one markdown file per **section** under
//! `sections/`, each with a small TOML header (title, tag, link). Jobs
//! write those files through the CLI; the TUI renders them and reloads
//! live while a job writes.
//!
//! Module layering (dependencies point strictly downward):
//!
//! ```text
//! run ──▶ cli
//!  └──▶ ui ──▶ store ──▶ model, front
//!        └──▶ beagle_tui (markdown, wrap, DocView, widgets, chrome)
//! ```

pub mod cli;
pub mod config;
pub mod error;
pub mod front;
pub mod model;
mod run;
pub mod store;
pub mod today;
pub mod ui;

pub use error::Error;

use std::ffi::OsString;
use std::process::ExitCode;

/// One line for `beagle help`.
pub const ABOUT: &str =
    "daily digests any agent job writes into: one titled doc per day, in sections";

/// The agent guide, printed by `beagle digest guide` so any agent, in any
/// directory, can learn the CLI, the on-disk format and the workflow.
pub const AGENT_GUIDE: &str = include_str!("../docs/AGENT_GUIDE.md");

/// Runs `beagle digest` with the arguments after `docs`.
pub fn run(args: Vec<OsString>) -> ExitCode {
    run::main(args)
}
