//! `GET /v1/features`: which tools are on; `PUT /v1/features/{tool}`:
//! turn one on or off, through `beagle features` ([`crate::features`]).

use beagle_utils::features::{document, find, Switches};
use serde::Deserialize;
use serde_json::Value;

use crate::api::{ApiError, ApiResult};
use crate::features::{Outcome, Request as Switch, Switcher};
use crate::http::Request;

/// `GET /v1/features`: `beagle features list --json`'s document.
///
/// # Errors
/// Never in practice; `500` if the document can't be serialized.
pub fn get(switches: &Switches) -> ApiResult {
    serde_json::to_value(document(switches))
        .map_err(|e| ApiError::internal(format!("features: {e}")))
}

/// The body of `PUT /v1/features/{tool}`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    on: bool,
    #[serde(default)]
    dry_run: bool,
    #[serde(default)]
    force: bool,
}

/// `PUT /v1/features/{tool}` with `{"on": bool, "dry_run"?: bool,
/// "force"?: bool}`, through `switcher`. Answers the switch's report: the
/// `GET` document plus `dry_run` and `actions`.
///
/// # Errors
/// `415` for a body that isn't JSON, `400` for a bad body, `404
/// not_found` for a tool the registry doesn't know, `409` with
/// `feature_core`, `feature_needed` or `feature_busy` (the message as
/// `beagle features` wrote it), `500` when the switch couldn't run.
pub fn put(switcher: Option<&Switcher>, tool: &str, req: &Request) -> ApiResult {
    if !req.is_json() {
        return Err(ApiError {
            status: 415,
            code: "unsupported_media_type",
            message: "send the body as Content-Type: application/json".into(),
        });
    }
    let bad = |e: String| {
        ApiError::bad_request(format!(
            "the body must be {{\"on\": bool, \"dry_run\"?: bool, \"force\"?: bool}}: {e}"
        ))
    };
    let raw: Value = serde_json::from_slice(&req.body).map_err(|e| bad(e.to_string()))?;
    if !raw.is_object() {
        return Err(bad("not an object".into()));
    }
    let body: Body = serde_json::from_value(raw).map_err(|e| bad(e.to_string()))?;
    // Only registered ids reach the child's command line.
    let feature = find(tool).ok_or_else(|| {
        ApiError::not_found(format!(
            "unknown tool {tool:?}: GET /v1/features lists them"
        ))
    })?;
    let switcher = switcher.ok_or_else(|| ApiError::internal("features can't be switched here"))?;
    let outcome = switcher.run(&Switch {
        tool: feature.id,
        on: body.on,
        dry_run: body.dry_run,
        force: body.force,
    });
    match outcome {
        Outcome::Done(report) => {
            serde_json::to_value(report).map_err(|e| ApiError::internal(format!("features: {e}")))
        }
        Outcome::Refused(body) => Err(refused(&body.error.code, body.error.message)),
        Outcome::Failed(message) => Err(ApiError::internal(message)),
    }
}

/// A refusal from `beagle features`, by its code.
fn refused(code: &str, message: String) -> ApiError {
    let (status, code) = match code {
        "feature_core" => (409, "feature_core"),
        "feature_needed" => (409, "feature_needed"),
        "feature_busy" => (409, "feature_busy"),
        "not_found" => (404, "not_found"),
        _ => (500, "internal"),
    };
    ApiError {
        status,
        code,
        message,
    }
}

#[cfg(test)]
#[path = "../tests/features_api.rs"]
mod tests;
