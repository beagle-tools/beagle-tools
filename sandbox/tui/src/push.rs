//! The sandbox as a phone push source: a run that starts, stops blocked,
//! finishes or fails becomes one record in
//! `$XDG_STATE_HOME/beagle/events/sandbox.jsonl`, which `beagle serve`
//! follows and pushes to the Beagle app (`docs/serve-push.md` at the repo
//! root is the contract, section "Sandbox").
//!
//! The runner calls [`notify`] once at start and once at each stop
//! (`sandbox/docs/design.md`, "Stop reasons", step 4). The record carries
//! the sandbox id, its attempt, the plan's title and one short line: the
//! reason in plain words and the next step. Never a credential, a log or a
//! diff; a summary the agent wrote is scrubbed ([`scrub`]) and cut.
//! `killed` (Matt stopped it) sends nothing. A run gets at most one record
//! per kind per attempt ([`append_once`]), so a runner that stops twice
//! doesn't push twice. Best effort: never fails or delays the run, and
//! `BEAGLE_EVENTS=0` turns it off.

use std::io;
use std::path::Path;

use beagle_utils::events::{self, Kind, Record};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use crate::stop::StopReason;

/// The tool name in records and the spool's file name.
pub const TOOL: &str = "sandbox";

/// A run started (or resumed).
pub const STARTED: &str = "started";
/// A run stopped and needs Matt: `blocked_auth`, `critical_command`,
/// `agent_blocked` or `no_progress`.
pub const BLOCKED: &str = "blocked";
/// A run finished its plan (`done`).
pub const DONE: &str = "done";
/// A run hit a limit or crashed: `budget`, `timeout`, or the runner died.
pub const FAILED: &str = "failed";

/// The sandbox's events, in the order the app lists them.
pub const CATALOG: [Kind; 4] = [
    Kind {
        kind: BLOCKED,
        label: "A run is blocked (needs you)",
        default: true,
        sound: true,
    },
    Kind {
        kind: DONE,
        label: "A run is done",
        default: true,
        sound: false,
    },
    Kind {
        kind: FAILED,
        label: "A run hit a limit or crashed",
        default: true,
        sound: true,
    },
    Kind {
        kind: STARTED,
        label: "A run starts",
        default: false,
        sound: false,
    },
];

/// A summary the agent wrote is cut to this many characters.
pub const MAX_SUMMARY_CHARS: usize = 120;

/// The run a record is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run<'a> {
    /// The sandbox id (`fix-retry-3f9a`): safe in a URL path and a command.
    pub id: &'a str,
    /// The attempt, from 1; a resume bumps it.
    pub attempt: u32,
    /// The plan's `title`.
    pub plan_title: &'a str,
    /// The repo as `owner/name`, for the first PR's URL; `None` if unknown.
    pub repo: Option<&'a str>,
}

/// What happened to the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event<'a> {
    /// The runner started the loop.
    Started,
    /// The run stopped for `reason`. `summary` is the stop's own line
    /// (`stop.json`'s `summary`, or the runner's detail), when there is
    /// one; `prs` are the draft PRs' numbers, stack order.
    Stopped {
        /// Why it stopped.
        reason: StopReason,
        /// One line on why, from the agent or the runner.
        summary: Option<&'a str>,
        /// The run's draft PRs.
        prs: &'a [u64],
    },
    /// The runner itself failed (a panic, podman gone) before it could
    /// decide a stop reason.
    Crashed {
        /// One line on what failed.
        summary: Option<&'a str>,
    },
}

/// The app link for a sandbox: `beagle://sandbox/<id>`.
#[must_use]
pub fn link(id: &str) -> String {
    format!("beagle://sandbox/{id}")
}

