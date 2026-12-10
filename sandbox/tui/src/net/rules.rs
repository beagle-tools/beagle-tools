//! `beagle sandbox net <id> block|allow <domain>` and `net <id> rules`:
//! change a live sandbox's lists and reload squid without a restart.
//!
//! ```text
//! block <d> ─▶ add d to net/block.txt ─┐
//! allow <d> ─▶ drop d from block.txt,  ├─▶ write in place ─▶ podman exec sbx-<id>-squid
//!              add it to allow.txt    ─┘                      squid -k reconfigure
//!                                                         ─▶ logs/net-changes.jsonl
//! ```
//!
//! The lists are always rewritten **in place** (truncate + write, same
//! inode), never by renaming a new file over them: after a rename squid
//! sometimes failed to open `block.txt` on reconfigure and then blocked
//! nothing (scout task 6). A failed read is also checked for in the proxy's
//! log after each reload.
//!
//! A domain is a host name (`api.github.com`) or `.domain` for it and every
//! subdomain. Nothing else is accepted: no `*`, spaces, newlines or other
//! characters that could add a line or an ACL to squid's files.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use super::{valid_host, Names};
use crate::image::Runtime;
use crate::PROGRAM;

/// The runtime binary.
const PODMAN: &str = "podman";

/// The change log, relative to the run folder. The scout store gets these
/// once a run has a scout project (task 16).
pub(crate) const CHANGE_LOG: &str = "logs/net-changes.jsonl";

/// What squid logs when it can't read an ACL file.
const READ_ERROR: &str = "Can not open file";

/// The `block.txt` placeholder that keeps the ACL non-empty; not a rule.
const PLACEHOLDER: &str = ".invalid";

/// Which way a change goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// Refuse the domain, even if it is allowed.
    Block,
    /// Lift a block on the domain and allow it.
    Allow,
}

impl Action {
    fn word(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Allow => "allow",
        }
    }
}

/// The domain the user typed, checked and lowercased: `api.github.com` or
/// `.github.com`. `Err` says what is accepted.
pub(crate) fn parse_host(input: &str) -> Result<String, String> {
    let host = input.to_ascii_lowercase();
    let charset_ok = host
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.');
    if charset_ok && valid_host(&host) {
        return Ok(host);
    }
    Err(format!(
        "`{}` is not a domain: give a host name (api.github.com) or a leading dot for it and its subdomains (.github.com); no IPs, `*`, spaces or ports",
        input.escape_debug()
    ))
}

/// The rules in a list file: every line but blanks and `#` comments.
pub(crate) fn entries(list: &str) -> Vec<&str> {
    list.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

/// Whether rule `rule` matches every host `host` matches (squid
/// `dstdomain`: `.x` is x and its subdomains).
fn covers(rule: &str, host: &str) -> bool {
    rule == host
        || rule.strip_prefix('.').is_some_and(|bare| {
            host == bare || host.ends_with(rule) || host.strip_prefix('.') == Some(bare)
        })
}

/// The first rule in `list` that already covers `host`.
pub(crate) fn covered_by<'a>(list: &'a str, host: &str) -> Option<&'a str> {
    entries(list).into_iter().find(|r| covers(r, host))
}

/// `list` with `host` appended and the rules it covers dropped (squid
/// warns on overlaps). `None` when a rule already covers it.
pub(crate) fn add(list: &str, host: &str) -> Option<String> {
    if covered_by(list, host).is_some() {
        return None;
    }
    let (kept, _) = drop_covered(list, host);
    Some(format!("{kept}{host}\n"))
}

