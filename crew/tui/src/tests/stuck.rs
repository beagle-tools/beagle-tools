//! Reading a lead stuck on a login, auth, limit or overload screen from
//! its pane (`relay/stuck.rs`), with Claude Code's own texts.

use std::fmt::Write as _;

use super::dialog::{IDLE, PROMPT};
use crate::relay::dialog;
use crate::relay::stuck::{find, Kind, Stuck, MAX_LINE};

/// A lead's pane that ends on `message` above an empty input box.
pub(super) fn stuck_on(message: &str) -> String {
    format!(
        "\
⏺ Running the tests before the push.

⏺ Bash(cargo test)
  ⎿  test result: ok. 42 passed

  ⎿  {message}

────────────────────────────────────────────────────────────────────────────────
❯
────────────────────────────────────────────────────────────────────────────────
  ⏵⏵ accept edits on (shift+tab to cycle)
"
    )
}

pub(super) const LOGIN: &str = "Not logged in · Please run /login";
pub(super) const LIMIT: &str = "You've hit your session limit · resets 3pm (Europe/Berlin)";
pub(super) const OVERLOADED: &str = "API Error: Repeated 529 Overloaded errors";

fn stuck(kind: Kind, line: &str) -> Stuck {
    Stuck {
        kind,
        line: line.to_owned(),
    }
}

#[test]
fn a_login_screen_is_login() {
    for line in [
        LOGIN,
        "Login expired · Please run /login",
        "OAuth token revoked · Please run /login",
        "Authentication required · Sign in again to continue",
        "Session expired. Please run /login to sign in again.",
        "Please run /login · API Error: 401 {\"type\":\"error\",\"error\":{\"type\":\
         \"authentication_error\",\"message\":\"OAuth token has expired.\"}}",
    ] {
        assert_eq!(
            find(&stuck_on(line)),
            Some(stuck(Kind::Login, line)),
            "{line}"
        );
    }
}

#[test]
fn a_bad_key_or_token_is_auth() {
    for line in [
        "Invalid API key · Fix external API key",
        "Invalid auth token · Fix external auth token",
        "Failed to authenticate. API Error: 401 invalid x-api-key",
        "Your organization has disabled API key authentication · Run /login to sign in with \
         your claude.ai account",
    ] {
        assert_eq!(
            find(&stuck_on(line)),
            Some(stuck(Kind::Auth, line)),
            "{line}"
        );
    }
}

#[test]
fn a_usage_or_rate_limit_is_limit() {
    for line in [
        LIMIT,
        "You've hit your weekly limit · resets Dec 20, 9am · progress saved",
        "Usage limit reached · continuing automatically at 3pm · esc to cancel",
        "You're out of usage credits · resets 5pm",
        "API Error: Request rejected (429)",
    ] {
        assert_eq!(
            find(&stuck_on(line)),
            Some(stuck(Kind::Limit, line)),
            "{line}"
        );
    }
}

#[test]
fn an_overloaded_api_is_overloaded() {
    for line in [
        OVERLOADED,
        "Opus is experiencing high load, please use /model to switch to Sonnet",
        "Server is temporarily limiting requests (not your usage limit)",
    ] {
        assert_eq!(
            find(&stuck_on(line)),
            Some(stuck(Kind::Overloaded, line)),
            "{line}"
        );
    }
}

#[test]
fn the_line_is_cleaned_and_cut() {
    let long = format!("{LOGIN} \u{1b}[31m{}", "x".repeat(400));
    let got = find(&stuck_on(&long)).unwrap();
    assert_eq!(got.kind, Kind::Login);
    assert!(got.line.chars().count() <= MAX_LINE, "{}", got.line);
    assert!(!got.line.contains('\u{1b}'));
}

#[test]
fn text_scrolled_up_out_of_the_bottom_does_not_count() {
    let mut screen = format!("  ⎿  {LOGIN}\n");
    for i in 0..20 {
        writeln!(screen, "  ⎿  line {i} of later output").unwrap();
    }
    screen.push_str(IDLE);
    assert_eq!(find(&screen), None);
    // Blank rows below the input box don't push it out.
    let padded = format!("{}{}", stuck_on(LOGIN), "\n".repeat(40));
    assert_eq!(find(&padded).unwrap().kind, Kind::Login);
}

#[test]
fn a_permission_prompt_is_not_stuck() {
    let screen = format!(
        "  ⎿  {LIMIT}\n\n Bash command\n   git status\n\n Do you want to proceed?\n ❯ 1. Yes\n   \
         2. No\n"
    );
    assert!(dialog::find(&screen).is_some(), "a prompt is up");
    assert_eq!(find(&screen), None);
    assert_eq!(find(PROMPT), None);
}

#[test]
fn an_idle_box_a_running_turn_and_quoted_text_are_not_stuck() {
    assert_eq!(find(IDLE), None);
    assert_eq!(find(""), None);
    let working = stuck_on(OVERLOADED).replace("❯\n", "✻ Retrying… (12s · esc to interrupt)\n❯\n");
    assert_eq!(find(&working), None, "still running: it is retrying");
    // A lead's diff or prose quoting the texts.
    for quoted in [
        "+    (Kind::Login, \"Please run /login\"),",
        "The screen said \"Not logged in · Please run /login\".",
        "Update(src/relay/stuck.rs) You've hit your limit",
    ] {
        assert_eq!(find(&stuck_on(quoted)), None, "{quoted}");
    }
}
