//! Installing and driving the daemon as an OS service: a launchd
//! `LaunchAgent` on macOS, a `systemd --user` unit on Linux.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use beagle_utils::paths;
use beagle_utils::process::output_with_timeout;

use super::state_dir;

mod restart;
mod systemd;
pub use restart::restart_if_loaded;
use systemd::{systemd_install, systemd_start, systemd_stop, systemd_uninstall};

/// Set when rca runs inside the unified `beagle` command, which carries the
/// daemon itself (`beagle rca agentd run`), so the service runs that binary
/// rather than a separate `beagle-agentd`.
static UNIFIED: AtomicBool = AtomicBool::new(false);

/// The arguments that make the unified `beagle` binary run the daemon.
pub const UNIFIED_DAEMON_ARGS: [&str; 3] = ["rca", "agentd", "run"];

/// Record that rca runs inside the unified `beagle` command (see
/// [`UNIFIED_DAEMON_ARGS`]).
pub fn set_unified() {
    UNIFIED.store(true, Ordering::Relaxed);
}

/// The launchd label / service name.
const LABEL: &str = "com.beagle.agentd";

/// The systemd user unit name.
const UNIT: &str = "beagle-agentd.service";

/// The error for every path that needs `$HOME` when it is unset or empty.
const NO_HOME: &str = "HOME is not set";

/// Bound on one service-manager call (`launchctl`, `systemctl`, `id`).
const SERVICE_TOOL_TIMEOUT: Duration = Duration::from_secs(30);

/// The inputs for a launchd plist.
#[derive(Debug)]
pub struct LaunchdConfig {
    /// The launchd label.
    pub label: String,
    /// Absolute path to the daemon's binary: `beagle-agentd`, or the
    /// unified `beagle`.
    pub program: PathBuf,
    /// The binary's arguments ([`UNIFIED_DAEMON_ARGS`] for `beagle`).
    pub args: Vec<String>,
    /// Directory for the daemon's stdout/stderr logs.
    pub log_dir: PathBuf,
    /// The `PATH` the daemon runs with. launchd starts agents with a bare
    /// `/usr/bin:/bin:/usr/sbin:/sbin`, so without this the daemon cannot
    /// find `gh`, `claude`, or anything Homebrew installed.
    pub path: String,
    /// The daemon's working directory: the RCA store `beagle rca` resolved
    /// at install time (see `agentd::store_root`). `None` leaves launchd's
    /// default (`/`).
    pub working_dir: Option<PathBuf>,
}

/// Escapes the five XML special characters for a plist `<string>`.
fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Renders a launchd `LaunchAgent` plist that starts the daemon on login and
/// restarts it on crash.
#[must_use]
pub fn render_plist(config: &LaunchdConfig) -> String {
    let out_log = config.log_dir.join("agentd.out.log");
    let err_log = config.log_dir.join("agentd.err.log");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{label}</string>
    <key>ProgramArguments</key>
    <array>
{program}
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
    <key>ProcessType</key>
    <string>Background</string>
    <key>EnvironmentVariables</key>
    <dict>
        <key>PATH</key>
        <string>{path}</string>
    </dict>
{workdir}    <key>StandardOutPath</key>
    <string>{out}</string>
    <key>StandardErrorPath</key>
    <string>{err}</string>
</dict>
</plist>
"#,
        label = xml_escape(&config.label),
        program = std::iter::once(config.program.display().to_string())
            .chain(config.args.iter().cloned())
            .map(|arg| format!("        <string>{}</string>", xml_escape(&arg)))
            .collect::<Vec<_>>()
            .join("\n"),
        path = xml_escape(&config.path),
        workdir = config
            .working_dir
            .as_ref()
            .map_or_else(String::new, |dir| format!(
                "    <key>WorkingDirectory</key>\n    <string>{}</string>\n",
                xml_escape(&dir.display().to_string())
            )),
        out = xml_escape(&out_log.display().to_string()),
        err = xml_escape(&err_log.display().to_string()),
    )
}

