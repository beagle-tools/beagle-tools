//! `beagle`: one command for every beagle-tools tool.
//!
//! This binary dispatches. `beagle <tool> …` hands everything after the
//! tool's name to that tool's own `run`, so each tool keeps its own
//! commands, flags and TUI exactly as it would standalone. The few
//! commands about the binary itself — `update`, `version`, `doctor`,
//! `help`, `setup`, `events`, `features` — are answered here, before any
//! tool. A tool turned off (`beagle features off <tool>`) is refused here
//! (`features::gate`) and left out of `beagle help`.

mod doctor;
mod events;
mod features;
mod health;
mod help;
mod selfupdate;
mod setup;
mod shared;
mod tools;

use std::ffi::OsString;
use std::process::ExitCode;

use beagle_utils::features::Switches;
use features::gate::{self, Verdict};

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let Some(first) = args.next() else {
        print!("{}", help::text(&Switches::load_default()));
        return ExitCode::SUCCESS;
    };
    let rest: Vec<OsString> = args.collect();
    match first.to_str() {
        Some("help" | "-h" | "--help") => {
            let switches = Switches::load_default();
            if let Some(name) = rest.first().and_then(|a| a.to_str()) {
                return match tools::find(name) {
                    Some(tool) => gated(tool, vec![OsString::from("--help")], &switches),
                    None => unknown(name),
                };
            }
            print!("{}", help::text(&switches));
            ExitCode::SUCCESS
        }
        Some("-V" | "--version") => {
            selfupdate::print_version();
            ExitCode::SUCCESS
        }
        Some("version") => selfupdate::run_version(&rest),
        Some("update") => selfupdate::run_update(&rest),
        Some("doctor") if rest.is_empty() => doctor::run(),
        Some("doctor") => {
            eprintln!("beagle: `doctor` takes no arguments");
            ExitCode::from(2)
        }
        Some("setup") => setup::run(&rest),
        Some("events") => events::run(&rest),
        Some("features") => features::run(&rest),
        Some(name) => match tools::find(name) {
            Some(tool) => gated(tool, rest, &Switches::load_default()),
            None => unknown(name),
        },
        None => unknown(&first.to_string_lossy()),
    }
}

/// Runs `tool` with `args` unless it is turned off. `help` and `version`
/// mean the same in every tool, and an off tool refuses them too.
fn gated(tool: &tools::Tool, args: Vec<OsString>, switches: &Switches) -> ExitCode {
    // A switch's own step (`beagle rca agent uninstall` under `features`).
    let step = std::env::var_os(gate::STEP_ENV).is_some();
    match gate::check(tool.name, &args, switches) {
        Verdict::Run => {}
        _ if step => {}
        Verdict::Quiet => return ExitCode::SUCCESS,
        Verdict::Idle => features::idle::until_on(tool.name),
        Verdict::Refuse(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    }
    match shared::shared(&args) {
        Some(shared::Shared::Help) => (tool.run)(vec![OsString::from("--help")]),
        Some(shared::Shared::Version) => {
            println!("{}", shared::version_line(tool.name));
            ExitCode::SUCCESS
        }
        None => (tool.run)(args),
    }
}

fn unknown(name: &str) -> ExitCode {
    eprintln!("beagle: unknown command `{name}` — run `beagle help` for the list");
    ExitCode::from(2)
}
