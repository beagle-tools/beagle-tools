//! `beagle features`: list the tools and turn whole tools on or off.
//!
//! The list is `features.toml` (`beagle_utils::features`); this command is
//! its only writer, under `features.lock`, and `beagle serve` runs it for
//! the phone (`--json`), so both share one code path. Turning a tool off
//! flips the switch the gates read (the dispatcher refuses it, `beagle
//! help` hides it, agentd skips its jobs) and stops its background parts
//! (`steps.rs`); turning it on brings back exactly what off stopped.
//!
//! ```text
//! off: lock → plan → live work? (refuse unless --force) → steps → save
//! on:  lock → plan → save → steps (from <state>/<tool>.json)
//! sync: lock → every tool's steps for what the file says
//! ```

pub mod busy;
pub mod gate;
mod host;
pub mod idle;
mod lock;
pub mod parts;
mod show;
pub mod steps;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use beagle_utils::features::{self, document, Action, SwitchReport, Switches, FEATURES};

use parts::Paths;
use show::{actions, fail, print_json, report, step_line, table};
use steps::{plan_off, plan_on, Host, Record};

const HELP: &str = "\
beagle features — turn whole beagle tools on or off

Usage:
  beagle features [list] [--json]            every tool and whether it is on
  beagle features off <tool>… [--dry-run] [--force] [--json]
  beagle features on  <tool>… [--dry-run] [--json]
  beagle features sync [--dry-run] [--json]  make background parts match the list

An off tool refuses to run and is hidden from `beagle help`, its launchd
units are removed, its skills moved aside and its agentd jobs skipped; its
data is never deleted, and `on` brings back what off stopped. Off waits
for live work (agent runs, sandbox runs, crew sessions) unless --force.
Core tools (serve, server-mode) are always on. A tool's hard needs stay on
while it is on (crew needs scout), and turning it on turns them on too.
The list is ~/.config/beagle/features.toml ($XDG_CONFIG_HOME); after a
hand edit, `sync` applies it.

Options:
  --dry-run   say what would change, change nothing
  --force     off: go ahead even with live work (it is left to finish)
  --json      print the result as JSON (what `beagle serve` reads)
";

/// Where the list and the lock are, resolved once from the environment.
#[derive(Debug)]
struct Env {
    config: PathBuf,
    state: PathBuf,
    paths: Paths,
}

/// One parsed `beagle features` command.
#[derive(Debug, PartialEq, Eq)]
enum Cmd {
    Help,
    List { json: bool },
    Switch(Switch),
    Sync { dry_run: bool, json: bool },
}

#[derive(Debug, PartialEq, Eq)]
struct Switch {
    verb: Verb,
    tools: Vec<String>,
    dry_run: bool,
    json: bool,
}

/// `on`, or `off` with or without `--force`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verb {
    On,
    Off { force: bool },
}

/// Runs `beagle features` with the arguments after `features`.
pub fn run(args: &[OsString]) -> ExitCode {
    let cmd = match parse(args) {
        Ok(cmd) => cmd,
        Err(message) => {
            eprintln!("beagle features: {message} — run `beagle features --help`");
            return ExitCode::from(2);
        }
    };
    let (Some(config), Some(state)) = (features::path(), features::state_dir()) else {
        eprintln!("beagle features: no home directory (set HOME or XDG_CONFIG_HOME)");
        return ExitCode::FAILURE;
    };
    let Some(paths) = Paths::from_env(state.clone()) else {
        eprintln!("beagle features: no home directory (set HOME)");
        return ExitCode::FAILURE;
    };
    let env = Env {
        config,
        state,
        paths,
    };
    match cmd {
        Cmd::Help => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        Cmd::List { json } => list(&env, json),
        Cmd::Switch(s) => {
            let sources = busy::Sources::from_env(env.paths.home.clone());
            switch(&env, &s, &sources, &mut host::Child)
        }
        Cmd::Sync { dry_run, json } => sync(&env, dry_run, json, &mut host::Child),
    }
}

fn parse(args: &[OsString]) -> Result<Cmd, String> {
    let mut words = Vec::with_capacity(args.len());
    for a in args {
        words.push(a.to_str().ok_or("arguments must be UTF-8")?);
    }
    let (verb, rest) = match words.split_first() {
        None => return Ok(Cmd::List { json: false }),
        Some((verb, rest)) => (*verb, rest),
    };
    let (mut json, mut dry_run, mut force, mut tools) = (false, false, false, Vec::new());
    for w in rest {
        match *w {
            "--json" => json = true,
            "--dry-run" => dry_run = true,
            "--force" => force = true,
            "-h" | "--help" => return Ok(Cmd::Help),
            flag if flag.starts_with('-') => return Err(format!("unknown flag `{flag}`")),
            tool => tools.push(tool.to_owned()),
        }
    }
    match verb {
        "help" | "-h" | "--help" => Ok(Cmd::Help),
        "--json" if rest.is_empty() => Ok(Cmd::List { json: true }),
        "list" if !dry_run && !force && tools.is_empty() => Ok(Cmd::List { json }),
        "list" => Err("`list` takes only --json".to_owned()),
        "on" if force => Err("--force is only for `off`".to_owned()),
        "on" | "off" if tools.is_empty() => Err(format!("`{verb}` needs at least one tool")),
        "on" | "off" => Ok(Cmd::Switch(Switch {
            verb: if verb == "on" {
                Verb::On
            } else {
                Verb::Off { force }
            },
            tools,
            dry_run,
            json,
        })),
        "sync" if !force && tools.is_empty() => Ok(Cmd::Sync { dry_run, json }),
        "sync" => Err("`sync` takes only --dry-run and --json".to_owned()),
        other => Err(format!(
            "unknown command `{other}` (try list, on, off, sync)"
        )),
    }
}

