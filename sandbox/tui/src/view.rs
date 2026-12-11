//! A read-only view of the run folders for other tools (`beagle serve`'s
//! `/v1/sandbox`): the same reads the TUI makes (`tui::data`), as public
//! types. Nothing here reads the Keychain, a run's env or its credentials;
//! the last event and stop detail are scrubbed like a push.
//!
//! ```text
//! <run>/run.toml state.json status.json plan.md checkpoint.md
//!       logs/runner.log  out/stack.json  logs/proxy-access.log
//!            └─▶ tui::data::row / detail ─┬─▶ Run    (the list)
//!                                         └─▶ Detail (+ checkpoint, PRs, traffic)
//! ```

use std::fs;
use std::path::Path;

use time::OffsetDateTime;

use crate::net::watch::{Entry, ACCESS_LOG};
use crate::run::folder::{self, Layout};
use crate::tui::data::{self, Row};

/// The longest last event or stop detail served (characters).
const EVENT_MAX: usize = 300;

/// One run on the list.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// The run id (`<slug>-<hex4>`).
    pub id: String,
    /// The plan's title (or its file name).
    pub title: String,
    /// `starting` | `running` | `stopping` | `blocked` | `done` | `stopped`
    /// | `killed` | `failed` | `orphaned`, as the TUI says it.
    pub status: &'static str,
    /// Whether the runner is (or should be) working on it.
    pub live: bool,
    /// The attempt (a resume adds one).
    pub attempt: u32,
    /// Rounds so far and the cap, across attempts.
    pub round: u32,
    /// See [`Run::round`].
    pub max_rounds: u32,
    /// Spend so far and the budget, in US dollars.
    pub cost_usd: f64,
    /// See [`Run::cost_usd`].
    pub max_usd: f64,
    /// When this attempt started (RFC 3339), empty when unknown.
    pub started: String,
    /// The last `state.json` write (RFC 3339), empty when unknown.
    pub updated: String,
    /// Seconds run across every attempt.
    pub runtime_secs: u64,
    /// The newest `runner.log` line, scrubbed.
    pub last_event: String,
    /// Why it stopped (`done`, `blocked_auth`, …), once it has.
    pub stop_reason: Option<String>,
    /// The stop's detail, scrubbed.
    pub detail: Option<String>,
}

/// One PR of the stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pr {
    /// The plan's `NN-slug`, or what the checkpoint names.
    pub name: String,
    /// What it holds: the plan's `## PRs` line, else the name.
    pub title: String,
    /// The PR number, once opened.
    pub number: Option<u64>,
    /// The PR's URL, once opened.
    pub url: Option<String>,
}

/// One proxy access-log row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Traffic {
    /// When (squid's UTC stamp).
    pub time: String,
    /// `CONNECT`, `GET`, …
    pub method: String,
    /// The host asked for.
    pub host: String,
    /// The port, `-` when unknown.
    pub port: String,
    /// The HTTP status, `-` when unknown.
    pub status: String,
    /// Bytes sent and received.
    pub sent: u64,
    /// See [`Traffic::sent`].
    pub received: u64,
    /// Whether the proxy let it through.
    pub allowed: bool,
}

/// The open run.
#[derive(Debug, Clone, PartialEq)]
pub struct Detail {
    /// What the list shows.
    pub run: Run,
    /// `checkpoint.md` (markdown, with its frontmatter), once it has stopped.
    pub checkpoint: Option<String>,
    /// The PR stack, in order.
    pub prs: Vec<Pr>,
    /// `prs` came from the plan: nothing is opened yet.
    pub prs_planned: bool,
    /// The scout project the runner mirrors into: `sandbox-<id>`, or the
    /// lead's project the run reports into.
    pub scout_project: Option<String>,
    /// The lead's task (its `NN-slug`) the run reports into, when it does.
    pub scout_task: Option<String>,
    /// The newest proxy rows, oldest first.
    pub traffic: Vec<Traffic>,
}

/// Whether `id` could be a run id: what `folder::new_id` writes.
#[must_use]
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with(['.', '-'])
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}

/// The folder the run folders under `home` live in
/// (`<home>/.local/state/beagle/sandbox`, or the host user's when
/// host-user mode is on), for a startup log line.
#[must_use]
pub fn runs_root(home: &Path) -> std::path::PathBuf {
    crate::host::runs_root(home)
}

/// Every run under `home`, newest start first.
#[must_use]
pub fn runs(home: &Path, now: OffsetDateTime) -> Vec<Run> {
    data::rows(home, now, &crate::run::control::alive)
        .into_iter()
        .map(run)
        .collect()
}

