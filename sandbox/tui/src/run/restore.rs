//! A resumed attempt's start (`sandbox/docs/design.md`, "Lifecycle" 5):
//! after the fresh clone, put `/work` on the last attempt's branch, and
//! tell the agent where it stands in the first prompt.
//!
//! ```text
//! parent.bundle, out/wip.bundle there ─▶ bundle verify, fetch HEAD:<branch> ─┐
//! else fetch origin <branch> ── fails, though it was pushed ─▶ failed        ├─▶ checkout <branch>
//! else (nothing was saved)  ─▶ a new <branch> from the base                  ─┘   HEAD vs the checkpoint
//! first prompt: attempt N resumes N-1 (reason), where /work is, the scout project, the checkpoint
//! ```

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use super::creds::env_of;
use super::engine::{OUT, SCOUT, WORK};
use super::folder::Parent;
use super::runner::Runner;
use super::wip;

/// Scout files the first prompt lists.
const SCOUT_LIST: usize = 40;

impl Runner<'_> {
    /// For a resumed attempt, checks out the last attempt's branch and
    /// returns the first prompt's note; `Ok(None)` for a first attempt.
    pub(super) fn restore(&mut self) -> Result<Option<String>, String> {
        let Some(parent) = self.state.parent.clone() else {
            return Ok(None);
        };
        let place = match parent.branch.as_deref() {
            None => "is on the base branch: the last attempt left no checkpoint branch".to_owned(),
            Some(branch) => self.checkout(&parent, branch)?,
        };
        self.log
            .line(&format!("attempt {}: {WORK} {place}", self.state.attempt));
        Ok(Some(self.seed(&parent, &place)))
    }

    fn checkout(&mut self, parent: &Parent, branch: &str) -> Result<String, String> {
        let env = env_of(&self.creds);
        let mut from = None;
        if parent.bundle && self.layout.out().join("wip.bundle").is_file() {
            let bundle = format!("{OUT}/wip.bundle");
            let into = format!("HEAD:refs/heads/{branch}");
            if self.git(&env, &["bundle", "verify", "--quiet", &bundle])
                && self.git(&env, &["fetch", "--quiet", &bundle, &into])
            {
                from = Some("restored from out/wip.bundle (the last attempt couldn't push)");
            } else {
                self.log
                    .line("resume: out/wip.bundle couldn't be read; trying origin");
            }
        }
        if from.is_none() {
            let spec = format!("refs/heads/{branch}:refs/heads/{branch}");
            if self.git(&env, &["fetch", "--quiet", "origin", &spec]) {
                from = Some("fetched from origin");
            } else if parent.pushed.is_some() {
                return Err(format!(
                    "`git fetch origin {branch}` failed, though the last attempt pushed it (see logs/exec-stderr.log)"
                ));
            }
        }
        let args: &[&str] = if from.is_some() {
            &["checkout", "--quiet", branch]
        } else {
            &["checkout", "--quiet", "-b", branch]
        };
        if !self.git(&env, args) {
            return Err(format!(
                "`git checkout {branch}` failed (see logs/exec-stderr.log)"
            ));
        }
        let from = from.unwrap_or("new from the base (nothing was pushed or bundled)");
        let mut place = format!("is on `{branch}`, {from}");
        let head = wip::read(self.rt, &self.names, &self.layout, &self.repo.base)
            .ok()
            .and_then(|g| g.head);
        match (head, parent.head.as_deref()) {
            (Some(h), Some(want)) if !h.starts_with(want) && !want.starts_with(&h) => {
                let _ = write!(place, ", at {h} (the checkpoint said {want})");
            }
            (Some(h), _) => {
                let _ = write!(place, ", at {h}");
            }
            (None, _) => {}
        }
        Ok(place)
    }

    fn git(&mut self, env: &[(String, String)], args: &[&str]) -> bool {
        let mut go = || true;
        matches!(
            wip::git(self.rt, &self.names, &self.layout, env, args, &mut go),
            Ok((Some(0), _))
        )
    }

    /// The first prompt's note for a resumed attempt.
    fn seed(&self, parent: &Parent, place: &str) -> String {
        let p = parent.attempt;
        let mut s = format!(
            "This is attempt {n} of sandbox `{id}`. It resumes attempt {p}, which stopped: {reason} \
             ({detail}). The containers and credentials are new; your checkpoint (below), your \
             scout project and the run folder carried over. Rounds, spend and the wall clock go on \
             from where attempt {p} left them.\n\n`{WORK}` {place}. Start from the first item \
             under `## Next` in your checkpoint.\n\n",
            n = self.state.attempt,
            id = self.names.id,
            reason = parent.stop_reason.as_deref().unwrap_or("no stop reason"),
            detail = parent.detail.as_deref().unwrap_or("no detail"),
        );
        let files = scout_files(&self.layout.scout());
        if files.is_empty() {
            let _ = write!(s, "Your scout project in `{SCOUT}` is empty.");
        } else {
            let _ = writeln!(s, "Your scout project in `{SCOUT}`:");
            s.push_str(&files.join("\n"));
        }
        s
    }
}

/// One line per file under the scout folder: its path, and a Markdown
/// file's `status` and `title` when its frontmatter has them.
pub(crate) fn scout_files(root: &Path) -> Vec<String> {
    let mut paths = Vec::new();
    walk(root, 0, &mut paths);
    paths.sort();
    let total = paths.len();
    let mut lines: Vec<String> = paths
        .iter()
        .take(SCOUT_LIST)
        .map(|p| {
            let rel = p.strip_prefix(root).unwrap_or(p).display().to_string();
            let text = (p.extension().is_some_and(|e| e == "md"))
                .then(|| fs::read_to_string(p).ok())
                .flatten()
                .unwrap_or_default();
            let status = front(&text, "status");
            let title = front(&text, "title");
            match (status, title) {
                (Some(s), Some(t)) => format!("- {rel}: {s}, {t}"),
                (Some(s), None) => format!("- {rel}: {s}"),
                (None, Some(t)) => format!("- {rel}: {t}"),
                (None, None) => format!("- {rel}"),
            }
        })
        .collect();
    if total > SCOUT_LIST {
        lines.push(format!("- … and {} more", total - SCOUT_LIST));
    }
    lines
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.filter_map(Result::ok) {
        let path = e.path();
        if path.is_dir() {
            if depth < 4 {
                walk(&path, depth + 1, out);
            }
        } else {
            out.push(path);
        }
    }
}

/// `key = "value"` from the first lines of a file's frontmatter.
fn front(text: &str, key: &str) -> Option<String> {
    text.lines().take(20).find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == key).then(|| v.trim().trim_matches('"').to_owned())
    })
}
