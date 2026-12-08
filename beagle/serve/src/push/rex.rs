//! Rex, the terminal multiplexer, as a push source. Until Rex sends its
//! own notifications, a Claude Code hook in a Rex session runs `beagle
//! events emit --tool rex …` ([`super::emit`]), which writes
//! `events/rex.jsonl` in the shared record shape: `project` is the Rex
//! session id, `project_title` its name, `task_title` the tab, and
//! `rex` the block id and host (`docs/serve-push.md`, "Rex").

use beagle_utils::events::Kind;

/// The tool name in records and the spool's file name.
pub const TOOL: &str = "rex";

/// Rex's events, in the order the app lists them.
pub const CATALOG: [Kind; 3] = [
    Kind {
        kind: "blocked",
        label: "An agent needs you",
        default: true,
        sound: true,
    },
    Kind {
        kind: "done",
        label: "An agent finished",
        default: true,
        sound: false,
    },
    Kind {
        kind: "notification",
        label: "Every other agent notification (noisy)",
        default: false,
        sound: false,
    },
];

/// Kinds a Rex hook may emit that only record a session's state and never
/// push: `working` (the agent went back to work) clears a session from
/// `GET /v1/rex/sessions`. Not in [`CATALOG`], so the app shows no switch
/// for them and no phone's settings can allow them.
pub const STATE_KINDS: [&str; 1] = ["working"];

/// The app link for a session: `beagle://rex/sessions/<id>`, the id
/// percent-encoded (`session:…` has a colon).
#[must_use]
pub fn link(session: &str) -> String {
    format!(
        "beagle://rex/sessions/{}",
        crate::pair::percent_encode(session)
    )
}

/// The banner's second line for `kind` in tab `tab` (may be empty), in
/// scout's style (`■ Needs you: …`).
#[must_use]
pub fn subtitle(kind: &str, tab: &str) -> String {
    let what = match kind {
        "blocked" => "■ Needs you",
        "done" => "✔ Done",
        "working" => "● Working",
        _ => "● Notification",
    };
    if tab.is_empty() {
        what.to_owned()
    } else {
        format!("{what}: {tab}")
    }
}

#[cfg(test)]
#[path = "../tests/push_rex.rs"]
mod tests;
