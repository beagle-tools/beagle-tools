//! `/v1/sandbox/…`: `beagle sandbox` runs, read from their run folders
//! (`~/.local/state/beagle/sandbox/<id>/`) through `sandbox::view`, the
//! same reads its TUI makes. Read-only: stopping and resuming stay on the
//! Mac. Nothing from the Keychain, a run's env or its credentials is read;
//! the last event and stop detail are scrubbed like the run's pushes.

use std::path::Path;

use ::sandbox::view::{self, Detail, Pr, Run, Traffic};
use serde_json::{json, Value};
use time::OffsetDateTime;

use super::{ApiError, ApiResult};
use crate::http::Request;

/// Proxy rows in a run's detail.
pub const TRAFFIC_ROWS: usize = 50;

/// Routes `rest` (the path after `/v1/sandbox`); `home` holds the run
/// folders.
///
/// # Errors
/// [`ApiError`] for unknown paths, bad ids and unknown runs.
pub fn route(home: &Path, rest: &[&str], req: &Request) -> ApiResult {
    let now = OffsetDateTime::now_utc();
    match rest {
        [] => Ok(list(home, now)),
        [id] => detail(home, id, now),
        _ => Err(ApiError::not_found(format!("no endpoint {}", req.path))),
    }
}

fn list(home: &Path, now: OffsetDateTime) -> Value {
    let runs: Vec<Value> = view::runs(home, now).iter().map(run).collect();
    json!({ "runs": runs })
}

fn detail(home: &Path, id: &str, now: OffsetDateTime) -> ApiResult {
    if !view::valid_id(id) {
        return Err(ApiError::bad_request(format!("not a sandbox id: {id:?}")));
    }
    let Some(Detail {
        run: r,
        checkpoint,
        prs,
        prs_planned,
        scout_project,
        scout_task,
        traffic,
    }) = view::detail(home, id, now, TRAFFIC_ROWS)
    else {
        return Err(ApiError::not_found(format!("no sandbox {id}")));
    };
    let mut body = run(&r);
    let extra = json!({
        "checkpoint": checkpoint,
        "prs": prs.iter().map(pr).collect::<Vec<_>>(),
        "prs_planned": prs_planned,
        "scout_project": scout_project,
        "scout_task": scout_task,
        "traffic": traffic.iter().map(row).collect::<Vec<_>>(),
    });
    if let (Value::Object(body), Value::Object(extra)) = (&mut body, extra) {
        body.extend(extra);
    }
    Ok(body)
}

fn run(r: &Run) -> Value {
    json!({
        "id": r.id,
        "title": r.title,
        "status": r.status,
        "live": r.live,
        "attempt": r.attempt,
        "round": r.round,
        "max_rounds": r.max_rounds,
        "cost_usd": r.cost_usd,
        "max_usd": r.max_usd,
        "started": empty_null(&r.started),
        "updated": empty_null(&r.updated),
        "runtime_secs": r.runtime_secs,
        "last_event": r.last_event,
        "stop_reason": r.stop_reason,
        "detail": r.detail,
        "link": ::sandbox::push::link(&r.id),
    })
}

fn pr(p: &Pr) -> Value {
    json!({ "name": p.name, "title": p.title, "number": p.number, "url": p.url })
}

fn row(t: &Traffic) -> Value {
    json!({
        "time": t.time,
        "method": t.method,
        "host": t.host,
        "port": t.port,
        "status": t.status,
        "sent": t.sent,
        "received": t.received,
        "allowed": t.allowed,
    })
}

fn empty_null(s: &str) -> Value {
    if s.is_empty() {
        Value::Null
    } else {
        Value::String(s.to_owned())
    }
}

#[cfg(test)]
#[path = "../tests/sandbox.rs"]
mod tests;
