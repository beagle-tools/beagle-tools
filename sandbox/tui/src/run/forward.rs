//! Forwarding a run's progress into a lead's scout task
//! ([`super::target`]): new log lines, cleaned and capped, appended to the
//! project's `log.md`, and the run's links added to the task. Never a
//! status.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::Path;

use super::folder::{self, Layout, State};
use super::mirror::{self, Synced};
use super::mirror_check::{snapshot, split};
use super::target::{read_small, Target};

/// The longest forwarded line's text, in characters.
pub(crate) const MAX_LINE: usize = 300;
/// The most lines forwarded in one sync; the rest go next time.
pub(crate) const MAX_PER_SYNC: usize = 50;
/// The most lines forwarded over a whole run (every attempt).
pub(crate) const MAX_FORWARDED: usize = 2000;
/// Which lines went already: one hash per line, so a resume doesn't
/// repeat them. Host-only (the agent sees `out/` and `scout/`).
pub(crate) const FORWARDED: &str = "logs/scout-forwarded";

/// `text` made safe for the lead's log: terminal escapes, control
/// characters (newlines too) and bidi or zero-width characters removed,
/// whitespace collapsed, at most `max` characters.
pub(crate) fn clean(text: &str, max: usize) -> String {
    let stripped: String = beagle_utils::events::strip_terminal(text)
        .chars()
        .filter(|c| {
            !matches!(
                c,
                '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}'
            )
        })
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    beagle_utils::text::one_line(&stripped, max)
}

/// What has been forwarded so far.
#[derive(Debug, Default)]
pub(crate) struct Forwarder {
    /// Hashes of the lines sent, loaded from [`FORWARDED`] on first use.
    sent: Option<HashSet<u64>>,
    /// How many lines were sent over the run.
    count: usize,
}

impl Forwarder {
    fn load(&mut self, layout: &Layout) -> &mut HashSet<u64> {
        let count = &mut self.count;
        self.sent.get_or_insert_with(|| {
            let text = fs::read_to_string(layout.root.join(FORWARDED)).unwrap_or_default();
            let set: HashSet<u64> = text
                .lines()
                .filter_map(|l| u64::from_str_radix(l.trim(), 16).ok())
                .collect();
            *count = set.len();
            set
        })
    }
}

/// One sync into `target` in the store at `root`.
pub(crate) fn sync(
    store: &Path,
    layout: &Layout,
    state: &State,
    target: &Target,
    fwd: &mut Forwarder,
) -> Result<Synced, String> {
    let id = &state.id;
    let snap = snapshot(&mirror::source(layout, id));
    let synced = mirror::summarize(snap.clone());
    let project = store.join(&target.project);
    let task_file = project.join("tasks").join(format!("{}.md", target.task));
    if !task_file.is_file() {
        return Err(format!(
            "scout task `{}/{}` is gone; nothing mirrored",
            target.project, target.task
        ));
    }
    // (hash, text): a hash for lines that count toward the caps, `None`
    // for the host's own "linked" lines.
    let mut out: Vec<(Option<u64>, String)> = Vec::new();
    for link in links(layout, state) {
        if add_link(&task_file, &link)? {
            out.push((None, format!("linked {link}")));
        }
    }
    let log = mirror::merged_log(snap.log.as_deref().unwrap_or(""), &layout.root);
    let steps = steps_line(&synced);
    let sent = fwd.load(layout).clone();
    let mut fresh: Vec<(u64, &str)> = Vec::new();
    for raw in log.lines().chain(steps.as_deref()) {
        let h = fnv(raw);
        if !sent.contains(&h) && !fresh.iter().any(|(k, _)| *k == h) {
            fresh.push((h, raw));
        }
    }
    let space = MAX_FORWARDED.saturating_sub(fwd.count).min(MAX_PER_SYNC);
    let capped = fresh.len() > space && fwd.count + space >= MAX_FORWARDED;
    let capped = capped && fwd.count < MAX_FORWARDED;
    for (h, raw) in fresh.into_iter().take(space) {
        let body = raw
            .strip_prefix("- **")
            .and_then(|r| r.split_once("** "))
            .map_or(raw, |(_, b)| b);
        out.push((Some(h), body.to_owned()));
    }
    if capped {
        out.push((
            None,
            format!("log cap reached ({MAX_FORWARDED} lines); the rest stays in the run folder"),
        ));
    }
    if out.is_empty() {
        return Ok(synced);
    }
    let tag = clean(&target.task, 80);
    let who = format!("sbx-{}", clean(id, 80));
    let mut text = String::new();
    let mut hashes = String::new();
    for (h, body) in &out {
        text.push_str(&mirror::log_line(&format!(
            "`{tag}` {who}: {}",
            clean(body, MAX_LINE)
        )));
        text.push('\n');
        if let Some(h) = h {
            let _ = writeln!(hashes, "{h:016x}");
        }
    }
    append(&project.join("log.md"), &text)?;
    let new: Vec<u64> = out.iter().filter_map(|(h, _)| *h).collect();
    fwd.count += new.len();
    if let Some(set) = fwd.sent.as_mut() {
        set.extend(&new);
    }
    if !hashes.is_empty() {
        append(&layout.root.join(FORWARDED), &hashes)?;
    }
    Ok(synced)
}

