//! `POST /v1/rex/sessions/<id>/open`: the phone calls this just before it
//! switches to the Rex iOS app. The answer is immediate (`202`); a
//! background thread waits for that app to connect to the Rex server and
//! then tells it to show the session:
//! `rex -C <client> do session.select session_id=<id>`.
//!
//! The only write outside `/v1/devices`. The id is checked twice — its
//! shape, then that `rex ls --json` lists it — and every `rex` call is a
//! [`Command`] with separate arguments, never a shell.

use std::fmt::Debug;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::rex::percent_decode;
use super::{ApiError, ApiResult};

/// How long the background thread waits for the Rex iOS app to connect.
pub const WAIT: Duration = Duration::from_secs(15);
/// How often it asks `rex client ls` meanwhile.
pub const POLL: Duration = Duration::from_millis(500);
/// The longest one `rex` call may take.
const TIMEOUT: Duration = Duration::from_secs(10);
/// The most characters after `session:` in an id.
const MAX_ID: usize = 64;
/// Where the Rex Mac app keeps its CLI, under `$HOME`, when `rex` is not on
/// `PATH` (a launchd agent's `PATH` is minimal).
const APP_CLI: &str =
    "Library/Application Support/com.superlogical.rex/RexServer/Versions/Current/Rex Server.app/Contents/MacOS/rex";

/// Runs `rex <args>` and returns its stdout (tests use a fake).
pub trait RexCli: Debug + Send + Sync {
    /// The output of `rex <args>`.
    ///
    /// # Errors
    /// Why it failed, for the log.
    fn run(&self, args: &[&str]) -> Result<String, String>;
}

/// A shared [`RexCli`].
pub type Shared = Arc<dyn RexCli>;

/// The real `rex` binary.
#[derive(Debug, Default, Clone, Copy)]
pub struct Cli;

impl RexCli for Cli {
    fn run(&self, args: &[&str]) -> Result<String, String> {
        let mut cmd = Command::new(program());
        // Never start a Rex server just because the phone asked.
        cmd.arg("--autostart=false").args(args);
        let shown = format!("`rex {}`", args.join(" "));
        let out = beagle_utils::process::output_with_timeout(&mut cmd, TIMEOUT)
            .map_err(|e| format!("{shown}: {e}"))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!("{shown} failed: {}", stderr.trim()));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

/// `rex`: on `PATH` (augmented with Homebrew's and the login shell's),
/// else the Rex Mac app's, else plain `rex`.
fn program() -> PathBuf {
    beagle_utils::process::which("rex")
        .or_else(|| {
            let app = PathBuf::from(std::env::var_os("HOME")?).join(APP_CLI);
            app.is_file().then_some(app)
        })
        .unwrap_or_else(|| PathBuf::from("rex"))
}

/// Whether `id` is a Rex session id: `session:` then 1–64 hex digits and
/// dashes (`session:01a251ad-b1ef-7c3c-80b1-efb0837c514b`).
#[must_use]
pub fn valid_id(id: &str) -> bool {
    id.strip_prefix("session:").is_some_and(|rest| {
        !rest.is_empty()
            && rest.len() <= MAX_ID
            && rest.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
    })
}

/// The session ids in `rex ls --json` output (`.sessions[].session_id`).
#[must_use]
pub fn session_ids(ls_json: &str) -> Vec<String> {
    let parsed: Value = serde_json::from_str(ls_json).unwrap_or_default();
    parsed["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["session_id"].as_str().map(str::to_owned))
        .collect()
}

/// The connected Rex iOS client in `rex client ls --json` output
/// (`.clients[]` with `.info.platform == "ios"` and `.connection_state ==
/// "connected"`); of several, the one that connected last.
#[must_use]
pub fn ios_client(clients_json: &str) -> Option<String> {
    let parsed: Value = serde_json::from_str(clients_json).ok()?;
    parsed["clients"]
        .as_array()?
        .iter()
        .filter(|c| c["info"]["platform"] == "ios" && c["connection_state"] == "connected")
        .max_by(|a, b| {
            let at = |c: &Value| c["connected_at"].as_str().unwrap_or_default().to_owned();
            at(a).cmp(&at(b))
        })
        .and_then(|c| c["client_id"].as_str().map(str::to_owned))
}

/// Waits (up to `wait`, asking every `poll`, sleeping through `sleep`) for
/// a connected Rex iOS client, then selects `session` on it. Returns the
/// client id.
///
/// # Errors
/// No iOS client connected in time, or the select failed.
pub fn select(
    rex: &dyn RexCli,
    session: &str,
    wait: Duration,
    poll: Duration,
    mut sleep: impl FnMut(Duration),
) -> Result<String, String> {
    let tries = wait.as_millis() / poll.as_millis().max(1) + 1;
    let mut last = String::new();
    for attempt in 0..tries {
        match rex.run(&["client", "ls", "--json"]) {
            Ok(out) => {
                if let Some(client) = ios_client(&out) {
                    let arg = format!("session_id={session}");
                    rex.run(&["-C", &client, "do", "session.select", &arg])?;
                    return Ok(client);
                }
            }
            Err(e) => last = e,
        }
        if attempt + 1 < tries {
            sleep(poll);
        }
    }
    let why = if last.is_empty() {
        String::new()
    } else {
        format!(" (last error: {last})")
    };
    Err(format!(
        "no Rex iOS app connected within {}s{why}",
        wait.as_secs()
    ))
}

/// `POST /v1/rex/sessions/<raw>/open`: checks the id, then queues the
/// select on a background thread.
///
/// # Errors
/// `400` for an id that isn't a session id, `404` for one Rex doesn't
/// list, `502 rex_unavailable` when `rex ls` fails.
pub fn open(rex: &Shared, raw: &str) -> ApiResult {
    let session = percent_decode(raw);
    if !valid_id(&session) {
        return Err(ApiError::bad_request(
            "the session id must look like session:<uuid>",
        ));
    }
    let listed = rex.run(&["ls", "--json"]).map_err(|e| {
        eprintln!("beagle serve: rex: open {session}: {e}");
        ApiError {
            status: 502,
            code: "rex_unavailable",
            message: format!("could not list Rex sessions: {e}"),
        }
    })?;
    if !session_ids(&listed).contains(&session) {
        return Err(ApiError::not_found(format!("no Rex session {session}")));
    }
    let rex = Arc::clone(rex);
    let spawned = std::thread::Builder::new()
        .name("rex-open".into())
        .spawn(
            move || match select(rex.as_ref(), &session, WAIT, POLL, std::thread::sleep) {
                Ok(client) => eprintln!("beagle serve: rex: open {session}: selected on {client}"),
                Err(e) => eprintln!("beagle serve: rex: open {session}: {e}"),
            },
        );
    if let Err(e) = spawned {
        return Err(ApiError::internal(format!(
            "could not start the select: {e}"
        )));
    }
    Ok(json!({ "queued": true }))
}

#[cfg(test)]
#[path = "../tests/rex_open.rs"]
pub(crate) mod tests;