/// Renders a `systemd --user` service unit that restarts the daemon on crash
/// and starts it on login (`WantedBy=default.target`). `path` becomes the
/// daemon's `PATH` (the user manager's default lacks `~/.local/bin` etc.).
/// `args` follow `program` on the `ExecStart` line; they are plain words
/// ([`UNIFIED_DAEMON_ARGS`]), so they need no quoting.
#[must_use]
pub fn render_unit(
    program: &Path,
    args: &[String],
    path: &str,
    working_dir: Option<&Path>,
) -> String {
    // systemd quoting: escape backslashes and quotes; `%` starts a specifier.
    let quote = |s: &str| {
        s.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('%', "%%")
    };
    let workdir = working_dir.map_or_else(String::new, |dir| {
        format!(
            "WorkingDirectory=\"{}\"\n",
            quote(&dir.display().to_string())
        )
    });
    let exec = std::iter::once(program.display().to_string())
        .chain(args.iter().cloned())
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "[Unit]\n\
         Description=beagle agent daemon (beagle-agentd)\n\
         After=default.target\n\
         \n\
         [Service]\n\
         Type=simple\n\
         Environment=\"PATH={path}\"\n\
         {workdir}\
         ExecStart={exec}\n\
         Restart=always\n\
         RestartSec=5\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n",
        path = quote(path),
    )
}

/// Installs and enables the daemon as an OS service (launchd on macOS,
/// `systemd --user` on Linux) so it runs on login and restarts on crash.
///
/// # Errors
/// Returns a message on an unsupported platform, if `beagle-agentd` cannot be
/// found, or if writing the unit / running the service manager fails.
pub fn install() -> Result<String, String> {
    dispatch("install", launchd_install, systemd_install)
}

/// Disables and removes the daemon service.
///
/// # Errors
/// Returns a message on an unsupported platform or if removal fails.
pub fn uninstall() -> Result<String, String> {
    dispatch("uninstall", launchd_uninstall, systemd_uninstall)
}

/// (Re)starts the installed service.
///
/// # Errors
/// Returns a message on an unsupported platform, if the service is not
/// installed, or if the service manager fails.
pub fn start() -> Result<String, String> {
    dispatch("start", launchd_start, systemd_start)
}

/// Stops the service.
///
/// # Errors
/// Returns a message on an unsupported platform or if the service manager fails.
pub fn stop() -> Result<String, String> {
    dispatch("stop", launchd_stop, systemd_stop)
}

/// Picks the macOS or Linux backend for an action, or errors on an unsupported
/// platform.
fn dispatch(
    action: &str,
    macos: fn() -> Result<String, String>,
    linux: fn() -> Result<String, String>,
) -> Result<String, String> {
    if cfg!(target_os = "macos") {
        macos()
    } else if cfg!(target_os = "linux") {
        linux()
    } else {
        Err(format!(
            "`beagle rca agent {action}` is only supported on macOS and Linux"
        ))
    }
}

/// The store `beagle rca` resolves here and now, which becomes the service's
/// working directory. `None` (no usable answer) leaves the default.
fn install_store_root() -> Option<PathBuf> {
    crate::agentd::store_root().ok().filter(|dir| dir.is_dir())
}

// ---- macOS (launchd) ----

fn launchd_install() -> Result<String, String> {
    let (program, args) = daemon_command()?;
    let log_dir = state_dir().ok_or(NO_HOME)?.join("logs");
    std::fs::create_dir_all(&log_dir).map_err(|err| format!("creating log dir: {err}"))?;
    let config = LaunchdConfig {
        label: LABEL.to_string(),
        program,
        args,
        log_dir,
        path: beagle_utils::process::augmented_path(),
        working_dir: install_store_root(),
    };
    let path = plist_path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("creating LaunchAgents dir: {err}"))?;
    }
    std::fs::write(&path, render_plist(&config))
        .map_err(|err| format!("writing plist {}: {err}", path.display()))?;

    let domain = gui_domain()?;
    // Reload cleanly if a previous copy was loaded.
    let _ = launchctl(&["bootout", &format!("{domain}/{LABEL}")]);
    launchctl(&["bootstrap", &domain, &path.to_string_lossy()])?;
    Ok(format!(
        "installed launchd agent {LABEL}\n  plist: {}\n  starts on login, restarts on crash",
        path.display()
    ))
}

fn launchd_uninstall() -> Result<String, String> {
    let domain = gui_domain()?;
    let _ = launchctl(&["bootout", &format!("{domain}/{LABEL}")]);
    let path = plist_path()?;
    remove_if_present(&path, "plist")?;
    Ok(format!("uninstalled launchd agent {LABEL}"))
}

