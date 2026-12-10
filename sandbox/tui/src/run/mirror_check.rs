//! Checks what the agent wrote under `<run>/scout/` before the host
//! mirror copies any of it ([`super::mirror`]). The agent is not trusted:
//! only `project.md`, `log.md` and `tasks/NN-slug.md`, regular files only
//! (no symlinks), each under a size cap, and frontmatter that matches
//! scout's own schema. Scout rejects unknown frontmatter keys, so a file
//! with one would break `beagle scout` for the whole store; it is skipped
//! instead.

use std::fs;
use std::path::Path;

use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

/// The biggest `project.md` or task file copied.
pub(crate) const MAX_FILE: u64 = 256 * 1024;
/// The biggest `log.md` read; the mirror keeps its last lines.
pub(crate) const MAX_LOG: u64 = 2 * 1024 * 1024;
/// The most task files copied.
pub(crate) const MAX_TASKS: usize = 200;

/// The project's statuses, as scout spells them.
const PROJECT_STATUSES: [&str; 5] = ["planning", "active", "paused", "done", "dropped"];
/// A task's statuses.
const TASK_STATUSES: [&str; 7] = [
    "todo", "working", "paused", "waiting", "blocked", "done", "skipped",
];

/// One task file that passed: its file name, text and frontmatter.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TaskFile {
    pub name: String,
    pub text: String,
    pub title: String,
    pub status: String,
}

/// What may be copied, plus why anything else was left out.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Snapshot {
    /// `project.md`, when it passed.
    pub project: Option<String>,
    /// `log.md`'s text (capped), when there is one.
    pub log: Option<String>,
    /// Task files, sorted by name.
    pub tasks: Vec<TaskFile>,
    /// One line per file left out.
    pub skipped: Vec<String>,
}

/// Reads and checks the project folder `dir`. A missing folder is an
/// empty snapshot.
pub(crate) fn snapshot(dir: &Path) -> Snapshot {
    let mut s = Snapshot::default();
    let Ok(entries) = fs::read_dir(dir) else {
        return s;
    };
    let mut names: Vec<String> = Vec::new();
    for e in entries.flatten() {
        match e.file_name().into_string() {
            Ok(n) => names.push(n),
            Err(n) => s
                .skipped
                .push(format!("{}: not UTF-8", n.to_string_lossy())),
        }
    }
    names.sort();
    for name in names {
        let path = dir.join(&name);
        match name.as_str() {
            "project.md" => match read(&path, MAX_FILE).and_then(|t| project(&t).map(|()| t)) {
                Ok(t) => s.project = Some(t),
                Err(why) => s.skipped.push(format!("project.md: {why}")),
            },
            "log.md" => match read(&path, MAX_LOG) {
                Ok(t) => s.log = Some(t),
                Err(why) => s.skipped.push(format!("log.md: {why}")),
            },
            "tasks" => tasks(&path, &mut s),
            _ => s.skipped.push(format!("{name}: not a scout file")),
        }
    }
    s
}

fn tasks(dir: &Path, s: &mut Snapshot) {
    match fs::symlink_metadata(dir) {
        Ok(m) if m.is_dir() => {}
        _ => {
            s.skipped.push("tasks: not a folder".to_owned());
            return;
        }
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    for name in names {
        if s.tasks.len() >= MAX_TASKS {
            s.skipped
                .push(format!("tasks/{name}: over {MAX_TASKS} tasks"));
            continue;
        }
        let checked = task_name(&name)
            .and_then(|()| read(&dir.join(&name), MAX_FILE))
            .and_then(|text| task(&text).map(|(title, status)| (text, title, status)));
        match checked {
            Ok((text, title, status)) => s.tasks.push(TaskFile {
                name,
                text,
                title,
                status,
            }),
            Err(why) => s.skipped.push(format!("tasks/{name}: {why}")),
        }
    }
}

/// A regular file (not a symlink) of at most `cap` bytes, as UTF-8.
fn read(path: &Path, cap: u64) -> Result<String, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink() {
        return Err("a symlink".to_owned());
    }
    if !meta.is_file() {
        return Err("not a regular file".to_owned());
    }
    if meta.len() > cap {
        return Err(format!("{} bytes, over the {cap}-byte cap", meta.len()));
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|_| "not UTF-8".to_owned())
}

/// `NN-slug.md`, as scout names task files.
pub(crate) fn task_name(name: &str) -> Result<(), String> {
    let bad = || Err("not named NN-slug.md".to_owned());
    let Some(stem) = name.strip_suffix(".md") else {
        return bad();
    };
    let Some((number, slug)) = stem.split_once('-') else {
        return bad();
    };
    if number.is_empty() || number.len() > 4 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return bad();
    }
    if !slug_ok(slug) {
        return bad();
    }
    Ok(())
}

/// Scout's slug rule: lowercase ASCII letters, digits and inner hyphens,
/// at most 64 characters.
pub(crate) fn slug_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

/// The `+++` TOML frontmatter of `text` and the body after it.
pub(crate) fn split(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix("+++\n")?;
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "+++" {
            return Some((&rest[..offset], &rest[offset + line.len()..]));
        }
        offset += line.len();
    }
    None
}

/// `project.md`'s frontmatter matches scout's `ProjectMeta`.
fn project(text: &str) -> Result<(), String> {
    let table = front(text)?;
    common(&table, &["sessions"], &PROJECT_STATUSES).map(|_| ())
}

/// A task's frontmatter matches scout's `TaskMeta`; returns its title and
/// status.
fn task(text: &str) -> Result<(String, String), String> {
    let table = front(text)?;
    common(&table, &[], &TASK_STATUSES)
}

fn front(text: &str) -> Result<toml::Table, String> {
    let (front, _) = split(text).ok_or("no `+++` frontmatter")?;
    front
        .parse::<toml::Table>()
        .map_err(|e| format!("frontmatter: {}", e.message()))
}

/// The keys both kinds share. `not_here` lists keys this kind lacks.
fn common(
    t: &toml::Table,
    not_here: &[&str],
    statuses: &[&str],
) -> Result<(String, String), String> {
    const KEYS: [&str; 6] = ["title", "status", "created", "updated", "links", "sessions"];
    if let Some(k) = t
        .keys()
        .find(|k| !KEYS.contains(&k.as_str()) || not_here.contains(&k.as_str()))
    {
        return Err(format!("unknown key `{k}` (scout would reject the file)"));
    }
    let text = |k: &str| t.get(k).and_then(toml::Value::as_str);
    let title = text("title")
        .filter(|s| !s.trim().is_empty())
        .ok_or("no `title`")?;
    let status = text("status").ok_or("no `status`")?;
    if !statuses.contains(&status) {
        return Err(format!(
            "status `{status}` is not one of {}",
            statuses.join("|")
        ));
    }
    for k in ["created", "updated"] {
        match t.get(k) {
            None if k == "updated" => {}
            None => return Err("no `created`".to_owned()),
            Some(v) => {
                let ok = v
                    .as_str()
                    .is_some_and(|s| OffsetDateTime::parse(s, &Rfc3339).is_ok());
                if !ok {
                    return Err(format!("`{k}` is not a quoted RFC 3339 time"));
                }
            }
        }
    }
    for k in ["links", "sessions"] {
        if let Some(v) = t.get(k) {
            let ok = v
                .as_array()
                .is_some_and(|a| a.iter().all(toml::Value::is_str));
            if !ok {
                return Err(format!("`{k}` is not a list of strings"));
            }
        }
    }
    Ok((title.to_owned(), status.to_owned()))
}