/// The record for `event` on `run` at `now`, or `None` when the phone
/// should hear nothing (`killed`).
#[must_use]
pub fn record(run: &Run<'_>, event: Event<'_>, now: OffsetDateTime) -> Option<Record> {
    let id = run.id;
    let (kind, body) = match event {
        Event::Started => (STARTED, format!("{}\nAttempt {}.", plan(run), run.attempt)),
        Event::Stopped {
            reason,
            summary,
            prs,
        } => match reason {
            StopReason::Killed => return None,
            StopReason::Done => (DONE, done_body(run, prs)),
            StopReason::Budget | StopReason::Timeout => (FAILED, stopped_body(reason, summary, id)),
            StopReason::BlockedAuth
            | StopReason::CriticalCommand
            | StopReason::AgentBlocked
            | StopReason::NoProgress => (BLOCKED, stopped_body(reason, summary, id)),
        },
        Event::Crashed { summary } => (
            FAILED,
            line(
                "The runner crashed",
                summary,
                &format!("read the run's logs, then `beagle sandbox resume {id}`"),
            ),
        ),
    };
    Some(Record {
        v: events::VERSION,
        id: uuid::Uuid::new_v4().to_string(),
        time: now
            .replace_nanosecond(0)
            .ok()
            .and_then(|t| t.format(&Rfc3339).ok())
            .unwrap_or_default(),
        tool: TOOL.to_owned(),
        kind: kind.to_owned(),
        project: id.to_owned(),
        project_title: plan(run),
        task: Some(format!("attempt-{}", run.attempt)),
        task_title: None,
        title: format!("Sandbox · {kind}"),
        subtitle: id.to_owned(),
        body,
        link: link(id),
        rex: None,
    })
}

/// Writes the record for `event` on `run` to the real spool, once per
/// kind per attempt: what the runner calls at start and at each stop.
pub fn notify(run: &Run<'_>, event: Event<'_>) {
    if let Some(record) = record(run, event, OffsetDateTime::now_utc()) {
        emit(events::dir().as_deref(), &record);
    }
}

/// Appends `record` to its spool in `dir`, fire and forget: off with
/// `BEAGLE_EVENTS=0` or without a `dir`, once per kind per attempt, and
/// every failure is silent.
pub fn emit(dir: Option<&Path>, record: &Record) {
    if !events::enabled() {
        return;
    }
    if let Some(dir) = dir {
        let _ = append_once(dir, record);
    }
}

/// Appends `record` to its spool in `dir` unless the spool (or its rotated
/// copy) already holds one of the same kind for the same sandbox and
/// attempt. Returns whether it wrote.
///
/// # Errors
/// The I/O error from the append.
pub fn append_once(dir: &Path, record: &Record) -> io::Result<bool> {
    let spool = events::spool(dir, &record.tool);
    let seen = [events::rotated(&spool), spool].iter().any(|path| {
        std::fs::read_to_string(path).is_ok_and(|text| {
            text.lines()
                .filter_map(|l| serde_json::from_str::<Record>(l).ok())
                .any(|r| {
                    r.tool == record.tool
                        && r.project == record.project
                        && r.task == record.task
                        && r.kind == record.kind
                })
        })
    });
    if seen {
        return Ok(false);
    }
    events::append(dir, record)?;
    Ok(true)
}

/// The plan's title, or the sandbox id when it has none. A title that is
/// a plan name goes as is: the id, sent unscrubbed, is made from it, and
/// [`scrub`] would take a long one with digits for a credential.
fn plan(run: &Run<'_>) -> String {
    if crate::plan::valid_name(run.plan_title) {
        return run.plan_title.to_owned();
    }
    match scrub(run.plan_title, MAX_SUMMARY_CHARS).as_str() {
        "" => run.id.to_owned(),
        t => t.to_owned(),
    }
}

/// `done`: the plan, how many draft PRs, and the first one's URL.
fn done_body(run: &Run<'_>, prs: &[u64]) -> String {
    let count = match prs.len() {
        0 => "No PRs".to_owned(),
        1 => "1 draft PR".to_owned(),
        n => format!("{n} draft PRs"),
    };
    let first = match (run.repo, prs.first()) {
        (Some(repo), Some(n)) if valid_repo(repo) => {
            format!("\nhttps://github.com/{repo}/pull/{n}")
        }
        _ => String::new(),
    };
    format!("{}\n{count}.{first}", plan(run))
}

/// A blocked or failed stop: the reason in plain words, the stop's own
/// line, and the next step.
fn stopped_body(reason: StopReason, summary: Option<&str>, id: &str) -> String {
    let resume = format!("`beagle sandbox resume {id}`");
    let (what, next) = match reason {
        StopReason::BlockedAuth => (
            "Needs a login",
            format!("sign in again (`beagle sandbox auth status`), then {resume}"),
        ),
        StopReason::CriticalCommand => (
            "Stopped at a forbidden command",
            format!("read the checkpoint, fix the plan, then {resume}"),
        ),
        StopReason::AgentBlocked => (
            "The agent needs a decision",
            format!("read the checkpoint, answer in the plan, then {resume}"),
        ),
        StopReason::NoProgress => (
            "No progress in 3 iterations",
            format!("read the checkpoint, then {resume} or drop it"),
        ),
        StopReason::Budget => (
            "Hit its spend or iteration limit",
            format!("raise the plan's Budget, then {resume}"),
        ),
        StopReason::Timeout => (
            "Hit its time limit",
            format!("raise the plan's Budget, then {resume}"),
        ),
        StopReason::Done | StopReason::Killed => ("Stopped", resume),
    };
    line(what, summary, &next)
}

