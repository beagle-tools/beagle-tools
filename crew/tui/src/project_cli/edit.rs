//! A change to one `[projects.<slug>]` table, made in place: only that
//! table's keys change, and every comment, blank line and other table
//! stays byte for byte. The new file is loaded and validated before it
//! replaces the old one.
//!
//! ```text
//! change(target, Change) ──▶ user or manager? ──▶ key in KEYS? ──▶ slug
//!   ──▶ locks/crew-toml.lock ──▶ read (through a symlink) ──▶ toml_edit
//!   ──▶ <dir>/.<name>.<pid>.tmp (the file's mode) ──▶ config::load(tmp)
//!         problems ─▶ tmp removed, every problem, the file untouched
//!         none     ─▶ rename over the file
//!   ──▶ audit `config.project` {slug, action, key, value} (ok or refused)
//! ```

use std::fs::{self, OpenOptions, Permissions};
use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

use serde_json::json;
use toml_edit::{Array, DocumentMut, Item, Table, TableLike, Value};

use crate::config::{self, Config};
use crate::lead::Actor;
use crate::state::StateDir;
use crate::{audit, names};

/// The `[projects.<slug>]` keys this command changes. The rest of
/// crew.toml (roles, tool rules, limits, merge rights) is the user's.
pub const KEYS: &[&str] = &["repo", "dir", "brains"];

/// One of [`KEYS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// `repo`: `<owner>/<name>` or a git URL.
    Repo,
    /// `dir`: the lead's folder, absolute or `~/…`.
    Dir,
    /// `brains`: `[[brains]]` names the lead may write.
    Brains,
}

impl Key {
    /// `word` as a key this command may change, or why not.
    pub fn parse(word: &str) -> Result<Self, String> {
        match word {
            "repo" => Ok(Self::Repo),
            "dir" => Ok(Self::Dir),
            "brains" => Ok(Self::Brains),
            "merge_on_green" => Err(format!(
                "merge_on_green: merge rights are the user's; this command changes only {}, \
                 and the user edits the rest of crew.toml",
                KEYS.join(", ")
            )),
            other => Err(format!(
                "`{other}`: this command changes only {}; every other key is the user's to \
                 edit in crew.toml",
                KEYS.join(", ")
            )),
        }
    }

    /// Its name in crew.toml.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Repo => "repo",
            Self::Dir => "dir",
            Self::Brains => "brains",
        }
    }
}

/// A change to `[projects.<slug>]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// `add <slug>`: a new table; refused when it exists.
    Add {
        /// The scout project.
        slug: String,
        /// `--repo`.
        repo: Option<String>,
        /// `--dir`.
        dir: Option<String>,
        /// `--brains`.
        brains: Vec<String>,
    },
    /// `set <slug> <key> <value>`.
    Set {
        /// The scout project.
        slug: String,
        /// Checked against [`KEYS`] when it runs.
        key: String,
        /// For `brains`, a comma list (`""` clears it).
        value: String,
    },
    /// `unset <slug> <key>`.
    Unset {
        /// The scout project.
        slug: String,
        /// Checked against [`KEYS`] when it runs.
        key: String,
    },
}

impl Change {
    /// The project it changes.
    pub fn slug(&self) -> &str {
        match self {
            Self::Add { slug, .. } | Self::Set { slug, .. } | Self::Unset { slug, .. } => slug,
        }
    }

    /// `add`, `set` or `unset`.
    pub fn verb(&self) -> &'static str {
        match self {
            Self::Add { .. } => "add",
            Self::Set { .. } => "set",
            Self::Unset { .. } => "unset",
        }
    }
}

/// Where a change lands and who asks.
#[derive(Debug, Clone, Copy)]
pub struct Target<'a> {
    /// The crew.toml (a symlink is followed and kept).
    pub path: &'a Path,
    /// Crew's state folder: the lock and the audit log.
    pub state: &'a StateDir,
    /// Who runs it.
    pub actor: Actor,
    /// Unix seconds, for the audit line.
    pub now: i64,
}

