//! The service's launchd lifecycle, behind a [`Launchctl`] seam so tests
//! drive it with a fake (never the real `launchctl`).
//!
//! Two ways to run the agent:
//!
//! - **`beagle serve install`**: enabled, so launchd loads it at every
//!   login and keeps it alive.
//! - **Server mode** (`beagle server-mode on`): [`start`] loads it and then
//!   *disables* it. A disabled agent that is already loaded keeps running
//!   (and is restarted if it exits), but launchd won't load it at the next
//!   login. [`stop`] unloads it and leaves it disabled, so after `off` or a
//!   reboot nothing listens until server mode is turned on again.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::service::{parse_print, Status, LABEL};

/// One finished `launchctl` call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Out {
    /// It exited 0.
    pub ok: bool,
    /// Its stdout.
    pub stdout: String,
    /// Its stderr.
    pub stderr: String,
}

/// `launchctl` in the current user's domain.
pub trait Launchctl {
    /// `gui/<uid>`.
    ///
    /// # Errors
    /// [`Error::Service`] when the uid can't be found.
    fn domain(&self) -> Result<String>;
    /// Runs `launchctl <args>`.
    ///
    /// # Errors
    /// [`Error::Service`] when it can't be run (not when it exits non-zero).
    fn run(&self, args: &[&str]) -> Result<Out>;
}

fn target(lc: &dyn Launchctl) -> Result<String> {
    Ok(format!("{}/{LABEL}", lc.domain()?))
}

fn checked(lc: &dyn Launchctl, args: &[&str]) -> Result<()> {
    let out = lc.run(args)?;
    if out.ok {
        return Ok(());
    }
    Err(Error::Service(format!(
        "`launchctl {}` failed: {}",
        args.join(" "),
        out.stderr.trim()
    )))
}

/// Whether `launchctl print-disabled` output marks the agent disabled.
#[must_use]
pub fn parse_disabled(stdout: &str) -> bool {
    let key = format!("\"{LABEL}\"");
    stdout.lines().any(|line| {
        line.trim()
            .split_once("=>")
            .is_some_and(|(k, v)| k.trim() == key && v.trim() == "disabled")
    })
}

fn disabled(lc: &dyn Launchctl) -> Result<bool> {
    let out = lc.run(&["print-disabled", &lc.domain()?])?;
    Ok(out.ok && parse_disabled(&out.stdout))
}

/// What launchd says about the agent whose plist is at `plist`.
///
/// # Errors
/// As [`Launchctl`].
pub fn status(lc: &dyn Launchctl, plist: &Path) -> Result<Status> {
    if !plist.is_file() {
        return Ok(Status::NotInstalled);
    }
    let out = lc.run(&["print", &target(lc)?])?;
    if !out.ok {
        return Ok(if disabled(lc)? {
            Status::ServerModeOnly(plist.to_path_buf())
        } else {
            Status::NotLoaded(plist.to_path_buf())
        });
    }
    let (state, pid) = parse_print(&out.stdout);
    Ok(Status::Loaded {
        plist: plist.to_path_buf(),
        state: state.unwrap_or_else(|| "unknown".to_owned()),
        pid,
    })
}

/// (Re)loads the agent from `plist`, enabled (so it starts at login):
/// `beagle serve install`.
///
/// # Errors
/// [`Error::Service`] when `enable` or `bootstrap` fails.
pub fn load(lc: &dyn Launchctl, plist: &Path) -> Result<()> {
    let domain = lc.domain()?;
    // A disabled agent can't be bootstrapped; server mode leaves it so.
    checked(lc, &["enable", &target(lc)?])?;
    // Not loaded yet is the normal first-install case, not an error.
    let _ = lc.run(&["bootout", &target(lc)?]);
    checked(lc, &["bootstrap", &domain, &plist.to_string_lossy()])
}