/// `What: summary.\nNext: step.` (`What.` without a summary).
fn line(what: &str, summary: Option<&str>, next: &str) -> String {
    let summary = summary.map(|s| scrub(s, MAX_SUMMARY_CHARS));
    match summary.as_deref() {
        Some(s) if !s.is_empty() => {
            let s = s.trim_end_matches('.');
            format!("{what}: {s}.\nNext: {next}.")
        }
        _ => format!("{what}.\nNext: {next}."),
    }
}

/// Whether `repo` is a plain `owner/name`.
fn valid_repo(repo: &str) -> bool {
    let mut parts = repo.split('/');
    let ok = |p: Option<&str>| {
        p.is_some_and(|p| {
            !p.is_empty()
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
    };
    ok(parts.next()) && ok(parts.next()) && parts.next().is_none()
}

/// `text` made safe and short for a lock screen: terminal escapes and
/// newlines gone, anything that looks like a credential replaced with
/// `[redacted]`, long paths and URLs cut to their last two parts, and the
/// whole cut to `max` characters with `…`.
#[must_use]
pub fn scrub(text: &str, max: usize) -> String {
    let plain = events::strip_terminal(text);
    let mut words: Vec<String> = Vec::new();
    let mut hide_next = false;
    for word in plain.split_whitespace() {
        if hide_next {
            hide_next = false;
            words.push("[redacted]".to_owned());
            continue;
        }
        if word.eq_ignore_ascii_case("bearer") {
            hide_next = true;
            words.push(word.to_owned());
            continue;
        }
        words.push(scrub_word(word));
    }
    let joined = words.join(" ");
    if joined.chars().count() <= max {
        return joined;
    }
    let mut out: String = joined.chars().take(max.saturating_sub(1)).collect();
    out.truncate(out.trim_end().len());
    out.push('…');
    out
}

/// One word of [`scrub`].
fn scrub_word(word: &str) -> String {
    if let Some((key, value)) = word.split_once(['=', ':']) {
        let key = key.to_ascii_lowercase();
        let secret_key = ["token", "secret", "password", "passwd", "key", "auth"]
            .iter()
            .any(|k| key.ends_with(k));
        if secret_key && !value.is_empty() && !key.starts_with("http") {
            return format!("{}=[redacted]", &word[..key.len()]);
        }
    }
    let bare = word.trim_matches(|c: char| "\"'`()[]{},;".contains(c));
    if looks_secret(bare) {
        return "[redacted]".to_owned();
    }
    if bare.chars().count() > 40 && bare.contains('/') {
        let parts: Vec<&str> = bare.trim_end_matches('/').rsplit('/').take(2).collect();
        return format!(
            "…/{}",
            parts.iter().rev().copied().collect::<Vec<_>>().join("/")
        );
    }
    word.to_owned()
}

/// Whether `word` looks like a credential: a known token prefix, a JWT, or
/// a long run of letters and digits with no path or sentence shape.
fn looks_secret(word: &str) -> bool {
    const PREFIXES: [&str; 11] = [
        "ghp_",
        "gho_",
        "ghs_",
        "ghu_",
        "ghr_",
        "github_pat_",
        "sk-",
        "xox",
        "AKIA",
        "ASIA",
        "eyJ",
    ];
    if PREFIXES.iter().any(|p| word.starts_with(p)) && word.len() >= 16 {
        return true;
    }
    let charset = word
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '=' | '/'));
    let digit = word.chars().any(|c| c.is_ascii_digit());
    let upper = word.chars().any(|c| c.is_ascii_uppercase());
    let lower = word.chars().any(|c| c.is_ascii_lowercase());
    if !charset || !digit || word.starts_with('/') {
        return false;
    }
    // A long base64 run (an AWS secret key has slashes), or a shorter
    // letters-and-digits run that isn't a path.
    (word.len() >= 32 && upper && lower)
        || (word.len() >= 24 && (upper || lower) && word.matches('/').count() < 2)
}

#[cfg(test)]
#[path = "push/tests.rs"]
mod tests;
