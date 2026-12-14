//! `beagle crew brain ls` and `brain show`: a lead reads a brain its
//! project may write, so it can search before it writes and link a new
//! note from a hub that exists (`crew/docs/design.md`, "Brains").
//!
//! ```text
//! lead ──▶ brain ls --brain B [--query Q] | brain show --brain B <note>
//!   role = lead? B in [projects.<p>] brains?
//!   brain/<repo>.lock (the lock writes hold)  in crew's own clone brain/clone/<repo>/
//!     fetch + reset to origin/main (a failed fetch: crew's last copy, said so)
//!     read every `.md` note under the brain's folder (no hidden parts, no symlinks)
//!   unlock ──▶ lines: relative paths, titles, hub marks, short excerpts or one
//!              note's text; control and bidi characters stripped, capped, and
//!              never an absolute path
//! ```
//!
//! Reads go through the same allowlist as writes: a lead reads exactly the
//! brains it may write (no separate read list; see the README's "Brain
//! reads"). Brain text is data for the lead, like any other text it reads.

use std::path::Path;
use std::time::Duration;

use serde_json::json;

use super::apply::{frontmatter, stem};
use super::git::Clone;
use super::land::{brain_dir, lock, repo_key};
use super::view::order;
pub use super::view::{find, list, sanitize, show};
use super::write::Caller;
use crate::config::Brain;
use crate::lead::{Actor, Crew};
use crate::names::clean;

/// The most notes one read loads.
pub const MAX_NOTES: usize = 5000;

/// The most bytes of note text one read loads (notes past it are listed by
/// path only).
pub const MAX_BYTES: usize = 64 * 1024 * 1024;

/// A note larger than this is listed but not read.
pub const MAX_NOTE: u64 = 1024 * 1024;

/// Lines `brain ls` prints without a query.
pub const MAX_LISTED: usize = 200;

/// Lines `brain ls --query` prints.
pub const MAX_MATCHES: usize = 50;

/// Characters in an excerpt.
pub const EXCERPT: usize = 140;

/// Bytes of a note `brain show` prints.
pub const MAX_SHOW: usize = 64 * 1024;

/// How deep the walk goes below the brain's folder.
const MAX_DEPTH: usize = 12;

/// How long a read waits for a write holding crew's clone.
const LOCK_WAIT: Duration = Duration::from_secs(30);

/// What a lead asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Read<'a> {
    /// `brain ls [--query Q]`.
    List {
        /// Only notes holding every word of it.
        query: Option<&'a str>,
    },
    /// `brain show <note>`: by path or title.
    Show {
        /// The note.
        note: &'a str,
    },
}

/// What a note is in its brain's structure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The root `Home` (or `index`) note, which links the hubs.
    Home,
    /// A hub (map of content): linked from Home, or tagged `hub`/`moc`.
    Hub,
    /// Any other note.
    Note,
}

/// One note, as read from crew's clone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// Its path relative to the brain (`Topic.md`, `area/Topic.md`).
    pub path: String,
    /// Frontmatter `title:`, else the file name.
    pub title: String,
    /// Home, hub or note.
    pub role: Role,
    /// Its text; `None` when it was too big to read.
    pub text: Option<String>,
}

/// A brain as crew's clone holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// The brain's name.
    pub brain: String,
    /// The clone's commit, short.
    pub commit: String,
    /// Whether the fetch before the read worked.
    pub fresh: bool,
    /// Every note, sorted: Home, hubs, then the rest, each by path.
    pub notes: Vec<Note>,
    /// Notes left out (past [`MAX_NOTES`]).
    pub skipped: usize,
}

