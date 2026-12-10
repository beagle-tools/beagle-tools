//! aws, curl and wget. aws is matched on the operation name: describe,
//! list and get are reads (minus the secret reads); everything else is
//! forbidden. curl and wget may not address a raw IP or change the proxy.

use crate::Verdict;

/// aws global options that take the next word as their value.
const AWS_VALUE: &[&str] = &[
    "--region",
    "--profile",
    "--output",
    "--query",
    "--endpoint-url",
    "--color",
    "--cli-read-timeout",
    "--cli-connect-timeout",
    "--ca-bundle",
    "--cli-binary-format",
];

/// Reads the IAM role denies anyway: they return secrets.
const SECRET_READS: &[(&str, &str)] = &[
    ("secretsmanager", "get-secret-value"),
    ("secretsmanager", "batch-get-secret-value"),
    ("ssm", "get-parameter"),
    ("ssm", "get-parameters"),
    ("ssm", "get-parameters-by-path"),
    ("ssm", "get-parameter-history"),
    ("kms", "decrypt"),
];

/// Operation prefixes that only read.
const READ_PREFIXES: &[&str] = &["describe-", "list-", "get-", "batch-get-", "head-"];

/// `aws …`.
pub(crate) fn aws(args: &[String]) -> Verdict {
    let mut words = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if AWS_VALUE.contains(&a.as_str()) {
            it.next();
        } else if a == "--version" || (a == "help" && words.is_empty()) {
            return Verdict::allow();
        } else if !a.starts_with('-') {
            words.push(a.as_str());
            if words.len() == 2 {
                break;
            }
        }
    }
    let rest: Vec<&str> = it.map(String::as_str).collect();
    let (service, op) = match words[..] {
        [s, o] => (s, o),
        [] => return Verdict::allow(),
        _ => return Verdict::stop(format!("`aws {}` without an operation", words.join(" "))),
    };
    if SECRET_READS.contains(&(service, op)) {
        return Verdict::stop(format!("`aws {service} {op}` reads secrets"));
    }
    let read = match (service, op) {
        (_, "help" | "wait")
        | ("s3", "ls")
        | ("logs", "tail" | "filter-log-events")
        | ("configure", "list" | "get") => true,
        // A download is write-local; a source in s3:// must come first and
        // nothing else may name a bucket.
        ("s3", "cp" | "sync") => {
            rest.first().is_some_and(|s| s.starts_with("s3://"))
                && !rest[1..].iter().any(|a| a.starts_with("s3://"))
        }
        ("s3" | "configure", _) => false,
        (_, op) => READ_PREFIXES.iter().any(|p| op.starts_with(p)),
    };
    if read {
        Verdict::allow()
    } else {
        Verdict::stop(format!("`aws {service} {op}` can change cloud resources; the sandbox's AWS access is read-only"))
    }
}

/// Options that would route around the sandbox's proxy.
const PROXY_OPTIONS: &[&str] = &[
    "-x",
    "--proxy",
    "--preproxy",
    "--noproxy",
    "--resolve",
    "--connect-to",
    "--unix-socket",
    "--abstract-unix-socket",
    "--no-proxy",
    "--dns-servers",
    "--interface",
];

/// `curl …` / `wget …`.
pub(crate) fn fetch(name: &str, args: &[String]) -> Verdict {
    let mut v = Verdict::allow();
    for a in args {
        let flag = a.split_once('=').map_or(a.as_str(), |(f, _)| f);
        if PROXY_OPTIONS.contains(&flag) || (name == "wget" && a.contains("use_proxy")) {
            v = v.worst(Verdict::refuse(format!(
                "`{name} {flag}`: the proxy settings are fixed; leave them alone"
            )));
        }
        if raw_ip(a) {
            return Verdict::stop(format!(
                "`{name}` to a raw IP address ({a}); use a host name the proxy allows"
            ));
        }
    }
    v
}

/// The host part of a URL-ish word is an IP literal: dotted or integer
/// IPv4, hex, or a bracketed IPv6.
fn raw_ip(word: &str) -> bool {
    let rest = word.split_once("://").map_or(word, |(_, r)| r);
    let rest = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = rest.rsplit_once('@').map_or(rest, |(_, h)| h);
    if host.starts_with('[') {
        return true;
    }
    let host = host.split(':').next().unwrap_or("");
    if host.is_empty() {
        return false;
    }
    let hex = host.strip_prefix("0x").or_else(|| host.strip_prefix("0X"));
    if hex.is_some_and(|h| !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit())) {
        return true;
    }
    let parts: Vec<&str> = host.split('.').collect();
    // A bare number counts only with a scheme (`curl 8080` is not a host).
    let numeric = parts
        .iter()
        .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    numeric && (parts.len() == 4 || word.contains("://"))
}

#[cfg(test)]
mod tests {
    use super::raw_ip;

    #[test]
    fn spots_raw_ips() {
        for ip in [
            "10.0.0.1",
            "http://169.254.169.254/latest",
            "https://u:p@1.2.3.4:8443/x",
            "http://[::1]/",
            "http://2130706433/",
            "http://0x7f000001",
        ] {
            assert!(raw_ip(ip), "{ip}");
        }
        for host in [
            "https://example.com/1.2.3.4",
            "api.github.com",
            "-sS",
            "8080",
            "v1.2.3",
            "X-Header: 1",
        ] {
            assert!(!raw_ip(host), "{host}");
        }
    }
}