/// `list` without the rules `host` covers (the placeholder stays), and
/// the rules dropped. Comments and order are kept.
pub(crate) fn drop_covered(list: &str, host: &str) -> (String, Vec<String>) {
    let mut kept = String::new();
    let mut dropped = Vec::new();
    for line in list.lines() {
        let rule = line.trim();
        if !rule.is_empty() && !rule.starts_with('#') && rule != PLACEHOLDER && covers(host, rule) {
            dropped.push(rule.to_owned());
        } else {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    (kept, dropped)
}

/// Rewrites `path` in place: same file, truncated, then written. Never a
/// rename (see the module docs).
pub(crate) fn write_in_place(path: &Path, text: &str) -> io::Result<()> {
    let mut f = OpenOptions::new().write(true).truncate(true).open(path)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()
}

/// `net <id> rules`: the allow and block lists, one rule per line.
pub(crate) fn rules(run: &Path, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    let mut lines = Vec::new();
    for (kind, file) in [("allow", "allow.txt"), ("block", "block.txt")] {
        match fs::read_to_string(run.join("net").join(file)) {
            Ok(text) => lines.extend(
                entries(&text)
                    .into_iter()
                    .filter(|r| *r != PLACEHOLDER)
                    .map(|r| format!("{kind}  {r}")),
            ),
            Err(e) => {
                let _ = writeln!(
                    err,
                    "{PROGRAM}: read {}: {e}",
                    run.join("net").join(file).display()
                );
                return ExitCode::FAILURE;
            }
        }
    }
    let _ = writeln!(out, "{}", lines.join("\n"));
    ExitCode::SUCCESS
}

/// The new `block.txt` and `allow.txt` (`None` = unchanged), and what to
/// tell the user.
type Edit = (Option<String>, Option<String>, String);

/// The [`Edit`] for `action` on `host`. Allowing lifts every block `host`
/// covers and adds it to the allowlist; `Err` when a wider block would
/// still refuse it.
pub(crate) fn plan_change(
    block: &str,
    allow: &str,
    action: Action,
    host: &str,
) -> Result<Edit, String> {
    match action {
        Action::Block => Ok(match add(block, host) {
            Some(new) => (Some(new), None, format!("blocked {host}")),
            None => (
                None,
                None,
                format!(
                    "{host} is already blocked (by `{}`)",
                    covered_by(block, host).unwrap_or(host)
                ),
            ),
        }),
        Action::Allow => {
            let (new_block, lifted) = drop_covered(block, host);
            if let Some(rule) = covered_by(&new_block, host) {
                return Err(format!(
                    "{host} is blocked by `{rule}`; `allow {rule}` lifts that block for the whole domain"
                ));
            }
            let new_allow = add(allow, host);
            let mut said = Vec::new();
            if !lifted.is_empty() {
                said.push(format!("unblocked {}", lifted.join(", ")));
            }
            if new_allow.is_some() {
                said.push(format!("allowed {host}"));
            }
            if said.is_empty() {
                return Ok((None, None, format!("{host} is already allowed")));
            }
            Ok((
                (!lifted.is_empty()).then_some(new_block),
                new_allow,
                said.join("; "),
            ))
        }
    }
}

/// How many times the proxy's log reports an unreadable ACL file, or
/// `Err` when the proxy isn't there.
fn read_errors(runtime: &mut dyn Runtime, n: &Names) -> Result<usize, String> {
    let a: Vec<std::ffi::OsString> = ["logs".into(), n.squid().into()].to_vec();
    match runtime.output(PODMAN, &a) {
        Ok((Some(0), text)) => Ok(text.matches(READ_ERROR).count()),
        Ok(_) => Err(format!(
            "proxy {} isn't running; `beagle sandbox net up {}` (or is the machine up? `{PODMAN} machine start`)",
            n.squid(),
            n.id
        )),
        Err(e) => Err(format!("run {PODMAN}: {e}")),
    }
}

/// `squid -k reconfigure` in the proxy, then waits `settle` and checks the
/// proxy's log for a new unreadable-file error (a fail-open blocklist).
pub(crate) fn reconfigure(
    runtime: &mut dyn Runtime,
    n: &Names,
    settle: Duration,
) -> Result<(), String> {
    let before = read_errors(runtime, n)?;
    let a: Vec<std::ffi::OsString> = ["exec", &n.squid(), "squid", "-k", "reconfigure"]
        .iter()
        .map(Into::into)
        .collect();
    match runtime.output(PODMAN, &a) {
        Ok((Some(0), _)) => {}
        Ok((_, text)) => return Err(format!("`squid -k reconfigure` failed: {}", text.trim())),
        Err(e) => return Err(format!("run {PODMAN}: {e}")),
    }
    std::thread::sleep(settle);
    if read_errors(runtime, n)? > before {
        return Err(format!(
            "squid couldn't read a list after the reload, so it may block nothing; check `{PODMAN} logs {}`",
            n.squid()
        ));
    }
    Ok(())
}

/// Appends one change to [`CHANGE_LOG`].
fn log_change(run: &Path, action: Action, host: &str, applied: bool) -> io::Result<()> {
    let line = serde_json::json!({
        "time": crate::now_rfc3339(),
        "action": action.word(),
        "host": host,
        "applied": applied,
    });
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(run.join(CHANGE_LOG))?;
    writeln!(f, "{line}")
}

/// One `net <id> block|allow <domain>`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Change<'a> {
    /// The run folder.
    pub run: &'a Path,
    /// The sandbox id.
    pub id: &'a str,
    /// Block or allow.
    pub action: Action,
    /// The domain as typed, not yet checked.
    pub input: &'a str,
}

/// `net <id> block|allow <domain>`: edits the lists in place, reloads
/// squid and logs the change. Waits `settle` after the reload before
/// checking it took.
pub(crate) fn change(
    runtime: &mut dyn Runtime,
    c: Change<'_>,
    settle: Duration,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let Change {
        run,
        id,
        action,
        input,
    } = c;
    let host = match parse_host(input) {
        Ok(host) => host,
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: {e}");
            return ExitCode::from(2);
        }
    };
    let (block_path, allow_path) = (run.join("net/block.txt"), run.join("net/allow.txt"));
    let read = |p: &Path| fs::read_to_string(p).map_err(|e| format!("read {}: {e}", p.display()));
    let lists = read(&block_path).and_then(|b| Ok((b, read(&allow_path)?)));
    let planned = lists.and_then(|(b, a)| plan_change(&b, &a, action, &host));
    let (new_block, new_allow, said) = match planned {
        Ok(p) => p,
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: {e}");
            return ExitCode::FAILURE;
        }
    };
    if new_block.is_none() && new_allow.is_none() {
        let _ = writeln!(out, "sandbox {id}: {said}; nothing changed");
        return ExitCode::SUCCESS;
    }
    for (path, text) in [(&block_path, new_block), (&allow_path, new_allow)] {
        if let Some(text) = text {
            if let Err(e) = write_in_place(path, &text) {
                let _ = writeln!(err, "{PROGRAM}: write {}: {e}", path.display());
                return ExitCode::FAILURE;
            }
        }
    }
    let reloaded = reconfigure(runtime, &Names::new(id), settle);
    if let Err(e) = log_change(run, action, &host, reloaded.is_ok()) {
        let _ = writeln!(
            err,
            "{PROGRAM}: log the change to {}: {e}",
            run.join(CHANGE_LOG).display()
        );
    }
    match reloaded {
        Ok(()) => {
            let _ = writeln!(out, "sandbox {id}: {said}; squid reloaded");
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(
                err,
                "{PROGRAM}: {said} in the list, but the reload failed: {e}"
            );
            ExitCode::FAILURE
        }
    }
}
