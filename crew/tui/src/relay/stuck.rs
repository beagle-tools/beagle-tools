//! A lead stopped on a Claude Code screen that is not a permission prompt
//! (a login, auth, usage-limit or overload message), read from a captured
//! pane. Pure: text in, [`Stuck`] out.
//!
//! ```text
//!   ⎿  Not logged in · Please run /login        ◀─ a line starting with a
//!                                                   marker, in the last
//! ────────────────────────────────────────          BOTTOM lines
//! ❯
//! ────────────────────────────────────────
//! ```
//!
//! A line counts when, less its decoration (`⎿`, `⏺`, box sides) and an
//! `API Error: ` in front, it *starts* with one of [`MARKERS`]: Claude
//! Code prints these as a line of their own, while a lead's diff, code or
//! prose quoting them has something else in front. Older lines that have
//! scrolled up don't count, nor does a screen with a permission prompt
//! (`relay::dialogs` has it) or a turn still running (`esc to interrupt`:
//! it is retrying, not stuck).
//!
//! The markers are Claude Code's own texts, found in its binaries
//! (2.1.277 and 2.1.301–2.1.303, `·` is U+00B7):
//!
//! - login: `Not logged in · Please run /login`,
//!   `Login expired · Please run /login`,
//!   `OAuth token revoked · Please run /login`,
//!   `Authentication required · Sign in again to continue`,
//!   `Session expired. Please run /login to sign in again.`,
//!   `Please run /login · API Error: <status> <body>`
//! - auth: `Invalid API key · Fix external API key`,
//!   `Invalid auth token · Fix external auth token`,
//!   `Failed to authenticate. API Error: …`,
//!   `Your organization has disabled API key authentication · …`,
//!   `Your ANTHROPIC_API_KEY belongs to a disabled organization · …`
//! - limit: `You've hit your <limit> · resets <time>` (`session limit`,
//!   `weekly limit`, `Opus limit`, `usage limit`, …),
//!   `Usage limit reached · continuing automatically …`,
//!   `You're out of usage credits`, `API Error: Request rejected (429)`
//! - overloaded: `API Error: Repeated 529 Overloaded errors` (retries
//!   used up), `Opus is experiencing high load, please use /model …` (and
//!   `Fable …`), `Server is temporarily limiting requests (not your …`

use super::dialog;
use crate::names;

/// The longest line crew passes on, in characters.
pub const MAX_LINE: usize = 200;

/// How many lines at the bottom of the screen are read (Claude Code's
/// input box and status line take about six).
pub const BOTTOM: usize = 15;

/// Claude Code's spinner line while a turn runs.
pub const WORKING: &str = "esc to interrupt";

/// What a stuck lead is stuck on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// Signed out, or its login expired.
    Login,
    /// A bad API key or auth token.
    Auth,
    /// A usage or rate limit.
    Limit,
    /// The API is overloaded.
    Overloaded,
}

impl Kind {
    /// `login`, `auth`, `limit` or `overloaded`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Login => "login",
            Self::Auth => "auth",
            Self::Limit => "limit",
            Self::Overloaded => "overloaded",
        }
    }

    /// What the user does about it, one sentence for the manager.
    pub fn what_to_do(self, project: &str) -> String {
        match self {
            Self::Login | Self::Auth => format!(
                "Run `claude /login` (or fix the API key) in any terminal, then `beagle crew \
                 lead {project}` resumes it."
            ),
            Self::Limit => "It waits for the limit to reset; nothing to do unless it stays \
                            stuck after the reset time."
                .to_owned(),
            Self::Overloaded => format!(
                "Usually clears by itself; if it stays, `beagle crew lead {project} --fresh` \
                 after its handoff."
            ),
        }
    }
}

/// The start of each line Claude Code shows on such a screen, with its
/// kind (first match wins).
pub const MARKERS: &[(Kind, &str)] = &[
    (Kind::Login, "Please run /login"),
    (Kind::Login, "Not logged in"),
    (Kind::Login, "Login expired"),
    (Kind::Login, "OAuth token revoked"),
    (Kind::Login, "Authentication required · Sign in again"),
    (Kind::Login, "Session expired. Please run /login"),
    (Kind::Auth, "Invalid API key"),
    (Kind::Auth, "Invalid auth token"),
    (Kind::Auth, "Failed to authenticate"),
    (
        Kind::Auth,
        "Your organization has disabled API key authentication",
    ),
    (
        Kind::Auth,
        "Your ANTHROPIC_API_KEY belongs to a disabled organization",
    ),
    (Kind::Limit, "You've hit your "),
    (Kind::Limit, "Usage limit reached"),
    (Kind::Limit, "You're out of usage credits"),
    (Kind::Limit, "Request rejected (429)"),
    (Kind::Overloaded, "Repeated 529 Overloaded errors"),
    (Kind::Overloaded, "Opus is experiencing high load"),
    (Kind::Overloaded, "Fable is experiencing high load"),
    (Kind::Overloaded, "Server is temporarily limiting requests"),
];

/// Claude Code's prefix on an API error line.
const API_ERROR: &str = "API Error: ";

/// A lead stuck on a screen nobody sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stuck {
    /// What it is stuck on.
    pub kind: Kind,
    /// The screen line that says so, clean (at most [`MAX_LINE`]).
    pub line: String,
}

/// The stuck screen at the bottom of `screen`, if it is one.
pub fn find(screen: &str) -> Option<Stuck> {
    if dialog::find(screen).is_some() {
        return None;
    }
    let lines: Vec<&str> = screen.lines().collect();
    let end = lines
        .iter()
        .rposition(|l| !l.trim().is_empty())
        .map_or(0, |i| i + 1);
    let bottom = &lines[end.saturating_sub(BOTTOM)..end];
    if bottom.iter().any(|l| l.contains(WORKING)) {
        return None;
    }
    bottom.iter().rev().find_map(|l| {
        let text = strip(l);
        let kind = kind_of(text)?;
        Some(Stuck {
            kind,
            line: names::clean(text, MAX_LINE),
        })
    })
}

/// The kind of `text` (a stripped line), if it starts with a marker.
fn kind_of(text: &str) -> Option<Kind> {
    let bare = text.strip_prefix(API_ERROR).unwrap_or(text);
    MARKERS
        .iter()
        .find(|(_, m)| text.starts_with(m) || bare.starts_with(m))
        .map(|(kind, _)| *kind)
}

/// A line less its decoration: blanks, box sides and Claude Code's
/// message marks.
fn strip(line: &str) -> &str {
    line.trim()
        .trim_start_matches(['│', '┃', '⎿', '⏺', '●', ' ', '\u{a0}'])
        .trim_end_matches(['│', '┃'])
        .trim()
}
