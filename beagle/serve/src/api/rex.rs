//! `/v1/rex/…`: the Rex events `beagle events emit` wrote, read straight
//! from the spool (`events/rex.jsonl` and its rotated `rex.jsonl.1`), so
//! the app can show what a push was about.

use std::path::Path;

use beagle_utils::events::{rotated, spool, Record};
use serde_json::{json, Value};

use super::{ApiError, ApiResult};
use crate::http::Request;
use crate::push::rex::TOOL;

/// The most events one answer holds.
pub const MAX_EVENTS: usize = 50;

/// Routes `rest` (the path after `/v1/rex/`); `dir` is the events
/// directory.
///
/// # Errors
/// [`ApiError`] for unknown paths and unreadable spools.
pub fn route(dir: &Path, rest: &[&str], req: &Request) -> ApiResult {
    match rest {
        ["events"] => events(dir, req.param("session").map(percent_decode).as_deref()),
        _ => Err(ApiError::not_found(format!("no endpoint {}", req.path))),
    }
}

/// `GET /v1/rex/events[?session=<id>]`: newest first, at most
/// [`MAX_EVENTS`]; no spool yet is an empty list.
fn events(dir: &Path, session: Option<&str>) -> ApiResult {
    let path = spool(dir, TOOL);
    let mut lines = Vec::new();
    for file in [rotated(&path), path] {
        match std::fs::read_to_string(&file) {
            Ok(text) => lines.extend(text.lines().map(str::to_owned)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(ApiError::internal(format!(
                    "could not read {}: {e}",
                    file.display()
                )))
            }
        }
    }
    let events: Vec<Value> = lines
        .iter()
        .rev()
        .filter_map(|line| serde_json::from_str::<Record>(line).ok())
        .filter(|r| r.tool == TOOL && session.is_none_or(|s| r.project == s))
        .take(MAX_EVENTS)
        .map(|r| event(&r))
        .collect();
    Ok(json!({ "events": events }))
}

fn event(r: &Record) -> Value {
    json!({
        "id": r.id,
        "time": r.time,
        "kind": r.kind,
        "session": r.project,
        "session_name": r.project_title,
        "tab": r.task_title.as_deref().unwrap_or_default(),
        "title": r.title,
        "subtitle": r.subtitle,
        "body": r.body,
    })
}

/// A query value with `%XX` escapes decoded (`session:…` arrives as
/// `session%3A…` from some clients); a broken escape is kept as is.
fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(b)) => {
                out.push(b);
                i += 3;
            }
            (b, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
#[path = "../tests/rex.rs"]
mod tests;
