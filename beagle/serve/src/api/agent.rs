//! `/v1/agent/…`: agentd's jobs, runs and logs, read from its state dir —
//! `state.db` opened read-only per request (never created, migrated or
//! written), the heartbeat file, and the write-ups runs leave on disk.
//! Starting, killing and resuming runs stay on the Mac.
//!
//! A job is a workflow: an entry agent plus the steps it fans out to, and
//! a run of it is a tree of step runs joined by `parent_run_id`. The
//! shapes here are agent-core's own ([`pipelines`], [`flow_tree`],
//! [`Lineage`](agent_core::lineage::Lineage)), so the phone draws the same
//! DAG agenttop does.

use std::path::Path;

use agent_core::daemon::{self, DaemonStatus};
use agent_core::pipelines::{self, flow_tree, Pipeline};
use agent_core::state::{RunFilter, Store};
use agent_core::transcript::prettify;
use agent_core::types::{AgentSpec, Event, Run, RunState};
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{json, Value};

mod run;

use super::{ApiError, ApiResult};
use crate::http::Request;

/// Where agentd's files are: its state dir, and the investigations dir
/// `ui.yaml` names (investigation write-ups live outside the state dir).
#[derive(Debug, Clone, Copy)]
pub struct Dirs<'a> {
    /// `beagle agent`'s state dir (`state.db`, `agentd.heartbeat`, `data/`,
    /// `summaries/`).
    pub state: &'a Path,
    /// `investigations_dir` from agentd's `ui.yaml`, when set.
    pub investigations: Option<&'a Path>,
}

/// Runs read to work out each job's shape: the same window agenttop uses.
const HISTORY: u32 = 600;
/// `?limit=` on the runs list: default and ceiling.
const DEFAULT_RUNS: u32 = 50;
const MAX_RUNS: u32 = 500;
/// `?lines=` on a run's log: default and ceiling (entries, not bytes).
const DEFAULT_LOG: usize = 200;
const MAX_LOG: usize = 500;
/// Feed entries shown in a run's detail.
const DETAIL_EVENTS: u32 = 20;
/// Runs walked in one chain, so a runaway fan-out cannot stall a request.
const MAX_CHAIN: usize = 200;
/// Longest write-up served; the rest is cut and `truncated` set.
const MAX_WRITEUP: usize = 256 * 1024;

/// Routes `rest` (the path after `/v1/agent`).
///
/// # Errors
/// [`ApiError`] for unknown paths, bad ids or filters, and store errors.
pub fn route(dirs: &Dirs<'_>, rest: &[&str], req: &Request) -> ApiResult {
    match rest {
        [] => overview(dirs, Utc::now()),
        ["runs"] => runs(dirs, req),
        ["runs", id] => run::detail(dirs, checked(id, "run id")?),
        ["runs", id, "log"] => log(dirs, checked(id, "run id")?, log_lines(req.param("lines"))?),
        _ => Err(ApiError::not_found(format!("no endpoint {}", req.path))),
    }
}

fn internal(e: &impl std::fmt::Display) -> ApiError {
    ApiError::internal(format!("agentd state store: {e}"))
}

fn open(dirs: &Dirs<'_>) -> Result<Option<Store>, ApiError> {
    Store::open_read_only(&dirs.state.join("state.db")).map_err(|e| internal(&e))
}

/// Project, agent and run ids: what agentd itself writes into them.
fn checked<'a>(s: &'a str, what: &str) -> Result<&'a str, ApiError> {
    let ok = !s.is_empty()
        && s.len() <= 200
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && !s.starts_with('.');
    if ok {
        Ok(s)
    } else {
        Err(ApiError::bad_request(format!("not a {what}: {s:?}")))
    }
}

fn time(t: Option<DateTime<Utc>>) -> Value {
    t.map_or(Value::Null, |t| {
        Value::String(t.to_rfc3339_opts(SecondsFormat::Secs, true))
    })
}

// ---- GET /v1/agent ---------------------------------------------------------

