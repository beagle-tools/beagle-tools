//! `beagle crew brain write`: a lead's notes into a brain, without
//! conflicts or leaks (`crew/docs/design.md`, "Brains";
//! `crew/docs/research/brains.md`, the protocol and the experiment behind
//! it).
//!
//! ```text
//! lead ──▶ brain write --brain B changes.json
//!   role = lead? B in [projects.<p>] brains? paths inside B, .md, no `..`? gitleaks installed?
//!   brain/<repo>.lock (flock, capped wait)  in crew's own clone brain/clone/<repo>/
//!   attempt 1..=N:
//!     fetch ▶ reset --hard origin/main ▶ re-apply the changes (idempotent:
//!     hub links only when missing, `updated:` = the latest date) ▶ no symlinks
//!     ▶ nothing changed? → "already upstream" ▶ add + gitleaks on the staged
//!     paths (a hit → reset, `brain.refused`, nothing kept) ▶ commit those
//!     paths ▶ push → ok: `brain.write`; rejected: backoff + jitter, again
//!   gave up ──▶ brain/outbox/<id>.json (`brain.outbox`), retried every sweep
//! ```
//!
//! Git never merges note text: every attempt starts from the newest
//! `origin/main` and re-applies the request, which is what survived the
//! concurrent-write experiment (60 notes, 0 conflicts).

pub mod apply;
pub(crate) mod cli;
pub(crate) mod git;
mod land;
pub mod outbox;
pub mod read;
pub mod scan;
mod view;
mod write;

use serde::{Deserialize, Serialize};

pub use cli::describe;
pub use write::{BrainTiming, Caller, Outcome};

/// The most changes one write may carry.
pub const MAX_CHANGES: usize = 50;

/// The largest note text one change may carry, in bytes.
pub const MAX_NOTE_BYTES: usize = 256 * 1024;

/// What a change does to its note.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A new note (`content`). Already there with the same text: nothing
    /// to do; with other text: a conflict.
    Add,
    /// An existing note: its whole text (`content`) or one section
    /// (`patch`).
    Update,
}

impl Kind {
    /// `add` or `update`, for the commit subject.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Update => "update",
        }
    }
}

/// One section of a note, replaced (or appended when the note has no
/// such heading yet).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Patch {
    /// The heading line, e.g. `## Details`.
    pub heading: String,
    /// The section's new text, below the heading.
    pub text: String,
}

/// A line to add to a hub note: `- [[<note>]] — <summary>`, unless the hub
/// already links the note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HubLink {
    /// The hub's path, relative to the brain.
    pub hub: String,
    /// One line about the note.
    pub summary: String,
}

/// One note to add or update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    /// The note's path, relative to the brain (`Topic.md`, `area/Topic.md`).
    pub path: String,
    /// `add` or `update`.
    pub kind: Kind,
    /// The note's whole text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// One section to replace (`update` only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<Patch>,
    /// `update` only: the SHA-256 (hex) of the text the lead read (the
    /// whole note for `content`, the section's text for `patch`). When the
    /// note moved on since, crew answers `brain_conflict` instead of
    /// overwriting someone else's edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_sha256: Option<String>,
    /// Hub links to add.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hubs: Vec<HubLink>,
}

/// The request file: a list of changes, or `{"changes": [...]}`.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RequestFile {
    List(Vec<Change>),
    Object {
        #[serde(default)]
        changes: Vec<Change>,
    },
}

/// Parses and checks a request (`changes.json`). Every problem is a line
/// the lead can act on.
pub fn parse_request(text: &str) -> Result<Vec<Change>, String> {
    let file: RequestFile = serde_json::from_str(text).map_err(|e| {
        format!(
            "the changes are not valid JSON ({e}); expected a list of \
             {{path, kind: add|update, content | patch, hubs}}"
        )
    })?;
    let changes = match file {
        RequestFile::List(c) | RequestFile::Object { changes: c } => c,
    };
    validate(&changes)?;
    Ok(changes)
}