impl Crew<'_> {
    /// `beagle crew brain ls|show --brain <name>`: the lead's own project
    /// must list `brain` in its writable brains. Lines for the lead, or a
    /// refusal it can act on. Audited as `brain.read` (never the query or
    /// any note text).
    pub fn brain_read(
        &self,
        brain: &str,
        caller: &Caller,
        read: Read<'_>,
    ) -> Result<Vec<String>, String> {
        let op = match read {
            Read::List { .. } => "ls",
            Read::Show { .. } => "show",
        };
        let refuse = |reason: &str, message: String| {
            self.audit(
                "brain.read",
                &caller.project,
                caller.session.as_deref(),
                "refused",
                json!({ "brain": clean(brain, 40), "op": op, "reason": reason }),
            );
            Err(format!("brain_refused: {message}"))
        };
        if self.actor != Actor::Lead {
            return refuse(
                "role",
                format!(
                    "only a lead reads brains through crew (from its own session); a {} may not",
                    self.actor.as_str()
                ),
            );
        }
        let allowed = self.config.writable_brains(&caller.project);
        let Some(target) = allowed.iter().find(|b| b.name == brain) else {
            let names: Vec<&str> = allowed.iter().map(|b| b.name.as_str()).collect();
            return refuse(
                "allowlist",
                format!(
                    "project `{}` may not read the brain `{}` (crew.toml [projects.{}] brains{})",
                    caller.project,
                    clean(brain, 40),
                    caller.project,
                    if names.is_empty() {
                        ": none".to_owned()
                    } else {
                        format!(": {}", names.join(", "))
                    }
                ),
            );
        };
        let snap = match snapshot(&self.state, target) {
            Ok(s) => s,
            Err(e) => return refuse("unavailable", e),
        };
        let lines = match read {
            Read::List { query } => Ok(list(&snap, query)),
            Read::Show { note } => show(&snap, note),
        };
        self.audit(
            "brain.read",
            &caller.project,
            caller.session.as_deref(),
            if lines.is_ok() { "ok" } else { "error" },
            json!({ "brain": target.name, "op": op, "fresh": snap.fresh, "notes": snap.notes.len() }),
        );
        lines
    }
}

/// Fetches crew's clone of `brain` (under the lock writes hold) and reads
/// every note in it. Errors never carry a local path or git's own text.
pub fn snapshot(state: &crate::state::StateDir, brain: &Brain) -> Result<Snapshot, String> {
    let key = repo_key(&brain.remote);
    let held = match lock(state, &key, LOCK_WAIT) {
        Ok(Some(l)) => l,
        Ok(None) => {
            return Err(format!(
                "a brain write held crew's copy of `{}` for {}s; try again in a minute",
                brain.name,
                LOCK_WAIT.as_secs()
            ))
        }
        Err(_) => return Err("crew's state folder can't be locked".to_owned()),
    };
    let dir = state
        .dir("brain/clone")
        .map_err(|_| "crew's state folder can't be written".to_owned())?
        .join(&key);
    let clone = Clone::open(dir, &brain.remote).map_err(|_| {
        format!(
            "crew could not clone the repo of the brain `{}`; check `[[brains]] remote` and \
             your access to it",
            brain.name
        )
    })?;
    let fresh = clone.reset_to_origin().is_ok();
    if !fresh {
        let target = format!("origin/{}", super::git::BRANCH);
        if clone
            .git(&["rev-parse", "--verify", "--quiet", &target])
            .is_err()
            || clone.clean().is_err()
        {
            return Err(format!(
                "crew could not fetch the repo of the brain `{}` and has no copy of it yet",
                brain.name
            ));
        }
    }
    let commit = clone
        .git(&["rev-parse", "--short", "HEAD"])
        .map(|s| s.trim().to_owned())
        .unwrap_or_default();
    let (root, _) = brain_dir(brain, &clone).map_err(|e| clean(&e, 200))?;
    let (mut notes, skipped) = walk(&root);
    drop(held);
    mark_roles(&mut notes);
    notes.sort_by(|a, b| {
        order(a.role)
            .cmp(&order(b.role))
            .then_with(|| a.path.cmp(&b.path))
    });
    Ok(Snapshot {
        brain: brain.name.clone(),
        commit,
        fresh,
        notes,
        skipped,
    })
}

