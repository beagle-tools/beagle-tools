//! `beagle crew watch install|uninstall|status`: the watcher as a launchd
//! agent (`~/Library/LaunchAgents/com.beagle.crew.watch.plist`), started at
//! login and restarted if it exits, logging to `<state>/logs/`. macOS
//! only. Same shape as `beagle serve install`; every `launchctl` and `id`
//! call is bounded by [`TOOL_TIMEOUT`].

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use beagle_utils::process::output_with_timeout;

use crate::state::StateDir;

/// The launchd label.
pub const LABEL: &str = "com.beagle.crew.watch";

/// Bound on one `launchctl` or `id` call.
pub const TOOL_TIMEOUT: Duration = Duration::from_secs(15);

/// Seconds launchd waits before restarting a watcher that exited.
pub const THROTTLE_SECS: u32 = 30;

/// Variables copied from the installing shell into the agent, so the
/// watcher reads the same stores and state the shell's commands do.
pub const PASSED_ENV: [&str; 9] = [
    "BEAGLE_CREW_STATE",
    "BEAGLE_CREW_REX_SESSION",
    "BEAGLE_SCOUT_ROOT",
    "SCOUT_ROOT",
    "BEAGLE_CONFIG",
    "BEAGLE_EVENTS",
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    "XDG_DATA_HOME",
];

/// Everything the plist says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plist {
    /// The `beagle` binary.
    pub program: PathBuf,
    /// Its arguments (`crew watch [--config P]`).
    pub args: Vec<String>,
    /// Where `watch.out.log` and `watch.err.log` go.
    pub log_dir: PathBuf,
    /// The working directory (the home directory).
    pub working_dir: PathBuf,
    /// Environment: `PATH`, `BEAGLE_CREW_ROLE=watcher`, and the
    /// [`PASSED_ENV`] values that were set.
    pub env: Vec<(String, String)>,
}

fn xml(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// The plist launchd loads: the watcher at login, kept alive, throttled.
pub fn render_plist(p: &Plist) -> String {
    let strings = |items: &mut dyn Iterator<Item = String>| -> String {
        items.fold(String::new(), |mut acc, s| {
            let _ = writeln!(acc, "        <string>{}</string>", xml(&s));
            acc
        })
    };
    let args = strings(
        &mut std::iter::once(p.program.display().to_string()).chain(p.args.iter().cloned()),
    );
    let env = p.env.iter().fold(String::new(), |mut acc, (k, v)| {
        let _ = writeln!(acc, "        <key>{}</key>", xml(k));
        let _ = writeln!(acc, "        <string>{}</string>", xml(v));
        acc
    });
    let log = |name: &str| xml(&p.log_dir.join(name).display().to_string());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{LABEL}</string>
    <key>ProgramArguments</key>
    <array>
{args}    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
    <key>ThrottleInterval</key>
    <integer>{THROTTLE_SECS}</integer>
    <key>ProcessType</key>
    <string>Background</string>
    <key>WorkingDirectory</key>
    <string>{workdir}</string>
    <key>EnvironmentVariables</key>
    <dict>
{env}    </dict>
    <key>StandardOutPath</key>
    <string>{out}</string>
    <key>StandardErrorPath</key>
    <string>{err}</string>
</dict>
</plist>
"#,
        workdir = xml(&p.working_dir.display().to_string()),
        out = log("watch.out.log"),
        err = log("watch.err.log"),
    )
}

/// `state` and `pid` from `launchctl print gui/<uid>/<label>` output.
pub fn parse_print(stdout: &str) -> (Option<String>, Option<u32>) {
    let field = |name: &str| {
        stdout.lines().find_map(|line| {
            let (key, value) = line.trim().split_once(" = ")?;
            (key == name).then(|| value.trim().to_owned())
        })
    };
    (field("state"), field("pid").and_then(|p| p.parse().ok()))
}

fn macos_only() -> Result<(), String> {
    if cfg!(target_os = "macos") {
        Ok(())
    } else {
        Err(
            "the watcher service is macOS-only (launchd); run `beagle crew watch` under your \
             own supervisor"
                .to_owned(),
        )
    }
}

fn tool(program: &str, args: &[&str]) -> Result<std::process::Output, String> {
    output_with_timeout(Command::new(program).args(args), TOOL_TIMEOUT)
        .map_err(|e| format!("`{program} {}`: {e}", args.join(" ")))
}

fn target() -> Result<String, String> {
    let out = tool("id", &["-u"])?;
    let uid = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if !out.status.success() || uid.is_empty() {
        return Err("could not determine the current uid".to_owned());
    }
    Ok(format!("gui/{uid}/{LABEL}"))
}

/// `~/Library/LaunchAgents/com.beagle.crew.watch.plist`.
pub fn plist_path() -> Result<PathBuf, String> {
    let home = beagle_utils::paths::home_dir().ok_or("$HOME is unset")?;
    Ok(home
        .join("Library/LaunchAgents")
        .join(format!("{LABEL}.plist")))
}

/// `<state>/logs`.
pub fn log_dir(state: &StateDir) -> PathBuf {
    state.root().join("logs")
}

/// The `beagle` to run: this binary at a path that survives upgrades.
fn program() -> Result<PathBuf, String> {
    let this = std::env::current_exe().map_err(|e| format!("current executable: {e}"))?;
    if this.file_name().and_then(|n| n.to_str()) != Some("beagle") {
        return Err(format!(
            "install the watcher from the `beagle` binary (this is {})",
            this.display()
        ));
    }
    let stable = beagle_utils::paths::stable_exe(&this);
    Ok(if stable.is_file() { stable } else { this })
}