/// The run's link and its PR stack (live `out/stack.json`, checked, then
/// `state.json`'s).
fn links(layout: &Layout, state: &State) -> Vec<String> {
    let id = &state.id;
    let mut links = vec![format!("{}{id}", mirror::LINK)];
    let repo = folder::read_run_toml(layout)
        .map(|r| r.repo)
        .unwrap_or_default();
    let live = super::stack::read(&layout.out(), id, &repo);
    for pr in live.iter().chain(&state.stack) {
        if !links.contains(&pr.url) {
            links.push(pr.url.clone());
        }
    }
    links
}

/// "steps 2/5 done; on `03-x` (working): Title", from the agent's tasks.
fn steps_line(s: &Synced) -> Option<String> {
    if s.tasks.1 == 0 {
        return None;
    }
    let on = s
        .current
        .as_ref()
        .map(|(stem, title, status)| format!("; on {stem} ({status}): {title}"))
        .unwrap_or_default();
    Some(format!("steps {}/{} done{on}", s.tasks.0, s.tasks.1))
}

/// Adds `link` to the task file's `links` (and stamps `updated`) when it
/// is missing; `true` when it was added. Nothing else in the file changes.
fn add_link(task_file: &Path, link: &str) -> Result<bool, String> {
    let text = read_small(task_file).map_err(|e| format!("{}: {e}", task_file.display()))?;
    let (front, _) = split(&text).ok_or("the lead's task lost its frontmatter")?;
    let table: toml::Table = front
        .parse()
        .map_err(|e: toml::de::Error| e.message().to_owned())?;
    let has = table
        .get("links")
        .and_then(toml::Value::as_array)
        .is_some_and(|a| a.iter().any(|v| v.as_str() == Some(link)));
    if has {
        return Ok(false);
    }
    let linked = mirror::with_link(&text, link)?;
    let (front, body) = split(&linked).ok_or("the lead's task lost its frontmatter")?;
    let mut table: toml::Table = front
        .parse()
        .map_err(|e: toml::de::Error| e.message().to_owned())?;
    table.insert("updated".into(), crate::now_rfc3339().into());
    let front = toml::to_string(&table).map_err(|e| e.to_string())?;
    mirror::write_if_changed(task_file, &format!("+++\n{front}+++\n{body}"))?;
    Ok(true)
}

fn append(path: &Path, text: &str) -> Result<(), String> {
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .map_err(|e| format!("append to {}: {e}", path.display()))
}

/// FNV-1a: a hash that stays the same across builds, for [`FORWARDED`].
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}
