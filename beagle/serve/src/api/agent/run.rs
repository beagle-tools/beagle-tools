//! `GET /v1/agent/runs/{id}`: one run, the workflow run it belongs to (its
//! chain, root first), and what it wrote. Split from `agent.rs` for size.

use std::path::Path;

use agent_core::lineage::Lineage;
use agent_core::state::Store;
use agent_core::types::Run;
use serde_json::{json, Map, Value};

use super::{
    entries, find, internal, is_live, open, run_json, Dirs, DETAIL_EVENTS, MAX_CHAIN, MAX_WRITEUP,
};
use crate::api::{ApiError, ApiResult};

pub(super) fn detail(dirs: &Dirs<'_>, id: &str) -> ApiResult {
    let store = open(dirs)?;
    let (run, store) = find(store.as_ref(), id)?;
    let chain = chain(store, &run)?;
    let lineage = Lineage::build(chain.iter());
    let root = lineage.roots().first().copied().unwrap_or(&run);
    let cost = lineage.subtree_cost(root);
    let children: Vec<Value> = lineage
        .children_of(&run.id)
        .iter()
        .map(|r| run_json(r))
        .collect();
    let rows: Vec<Value> = lineage
        .rows(Some(&root.id))
        .into_iter()
        .map(|(r, depth)| {
            let mut row = run_json(r);
            row["depth"] = json!(depth);
            row
        })
        .collect();
    let events = store
        .last_events(&run.id, DETAIL_EVENTS)
        .map_err(|e| internal(&e))?;
    let mut detail = run_json(&run);
    detail["params"] = params_json(&run);
    detail["workdir"] = json!(run.workdir.as_ref().map(|w| w.display().to_string()));
    detail["live"] = json!(is_live(&run));
    Ok(json!({
        "run": detail,
        "headline": headline(dirs.state, &run.id),
        "writeup": writeup(dirs, &run.id, &root.id),
        "children": children,
        "chain": {
            "root_run_id": root.id,
            "cost_usd": { "total": cost.total, "partial": cost.partial },
            "runs": rows,
        },
        "events": entries(&events, usize::MAX).0,
    }))
}

/// The run's `-p key=value` params, as agenttop's run pane spells them out.
fn params_json(run: &Run) -> Value {
    run.params
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Map<String, Value>>(raw).ok())
        .map_or_else(|| json!({}), Value::Object)
}

/// Every run in `run`'s chain: up to its root, then everything below it.
fn chain(store: &Store, run: &Run) -> Result<Vec<Run>, ApiError> {
    let mut root = run.clone();
    for _ in 0..32 {
        let Some(parent) = root.parent_run_id.as_deref() else {
            break;
        };
        match store.get_run(parent).map_err(|e| internal(&e))? {
            Some(p) => root = p,
            // Pruned: the chain starts at the oldest run still stored.
            None => break,
        }
    }
    let mut out = vec![root];
    let mut next = 0;
    while next < out.len() && out.len() < MAX_CHAIN {
        let kids = store.child_runs(&out[next].id).map_err(|e| internal(&e))?;
        for kid in kids {
            if out.len() < MAX_CHAIN && !out.iter().any(|r| r.id == kid.id) {
                out.push(kid);
            }
        }
        next += 1;
    }
    Ok(out)
}

/// The one-line headline a run writes to `data/<id>/notify.txt`.
fn headline(state: &Path, id: &str) -> Value {
    std::fs::read_to_string(state.join("data").join(id).join("notify.txt"))
        .ok()
        .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|t| !t.is_empty())
        .map_or(Value::Null, Value::String)
}

/// The write-up agenttop's `w` opens for this step, most specific first.
fn writeup(dirs: &Dirs<'_>, id: &str, root: &str) -> Value {
    let summaries = dirs.state.join("summaries");
    let mut candidates = Vec::new();
    if let Some(dir) = dirs.investigations {
        candidates.push(("investigation", dir.join(id).join("OUTPUT.md")));
    }
    candidates.push(("step", dirs.state.join("data").join(id).join("summary.md")));
    candidates.push(("run", summaries.join(format!("{id}.md"))));
    if root != id {
        candidates.push(("chain", summaries.join(format!("{root}.md"))));
    }
    for (kind, path) in candidates {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let cut = beagle_utils::text::truncate_bytes(&text, MAX_WRITEUP);
        return json!({
            "kind": kind,
            "markdown": cut,
            "truncated": cut.len() < text.len(),
        });
    }
    Value::Null
}

#[cfg(test)]
#[path = "../../tests/agent_run.rs"]
mod tests;
