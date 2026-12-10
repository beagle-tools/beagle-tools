//! Reading `claude -p --output-format stream-json`: one JSON object per
//! line. The runner needs two things from it: the `result` line that ends
//! every iteration (turns, `total_cost_usd`) and any sign that Claude's
//! credential stopped working.
//!
//! ```text
//! {"type":"system",…}                          ──▶ Event::Other
//! {"type":"assistant","error":"authentication_failed",…}
//!                                              ──▶ Event::AuthFailed
//! {"type":"result","num_turns":7,"total_cost_usd":0.42,"is_error":false,…}
//!                                              ──▶ Event::Result
//! ```
//!
//! Auth failures are only looked for in lines Claude Code marks as errors
//! (an assistant message with an `error` field or `isApiErrorMessage`, a
//! system error, a `result` with `is_error`), never in what the agent
//! writes: an agent fixing an HTTP client says "401" all day.

use serde_json::Value;

/// What one stream-json line means to the runner.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The iteration's closing `result` line.
    Result(Usage),
    /// Claude could not authenticate; the text says why (never the token:
    /// Claude Code doesn't echo it).
    AuthFailed(String),
    /// Anything else: progress, tool calls, other errors.
    Other,
}

/// What a `result` line reports.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Usage {
    /// `num_turns`: model round trips in the iteration.
    pub turns: u64,
    /// `total_cost_usd`. On a subscription token this is Claude Code's
    /// estimate at API prices, not a bill.
    pub cost_usd: f64,
    /// `is_error`: the iteration ended in an error.
    pub is_error: bool,
}

/// The `error` codes on an assistant message that mean the credential is
/// the problem (the others, like `rate_limit` or `overloaded`, are not).
const AUTH_ERROR_CODES: &[&str] = &[
    "authentication_failed",
    "oauth_org_not_allowed",
    "verification_required",
];

/// Phrases in an error's text that mean the credential is the problem,
/// lowercase. From Claude Code's own messages and the API's 401 body.
const AUTH_PHRASES: &[&str] = &[
    "authentication_error",
    "authentication_failed",
    "failed to authenticate",
    "invalid api key",
    "invalid auth token",
    "invalid bearer token",
    "oauth token has expired",
    "oauth token revoked",
    "oauth session expired",
    "not logged in",
    "please run /login",
    "api error: 401",
    "status 401",
    "401 unauthorized",
];

/// Reads one stream-json line. Lines that aren't JSON objects (a stray
/// warning on stdout) are [`Event::Other`].
#[must_use]
pub fn parse_line(line: &str) -> Event {
    let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(line.trim()) else {
        return Event::Other;
    };
    let kind = obj.get("type").and_then(Value::as_str).unwrap_or_default();
    match kind {
        "result" => {
            let is_error = obj.get("is_error").and_then(Value::as_bool) == Some(true);
            if is_error {
                let text = [
                    text_of(obj.get("result")),
                    text_of(obj.get("errors")),
                    text_of(obj.get("subtype")),
                ]
                .join("\n");
                if let Some(why) = auth_failure(&text) {
                    return Event::AuthFailed(why);
                }
            }
            Event::Result(Usage {
                turns: obj.get("num_turns").and_then(Value::as_u64).unwrap_or(0),
                cost_usd: obj
                    .get("total_cost_usd")
                    .and_then(Value::as_f64)
                    .filter(|c| c.is_finite() && *c >= 0.0)
                    .unwrap_or(0.0),
                is_error,
            })
        }
        "assistant" => {
            let code = obj.get("error").and_then(Value::as_str);
            let flagged = obj.get("isApiErrorMessage").and_then(Value::as_bool) == Some(true)
                || obj
                    .get("message")
                    .and_then(|m| m.get("isApiErrorMessage"))
                    .and_then(Value::as_bool)
                    == Some(true);
            let text = text_of(obj.get("message").and_then(|m| m.get("content")));
            if let Some(code) = code.filter(|c| AUTH_ERROR_CODES.contains(c)) {
                return Event::AuthFailed(first_line(&text).unwrap_or(code).to_owned());
            }
            if code.is_some() || flagged {
                if let Some(why) = auth_failure(&text) {
                    return Event::AuthFailed(why);
                }
            }
            Event::Other
        }
        "system" => {
            let status = obj.get("error_status").and_then(Value::as_u64);
            let error = text_of(obj.get("error"));
            if status == Some(401) {
                return Event::AuthFailed(
                    first_line(&error)
                        .unwrap_or("the API answered 401")
                        .to_owned(),
                );
            }
            auth_failure(&error).map_or(Event::Other, Event::AuthFailed)
        }
        _ => Event::Other,
    }
}

/// The error's first line when `text` looks like an auth failure.
fn auth_failure(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    AUTH_PHRASES.iter().any(|p| lower.contains(p)).then(|| {
        first_line(text)
            .unwrap_or("authentication failed")
            .to_owned()
    })
}

/// The first non-blank line, trimmed and cut to 200 characters.
fn first_line(text: &str) -> Option<&str> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    Some(match line.char_indices().nth(200) {
        Some((i, _)) => &line[..i],
        None => line,
    })
}

/// Every string inside `value` (the text blocks of a message's content,
/// an `errors` array, a plain string), joined by newlines.
fn text_of(value: Option<&Value>) -> String {
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) => out.push(s.clone()),
            Value::Array(items) => items.iter().for_each(|i| walk(i, out)),
            Value::Object(map) => {
                for key in ["text", "message", "error"] {
                    if let Some(inner) = map.get(key) {
                        walk(inner, out);
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    if let Some(v) = value {
        walk(v, &mut out);
    }
    out.join("\n")
}

#[cfg(test)]
mod tests;
