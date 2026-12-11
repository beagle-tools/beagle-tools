//! Getting a list edit into a live proxy: confirm it through the list
//! helper (no reload), or, for a proxy started before the helper existed,
//! `squid -k reconfigure` (see [`super::rules`]).
//!
//! ```text
//! net/list-acl.sh in the run? ─yes─▶ podman exec sbx-<id>-squid list-acl.sh <list> - <host>
//!                             └─no──▶ podman exec sbx-<id>-squid squid -k reconfigure
//! ```

use std::time::Duration;

use super::podman::CONF_DIR;
use super::rules::Action;
use super::Names;
use crate::image::Runtime;

/// The runtime binary.
const PODMAN: &str = "podman";

/// The list helper in a run's `net/` folder (`deploy/proxy/list-acl.sh`).
pub(crate) const HELPER: &str = "list-acl.sh";

/// What squid logs when it can't read an ACL file.
const READ_ERROR: &str = "Can not open file";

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

/// For a proxy started before [`HELPER`]: `squid -k reconfigure` in the
/// proxy, then waits `settle` and checks the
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

/// Whether the proxy, through its list helper, sees `host` covered by
/// `file` (`block.txt` or `allow.txt`). `Err` when it can't be asked.
fn proxy_covers(
    runtime: &mut dyn Runtime,
    n: &Names,
    file: &str,
    host: &str,
) -> Result<bool, String> {
    let helper = format!("{CONF_DIR}/{HELPER}");
    let list = format!("{CONF_DIR}/{file}");
    let a: Vec<std::ffi::OsString> = ["exec", &n.squid(), "/bin/sh", &helper, &list, "-", host]
        .iter()
        .map(Into::into)
        .collect();
    match runtime.output(PODMAN, &a) {
        Ok((Some(0), _)) => Ok(true),
        Ok((Some(1), _)) => Ok(false),
        Ok((Some(2), _)) => Err(format!(
            "the proxy can't read {file}, so it refuses everything; check `{PODMAN} logs {}`",
            n.squid()
        )),
        Ok(_) => Err(format!(
            "proxy {} isn't running; `beagle sandbox net up {}` (or is the machine up? `{PODMAN} machine start`)",
            n.squid(),
            n.id
        )),
        Err(e) => Err(format!("run {PODMAN}: {e}")),
    }
}

/// Waits `settle` for the edit to reach the proxy's VM, then checks the
/// proxy sees it: a blocked `host` in `block.txt`; an allowed one in
/// `allow.txt` and not in `block.txt`. No reload: the helper rereads the
/// lists for every request.
pub(crate) fn confirm(
    runtime: &mut dyn Runtime,
    n: &Names,
    action: Action,
    host: &str,
    settle: Duration,
) -> Result<(), String> {
    std::thread::sleep(settle);
    let name = host.trim_start_matches('.');
    let blocked = proxy_covers(runtime, n, "block.txt", name)?;
    let seen = match action {
        Action::Block => blocked,
        Action::Allow => !blocked && proxy_covers(runtime, n, "allow.txt", name)?,
    };
    if seen {
        return Ok(());
    }
    Err(format!(
        "the proxy doesn't see the new list yet; check `{PODMAN} exec {} cat {CONF_DIR}/block.txt {CONF_DIR}/allow.txt`",
        n.squid()
    ))
}
