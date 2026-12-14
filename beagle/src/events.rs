//! `beagle events emit`: writes one event to a tool's spool
//! (`$XDG_STATE_HOME/beagle/events/<tool>.jsonl`) for `beagle serve` to
//! push to the phone. It is how a tool with no crate here sends events:
//! today Rex, through a Claude Code hook in a Rex session
//! (`docs/serve-push.md`, "Rex").

use std::ffi::OsString;
use std::io::Read as _;
use std::process::ExitCode;

use beagle_serve::push::emit::{self, Emit};
use beagle_utils::events;

/// The most of stdin `--body -` reads; only the tail is kept anyway.
const MAX_STDIN_BYTES: u64 = 1 << 20;

const HELP: &str = "\
beagle events — write phone-notification events for `beagle serve`

Usage:
  beagle events emit --tool <tool> --kind <kind> --project <id> [options]

Options:
  --tool <tool>            the tool (rex)
  --kind <kind>            one of the tool's kinds (rex: blocked, done, notification;
                           working records state only and never pushes)
  --project <id>           the project id (rex: the session id, `session:…`)
  --project-title <name>   the project's name (rex: the session name)
  --task-title <name>      the task's name (rex: the tab or window name)
  --title <text>           the bold line (default `<Tool> · <project title>`)
  --subtitle <text>        the second line (default by kind, e.g. `■ Needs you: <tab>`)
  --body <text>|-          the body; `-` reads stdin. Escape codes are stripped
                           and only the last 1,000 characters are kept
  --link <url>             where tapping goes (rex default
                           `beagle://rex/sessions/<session id>`)
  --rex-block-id <id>      rex: the output block (`block:…`)
  --rex-host <label>       rex: which machine sent it

BEAGLE_EVENTS=0 checks the arguments but writes nothing. A tool turned off
with `beagle features off <tool>` gets nothing written either (exit 0).

Example:
  printf 'Allow edit to src/lib.rs?' | beagle events emit --tool rex \\
    --kind blocked --project session:01a251ad --project-title api \\
    --task-title tests --body -
";

/// Runs `beagle events` with the arguments after `events`.
pub fn run(args: &[OsString]) -> ExitCode {
    let args: Vec<String> = match args.iter().map(|a| a.clone().into_string()).collect() {
        Ok(args) => args,
        Err(_) => return usage("arguments must be UTF-8"),
    };
    match args.first().map(String::as_str) {
        None | Some("help" | "-h" | "--help") => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        Some("emit") if args[1..].iter().any(|a| a == "-h" || a == "--help") => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        Some("emit") => emit_cmd(&args[1..]),
        Some(other) => usage(&format!("unknown command `{other}` (try `emit`)")),
    }
}

fn emit_cmd(args: &[String]) -> ExitCode {
    let e = match parse(args, &mut std::io::stdin()) {
        Ok(e) => e,
        Err(message) => return usage(&message),
    };
    // Hooks call this; an off tool's events are dropped without a word, so
    // the hook never fails or prints (`beagle features off <tool>`).
    if !beagle_utils::features::Switches::load_default().is_on(&e.tool) {
        return ExitCode::SUCCESS;
    }
    let record = match emit::record_now(e) {
        Ok(record) => record,
        Err(message) => return usage(&message),
    };
    if !events::enabled() {
        return ExitCode::SUCCESS;
    }
    let Some(dir) = events::dir() else {
        eprintln!("beagle events: no home directory for the event spool");
        return ExitCode::FAILURE;
    };
    match events::append(&dir, &record) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("beagle events: could not write {}: {e}", dir.display());
            ExitCode::FAILURE
        }
    }
}

fn usage(message: &str) -> ExitCode {
    eprintln!("beagle events: {message} — run `beagle events --help`");
    ExitCode::from(2)
}

/// `emit`'s flags (`--flag value` or `--flag=value`), with `--body -`
/// read from `stdin`.
///
/// # Errors
/// An unknown flag, a flag without its value, or a missing required one.
fn parse(args: &[String], stdin: &mut impl std::io::Read) -> Result<Emit, String> {
    let mut e = Emit::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if arg.starts_with("--") => (flag, Some(value.to_owned())),
            _ => (arg.as_str(), None),
        };
        let mut value = || {
            inline
                .clone()
                .or_else(|| it.next().cloned())
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag {
            "--tool" => e.tool = value()?,
            "--kind" => e.kind = value()?,
            "--project" => e.project = value()?,
            "--project-title" => e.project_title = value()?,
            "--task-title" => e.task_title = Some(value()?),
            "--title" => e.title = Some(value()?),
            "--subtitle" => e.subtitle = Some(value()?),
            "--body" => e.body = value()?,
            "--link" => e.link = Some(value()?),
            "--rex-block-id" => e.rex_block = Some(value()?),
            "--rex-host" => e.rex_host = Some(value()?),
            other => return Err(format!("unknown flag `{other}`")),
        }
    }
    for (flag, given) in [
        ("--tool", &e.tool),
        ("--kind", &e.kind),
        ("--project", &e.project),
    ] {
        if given.is_empty() {
            return Err(format!("{flag} is required"));
        }
    }
    if e.body == "-" {
        let mut bytes = Vec::new();
        stdin
            .take(MAX_STDIN_BYTES)
            .read_to_end(&mut bytes)
            .map_err(|err| format!("could not read the body from stdin: {err}"))?;
        e.body = String::from_utf8_lossy(&bytes).into_owned();
    }
    Ok(e)
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;
