//! `beagle crew brain write` on the command line: its arguments, and the
//! run on the real ports.

use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;

use crate::cli::Command;
use crate::{brain, lead, PROGRAM};

/// What `beagle crew brain <anything but write>` says.
pub(crate) const EXPECTED: &str = "brain: expected `brain write --brain <name> <changes.json|->`";

/// `beagle crew brain write --help`: the usage and the changes format, so a
/// lead can write one without crew's docs at hand.
pub(crate) const HELP: &str = r###"beagle crew brain write --brain <name> <changes.json | ->

Run by a lead: notes into a brain its project may write, through crew's own
clone (gitleaks scan, commit, push, retry); one that can't land waits in the
outbox. <changes.json> (or stdin with `-`) is a JSON list:

  [{"path": "Retry budget.md", "kind": "add",
    "content": "---\ntitle: Retry budget\n---\n\n# Retry budget\n…",
    "hubs": [{"hub": "Tools.md", "summary": "how many retries a job gets"}]},
   {"path": "Cache.md", "kind": "update",
    "patch": {"heading": "## Details", "text": "…"},
    "base_sha256": "<optional: the note's sha256 you read>"}]

Paths are relative to the brain, `.md` only, no `..` or hidden parts. `hubs`
links each note from a hub note (added only when missing).
"###;

/// `brain write --brain <name> [--request] <changes.json|->`. No
/// `--config`: a lead uses the crew.toml crew gave it.
pub(crate) fn parse(rest: &[OsString]) -> Result<Command, String> {
    let (mut brain, mut request) = (None, None);
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy().into_owned();
        if text == "--help" || text == "-h" {
            return Ok(Command::BrainWriteHelp);
        }
        let mut value = |flag: &str| -> Result<String, String> {
            match text.strip_prefix(&format!("{flag}=")) {
                Some(v) => Ok(v.to_owned()),
                None => it
                    .next()
                    .map(|v| v.to_string_lossy().into_owned())
                    .ok_or(format!("{flag}: needs a value")),
            }
        };
        let slot = if text == "--brain" || text.starts_with("--brain=") {
            (&mut brain, value("--brain")?)
        } else if text == "--request" || text.starts_with("--request=") {
            (&mut request, value("--request")?)
        } else if text == "-" || !text.starts_with('-') {
            (&mut request, text.clone())
        } else {
            return Err(format!("brain write: unexpected `{text}`"));
        };
        if slot.0.replace(slot.1).is_some() {
            return Err("brain write: give one --brain and one changes file".to_owned());
        }
    }
    Ok(Command::BrainWrite {
        brain: brain.ok_or("brain write: give the brain, e.g. `--brain personal`")?,
        request: request.ok_or("brain write: give the changes file, or `-` for stdin")?,
    })
}

/// `beagle crew brain write`: reads the request, then lands it as the
/// lead running this command ([`lead::Crew::brain_write`]).
pub(crate) fn run(
    brain: &str,
    request: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    use std::io::Read as _;
    let text = if request == "-" {
        let mut t = String::new();
        io::stdin()
            .take(16 * 1024 * 1024)
            .read_to_string(&mut t)
            .map(|_| t)
    } else {
        std::fs::read_to_string(request)
    };
    let text = match text {
        Ok(t) => t,
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: read the changes ({request}): {e}");
            return ExitCode::FAILURE;
        }
    };
    crate::lifecycle(None, out, err, |crew| {
        let caller = match crew.brain_caller() {
            Ok(c) => c,
            Err(e) if crew.actor == lead::Actor::Lead => return Err(e),
            Err(_) => brain::Caller {
                project: String::new(),
                session: None,
                task: None,
            },
        };
        let changes = brain::parse_request(&text).map_err(|e| format!("brain_refused: {e}"))?;
        let scanner = brain::scan::Gitleaks::detect();
        let outcome = crew.brain_write(
            brain,
            &changes,
            &caller,
            &scanner,
            brain::BrainTiming::write(),
        )?;
        Ok(vec![format!(
            "brain {brain}: {}",
            brain::describe(&outcome)
        )])
    })
}

/// One line for a lead or the log.
pub fn describe(outcome: &brain::Outcome) -> String {
    match outcome {
        brain::Outcome::Pushed { commit, attempts } => format!(
            "written and pushed as {} ({attempts} push{})",
            commit.chars().take(12).collect::<String>(),
            if *attempts == 1 { "" } else { "es" }
        ),
        brain::Outcome::AlreadyUpstream => "already in the brain; nothing to write".to_owned(),
        brain::Outcome::Queued { id, reason } => format!(
            "NOT written yet ({reason}); queued in crew's brain outbox as {id}. The watcher \
             retries it every sweep (about 5 minutes); nothing more for you to do"
        ),
    }
}