/// `brains` as typed: a comma list, blanks dropped (`""` is none).
pub fn brain_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Only the user and the manager change or read projects through crew:
/// never a lead, the watcher or a sweep. Audited as `limit.refused`.
pub fn allowed(t: &Target<'_>, slug: &str, verb: &str) -> Result<(), String> {
    if matches!(t.actor, Actor::User | Actor::Manager) {
        return Ok(());
    }
    let mut line = audit::Line::new(
        t.now,
        "limit.refused",
        "refused",
        audit::ActorView::of(t.actor),
    );
    slug.clone_into(&mut line.project);
    line.detail = json!({ "limit": "role", "verb": format!("project {verb}") });
    let _ = audit::append(t.state, &line);
    Err(format!(
        "a {} may not run `beagle crew project {verb}`; ask the user or the manager",
        t.actor.as_str()
    ))
}

/// Makes `change` to the crew.toml at `t.path`, or leaves it as it was
/// and returns every problem. `Ok` is the line to print.
pub fn change(t: &Target<'_>, change: &Change) -> Result<String, Vec<String>> {
    allowed(t, change.slug(), change.verb()).map_err(|e| vec![e])?;
    let result = apply(t, change);
    let mut line = audit::Line::new(
        t.now,
        "config.project",
        if result.is_ok() { "ok" } else { "refused" },
        audit::ActorView::of(t.actor),
    );
    change.slug().clone_into(&mut line.project);
    line.config = Some(t.path.display().to_string());
    line.detail = detail(change);
    if let Err(problems) = &result {
        line.detail["problems"] = json!(problems.len());
    }
    let _ = audit::append(t.state, &line);
    result?;
    let slug = change.slug();
    Ok(match change {
        Change::Add { .. } => format!(
            "{}: added [projects.{slug}]; `beagle crew start {slug}` starts its lead",
            t.path.display()
        ),
        Change::Set { key, .. } => format!("{}: set projects.{slug}.{key}", t.path.display()),
        Change::Unset { key, .. } => format!("{}: unset projects.{slug}.{key}", t.path.display()),
    })
}

/// The audit detail: what changed, values included (repo names and
/// folders, never secrets).
fn detail(change: &Change) -> serde_json::Value {
    match change {
        Change::Add {
            slug,
            repo,
            dir,
            brains,
        } => json!({ "slug": slug, "action": "add", "repo": repo, "dir": dir, "brains": brains }),
        Change::Set { slug, key, value } => {
            json!({ "slug": slug, "action": "set", "key": key, "value": value })
        }
        Change::Unset { slug, key } => json!({ "slug": slug, "action": "unset", "key": key }),
    }
}

/// Checks, edits and replaces the file under the crew-toml lock.
fn apply(t: &Target<'_>, change: &Change) -> Result<(), Vec<String>> {
    let one = |e: String| vec![e];
    let key = match change {
        Change::Set { key, .. } | Change::Unset { key, .. } => Some(Key::parse(key).map_err(one)?),
        Change::Add { .. } => None,
    };
    names::check_slug(change.slug()).map_err(one)?;
    let _lock = t
        .state
        .lock("crew-toml")
        .map_err(|e| one(format!("lock crew-toml: {e}")))?;
    let real = fs::canonicalize(t.path).map_err(|e| one(format!("read: {e}")))?;
    let text = fs::read_to_string(&real).map_err(|e| one(format!("read: {e}")))?;
    let new = edit(&text, change, key).map_err(one)?;
    replace(&real, &new)
}

/// `text` with `change` made: only the project's table is touched.
fn edit(text: &str, change: &Change, key: Option<Key>) -> Result<String, String> {
    let current = config::parse(text).map_err(|p| p.join("; "))?;
    let mut doc: DocumentMut = text.parse().map_err(|e| format!("parse: {e}"))?;
    let slug = change.slug();
    match (change, key) {
        (
            Change::Add {
                repo, dir, brains, ..
            },
            _,
        ) => {
            if current.projects.contains_key(slug) {
                return Err(format!(
                    "[projects.{slug}] is already in crew.toml; change it with \
                     `beagle crew project set {slug} <key> <value>`"
                ));
            }
            if repo.is_none() && dir.is_none() {
                return Err(format!(
                    "projects.{slug}: needs --repo OWNER/NAME (crew clones it into the work \
                     root) or --dir PATH (a folder of the user's)"
                ));
            }
            let mut table = Table::new();
            for (k, v) in [(Key::Repo, repo), (Key::Dir, dir)] {
                if let Some(v) = v {
                    table.insert(k.as_str(), Item::Value(value(&current, k, v)?));
                }
            }
            if !brains.is_empty() {
                let v = value(&current, Key::Brains, &brains.join(","))?;
                table.insert("brains", Item::Value(v));
            }
            projects_mut(&mut doc)?.insert(slug, Item::Table(table));
        }
        (Change::Set { value: v, .. }, Some(k)) => {
            let v = value(&current, k, v)?;
            set_keeping_decor(entry_mut(&mut doc, slug)?, k.as_str(), v);
        }
        (Change::Unset { .. }, Some(k)) => {
            entry_mut(&mut doc, slug)?.remove(k.as_str());
        }
        (_, None) => return Err("no key given".to_owned()),
    }
    Ok(doc.to_string())
}

