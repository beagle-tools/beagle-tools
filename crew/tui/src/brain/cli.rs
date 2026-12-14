//! `beagle crew brain write|ls|show` on the command line: their
//! arguments, and the run on the real ports.

use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;

use super::read::Read;
use crate::cli::Command;
use crate::{brain, lead, PROGRAM};

/// What `beagle crew brain <anything else>` says.
pub(crate) const EXPECTED: &str = "brain: expected `brain write --brain <name> <changes.json|->`, \
     `brain ls --brain <name> [--query <words>]` or `brain show --brain <name> <note>`";

/// `beagle crew brain …`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Brain {
    /// `write --brain <name> <changes.json|->`: a lead's notes into a brain.
    Write {
        /// The `[[brains]]` name.
        brain: String,
        /// The request file, or `-` for stdin.
        request: String,
    },
    /// `ls --brain <name> [--query <words>]`: its notes and hubs.
    Ls {
        /// The `[[brains]]` name.
        brain: String,
        /// Only notes holding every word.
        query: Option<String>,
    },
    /// `show --brain <name> <note>`: one note's text.
    Show {
        /// The `[[brains]]` name.
        brain: String,
        /// Its path or title.
        note: String,
    },
    /// `--help` of one of them.
    Help(&'static str),
}

/// `beagle crew brain ls|show --help`.
pub(crate) const READ_HELP: &str = r"beagle crew brain ls --brain <name> [--query <words>]
beagle crew brain show --brain <name> <note>

Run by a lead: read a brain its project may write (crew.toml [projects.<p>]
brains), from crew's own copy of the brain repo, fetched first.

  ls     every note, Home and hubs first (marked [home], [hub]), each with its
         title and a short excerpt; --query keeps the notes holding every
         word (path, title or text), each with the line that matched
  show   one note's whole text, by path (`Topic.md`, `area/Topic.md`) or
         title, with its sha256 (an update's `base_sha256`)

Search before you write: update an existing note rather than adding a
near-duplicate, and link a new note from a hub `ls` marks.
";

/// `brain <write|ls|show> …` (the words after `brain`).
pub(crate) fn parse(rest: &[OsString]) -> Result<Command, String> {
    let verb = rest.first().map(|a| a.to_string_lossy().into_owned());
    let brain = match verb.as_deref() {
        Some("write") => write(&rest[1..])?,
        Some(v @ ("ls" | "show")) => read(v, &rest[1..])?,
        _ => return Err(EXPECTED.to_owned()),
    };
    Ok(Command::Brain(brain))
}

/// `ls --brain <name> [--query Q]` and `show --brain <name> <note…>` (the
/// note's words are joined, so an unquoted `Retry budget.md` works).
fn read(verb: &str, rest: &[OsString]) -> Result<Brain, String> {
    let (mut brain, mut query, mut words) = (None, None, Vec::new());
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy().into_owned();
        if text == "--help" || text == "-h" {
            return Ok(Brain::Help(READ_HELP));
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
        let (slot, v) = if text == "--brain" || text.starts_with("--brain=") {
            (&mut brain, value("--brain")?)
        } else if verb == "ls" && (text == "--query" || text.starts_with("--query=")) {
            (&mut query, value("--query")?)
        } else if verb == "show" && !text.starts_with('-') {
            words.push(text);
            continue;
        } else {
            return Err(format!("brain {verb}: unexpected `{text}`"));
        };
        if slot.replace(v).is_some() {
            return Err(format!("brain {verb}: give each flag once"));
        }
    }
    let brain = brain.ok_or(format!(
        "brain {verb}: give the brain, e.g. `--brain personal`"
    ))?;
    if verb == "ls" {
        return Ok(Brain::Ls { brain, query });
    }
    if words.is_empty() {
        return Err("brain show: give the note, by path (`Topic.md`) or title".to_owned());
    }
    Ok(Brain::Show {
        brain,
        note: words.join(" "),
    })
}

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
fn write(rest: &[OsString]) -> Result<Brain, String> {
    let (mut brain, mut request) = (None, None);
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy().into_owned();
        if text == "--help" || text == "-h" {
            return Ok(Brain::Help(HELP));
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
    Ok(Brain::Write {
        brain: brain.ok_or("brain write: give the brain, e.g. `--brain personal`")?,
        request: request.ok_or("brain write: give the changes file, or `-` for stdin")?,
    })
}

/// `beagle crew brain …` on the real ports.
pub(crate) fn run(command: &Brain, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    match command {
        Brain::Help(text) => {
            let _ = out.write_all(text.as_bytes());
            ExitCode::SUCCESS
        }
        Brain::Write { brain, request } => run_write(brain, request, out, err),
        Brain::Ls { brain, query } => run_read(
            brain,
            Read::List {
                query: query.as_deref(),
            },
            out,
            err,
        ),
        Brain::Show { brain, note } => run_read(brain, Read::Show { note }, out, err),
    }
}

/// `brain ls|show`, as the lead running this command
/// ([`lead::Crew::brain_read`]).
fn run_read(brain: &str, read: Read<'_>, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    crate::lifecycle(None, out, err, |crew| {
        let caller = crew.brain_caller()?;
        crew.brain_read(brain, &caller, read)
    })
}

/// `beagle crew brain write`: reads the request, then lands it as the
/// lead running this command ([`lead::Crew::brain_write`]).
fn run_write(brain: &str, request: &str, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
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
