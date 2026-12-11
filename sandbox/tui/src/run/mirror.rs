//! The host mirror (`sandbox/docs/design.md`, "Components"): copies the
//! sandbox's own scout project (`<run>/scout/sandbox-<id>/`, which the
//! agent writes as `/sandbox/scout/sandbox-<id>/`) into the host's scout
//! store as project `sandbox-<id>`, so `beagle scout` and the phone (which
//! reads the same store through `beagle serve`) show the run. A run
//! started for a lead's task (`--scout-project`/`--scout-task`) skips this
//! and reports into that task instead ([`super::target`]).
//!
//! ```text
//! <run>/scout/sandbox-<id>/ ─▶ mirror_check (names, no symlinks, caps, schema)
//!   project.md  ─▶ + link beagle://sandbox/<id> ─┐
//!   tasks/NN-*.md ───────────────────────────────┼─▶ <store>/sandbox-<id>/
//!   log.md ─┬─ + logs/scout-events.log (runner)  │     (written only when changed;
//!           └─ + logs/net-changes.jsonl (net) ───┘      stale tasks removed)
//! ```
//!
//! The mirror is a read-only copy: every sync overwrites it, and nothing is
//! read back from the store. The link marks it (scout's frontmatter takes no
//! unknown keys), and a folder of that name *without* the link is somebody's
//! own project, which is left alone.

use std::fs;
use std::path::{Path, PathBuf};

use time::format_description::well_known::Rfc3339;
use time::macros::format_description;
use time::OffsetDateTime;

use super::folder::Layout;
use super::mirror_check::{snapshot, split, Snapshot, TaskFile};

/// The link that marks a mirror, plus the sandbox id.
pub(crate) const LINK: &str = "beagle://sandbox/";
/// The runner's own lines for the mirror's log, in scout's log format.
pub(crate) const EVENTS: &str = "logs/scout-events.log";
/// The mirror's log keeps this many entries, the newest.
const MAX_LOG_ENTRIES: usize = 2000;

/// The scout project's id for sandbox `id`, inside and outside.
pub(crate) fn project_id(id: &str) -> String {
    format!("sandbox-{id}")
}

/// The agent's project folder in the run folder.
pub(crate) fn source(layout: &Layout, id: &str) -> PathBuf {
    layout.scout().join(project_id(id))
}

/// Where the host's scout store is.
pub(crate) trait Store {
    /// The store's root folder.
    fn root(&mut self) -> Result<PathBuf, String>;
}

/// The real store: whatever `beagle scout root` says (`--root`, then
/// `$BEAGLE_SCOUT_ROOT`/`$SCOUT_ROOT`, then the config), asked once.
/// `beagle` is this binary, so the runner and scout agree on the store.
pub(crate) struct BeagleScout {
    pub beagle: PathBuf,
    pub found: Option<PathBuf>,
}

impl Store for BeagleScout {
    fn root(&mut self) -> Result<PathBuf, String> {
        if let Some(root) = &self.found {
            return Ok(root.clone());
        }
        let o = std::process::Command::new(&self.beagle)
            .args(["scout", "root"])
            .output()
            .map_err(|e| format!("run `beagle scout root`: {e}"))?;
        let text = String::from_utf8_lossy(&o.stdout);
        let root = parse_root(&text)
            .filter(|_| o.status.success())
            .ok_or_else(|| {
                let why = String::from_utf8_lossy(&o.stderr);
                format!("`beagle scout root` failed: {}", why.trim())
            })?;
        self.found = Some(root.clone());
        Ok(root)
    }
}

/// A store at a known folder (tests).
#[cfg(test)]
pub(crate) struct Fixed(pub PathBuf);

#[cfg(test)]
impl Store for Fixed {
    fn root(&mut self) -> Result<PathBuf, String> {
        Ok(self.0.clone())
    }
}

/// `beagle scout root` prints `<dir>\t(<why>)`.
pub(crate) fn parse_root(text: &str) -> Option<PathBuf> {
    let first = text.lines().next()?.split('\t').next()?.trim();
    let path = PathBuf::from(first);
    path.is_absolute().then_some(path)
}

/// What one sync did.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Synced {
    /// The task being worked: the first `working` one, else the first
    /// `blocked`/`waiting`, as `(file stem, title, status)`.
    pub current: Option<(String, String, String)>,
    /// `(closed, all)` tasks.
    pub tasks: (usize, usize),
    /// Files left out, and why.
    pub skipped: Vec<String>,
}

