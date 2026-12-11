//! Telling the sandbox proxy's refusal apart from a credential failure in
//! what git and gh print. Both reach GitHub through squid; when squid
//! refuses the `CONNECT`, the request never reaches GitHub, but the error
//! still says 403 / Forbidden, which reads like a dead login.
//!
//! ```text
//! git (curl): unable to access 'https://github.com/o/r/': CONNECT tunnel failed, response 403
//!             … Received HTTP code 403 from proxy after CONNECT
//! gh (Go):    Post "https://api.github.com/graphql": Forbidden
//! GitHub:     HTTP 403: Resource not accessible … / The requested URL returned error: 403
//!             (these are GitHub's own answers: not a proxy denial)
//! ```
//!
//! [`run`] runs git or gh for `sbx-pr`: a proxy denial is tried once more
//! after `SBX_PR_RETRY_SECS` (default 5) seconds, in case the proxy was
//! mid-change, and if it is refused again the error says so.

use std::process::Command;
use std::time::Duration;

/// A refusal by the sandbox proxy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Denial {
    /// The host it refused, when the message names one.
    pub host: Option<String>,
}

/// Whether `text` (what git or gh printed) is the proxy refusing a
/// connection rather than the far end answering 401/403.
#[must_use]
pub fn proxy_denial(text: &str) -> Option<Denial> {
    text.lines().find_map(|line| {
        let low = line.to_ascii_lowercase();
        let curl = low.contains("connect tunnel failed, response 403")
            || low.contains("403 from proxy after connect");
        // Go's HTTP client turns a refused CONNECT into the bare status
        // text after the URL; GitHub's own 403 comes back as `HTTP 403: …`.
        let go = low.trim_end().ends_with(": forbidden") && !low.contains("http 403");
        (curl || go).then(|| Denial {
            host: host_in(line),
        })
    })
}

/// The host of the first `http(s)://` URL in `line`.
fn host_in(line: &str) -> Option<String> {
    let at = line.find("://")? + 3;
    let host: String = line[at..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
        .collect();
    (!host.is_empty()).then_some(host)
}

/// What to tell the agent after a proxy denial in sandbox `id`.
#[must_use]
pub fn explain(d: &Denial, id: &str) -> String {
    let host = d.host.as_deref().unwrap_or("<host>");
    format!(
        "the sandbox proxy refused the connection to {host}. This is a network denial, not a \
         login problem (GitHub never saw the credential), so it is not blocked_auth. If {host} \
         should be reachable, the person can run `beagle sandbox net {id} allow {host}`; \
         otherwise stop with agent_blocked naming {host}."
    )
}

/// Runs `cmd` (`name` and the first `args` label its error); its stdout
/// trimmed, or what it said. `id` is the sandbox, for the `net allow` hint.
///
/// # Errors
///
/// What the command printed when it fails, explained when the proxy
/// refused it twice.
pub fn run(cmd: &mut Command, name: &str, args: &[&str], id: &str) -> Result<String, String> {
    let first = run_once(cmd, name, args);
    let Err(e) = &first else { return first };
    if proxy_denial(e).is_none() {
        return first;
    }
    let secs = std::env::var("SBX_PR_RETRY_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(5)
        .min(60);
    std::thread::sleep(Duration::from_secs(secs));
    run_once(cmd, name, args).map_err(|e| match proxy_denial(&e) {
        Some(d) => format!("{}\n{e}", explain(&d, id)),
        None => e,
    })
}

fn run_once(cmd: &mut Command, name: &str, args: &[&str]) -> Result<String, String> {
    let out = cmd.output().map_err(|e| format!("can't run {name}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        let said = String::from_utf8_lossy(&out.stderr);
        let shown: Vec<&str> = args.iter().take(4).copied().collect();
        Err(format!(
            "`{name} {}` failed: {}",
            shown.join(" "),
            said.trim()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The host of the denial in `text`, `""` when it names none.
    fn host(text: &str) -> Option<String> {
        proxy_denial(text).map(|d| d.host.unwrap_or_default())
    }

    #[test]
    fn a_refused_connect_is_a_proxy_denial() {
        let gh = host("failed: Post \"https://api.github.com/graphql\": Forbidden");
        assert_eq!(gh.as_deref(), Some("api.github.com"));
        let git = host(
            "fatal: unable to access 'https://github.com/o/r.git/': CONNECT tunnel failed, \
             response 403",
        );
        assert_eq!(git.as_deref(), Some("github.com"));
        let curl = host("curl: (56) Received HTTP code 403 from proxy after CONNECT");
        assert_eq!(curl.as_deref(), Some(""));
    }

    #[test]
    fn githubs_own_403_and_401_are_not() {
        for text in [
            "HTTP 403: Resource not accessible by integration (https://api.github.com/graphql)",
            "HTTP 401: Bad credentials (https://api.github.com/graphql)",
            "fatal: unable to access 'https://github.com/o/r.git/': The requested URL returned \
             error: 403",
            "remote: Permission to o/r.git denied to someone.",
            "gh: HTTP 403: Forbidden (https://api.github.com/repos/o/r)",
            "",
        ] {
            assert_eq!(proxy_denial(text), None, "{text}");
        }
    }

    #[test]
    fn the_explanation_names_the_host_and_the_fix() {
        let d = Denial {
            host: Some("api.github.com".to_owned()),
        };
        let text = explain(&d, "fix-3f9a");
        assert!(text.contains("not blocked_auth"), "{text}");
        assert!(text.contains("beagle sandbox net fix-3f9a allow api.github.com"));
    }
}