fn launchd_start() -> Result<String, String> {
    let path = plist_path()?;
    if !path.is_file() {
        return Err("agent is not installed; run `beagle rca agent install` first".to_string());
    }
    // A fresh registration, so launchd starts the binary on disk now.
    let domain = gui_domain()?;
    let _ = launchctl(&["bootout", &format!("{domain}/{LABEL}")]);
    launchctl(&["bootstrap", &domain, &path.to_string_lossy()])?;
    Ok(format!("started {LABEL}"))
}

fn launchd_stop() -> Result<String, String> {
    launchctl(&["bootout", &format!("{}/{LABEL}", gui_domain()?)])?;
    Ok(format!("stopped {LABEL}"))
}

/// The launchd plist path: `~/Library/LaunchAgents/<label>.plist`.
fn plist_path() -> Result<PathBuf, String> {
    let home = paths::home_dir().ok_or(NO_HOME)?;
    Ok(home
        .join("Library/LaunchAgents")
        .join(format!("{LABEL}.plist")))
}

/// The launchd GUI domain target for the current user (`gui/<uid>`).
fn gui_domain() -> Result<String, String> {
    let output = output_with_timeout(Command::new("id").arg("-u"), SERVICE_TOOL_TIMEOUT)
        .map_err(|err| format!("running id: {err}"))?;
    if !output.status.success() {
        return Err("could not determine the current uid".to_string());
    }
    let uid = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok(format!("gui/{uid}"))
}

/// Runs `launchctl args...`, mapping a non-zero exit to an error.
fn launchctl(args: &[&str]) -> Result<(), String> {
    run_checked("launchctl", &[], args)
}

// ---- shared ----

/// Runs `program prefix... args...`, mapping a spawn failure or non-zero exit
/// to a message that names the full invocation and its stderr.
fn run_checked(program: &str, prefix: &[&str], args: &[&str]) -> Result<(), String> {
    let output = output_with_timeout(
        Command::new(program).args(prefix).args(args),
        SERVICE_TOOL_TIMEOUT,
    )
    .map_err(|err| format!("running {program}: {err}"))?;
    if output.status.success() {
        return Ok(());
    }
    let invocation = prefix
        .iter()
        .chain(args)
        .fold(program.to_string(), |acc, arg| format!("{acc} {arg}"));
    Err(format!(
        "{invocation} failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}

/// Deletes the service file at `path`; already gone counts as success.
fn remove_if_present(path: &Path, what: &str) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("removing {what} {}: {err}", path.display())),
    }
}

/// What the service runs, as (binary, arguments): `$BEAGLE_AGENTD` when set;
/// inside the unified `beagle` command, that same binary (at its
/// upgrade-proof path) with [`UNIFIED_DAEMON_ARGS`]; otherwise a
/// `beagle-agentd` on the augmented `PATH` (`PATH` plus Homebrew,
/// `~/.local/bin`, `~/bin`, and the login shell's `PATH`).
pub(super) fn daemon_command() -> Result<(PathBuf, Vec<String>), String> {
    if let Some(explicit) = paths::env_path("BEAGLE_AGENTD") {
        return Ok((explicit, Vec::new()));
    }
    if UNIFIED.load(Ordering::Relaxed) {
        let exe = std::env::current_exe()
            .map_err(|err| format!("could not resolve the running `beagle` binary: {err}"))?;
        return Ok(unified_command(&exe));
    }
    find_agentd().map(|program| (program, Vec::new()))
}

/// The service command for the unified `beagle` binary at `exe`.
#[must_use]
pub fn unified_command(exe: &Path) -> (PathBuf, Vec<String>) {
    (
        paths::stable_exe(exe),
        UNIFIED_DAEMON_ARGS
            .iter()
            .map(|a| (*a).to_owned())
            .collect(),
    )
}

fn find_agentd() -> Result<PathBuf, String> {
    beagle_utils::process::which("beagle-agentd").ok_or_else(|| {
        "beagle-agentd not found on PATH; it ships with `beagle` (`brew install beagle-tools/tap/beagle`, or `beagle update`), or set BEAGLE_AGENTD".to_string()
    })
}