fn list(env: &Env, json: bool) -> ExitCode {
    let switches = Switches::load(&env.config);
    if json {
        return print_json(&document(&switches));
    }
    print!("{}", table(&switches));
    for p in switches.problems() {
        eprintln!("beagle features: warning: {p}");
    }
    ExitCode::SUCCESS
}

/// Takes the lock unless this is a dry run (which only reads).
fn lock(env: &Env, dry_run: bool) -> Result<Option<lock::Lock>, String> {
    if dry_run {
        return Ok(None);
    }
    lock::take(&env.state)
        .map(Some)
        .map_err(|e| format!("could not lock {}: {e}", env.state.display()))
}

fn switch(env: &Env, s: &Switch, sources: &busy::Sources, host: &mut dyn Host) -> ExitCode {
    let on = s.verb == Verb::On;
    let _lock = match lock(env, s.dry_run) {
        Ok(lock) => lock,
        Err(message) => return fail(s.json, "internal", &message, ExitCode::FAILURE),
    };
    let mut switches = Switches::load(&env.config);
    let names: Vec<&str> = s.tools.iter().map(String::as_str).collect();
    let mut plan = match features::plan(&switches, on, &names) {
        Ok(plan) => plan,
        Err(refusal) => {
            let code = match refusal {
                features::Refusal::Unknown(_) => ExitCode::from(2),
                _ => ExitCode::FAILURE,
            };
            return fail(s.json, refusal.code(), &refusal.to_string(), code);
        }
    };
    let ids: Vec<&'static str> = plan.changes.iter().map(|f| f.id).collect();
    if let Verb::Off { force } = s.verb {
        if let Some(busy) = busy::refusal(&ids, sources) {
            if !force {
                return fail(s.json, "feature_busy", &busy, ExitCode::FAILURE);
            }
            plan.notes.push(format!("--force: {busy}"));
        }
    }
    for f in &plan.changes {
        switches.set(f, on);
    }
    let mut steps = Vec::new();
    if s.dry_run || on {
        // On: the tool must be on before its own install commands run.
        if !s.dry_run && !ids.is_empty() {
            if let Err(e) = switches.save(&env.config) {
                return fail(s.json, "internal", &e.to_string(), ExitCode::FAILURE);
            }
        }
        for id in &ids {
            steps.extend(tool_steps(env, id, on, s.dry_run, host));
        }
    } else {
        // Off: its own uninstall commands run while it is still on.
        for id in &ids {
            steps.extend(tool_steps(env, id, false, false, host));
        }
        if !ids.is_empty() {
            if let Err(e) = switches.save(&env.config) {
                return fail(s.json, "internal", &e.to_string(), ExitCode::FAILURE);
            }
        }
    }
    if s.json {
        return print_json(&SwitchReport {
            document: document(&switches),
            dry_run: s.dry_run,
            actions: actions(&plan, &steps),
        });
    }
    print!("{}", report(&plan, s.dry_run, &steps));
    ExitCode::SUCCESS
}

/// `sync`: every switchable tool's background parts made to match the
/// list (after a hand edit, or when doctor finds them drifted).
fn sync(env: &Env, dry_run: bool, json: bool, host: &mut dyn Host) -> ExitCode {
    let _lock = match lock(env, dry_run) {
        Ok(lock) => lock,
        Err(message) => return fail(json, "internal", &message, ExitCode::FAILURE),
    };
    let switches = Switches::load(&env.config);
    let steps: Vec<Action> = FEATURES
        .iter()
        .filter(|f| !f.core)
        .flat_map(|f| tool_steps(env, f.id, switches.is_on(f.id), dry_run, host))
        .collect();
    if json {
        return print_json(&SwitchReport {
            document: document(&switches),
            dry_run,
            actions: steps,
        });
    }
    for a in &steps {
        println!("{}", step_line(a));
    }
    println!(
        "{}",
        match (steps.is_empty(), dry_run) {
            (true, _) => "Everything already matches the list.",
            (false, true) => "(dry run, nothing changed)",
            (false, false) => "✓ background parts match the list.",
        }
    );
    ExitCode::SUCCESS
}

/// Works out and (unless `dry_run`) applies `tool`'s background steps,
/// keeping `<state>/<tool>.json` up to date.
fn tool_steps(env: &Env, tool: &str, on: bool, dry_run: bool, host: &mut dyn Host) -> Vec<Action> {
    let paths = &env.paths;
    let mut record = Record::load(paths, tool);
    let steps = if on {
        plan_on(tool, paths, &record)
    } else {
        plan_off(tool, paths)
    };
    if dry_run {
        return steps.iter().map(|s| s.dry(&paths.home)).collect();
    }
    let mut out: Vec<Action> = steps
        .iter()
        .map(|s| s.apply(host, paths, &mut record))
        .collect();
    if on {
        // A unit back by other means (its install, typed) needs nothing more.
        record
            .units
            .retain(|l| parts::unit(l).is_none_or(|u| !u.installed(paths)));
    }
    if let Err(message) = record.save(paths, tool) {
        out.push(Action {
            what: format!("record {tool}"),
            ok: false,
            message,
        });
    }
    out
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