/// `text` as `key`'s value, checked: a repo crew can clone, a `dir` that
/// is absolute or under `~`, brains crew.toml defines.
fn value(config: &Config, key: Key, text: &str) -> Result<Value, String> {
    match key {
        Key::Repo if crate::workdir::clone_url(text).is_none() => Err(format!(
            "repo: `{text}` is not <owner>/<name> or a git URL crew can clone"
        )),
        Key::Dir if !(Path::new(text).is_absolute() || text == "~" || text.starts_with("~/")) => {
            Err(format!(
                "dir: `{text}` must be an absolute path or start with ~/"
            ))
        }
        Key::Repo | Key::Dir => Ok(Value::from(text.trim())),
        Key::Brains => {
            let list = brain_list(text);
            let known: Vec<&str> = config.brains.iter().map(|b| b.name.as_str()).collect();
            if let Some(bad) = list.iter().find(|b| !known.contains(&b.as_str())) {
                return Err(format!(
                    "brains: `{bad}` is not a [[brains]] name in crew.toml (known: {})",
                    if known.is_empty() {
                        "none".to_owned()
                    } else {
                        known.join(", ")
                    }
                ));
            }
            Ok(Value::Array(
                list.iter().map(String::as_str).collect::<Array>(),
            ))
        }
    }
}

/// The `projects` table, made (as `[projects.*]` headers only) when
/// crew.toml has none.
fn projects_mut(doc: &mut DocumentMut) -> Result<&mut dyn TableLike, String> {
    let root = doc.as_table_mut();
    if !root.contains_key("projects") {
        let mut t = Table::new();
        t.set_implicit(true);
        root.insert("projects", Item::Table(t));
    }
    root.get_mut("projects")
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| "crew.toml's `projects` is not a table".to_owned())
}

/// `[projects.<slug>]`, which must exist.
fn entry_mut<'d>(doc: &'d mut DocumentMut, slug: &str) -> Result<&'d mut dyn TableLike, String> {
    doc.get_mut("projects")
        .and_then(Item::as_table_like_mut)
        .and_then(|p| p.get_mut(slug))
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| {
            format!(
                "no [projects.{slug}] in crew.toml; add it with \
                 `beagle crew project add {slug} --repo OWNER/NAME`"
            )
        })
}

/// Sets `key`, keeping the old value's spacing and trailing comment and
/// the key's place (and the comments above it).
fn set_keeping_decor(table: &mut dyn TableLike, key: &str, mut new: Value) {
    match table.get_mut(key) {
        Some(item) => {
            if let Some(old) = item.as_value() {
                *new.decor_mut() = old.decor().clone();
            }
            *item = Item::Value(new);
        }
        None => {
            table.insert(key, Item::Value(new));
        }
    }
}

/// Writes `text` beside `real` with its mode, loads it, and renames it
/// over `real` only when it loads with no problems.
fn replace(real: &Path, text: &str) -> Result<(), Vec<String>> {
    let one = |e: String| vec![e];
    let (Some(dir), Some(name)) = (real.parent(), real.file_name()) else {
        return Err(one(format!("{}: not a file", real.display())));
    };
    let tmp = dir.join(format!(
        ".{}.{}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));
    let mode = fs::metadata(real).map_or(0o600, |m| m.permissions().mode() & 0o7777);
    let _ = fs::remove_file(&tmp);
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&tmp)
        .and_then(|mut f| f.write_all(text.as_bytes()).and_then(|()| f.sync_all()))
        .and_then(|()| fs::set_permissions(&tmp, Permissions::from_mode(mode)));
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(one(format!("write {}: {e}", tmp.display())));
    }
    if let Err(problems) = config::load(&tmp) {
        let _ = fs::remove_file(&tmp);
        return Err(problems);
    }
    fs::rename(&tmp, real).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        one(format!("replace {}: {e}", real.display()))
    })
}