/// Checks the changes before anything is touched.
pub fn validate(changes: &[Change]) -> Result<(), String> {
    if changes.is_empty() {
        return Err("no changes: give at least one note".to_owned());
    }
    if changes.len() > MAX_CHANGES {
        return Err(format!(
            "{} changes; one write takes at most {MAX_CHANGES}",
            changes.len()
        ));
    }
    let mut seen: Vec<&str> = Vec::new();
    for c in changes {
        check_path(&c.path)?;
        if seen.contains(&c.path.as_str()) {
            return Err(format!("{}: listed twice; one change per note", c.path));
        }
        seen.push(&c.path);
        match (c.kind, &c.content, &c.patch) {
            (Kind::Add | Kind::Update, Some(_), None) | (Kind::Update, None, Some(_)) => {}
            (Kind::Add, _, _) => {
                return Err(format!(
                    "{}: `add` takes the note's `content` (no `patch`)",
                    c.path
                ))
            }
            (Kind::Update, _, _) => {
                return Err(format!(
                    "{}: `update` takes either `content` (the whole note) or `patch`",
                    c.path
                ))
            }
        }
        if c.kind == Kind::Add && c.base_sha256.is_some() {
            return Err(format!("{}: `base_sha256` is for `update` only", c.path));
        }
        if let Some(sha) = &c.base_sha256 {
            if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(format!("{}: `base_sha256` must be 64 hex digits", c.path));
            }
        }
        if let Some(text) = &c.content {
            check_text(&c.path, text)?;
        }
        if let Some(p) = &c.patch {
            check_heading(&c.path, &p.heading)?;
            check_text(&c.path, &p.text)?;
        }
        for h in &c.hubs {
            check_path(&h.hub)?;
            if h.hub == c.path {
                return Err(format!("{}: a note can't be its own hub", c.path));
            }
            if changes.iter().any(|o| o.path == h.hub) {
                return Err(format!(
                    "{}: hub {} is also changed in this write; put the link in its text",
                    c.path, h.hub
                ));
            }
            if h.summary.trim().is_empty()
                || h.summary.contains(['\n', '\r'])
                || h.summary.chars().count() > 200
                || h.summary.contains("[[")
                || h.summary.contains("]]")
            {
                return Err(format!(
                    "{}: hub summary for {} must be one line of text (at most 200 characters, \
                     no wikilinks)",
                    c.path, h.hub
                ));
            }
        }
    }
    Ok(())
}

/// A note path inside the brain: relative, no `.`/`..`/hidden parts, no
/// backslashes or control characters, ending in `.md`.
pub fn check_path(path: &str) -> Result<(), String> {
    let bad = |why: &str| Err(format!("path `{}`: {why}", crate::names::clean(path, 120)));
    if path.is_empty() || path.len() > 240 {
        return bad("must be 1 to 240 characters");
    }
    if path.starts_with('/') || path.starts_with('~') {
        return bad("must be relative to the brain");
    }
    if path.contains('\\') || path.chars().any(char::is_control) {
        return bad("no backslashes or control characters");
    }
    for part in path.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return bad("no empty, `.` or `..` parts");
        }
        if part.starts_with('.') {
            return bad("no hidden files or folders");
        }
    }
    let Some(stem) = path.rsplit('/').next().and_then(|f| f.strip_suffix(".md")) else {
        return bad("only Markdown notes (`.md`)");
    };
    if stem.trim().is_empty() || stem.contains(['[', ']', '|', '#', '^']) {
        return bad("the file name can't be a wikilink target (`[`, `]`, `|`, `#`, `^`)");
    }
    Ok(())
}

fn check_heading(path: &str, heading: &str) -> Result<(), String> {
    let hashes = heading.chars().take_while(|c| *c == '#').count();
    if !(1..=6).contains(&hashes)
        || !heading[hashes..].starts_with(' ')
        || heading.trim().len() <= hashes
        || heading.contains(['\n', '\r'])
    {
        return Err(format!(
            "{path}: patch heading must be one Markdown heading line, e.g. `## Details`"
        ));
    }
    Ok(())
}

fn check_text(path: &str, text: &str) -> Result<(), String> {
    if text.len() > MAX_NOTE_BYTES {
        return Err(format!("{path}: longer than {MAX_NOTE_BYTES} bytes"));
    }
    if text.contains('\0') {
        return Err(format!("{path}: contains a NUL byte"));
    }
    if apply::has_conflict_markers(text) {
        return Err(format!("{path}: contains git conflict markers"));
    }
    // An inline allow comment would switch the secret scan off for its line.
    if text.to_ascii_lowercase().contains("gitleaks:allow") {
        return Err(format!(
            "{path}: contains `gitleaks:allow`, which would skip the secret scan"
        ));
    }
    let fm = apply::frontmatter(text);
    if text.starts_with("---\n") && fm.is_none() {
        return Err(format!("{path}: frontmatter has no closing `---`"));
    }
    if let Some((fm, _)) = fm {
        if fm.lines().filter(|l| l.starts_with("updated:")).count() > 1 {
            return Err(format!("{path}: frontmatter has more than one `updated:`"));
        }
    }
    Ok(())
}

/// The note's title: frontmatter `title:`, else its file name.
pub fn title(path: &str, text: Option<&str>) -> String {
    let from_fm = text
        .and_then(apply::frontmatter)
        .and_then(|(fm, _)| {
            fm.lines()
                .find_map(|l| l.strip_prefix("title:"))
                .map(|t| t.trim().trim_matches(['"', '\'']).to_owned())
        })
        .filter(|t| !t.is_empty());
    let name = from_fm.unwrap_or_else(|| apply::stem(path).to_owned());
    crate::names::clean(&name, 80)
}

/// The commit subject: `<brain>: add|update <Title>` (`(+N more)` when the
/// write carries several notes).
pub fn subject(brain: &str, changes: &[Change]) -> String {
    let first = &changes[0];
    let text = first.content.as_deref();
    let more = if changes.len() > 1 {
        format!(" (+{} more)", changes.len() - 1)
    } else {
        String::new()
    };
    format!(
        "{brain}: {} {}{more}",
        first.kind.as_str(),
        title(&first.path, text)
    )
}
