//! Rex, the terminal multiplexer, as a push source. Until Rex sends its
//! own notifications, a Claude Code hook in a Rex session runs `beagle
//! events emit --tool rex …` ([`super::emit`]), which writes
//! `events/rex.jsonl` in the shared record shape: `project` is the Rex
//! session id, `project_title` its name, `task_title` the tab, and
//! `rex` the block id and host (`docs/serve-push.md`, "Rex").

use beagle_utils::events::{strip_terminal, Kind};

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

/// How long a Rex push's body may be, in characters.
pub const SUMMARY_CHARS: usize = 120;

/// The body for a Rex push: one short line, not the agent's whole
/// message. The first line that says something (headings, list and quote
/// markers, bold and code marks removed; tables, rules and code fences
/// skipped), cut to [`SUMMARY_CHARS`] on a word with `…`. Tapping the push
/// opens Rex, where the rest is.
#[must_use]
pub fn summary(raw: &str) -> String {
    let plain = strip_terminal(raw);
    let line = plain.lines().map(clean).find(|l| !l.is_empty());
    cut(&line.unwrap_or_default(), SUMMARY_CHARS)
}

/// One line without Markdown's markers, or empty when it is only markup.
fn clean(line: &str) -> String {
    let line = line.trim();
    if line.starts_with('|')
        || line.starts_with("```")
        || line.chars().all(|c| "-*_=~… ".contains(c))
    {
        return String::new();
    }
    let mut rest = line.trim_start_matches('#').trim_start();
    for marker in ["- ", "* ", "+ ", "> "] {
        rest = rest.strip_prefix(marker).unwrap_or(rest);
    }
    if let Some((n, after)) = rest.split_once(". ") {
        if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) {
            rest = after;
        }
    }
    rest.replace("**", "")
        .replace("__", "")
        .replace('`', "")
        .trim()
        .to_owned()
}

/// `text` cut to `max` characters, on a word when one ends in the second
/// half, with `…` in place of the rest.
fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let head: String = text.chars().take(max - 1).collect();
    let head = match head.rfind(' ') {
        Some(i) if head[..i].chars().count() >= max / 2 => &head[..i],
        _ => head.as_str(),
    };
    format!("{}…", head.trim_end_matches([' ', ',', ';', ':']))
}

#[cfg(test)]
#[path = "../tests/push_rex.rs"]
mod tests;
