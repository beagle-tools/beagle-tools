//! `no_progress`: N rounds in a row (the plan's `## Budget`, default 3)
//! with no new commit, no change under `scout/` and no new or changed file
//! in `out/` (the checkpoint draft, `progress.jsonl`).
//!
//! ```text
//! after clone ─▶ mark ─▶ round ─▶ mark: same as before? still += 1 : still = 0
//!                                  still == limit ─▶ no_progress
//! ```

use std::fs;
use std::path::Path;
use std::time::SystemTime;

use super::folder::Layout;
use super::wip;
use crate::image::Runtime;
use crate::net::Names;

/// Files in `out/` the runner or the hook writes and clears each round.
const NOT_PROGRESS: &[&str] = &["hook.jsonl", "stop.json"];

/// What a round could change, at one moment.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Mark {
    /// Every ref's commit in `/work` (`git rev-parse HEAD --all`).
    refs: String,
    /// `scout/` and `out/`: path, size, modified.
    files: Vec<(String, u64, Option<SystemTime>)>,
}

fn walk(dir: &Path, rel: &str, skip: &[&str], out: &mut Vec<(String, u64, Option<SystemTime>)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.filter_map(Result::ok) {
        let name = e.file_name().to_string_lossy().into_owned();
        if skip.contains(&name.as_str()) {
            continue;
        }
        let path = format!("{rel}/{name}");
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_dir() {
            walk(&e.path(), &path, &[], out);
        } else {
            out.push((path, meta.len(), meta.modified().ok()));
        }
    }
}

/// Takes a mark. A git that can't be asked counts as unchanged.
pub(crate) fn mark(rt: &mut dyn Runtime, names: &Names, layout: &Layout) -> Mark {
    let mut go = || true;
    let refs = match wip::git(
        rt,
        names,
        layout,
        &[],
        &["rev-parse", "HEAD", "--all"],
        &mut go,
    ) {
        Ok((Some(0), out)) => out,
        _ => String::new(),
    };
    let mut files = Vec::new();
    walk(&layout.scout(), "scout", &[], &mut files);
    walk(&layout.out(), "out", NOT_PROGRESS, &mut files);
    files.sort();
    Mark { refs, files }
}

/// Rounds without progress, against a limit.
#[derive(Debug)]
pub(crate) struct Progress {
    last: Mark,
    still: u32,
    limit: u32,
}

impl Progress {
    pub(crate) fn new(first: Mark, limit: u32) -> Self {
        Self {
            last: first,
            still: 0,
            limit,
        }
    }

    /// After a round: `Some(n)` when `n` rounds in a row changed nothing
    /// and that reaches the limit.
    pub(crate) fn after_round(&mut self, now: Mark) -> Option<u32> {
        if now == self.last {
            self.still += 1;
        } else {
            self.still = 0;
            self.last = now;
        }
        (self.still >= self.limit).then_some(self.still)
    }
}