/// Mirrors sandbox `id` into the store at `root`.
pub(crate) fn sync(root: &Path, layout: &Layout, id: &str) -> Result<Synced, String> {
    let snap = snapshot(&source(layout, id));
    let dest = root.join(project_id(id));
    let link = format!("{LINK}{id}");
    let project = snap
        .project
        .as_deref()
        .ok_or("the sandbox has no valid project.md yet")?;
    let project = with_link(project, &link)?;
    if let Ok(meta) = fs::symlink_metadata(&dest) {
        if !meta.is_dir() {
            return Err(format!("{} is not a folder; left alone", dest.display()));
        }
        let ours = fs::read_to_string(dest.join("project.md"))
            .is_ok_and(|t| split(&t).is_some_and(|(front, _)| front.contains(&link)));
        if !ours {
            return Err(format!(
                "{} is not this sandbox's mirror (no `{link}` link); left alone",
                dest.display()
            ));
        }
    }
    let tasks = dest.join("tasks");
    fs::create_dir_all(&tasks).map_err(|e| format!("create {}: {e}", tasks.display()))?;
    write_if_changed(&dest.join("project.md"), &project)?;
    for t in &snap.tasks {
        write_if_changed(&tasks.join(&t.name), &t.text)?;
    }
    if let Ok(entries) = fs::read_dir(&tasks) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let kept = snap.tasks.iter().any(|t| t.name == name);
            if Path::new(&name).extension().is_some_and(|x| x == "md") && !kept {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    let log = merged_log(snap.log.as_deref().unwrap_or(""), &layout.root);
    write_if_changed(&dest.join("log.md"), &log)?;
    Ok(summarize(snap))
}

/// What `status.json` says of the agent's project `snap`.
pub(crate) fn summarize(snap: Snapshot) -> Synced {
    Synced {
        current: current(&snap.tasks),
        tasks: (
            snap.tasks
                .iter()
                .filter(|t| matches!(t.status.as_str(), "done" | "skipped"))
                .count(),
            snap.tasks.len(),
        ),
        skipped: snap.skipped,
    }
}

fn current(tasks: &[TaskFile]) -> Option<(String, String, String)> {
    let pick = |s: &[&str]| tasks.iter().find(|t| s.contains(&t.status.as_str()));
    pick(&["working"])
        .or_else(|| pick(&["blocked", "waiting"]))
        .map(|t| {
            let stem = t.name.trim_end_matches(".md").to_owned();
            (stem, t.title.clone(), t.status.clone())
        })
}

/// `project.md` with `link` in its frontmatter's `links`.
pub(crate) fn with_link(text: &str, link: &str) -> Result<String, String> {
    let (front, body) = split(text).ok_or("project.md lost its frontmatter")?;
    let mut table: toml::Table = front
        .parse()
        .map_err(|e: toml::de::Error| e.message().to_owned())?;
    let links = table
        .entry("links")
        .or_insert_with(|| toml::Value::Array(Vec::new()));
    if let Some(a) = links.as_array_mut() {
        if !a.iter().any(|v| v.as_str() == Some(link)) {
            a.push(toml::Value::String(link.to_owned()));
        }
    }
    let front = toml::to_string(&table).map_err(|e| e.to_string())?;
    Ok(format!("+++\n{front}+++\n{body}"))
}

/// Writes through a temp file and a rename, and only when the text
/// changed, so a watching TUI doesn't redraw every few seconds.
pub(crate) fn write_if_changed(path: &Path, text: &str) -> Result<(), String> {
    if fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    let tmp = path.with_extension("md.tmp");
    fs::write(&tmp, text)
        .and_then(|()| fs::rename(&tmp, path))
        .map_err(|e| format!("write {}: {e}", path.display()))
}

/// The agent's log, the runner's events and the net changes, by time.
pub(crate) fn merged_log(agent: &str, run: &Path) -> String {
    let mut entries: Vec<(String, String)> = Vec::new();
    for line in agent.lines().filter(|l| !l.trim().is_empty()) {
        match (stamp_of(line), entries.last_mut()) {
            (None, Some(last)) => {
                last.1.push(' ');
                last.1.push_str(line.trim());
            }
            (stamp, _) => entries.push((stamp.unwrap_or_default(), line.to_owned())),
        }
    }
    let events = fs::read_to_string(run.join(EVENTS)).unwrap_or_default();
    for line in events.lines() {
        if let Some(stamp) = stamp_of(line) {
            entries.push((stamp, line.to_owned()));
        }
    }
    let net = fs::read_to_string(run.join(crate::net::rules::CHANGE_LOG)).unwrap_or_default();
    entries.extend(net.lines().filter_map(net_line));
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let skip = entries.len().saturating_sub(MAX_LOG_ENTRIES);
    let mut out = String::new();
    for (_, line) in entries.into_iter().skip(skip) {
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// The `YYYY-MM-DD HH:MM UTC` of a scout log line `- **<stamp>** ...`.
fn stamp_of(line: &str) -> Option<String> {
    let rest = line.strip_prefix("- **")?;
    let (stamp, _) = rest.split_once("**")?;
    Some(stamp.to_owned())
}

/// A scout log line for one `logs/net-changes.jsonl` entry.
fn net_line(json: &str) -> Option<(String, String)> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let stamp = scout_stamp(v.get("time")?.as_str()?)?;
    let action = v.get("action")?.as_str()?;
    let host = v.get("host")?.as_str()?;
    let failed = if v.get("applied").and_then(serde_json::Value::as_bool) == Some(false) {
        " (the proxy reload failed)"
    } else {
        ""
    };
    let line = format!("- **{stamp}** net: {action} `{host}`{failed}");
    Some((stamp, line))
}

/// An RFC 3339 time as scout's log stamp.
pub(crate) fn scout_stamp(rfc3339: &str) -> Option<String> {
    let t = OffsetDateTime::parse(rfc3339, &Rfc3339).ok()?;
    t.to_offset(time::UtcOffset::UTC)
        .format(format_description!(
            "[year]-[month]-[day] [hour]:[minute] UTC"
        ))
        .ok()
}

/// One scout log line, stamped now.
pub(crate) fn log_line(message: &str) -> String {
    let stamp = scout_stamp(&crate::now_rfc3339()).unwrap_or_default();
    let message = message.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("- **{stamp}** {message}")
}
