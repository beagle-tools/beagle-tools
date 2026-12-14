//! The sandbox network: an `--internal` podman network whose only exit is a
//! squid proxy that allows HTTPS to a domain allowlist and logs every
//! request (`sandbox/docs/design.md`, "Components").
//!
//! ```text
//!  pod sbx-<id> ── sbx-<id>-net (--internal) ── sbx-<id>-squid ── podman net ── internet
//!   agent: HTTP(S)_PROXY=http://sbx-<id>-squid:3128      │ allow.txt / block.txt (ro)
//!                                                        └ logs/proxy-access.log (JSON lines)
//! ```
//!
//! This module is pure: it renders the allowlist and `squid.conf` from a
//! plan. [`podman`] turns them into podman commands behind the
//! [`crate::image::Runtime`] seam, and backs the hidden
//! `beagle sandbox net up|down <id>` used to check the network by hand.
//! [`watch`] tails a run's access log (`beagle sandbox net <id>`), and
//! [`rules`] blocks or allows a domain mid-run (`net <id> block|allow`), and
//! [`reload`] gets the edit into the running proxy.

pub(crate) mod podman;
pub(crate) mod reload;
pub(crate) mod rules;
pub(crate) mod watch;

#[cfg(test)]
mod reload_tests;
#[cfg(test)]
mod rules_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod watch_tests;

use crate::plan;

/// The squid config template; `@SANDBOX_ID@` becomes the sandbox id.
pub(crate) const SQUID_CONF: &str = include_str!("../../../deploy/proxy/squid.conf");

/// The external ACL helper squid reads allow.txt / block.txt through, so
/// a live list edit needs no reconfigure (scout task 26).
pub(crate) const LIST_ACL: &str = include_str!("../../../deploy/proxy/list-acl.sh");

/// The proxy image's Containerfile, embedded like the agent image's.
pub(crate) const PROXY_CONTAINERFILE: &str = include_str!("../../../deploy/proxy/Containerfile");

/// The port squid listens on.
pub(crate) const PROXY_PORT: u16 = 3128;

/// Hosts every sandbox may reach. A leading `.` allows the domain and every
/// subdomain (squid `dstdomain`). AWS is STS only: the agent's credentials
/// are minted on the host; each service endpoint it may read (e.g.
/// `ec2.us-east-1.amazonaws.com`) goes in the plan's `## Network`.
pub(crate) const DEFAULT_ALLOW: &[&str] = &[
    "github.com",
    "api.github.com",
    ".githubusercontent.com",
    "api.anthropic.com",
    "registry.npmjs.org",
    "pypi.org",
    "files.pythonhosted.org",
    "crates.io",
    "index.crates.io",
    "static.crates.io",
    "sts.amazonaws.com",
];

/// The registries a toolchain needs at run time, allowed only for a plan
/// that lists it in `toolchains = [...]`. Rust's and Python's are in
/// [`DEFAULT_ALLOW`] already, and so is npm's (Claude Code's own registry).
/// Each image's build reaches its download hosts (go.dev, releases.hashicorp.com,
/// registry.npmjs.org) outside the sandbox; these are what `go mod download`,
/// `terraform init` and `pnpm install` reach from inside it.
pub(crate) const TOOLCHAIN_ALLOW: &[(&str, &[&str])] = &[
    ("go", &["proxy.golang.org", "sum.golang.org"]),
    ("pnpm", &["registry.npmjs.org"]),
    (
        "terraform",
        &["registry.terraform.io", "releases.hashicorp.com"],
    ),
];

/// The hosts [`TOOLCHAIN_ALLOW`] adds for `toolchains`, in list order.
pub(crate) fn toolchain_hosts<S: AsRef<str>>(toolchains: &[S]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in toolchains {
        let hosts = TOOLCHAIN_ALLOW
            .iter()
            .find(|(name, _)| *name == t.as_ref())
            .map_or(&[][..], |(_, h)| *h);
        for h in hosts {
            if !out.iter().any(|o| o == h) {
                out.push((*h).to_owned());
            }
        }
    }
    out
}

/// The `block.txt` a new run starts with: squid warns on an empty ACL file,
/// so it holds `.invalid`, a reserved name nothing resolves to.
pub(crate) const EMPTY_BLOCKLIST: &str =
    "# Domains blocked for this sandbox, one per line (`.example.com` for a domain and its subdomains).\n.invalid\n";