/// Writes the plist and (re)loads it. `config`: a crew.toml other than
/// the default, passed as `--config`.
pub fn install(state: &StateDir, config: Option<&Path>) -> Result<String, String> {
    macos_only()?;
    let log_dir = log_dir(state);
    std::fs::create_dir_all(&log_dir).map_err(|e| format!("{}: {e}", log_dir.display()))?;
    let mut args = vec!["crew".to_owned(), "watch".to_owned()];
    if let Some(c) = config {
        let abs = std::fs::canonicalize(c).map_err(|e| format!("{}: {e}", c.display()))?;
        args.extend(["--config".to_owned(), abs.display().to_string()]);
    }
    let mut env = vec![
        ("PATH".to_owned(), beagle_utils::process::augmented_path()),
        ("BEAGLE_CREW_ROLE".to_owned(), "watcher".to_owned()),
    ];
    env.extend(PASSED_ENV.iter().filter_map(|k| {
        let value = std::env::var(k).ok().filter(|v| !v.is_empty())?;
        Some(((*k).to_owned(), value))
    }));
    let plist = Plist {
        program: program()?,
        args,
        log_dir,
        working_dir: beagle_utils::paths::home_dir().ok_or("$HOME is unset")?,
        env,
    };
    let path = plist_path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    beagle_utils::fs::write_atomic(&path, render_plist(&plist).as_bytes())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let target = target()?;
    let domain = target.trim_end_matches(&format!("/{LABEL}")).to_owned();
    let _ = tool("launchctl", &["enable", &target]);
    // Not loaded yet is the normal first install, not an error.
    let _ = tool("launchctl", &["bootout", &target]);
    let out = tool(
        "launchctl",
        &["bootstrap", &domain, &path.to_string_lossy()],
    )?;
    if !out.status.success() {
        return Err(format!(
            "`launchctl bootstrap {domain} {}` failed: {}",
            path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    // A Background agent's RunAtLoad spawn can stay pended ("speculative",
    // seen live); start it now, as agentd's install does.
    let _ = tool("launchctl", &["kickstart", &target]);
    Ok(format!(
        "installed launchd agent {LABEL}\n  plist: {}\n  logs:  {}\n  starts at login, \
         restarts if it exits",
        path.display(),
        plist.log_dir.display()
    ))
}

/// Unloads the agent and removes its plist (idempotent).
pub fn uninstall() -> Result<String, String> {
    macos_only()?;
    if let Ok(target) = target() {
        let _ = tool("launchctl", &["bootout", &target]);
    }
    let path = plist_path()?;
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(format!("uninstalled launchd agent {LABEL}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Ok(format!("{LABEL} was not installed"))
        }
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Restarts the watcher onto the current binary when its launchd agent is
/// loaded (`launchctl kickstart -k`), for `beagle update`. `Ok(false)`
/// when it isn't installed or loaded.
pub fn restart_if_loaded() -> Result<bool, String> {
    macos_only()?;
    if !plist_path()?.is_file() {
        return Ok(false);
    }
    let target = target()?;
    if !tool("launchctl", &["print", &target])?.status.success() {
        return Ok(false);
    }
    let out = tool("launchctl", &["kickstart", "-k", &target])?;
    if out.status.success() {
        Ok(true)
    } else {
        Err(format!(
            "`launchctl kickstart -k {target}` failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// One line on what launchd says, plus the watcher's last heartbeat.
pub fn status(state: &StateDir) -> Result<String, String> {
    macos_only()?;
    let path = plist_path()?;
    let launchd = if path.is_file() {
        let out = tool("launchctl", &["print", &target()?])?;
        if out.status.success() {
            match parse_print(&String::from_utf8_lossy(&out.stdout)) {
                (s, Some(pid)) => format!(
                    "{LABEL}: {} (pid {pid})",
                    s.unwrap_or_else(|| "running".to_owned())
                ),
                (s, None) => format!(
                    "{LABEL}: loaded but {}; see {}",
                    s.unwrap_or_else(|| "not running".to_owned()),
                    log_dir(state).join("watch.err.log").display()
                ),
            }
        } else {
            format!(
                "{LABEL}: installed ({}) but not loaded; run `beagle crew watch install` again",
                path.display()
            )
        }
    } else {
        format!("{LABEL}: not installed (`beagle crew watch install`)")
    };
    let beat = beagle_utils::fs::read_optional(state.root().join("watch.json"))
        .ok()
        .flatten()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("heartbeat")?.as_str().map(str::to_owned));
    Ok(match beat {
        Some(b) => format!("{launchd}\nlast heartbeat: {b}"),
        None => launchd,
    })
}

/// Runs a `watch install|uninstall|status` step and prints its result.
pub(crate) fn step(
    out: &mut dyn std::io::Write,
    err: &mut dyn std::io::Write,
    f: impl FnOnce(&crate::state::StateDir) -> Result<String, String>,
) -> std::process::ExitCode {
    let Some(root) = crate::state::StateDir::default_root() else {
        let _ = writeln!(err, "beagle crew: no state folder ($HOME is unset)");
        return std::process::ExitCode::FAILURE;
    };
    match f(&crate::state::StateDir::new(root)) {
        Ok(text) => {
            let _ = writeln!(out, "{text}");
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(err, "beagle crew: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
