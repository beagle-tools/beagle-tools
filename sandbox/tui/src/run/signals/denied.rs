//! Checks an agent's `blocked_auth` against the proxy before taking it.
//! When the proxy refuses a `CONNECT`, git and gh print 403 / Forbidden,
//! which an agent can read as a dead login. If the agent's summary is a
//! proxy refusal, or names a host the access log shows DENIED, the stop is
//! `agent_blocked` with the `net allow` hint: the credential was never tried.
//!
//! ```text
//! stop.json blocked_auth ──▶ summary is a proxy 403?            ──┐
//!                        └─▶ a DENIED host in proxy-access.log    ├─ yes ─▶ agent_blocked
//!                            that the summary names?            ──┘  no ──▶ blocked_auth
//! ```

use beagle_sandbox_policy::netdeny;

use super::AgentStop;
use crate::net::watch::{Entry, ACCESS_LOG};
use crate::run::folder::Layout;
use crate::stop::StopReason;
use crate::tui::data;

/// How many of the newest access-log lines are searched.
const RECENT: usize = 400;

/// `stop` as it should be taken in sandbox `id`.
pub(crate) fn recheck(layout: &Layout, id: &str, stop: AgentStop) -> AgentStop {
    if stop.reason != StopReason::BlockedAuth {
        return stop;
    }
    let host = match netdeny::proxy_denial(&stop.summary) {
        Some(d) => d.host.or_else(|| denied_named(layout, &stop.summary)),
        None => match denied_named(layout, &stop.summary) {
            Some(h) => Some(h),
            None => return stop,
        },
    };
    let host = host.unwrap_or_else(|| "<host>".to_owned());
    AgentStop {
        reason: StopReason::AgentBlocked,
        summary: format!(
            "the proxy refused {host}; the agent reported it as blocked_auth, but it is a network \
             denial, not a credential failure (`beagle sandbox net {id} allow {host}` if it \
             should be reachable): {}",
            stop.summary
        ),
    }
}

/// The newest host the proxy DENIED that `summary` names.
fn denied_named(layout: &Layout, summary: &str) -> Option<String> {
    data::tail_lines(&layout.root.join(ACCESS_LOG), RECENT)
        .iter()
        .rev()
        .filter_map(|l| Entry::parse(l))
        .filter(|e| !e.allowed())
        .map(|e| e.host())
        .find(|h| h != "-" && names(summary, h))
}

/// Whether `text` has `host` as a whole name (not `github.com` inside
/// `api.github.com`).
fn names(text: &str, host: &str) -> bool {
    let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-');
    text.match_indices(host).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + host.len()..].chars().next();
        !before.is_some_and(part) && !after.is_some_and(|c| part(c) && c != '.')
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // panicking is the correct failure mode in tests

    use super::*;

    fn stop(reason: StopReason, summary: &str) -> AgentStop {
        AgentStop {
            reason,
            summary: summary.to_owned(),
        }
    }

    fn layout_with(log: &str) -> (tempfile::TempDir, Layout) {
        let home = tempfile::tempdir().unwrap();
        let layout = Layout::new(home.path(), "x-1a2b");
        std::fs::create_dir_all(layout.logs()).unwrap();
        std::fs::write(layout.root.join(ACCESS_LOG), log).unwrap();
        (home, layout)
    }

    const DENIED: &str = "{\"time\":\"t\",\"method\":\"CONNECT\",\"host\":\"api.github.com\",\
                          \"port\":\"443\",\"status\":\"403\",\"result\":\"TCP_DENIED\"}\n";

    #[test]
    fn a_proxy_403_reported_as_auth_is_agent_blocked() {
        let (_h, l) = layout_with("");
        let s = stop(
            StopReason::BlockedAuth,
            "gh pr list failed: Post \"https://api.github.com/graphql\": Forbidden",
        );
        let got = recheck(&l, "x-1a2b", s);
        assert_eq!(got.reason, StopReason::AgentBlocked);
        assert!(got
            .summary
            .contains("beagle sandbox net x-1a2b allow api.github.com"));
    }

    #[test]
    fn a_denied_host_the_summary_names_is_agent_blocked() {
        let (_h, l) = layout_with(DENIED);
        let s = stop(StopReason::BlockedAuth, "can't reach api.github.com: 403");
        let got = recheck(&l, "x-1a2b", s);
        assert_eq!(got.reason, StopReason::AgentBlocked, "{}", got.summary);
        assert!(got.summary.ends_with("can't reach api.github.com: 403"));
    }

    #[test]
    fn a_real_auth_failure_stays_blocked_auth() {
        let (_h, l) = layout_with(DENIED);
        for summary in [
            "HTTP 401: Bad credentials (https://github.com/graphql)",
            "token for notapi.github.com expired",
        ] {
            let got = recheck(&l, "x-1a2b", stop(StopReason::BlockedAuth, summary));
            assert_eq!(got.reason, StopReason::BlockedAuth, "{summary}");
        }
        let done = recheck(&l, "x-1a2b", stop(StopReason::Done, "api.github.com"));
        assert_eq!(done.reason, StopReason::Done);
    }

    #[test]
    fn host_names_are_whole() {
        assert!(names(
            "Post https://api.github.com/graphql",
            "api.github.com"
        ));
        assert!(names("reach api.github.com.", "api.github.com"));
        assert!(!names("api.github.com", "github.com"));
        assert!(!names("github.community", "github.com"));
    }
}