/// The names of one sandbox's network objects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Names {
    /// The sandbox id.
    pub id: String,
}

impl Names {
    /// Names for sandbox `id`.
    pub(crate) fn new(id: &str) -> Self {
        Self { id: id.to_owned() }
    }

    /// The internal network, `sbx-<id>-net`.
    pub(crate) fn network(&self) -> String {
        format!("sbx-{}-net", self.id)
    }

    /// The pod, `sbx-<id>`.
    pub(crate) fn pod(&self) -> String {
        format!("sbx-{}", self.id)
    }

    /// The proxy container, `sbx-<id>-squid`.
    pub(crate) fn squid(&self) -> String {
        format!("sbx-{}-squid", self.id)
    }

    /// The agent container, `sbx-<id>-agent`.
    pub(crate) fn agent(&self) -> String {
        format!("sbx-{}-agent", self.id)
    }

    /// The proxy URL the agent uses, `http://sbx-<id>-squid:3128`.
    pub(crate) fn proxy_url(&self) -> String {
        format!("http://{}:{PROXY_PORT}", self.squid())
    }
}

/// `squid.conf` for sandbox `id`.
pub(crate) fn squid_conf(id: &str) -> String {
    SQUID_CONF.replace("@SANDBOX_ID@", id)
}

/// The extra hosts in a plan's `## Network` section. Every word with a dot
/// in it is a host (`docs.rs`, `*.example.com`, `.example.com`); other words
/// (`defaults only`) are prose. A word with a dot that isn't a host name is
/// an error, so a typo can't silently allow nothing.
pub(crate) fn plan_hosts(plan_text: &str) -> Result<Vec<String>, String> {
    let Some(body) = plan::section(plan_text, "Network") else {
        return Ok(Vec::new());
    };
    let mut hosts = Vec::new();
    for line in body {
        let line = strip_comments(line);
        for word in line.split(|c: char| c.is_whitespace() || c == ',') {
            let word = word
                .trim_matches(|c: char| matches!(c, '`' | '(' | ')' | ';' | ':' | '"' | '\''))
                .trim_end_matches('.');
            if word.is_empty() || matches!(word, "-" | "*" | "+") || !word.contains('.') {
                continue;
            }
            let host = word.to_ascii_lowercase();
            let host = host.strip_prefix('*').unwrap_or(&host).to_owned();
            if !valid_host(&host) {
                return Err(format!(
                    "## Network: `{word}` is not a host name (e.g. docs.rs, or .example.com for a domain and its subdomains)"
                ));
            }
            hosts.push(host);
        }
    }
    Ok(hosts)
}

/// `line` without any `<!-- … -->` on it (a comment spanning lines is
/// rare in a plan; its inner lines would just hold prose).
fn strip_comments(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        match rest[start..].find("-->") {
            Some(end) => rest = &rest[start + end + 3..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// A host name squid's `dstdomain` takes: lowercase labels of letters,
/// digits and `-`, at least two, optionally led by `.` for "and every
/// subdomain". IP addresses are refused; allow names, not addresses.
pub(crate) fn valid_host(host: &str) -> bool {
    let name = host.strip_prefix('.').unwrap_or(host);
    let labels: Vec<&str> = name.split('.').collect();
    labels.len() >= 2
        && name.len() <= 253
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
        && labels
            .last()
            .is_some_and(|tld| !tld.chars().all(|c| c.is_ascii_digit()))
}

/// The allowlist: [`DEFAULT_ALLOW`] plus `extra`, one host per line, in
/// that order. Duplicates go, and so does any host a `.domain` entry
/// already covers (squid warns on overlaps).
pub(crate) fn allowlist(extra: &[String]) -> String {
    let all: Vec<&str> = DEFAULT_ALLOW
        .iter()
        .copied()
        .chain(extra.iter().map(String::as_str))
        .collect();
    let wildcards: Vec<&str> = all.iter().copied().filter(|h| h.starts_with('.')).collect();
    let mut kept: Vec<&str> = Vec::new();
    for host in all {
        let covered = wildcards
            .iter()
            .any(|w| *w != host && (host.ends_with(w) || Some(host) == w.strip_prefix('.')));
        if !covered && !kept.contains(&host) {
            kept.push(host);
        }
    }
    let mut out = String::from(
        "# Hosts this sandbox may reach over HTTPS, one per line; `.example.com` allows a domain and its subdomains.\n",
    );
    for host in kept {
        out.push_str(host);
        out.push('\n');
    }
    out
}