fn overview(dirs: &Dirs<'_>, now: DateTime<Utc>) -> ApiResult {
    let daemon = daemon_json(&dirs.state.join("agentd.heartbeat"), now);
    let Some(store) = open(dirs)? else {
        return Ok(json!({ "daemon": daemon, "jobs": [], "agents": [] }));
    };
    let specs = store.list_agents().map_err(|e| internal(&e))?;
    let history = store
        .list_runs(&RunFilter {
            limit: Some(HISTORY),
            ..RunFilter::default()
        })
        .map_err(|e| internal(&e))?;
    let jobs: Vec<Value> = pipelines::pipelines(&specs, &history)
        .iter()
        .map(|p| job_json(p, &specs, &history))
        .collect();
    let agents = specs
        .iter()
        .map(|s| agent_json(&store, s, &history))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({ "daemon": daemon, "jobs": jobs, "agents": agents }))
}

fn daemon_json(heartbeat: &Path, now: DateTime<Utc>) -> Value {
    let (beat, status) = daemon::status_at(heartbeat, now);
    let last = beat.and_then(|b| DateTime::<Utc>::from_timestamp(b.at, 0));
    let state = match status {
        DaemonStatus::Running => "running",
        DaemonStatus::Stalled { .. } => "stalled",
        DaemonStatus::Stopped { .. } => "stopped",
    };
    json!({
        "state": state,
        "running": status.is_running(),
        "last_heartbeat": time(last),
        "heartbeat_age_seconds": last.map(|t| (now - t).num_seconds().max(0)),
        "tick_seconds": beat.map(|b| b.tick_seconds),
        "message": status.banner(now),
    })
}

fn job_json(p: &Pipeline<'_>, specs: &[AgentSpec], history: &[Run]) -> Value {
    let tree = flow_tree(&p.entry.project, &p.entry.name, history, specs);
    let mut steps: Vec<&str> = Vec::new();
    let mut edges: Vec<(&str, &str)> = Vec::new();
    // Rows are a depth-first walk: a row's parent is the nearest row above
    // it one level up. A step reachable two ways appears twice in the tree
    // but once in `steps`, with an edge from each parent.
    let mut path: Vec<&str> = Vec::new();
    for (agent, depth) in &tree {
        path.truncate(*depth);
        if let Some(parent) = path.last() {
            if !edges.contains(&(parent, agent.as_str())) {
                edges.push((parent, agent.as_str()));
            }
        }
        if !steps.contains(&agent.as_str()) {
            steps.push(agent);
        }
        path.push(agent);
    }
    json!({
        "key": p.key(),
        "project": p.entry.project,
        "entry": p.entry.name,
        "schedule": p.entry.schedule,
        "enabled": p.entry.enabled,
        "running": p.is_running(),
        "active_steps": p.active_steps(),
        "active_run_ids": p.active.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        "last_run": p.last.map_or(Value::Null, run_json),
        "steps": steps,
        "edges": edges.iter().map(|(from, to)| json!({ "from": from, "to": to })).collect::<Vec<_>>(),
        "tree": tree.iter().map(|(agent, depth)| json!({ "agent": agent, "depth": depth })).collect::<Vec<_>>(),
    })
}

fn agent_json(store: &Store, s: &AgentSpec, history: &[Run]) -> ApiResult {
    let running = store
        .running_count(&s.project, &s.name)
        .map_err(|e| internal(&e))?;
    let active = store
        .active_run_count(&s.project, &s.name)
        .map_err(|e| internal(&e))?;
    let last = store
        .latest_run(&s.project, &s.name)
        .map_err(|e| internal(&e))?;
    Ok(json!({
        "project": s.project,
        "name": s.name,
        "runner": s.runner.as_str(),
        "model": s.model,
        "schedule": s.schedule,
        "timezone": if matches!(s.timezone, agent_core::types::ScheduleTz::Local) { "local" } else { "utc" },
        "enabled": s.enabled,
        "entrypoint": pipelines::is_entry(s, history),
        "triggers": s.triggers,
        "timeout_minutes": s.timeout_minutes,
        "max_concurrent": s.max_concurrent,
        "running": running,
        "pending": active.saturating_sub(running),
        "last_run": last.as_ref().map_or(Value::Null, run_json),
    }))
}

// ---- GET /v1/agent/runs ----------------------------------------------------

