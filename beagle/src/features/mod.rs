//! `beagle features`: list the tools and turn whole tools on or off.
//!
//! The list is `features.toml` (`beagle_utils::features`); this command is
//! its only writer, under `features.lock`, and `beagle serve` runs it for
//! the phone (`--json`), so both share one code path. Turning a tool off
//! here flips the switch the gates read: the dispatcher refuses it and
//! `beagle help` hides it. Stopping its background parts is task 04's.

pub mod gate;
mod lock;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use beagle_utils::features::{
    self, document, Action, ErrorBody, ErrorDetail, Plan, SwitchReport, Switches, FEATURES,
};

const HELP: &str = "\
beagle features — turn whole beagle tools on or off

Usage:
  beagle features [list] [--json]            every tool and whether it is on
  beagle features off <tool>… [--dry-run] [--force] [--json]
  beagle features on  <tool>… [--dry-run] [--json]

An off tool refuses to run and is hidden from `beagle help`; its data is
never deleted. Core tools (serve, server-mode) are always on. A tool's hard
needs stay on while it is on (crew needs scout), and turning it on turns
them on too. The list is ~/.config/beagle/features.toml ($XDG_CONFIG_HOME).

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
}

/// One parsed `beagle features` command.
#[derive(Debug, PartialEq, Eq)]
enum Cmd {
    Help,
    List { json: bool },
    Switch(Switch),
}

#[derive(Debug, PartialEq, Eq)]
struct Switch {
    on: bool,
    tools: Vec<String>,
    dry_run: bool,
    json: bool,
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
    let env = Env { config, state };
    match cmd {
        Cmd::Help => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        Cmd::List { json } => list(&env, json),
        Cmd::Switch(s) => switch(&env, &s),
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
        // TODO(beagle-feature-switches task 04): refuse `off` while the
        // tool has live work (agent/sandbox runs, crew sessions) unless
        // --force. Nothing is stopped yet, so there is nothing to refuse.
        "on" | "off" => Ok(Cmd::Switch(Switch {
            on: verb == "on",
            tools,
            dry_run,
            json,
        })),
        other => Err(format!("unknown command `{other}` (try list, on, off)")),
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

/// The `beagle features` table.
fn table(switches: &Switches) -> String {
    let rows: Vec<[String; 4]> = FEATURES
        .iter()
        .map(|f| {
            let state = match (f.core, switches.is_on(f.id)) {
                (true, _) => "core",
                (false, true) => "on",
                (false, false) => "off",
            };
            let needs = f.needs.iter().map(|n| (*n).to_owned());
            let soft = f.uses.iter().map(|u| format!("·{u}"));
            let users = features::needed_by(f.id).chain(features::used_by(f.id));
            [
                f.id.to_owned(),
                state.to_owned(),
                needs.chain(soft).collect::<Vec<_>>().join(" "),
                users.map(|u| u.id).collect::<Vec<_>>().join(", "),
            ]
        })
        .collect();
    let head = ["TOOL", "STATE", "NEEDS", "USED BY"].map(str::to_owned);
    let width = |i: usize| {
        rows.iter()
            .chain([&head])
            .map(|r| r[i].chars().count())
            .max()
            .unwrap_or(0)
    };
    let (w0, w1, w2) = (width(0), width(1), width(2));
    let mut out = String::new();
    for r in std::iter::once(&head).chain(&rows) {
        let line = format!("{:w0$}  {:w1$}  {:w2$}  {}", r[0], r[1], r[2], r[3]);
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out.push_str("(· = soft: works without it, but some parts need it)\n");
    out
}

fn switch(env: &Env, s: &Switch) -> ExitCode {
    // A dry run only reads; the lock is for writers.
    let _lock = if s.dry_run {
        None
    } else {
        match lock::take(&env.state) {
            Ok(lock) => Some(lock),
            Err(e) => {
                let message = format!("could not lock {}: {e}", env.state.display());
                return fail(s.json, "internal", &message, ExitCode::FAILURE);
            }
        }
    };
    let mut switches = Switches::load(&env.config);
    let names: Vec<&str> = s.tools.iter().map(String::as_str).collect();
    let plan = match features::plan(&switches, s.on, &names) {
        Ok(plan) => plan,
        Err(refusal) => {
            let code = match refusal {
                features::Refusal::Unknown(_) => ExitCode::from(2),
                _ => ExitCode::FAILURE,
            };
            return fail(s.json, refusal.code(), &refusal.to_string(), code);
        }
    };
    for f in &plan.changes {
        switches.set(f, s.on);
    }
    if !s.dry_run && !plan.changes.is_empty() {
        if let Err(e) = switches.save(&env.config) {
            return fail(s.json, "internal", &e.to_string(), ExitCode::FAILURE);
        }
    }
    if s.json {
        return print_json(&SwitchReport {
            document: document(&switches),
            dry_run: s.dry_run,
            actions: actions(&plan),
        });
    }
    print!("{}", report(&plan, s.dry_run));
    ExitCode::SUCCESS
}

/// The plan as steps for `--json`: its notes, then one per switched tool.
fn actions(plan: &Plan) -> Vec<Action> {
    let word = if plan.on { "on" } else { "off" };
    let notes = plan.notes.iter().map(|n| Action {
        what: "note".to_owned(),
        ok: true,
        message: n.clone(),
    });
    let changes = plan.changes.iter().map(|f| Action {
        what: format!("{} {word}", f.id),
        ok: true,
        message: format!("{} is {word}", f.id),
    });
    notes.chain(changes).collect()
}

/// What `on`/`off` prints for a person.
fn report(plan: &Plan, dry_run: bool) -> String {
    let word = if plan.on { "on" } else { "off" };
    let mut lines: Vec<String> = plan.notes.iter().map(|n| format!("→ {n}")).collect();
    let ids: Vec<&str> = plan.changes.iter().map(|f| f.id).collect();
    lines.push(if ids.is_empty() {
        "Nothing to change.".to_owned()
    } else if dry_run {
        format!(
            "Would turn {word}: {} (dry run, nothing changed)",
            ids.join(", ")
        )
    } else if plan.on {
        format!("✓ {} on.", ids.join(", "))
    } else {
        let verb = if ids.len() == 1 { "is" } else { "are" };
        format!(
            "✓ {} {verb} off. Data is kept.\n  Turn back on with `beagle features on {}`.",
            ids.join(", "),
            ids.join(" ")
        )
    });
    lines.join("\n") + "\n"
}

fn print_json(value: &impl serde::Serialize) -> ExitCode {
    match serde_json::to_string_pretty(value) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("beagle features: could not write JSON: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Prints `message` (as an error body on stdout with `--json`, so the
/// caller always gets JSON) and returns `code`.
fn fail(json: bool, error: &str, message: &str, code: ExitCode) -> ExitCode {
    if json {
        let body = ErrorBody {
            error: ErrorDetail {
                code: error.to_owned(),
                message: message.to_owned(),
            },
        };
        // The exit code already says it failed; a JSON error is extra.
        let _ = print_json(&body);
    }
    eprintln!("beagle features: {message}");
    code
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