/// Run `id`'s detail with its last `traffic` proxy rows; `None` when
/// there is no such run (or `id` isn't one).
#[must_use]
pub fn detail(home: &Path, id: &str, now: OffsetDateTime, traffic: usize) -> Option<Detail> {
    if !valid_id(id) || !folder::ids(home).iter().any(|i| i == id) {
        return None;
    }
    let row = data::row(home, id, now, &crate::run::control::alive);
    let layout = Layout::new(home, id);
    let view = data::detail(home, id, 0);
    let (prs, prs_planned) = stack(&layout, id, view.checkpoint.as_deref());
    let state = folder::read_state(&layout).unwrap_or_default();
    let scout_task = view
        .status
        .scout_task
        .filter(|t| !t.is_empty())
        .or(state.scout_task);
    let scout_project = view
        .status
        .scout_project
        .filter(|p| !p.is_empty())
        .or(state.scout_project)
        .or_else(|| Some(format!("sandbox-{id}")));
    Some(Detail {
        run: run(row),
        checkpoint: view.checkpoint,
        prs,
        prs_planned,
        scout_project,
        scout_task,
        traffic: traffic_tail(&layout, traffic),
    })
}

fn run(row: Row) -> Run {
    let s = row.state;
    Run {
        id: row.id,
        title: row.title,
        status: row.health.label(),
        live: row.health.live(),
        attempt: s.attempt.max(1),
        round: s.round,
        max_rounds: s.max_rounds,
        cost_usd: s.cost_usd,
        max_usd: s.max_usd,
        started: s.started,
        updated: s.updated,
        runtime_secs: row.runtime,
        last_event: crate::push::scrub(&row.last_event, EVENT_MAX),
        stop_reason: s.stop_reason,
        detail: s
            .detail
            .map(|d| crate::push::scrub(&d, EVENT_MAX))
            .filter(|d| !d.is_empty()),
    }
}

/// The stack as `tui::data` orders it (live `out/stack.json`, then
/// `state.json`, then the checkpoint's `prs`, then the plan), with URLs.
fn stack(layout: &Layout, id: &str, checkpoint: Option<&str>) -> (Vec<Pr>, bool) {
    let plan = fs::read_to_string(layout.plan()).unwrap_or_default();
    let planned: Vec<(String, String)> = data::planned_prs(&plan)
        .into_iter()
        .map(|line| match line.split_once(':') {
            Some((name, scope)) => (name.trim().to_owned(), scope.trim().to_owned()),
            None => (line.clone(), line),
        })
        .collect();
    let title_of = |name: &str| {
        planned
            .iter()
            .find(|(n, _)| n == name)
            .map_or_else(|| name.to_owned(), |(_, scope)| scope.clone())
    };
    let repo = folder::read_run_toml(layout)
        .map(|r| r.repo)
        .unwrap_or_default();
    let mut opened = crate::run::stack::read(&layout.out(), id, &repo);
    if opened.is_empty() {
        opened = folder::read_state(layout)
            .map(|s| s.stack)
            .unwrap_or_default();
    }
    if !opened.is_empty() {
        let prs = opened
            .into_iter()
            .map(|p| Pr {
                title: title_of(&p.name),
                name: p.name,
                number: Some(p.number),
                url: Some(p.url),
            })
            .collect();
        return (prs, false);
    }
    let named = checkpoint.map(data::prs).unwrap_or_default();
    if !named.is_empty() {
        let prs = named
            .into_iter()
            .map(|n| {
                let url = n.starts_with("https://").then(|| n.clone());
                let number = n
                    .strip_prefix('#')
                    .or_else(|| n.rsplit_once("/pull/").map(|(_, num)| num))
                    .and_then(|num| num.parse().ok());
                Pr {
                    title: n.clone(),
                    name: n,
                    number,
                    url,
                }
            })
            .collect();
        return (prs, false);
    }
    let prs = planned
        .into_iter()
        .map(|(name, title)| Pr {
            name,
            title,
            number: None,
            url: None,
        })
        .collect();
    (prs, true)
}

/// The last `n` parseable rows of `logs/proxy-access.log`.
fn traffic_tail(layout: &Layout, n: usize) -> Vec<Traffic> {
    if n == 0 {
        return Vec::new();
    }
    // Read a few spare lines: a cut or odd line is skipped, not shown.
    let lines = data::tail_lines(&layout.root.join(ACCESS_LOG), n + 8);
    let mut rows: Vec<Traffic> = lines
        .iter()
        .filter_map(|l| Entry::parse(l))
        .map(|e| Traffic {
            time: e.text("time"),
            method: e.text("method"),
            host: e.host(),
            port: e.text("port"),
            status: e.text("status"),
            sent: e.bytes("req_bytes"),
            received: e.bytes("reply_bytes"),
            allowed: e.allowed(),
        })
        .collect();
    let skip = rows.len().saturating_sub(n);
    rows.drain(..skip);
    rows
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
#[path = "view_tests.rs"]
mod tests;