fn runs(dirs: &Dirs<'_>, req: &Request) -> ApiResult {
    let project = req
        .param("project")
        .map(|p| checked(p, "project"))
        .transpose()?;
    let agent = req
        .param("agent")
        .map(|a| checked(a, "agent"))
        .transpose()?;
    let state = req
        .param("state")
        .map(|s| {
            s.parse::<RunState>()
                .map_err(|_| ApiError::bad_request(format!("not a run state: {s:?}")))
        })
        .transpose()?;
    let limit = match req.param("limit") {
        None => DEFAULT_RUNS,
        Some(raw) => raw
            .parse::<u32>()
            .map(|n| n.clamp(1, MAX_RUNS))
            .map_err(|_| ApiError::bad_request(format!("limit must be a number, not {raw:?}")))?,
    };
    let Some(store) = open(dirs)? else {
        return Ok(json!({ "runs": [] }));
    };
    let runs = store
        .list_runs(&RunFilter {
            project: project.map(str::to_owned),
            agent: agent.map(str::to_owned),
            states: state.map(|s| vec![s]),
            limit: Some(limit),
        })
        .map_err(|e| internal(&e))?;
    Ok(json!({ "runs": runs.iter().map(run_json).collect::<Vec<_>>() }))
}

/// A run as every list shows it. No params, env, paths or usage blob.
fn run_json(r: &Run) -> Value {
    let started = r.started_at.unwrap_or(r.created_at);
    json!({
        "id": r.id,
        "project": r.project,
        "agent": r.agent,
        "state": r.state.as_str(),
        "trigger": r.trigger.as_str(),
        "parent_run_id": r.parent_run_id,
        "model": r.model,
        "cost_usd": r.cost_usd,
        "num_turns": r.num_turns,
        "exit_code": r.exit_code,
        "created_at": time(Some(r.created_at)),
        "started_at": time(r.started_at),
        "finished_at": time(r.finished_at),
        "duration_seconds": r.finished_at.map(|end| (end - started).num_seconds().max(0)),
    })
}

fn is_live(r: &Run) -> bool {
    matches!(r.state, RunState::Pending | RunState::Running)
}

fn find<'s>(store: Option<&'s Store>, id: &str) -> Result<(Run, &'s Store), ApiError> {
    let missing = || ApiError::not_found(format!("no agent run `{id}`"));
    let store = store.ok_or_else(missing)?;
    let run = store
        .get_run(id)
        .map_err(|e| internal(&e))?
        .ok_or_else(missing)?;
    Ok((run, store))
}

// ---- GET /v1/agent/runs/{id}/log -------------------------------------------

/// `?lines=`: default 200, clamped to 1..=500.
fn log_lines(raw: Option<&str>) -> Result<usize, ApiError> {
    match raw {
        None => Ok(DEFAULT_LOG),
        Some(raw) => raw
            .parse::<usize>()
            .map(|n| n.clamp(1, MAX_LOG))
            .map_err(|_| ApiError::bad_request(format!("lines must be a number, not {raw:?}"))),
    }
}

/// The feed as agenttop's log view reads it, last `n` entries; and whether
/// older ones were left out.
fn entries(events: &[Event], n: usize) -> (Vec<Value>, bool) {
    let all: Vec<Value> = events
        .iter()
        .flat_map(prettify)
        .map(|e| {
            json!({
                "ts": time(Some(e.ts)),
                "tag": e.tag,
                "source": e.source,
                "body": e.body,
            })
        })
        .collect();
    let skip = all.len().saturating_sub(n);
    (all[skip..].to_vec(), skip > 0)
}

fn log(dirs: &Dirs<'_>, id: &str, lines: usize) -> ApiResult {
    let store = open(dirs)?;
    let (run, store) = find(store.as_ref(), id)?;
    // Noise events (rate-limit pings, lifecycle markers) render as nothing,
    // so read twice as many as asked for to fill the page.
    let want = u32::try_from(lines * 2).unwrap_or(u32::MAX);
    let events = store.last_events(&run.id, want).map_err(|e| internal(&e))?;
    let (entries, cut) = entries(&events, lines);
    let log_file = run.log_path.as_deref().is_some_and(Path::is_file);
    Ok(json!({
        "run_id": run.id,
        "state": run.state.as_str(),
        "live": is_live(&run),
        "pruned": !log_file && !is_live(&run),
        "truncated": cut || events.len() as u64 >= u64::from(want),
        "entries": entries,
    }))
}

#[cfg(test)]
#[path = "../tests/agent.rs"]
mod tests;