/// Every `.md` note under `root`: no hidden parts, no symlinks, at most
/// [`MAX_NOTES`] notes and [`MAX_BYTES`] of text. `(notes, skipped)`.
pub fn walk(root: &Path) -> (Vec<Note>, usize) {
    let mut notes = Vec::new();
    let (mut skipped, mut bytes) = (0, 0_usize);
    let mut stack = vec![(root.to_path_buf(), String::new(), 0_usize)];
    while let Some((dir, prefix, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            let rel = format!("{prefix}{name}");
            if meta.is_dir() {
                if depth < MAX_DEPTH {
                    stack.push((entry.path(), format!("{rel}/"), depth + 1));
                }
                continue;
            }
            if !meta.is_file() || super::check_path(&rel).is_err() {
                continue;
            }
            if notes.len() >= MAX_NOTES {
                skipped += 1;
                continue;
            }
            let len = usize::try_from(meta.len()).unwrap_or(usize::MAX);
            let text = (meta.len() <= MAX_NOTE && bytes.saturating_add(len) <= MAX_BYTES)
                .then(|| std::fs::read(entry.path()).ok())
                .flatten()
                .map(|b| String::from_utf8_lossy(&b).into_owned());
            bytes = bytes.saturating_add(text.as_ref().map_or(0, String::len));
            let title = super::title(&rel, text.as_deref());
            notes.push(Note {
                path: rel,
                title,
                role: Role::Note,
                text,
            });
        }
    }
    (notes, skipped)
}

/// Marks the root `Home` (or `index`) note, the notes it links, and notes
/// tagged `hub` or `moc` in their frontmatter.
fn mark_roles(notes: &mut [Note]) {
    let home = notes.iter().position(|n| {
        !n.path.contains('/') && matches!(stem(&n.path).to_lowercase().as_str(), "home" | "index")
    });
    let mut hubs: Vec<usize> = Vec::new();
    if let Some(h) = home {
        if let Some(text) = notes[h].text.clone() {
            for target in wikilinks(&text) {
                if let Some(i) = resolve_link(notes, &target).filter(|i| *i != h) {
                    hubs.push(i);
                }
            }
        }
        notes[h].role = Role::Home;
    }
    for (i, n) in notes.iter_mut().enumerate() {
        if n.role == Role::Note && (hubs.contains(&i) || tagged_hub(n.text.as_deref())) {
            n.role = Role::Hub;
        }
    }
}

/// Whether the frontmatter tags the note (or types it) `hub` or `moc`.
fn tagged_hub(text: Option<&str>) -> bool {
    let Some((fm, _)) = text.and_then(frontmatter) else {
        return false;
    };
    let mut in_tags = false;
    for line in fm.lines() {
        let lower = line.trim().to_lowercase();
        let value = if let Some(v) = lower
            .strip_prefix("tags:")
            .or_else(|| lower.strip_prefix("type:"))
        {
            in_tags = lower.starts_with("tags:");
            v.to_owned()
        } else if in_tags && lower.starts_with('-') {
            lower[1..].to_owned()
        } else {
            in_tags = false;
            continue;
        };
        if value
            .split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'))
            .any(|w| w == "hub" || w == "moc")
        {
            return true;
        }
    }
    false
}

/// The targets of `[[target]]`, `[[target|alias]]` and `[[target#heading]]`.
fn wikilinks(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("]]") else {
            break;
        };
        let inner = &after[..end];
        let target = inner.split(['|', '#', '^']).next().unwrap_or("").trim();
        if !target.is_empty() && !target.contains('\n') {
            out.push(target.to_owned());
        }
        rest = &after[end + 2..];
    }
    out
}

/// The note a wikilink target names: its path without `.md`, or its file
/// name, ignoring case.
fn resolve_link(notes: &[Note], target: &str) -> Option<usize> {
    let t = target.trim_end_matches(".md").to_lowercase();
    notes
        .iter()
        .position(|n| n.path.trim_end_matches(".md").to_lowercase() == t)
        .or_else(|| notes.iter().position(|n| stem(&n.path).to_lowercase() == t))
}