/// Starts the server for server mode and disables it at login. Loads it
/// with `install` (which writes the plist) when it isn't loaded, starts a
/// loaded one that isn't running, leaves a running one alone. Returns
/// what it did.
///
/// A freshly loaded agent is kickstarted too: its `RunAtLoad` launch is
/// asynchronous, and the `disable` right after `bootstrap` can drop it,
/// leaving the agent loaded but never run.
///
/// # Errors
/// As [`status`] and `install`; [`Error::Service`] when `kickstart` or
/// `disable` fails.
pub fn start(
    lc: &dyn Launchctl,
    plist: &Path,
    install: impl FnOnce() -> Result<String>,
) -> Result<String> {
    let (did, kick) = match status(lc, plist)? {
        Status::NotInstalled | Status::NotLoaded(_) | Status::ServerModeOnly(_) => {
            (install()?, true)
        }
        Status::Loaded { pid: Some(_), .. } => ("already running".to_owned(), false),
        Status::Loaded { .. } => ("started".to_owned(), true),
    };
    checked(lc, &["disable", &target(lc)?])?;
    if kick {
        checked(lc, &["kickstart", &target(lc)?])?;
    }
    Ok(did)
}

/// Stops the server for server mode: disables it at login, then unloads it
/// (`bootout`, so launchd doesn't restart it), keeping its plist, token,
/// phones and settings. `Ok(false)` when it wasn't loaded.
///
/// # Errors
/// As [`status`]; [`Error::Service`] when `disable` or `bootout` fails.
pub fn stop(lc: &dyn Launchctl, plist: &Path) -> Result<bool> {
    let status = status(lc, plist)?;
    if matches!(status, Status::NotInstalled) {
        return Ok(false);
    }
    checked(lc, &["disable", &target(lc)?])?;
    if !matches!(status, Status::Loaded { .. }) {
        return Ok(false);
    }
    checked(lc, &["bootout", &target(lc)?])?;
    Ok(true)
}

/// What [`restart_if_serves`] did after a token rotation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Restart {
    /// The agent reads the changed config and was restarted.
    Restarted,
    /// No agent is loaded, so nothing was running the old token.
    NotLoaded,
    /// The agent reads another config (the path, when the plist says), so
    /// it was left alone.
    OtherConfig(Option<PathBuf>),
}

/// The text of `<string>` right after `<key>{key}</key>` in a plist we
/// wrote ([`crate::service::render_plist`]), XML-unescaped.
fn plist_string(text: &str, key: &str) -> Option<String> {
    let after = text.split_once(&format!("<key>{key}</key>"))?.1;
    let value = after.trim_start().strip_prefix("<string>")?;
    Some(unescape(value.split_once("</string>")?.0))
}

/// `value` with the plist's XML escapes undone.
fn unescape(value: &str) -> String {
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// The program the agent whose plist text is `text` runs: the first of
/// its `ProgramArguments` (often the Homebrew symlink, not the binary).
#[must_use]
pub fn program_of(text: &str) -> Option<PathBuf> {
    let after = text.split_once("<key>ProgramArguments</key>")?.1;
    let first = after.trim_start().strip_prefix("<array>")?.trim_start();
    let value = first.strip_prefix("<string>")?.split_once("</string>")?.0;
    Some(PathBuf::from(unescape(value)))
}

/// The `serve.toml` the agent whose plist text is `text` reads: its
/// `XDG_CONFIG_HOME`, else `.config` under its working directory (the
/// home directory it was installed from). `None` when the plist says
/// neither.
#[must_use]
pub fn config_path_of(text: &str) -> Option<PathBuf> {
    let xdg = plist_string(text, "XDG_CONFIG_HOME");
    let home = plist_string(text, "WorkingDirectory");
    beagle_utils::paths::xdg_config_home_from(
        xdg.as_deref().map(OsStr::new),
        home.as_deref().map(OsStr::new),
    )
    .map(|dir| dir.join("beagle/serve.toml"))
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Restarts the loaded agent so it rereads `changed` (a rotated
/// `serve.toml`), but only when `changed` is the config that agent reads:
/// rotating a second or throwaway config must never bounce the real
/// server.
///
/// # Errors
/// As [`status`]; [`Error::Service`] when `kickstart` fails.
pub fn restart_if_serves(lc: &dyn Launchctl, plist: &Path, changed: &Path) -> Result<Restart> {
    if !matches!(status(lc, plist)?, Status::Loaded { .. }) {
        return Ok(Restart::NotLoaded);
    }
    let text = std::fs::read_to_string(plist).map_err(Error::io(plist))?;
    match config_path_of(&text) {
        Some(reads) if same_file(&reads, changed) => {}
        reads => return Ok(Restart::OtherConfig(reads)),
    }
    checked(lc, &["kickstart", "-k", &target(lc)?])?;
    Ok(Restart::Restarted)
}

#[cfg(test)]
#[path = "tests/launchd.rs"]
mod tests;
