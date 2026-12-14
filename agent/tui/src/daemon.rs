//! `agentctl daemon install|restart|uninstall` (`beagle agent daemon …`
//! under the unified command) — run the daemon under launchd
//! from the installed binaries alone (a brew install has no repo checkout,
//! so the unit template, icons and notifier builder are embedded; see
//! [`crate::launchd`]).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use agent_core::paths;
use anyhow::{bail, Context, Result};
use beagle_utils::process::{output_with_timeout, which};

use crate::launchd::{
    hosted_program, render_plist, resolve_agentd, Program, BUILD_NOTIFIER_SH, LABEL, NOTIFY_ICONS,
};
use crate::unit::{self, Launchctl};

/// How long to wait for launchd to report a running agentd.
const START_TIMEOUT: Duration = Duration::from_secs(12);

/// Render the unit; with `print`, only show it. Otherwise write it to
/// `~/Library/LaunchAgents`, unpack the notification icons, build the
/// branded notifiers when terminal-notifier is installed, and (re)load the
/// unit so the daemon is running when this returns.
pub fn install(print: bool) -> Result<()> {
    let program = locate_program()?;
    let log_dir = home()?.join("Library/Logs/agentd");
    let plist = render_plist(&program, &log_dir);
    if print {
        print!("{plist}");
        return Ok(());
    }
    require_macos()?;
    std::fs::create_dir_all(&log_dir)
        .with_context(|| format!("create log dir {}", log_dir.display()))?;
    let target = plist_path()?;
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    beagle_utils::fs::write_atomic(&target, plist.as_bytes())
        .with_context(|| format!("write {}", target.display()))?;
    let runs = std::iter::once(program.bin.display().to_string())
        .chain(program.args.iter().cloned())
        .collect::<Vec<_>>()
        .join(" ");
    println!("wrote {} (runs: {runs})", target.display());

    install_notifiers()?;

    let domain = gui_domain()?;
    unit::reregister(&System, &domain, &target)?;
    report_running(&domain)
}

/// Restart the daemon so a freshly upgraded binary takes over. Required
/// after every upgrade: manifests use `deny_unknown_fields`, so an old
/// daemon silently drops agents that use a field it predates. Registers the
/// unit again from its plist ([`unit`]): a plain kickstart can leave launchd
/// at exit 78 after an upgrade.
pub fn restart() -> Result<()> {
    require_macos()?;
    let plist = plist_path()?;
    if !plist.is_file() {
        bail!(
            "{LABEL} is not installed — run `{} daemon install` first",
            agent_core::ctl::name()
        );
    }
    let domain = gui_domain()?;
    unit::reregister(&System, &domain, &plist)?;
    report_running(&domain)
}

/// After `beagle update`: restarts the daemon onto the new binary when its
/// unit is loaded. `Ok(false)` when there is nothing to restart.
///
/// # Errors
/// As `daemon restart`, when the restarted daemon does not come up.
pub fn restart_if_loaded() -> Result<bool> {
    if !cfg!(target_os = "macos") || !plist_path()?.is_file() {
        return Ok(false);
    }
    if !unit::loaded(&System, &gui_domain()?) {
        return Ok(false);
    }
    restart().map(|()| true)
}

/// Stop the daemon and remove its unit. Runs in flight keep going in tmux;
/// the store, logs and notifier apps are left in place.
pub fn uninstall() -> Result<()> {
    require_macos()?;
    let domain = gui_domain()?;
    let _ = launchctl(&["bootout", &format!("{domain}/{LABEL}")]);
    let target = plist_path()?;
    match std::fs::remove_file(&target) {
        Ok(()) => println!("removed {}", target.display()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            println!("{} was not installed", target.display());
        }
        Err(e) => return Err(e).with_context(|| format!("remove {}", target.display())),
    }
    Ok(())
}

fn require_macos() -> Result<()> {
    if cfg!(target_os = "macos") {
        Ok(())
    } else {
        let ctl = agent_core::ctl::name();
        bail!("`{ctl} daemon` manages a launchd unit and only works on macOS — run `{ctl} daemon run` under your own service manager instead")
    }
}

fn home() -> Result<PathBuf> {
    beagle_utils::paths::home_dir().context("$HOME is not set")
}

fn plist_path() -> Result<PathBuf> {
    Ok(home()?.join(format!("Library/LaunchAgents/{LABEL}.plist")))
}

/// What the unit runs. Inside the unified `beagle` command: this very
/// binary, as `beagle agent daemon run`. Standalone: the `agentd` binary
/// from the same install.
fn locate_program() -> Result<Program> {
    let exe = std::env::current_exe().ok();
    if !crate::standalone() {
        let exe = exe.context("could not resolve the path of the running `beagle` binary")?;
        return Ok(hosted_program(&exe));
    }
    let bin = resolve_agentd(exe.as_deref(), which("agentd"), Path::is_file).context(
        "could not find the agentd binary next to agentctl or on PATH — \
         install it with `make install`, or switch to `beagle agent daemon install` \
         (brew install beagle-tools/tap/beagle)",
    )?;
    Ok(Program {
        bin,
        args: Vec::new(),
    })
}

/// Unpack the stock icons into `<state>/assets/notify/` (where agentd looks
/// when the manifests repo has none) and build one branded notifier app per
/// icon. Without terminal-notifier, notifications fall back to osascript.
fn install_notifiers() -> Result<()> {
    let state = paths::state_dir().context("resolve agentd state dir")?;
    let icons = state.join("assets/notify");
    std::fs::create_dir_all(&icons).with_context(|| format!("create {}", icons.display()))?;
    for (name, bytes) in NOTIFY_ICONS {
        let path = icons.join(name);
        beagle_utils::fs::write_atomic(&path, bytes)
            .with_context(|| format!("write {}", path.display()))?;
    }
    if which("terminal-notifier").is_none() {
        println!(
            "terminal-notifier not found: notifications will have no icon \
             (brew install terminal-notifier, then re-run `{} daemon install`)",
            agent_core::ctl::name()
        );
        return Ok(());
    }
    // Bounded (output still shown): a stuck build must not hang the install.
    let status = beagle_utils::process::status_with_timeout(
        beagle_utils::process::command("bash")
            .args(["-c", BUILD_NOTIFIER_SH, "build-notifier"])
            .env("AGENTD_NOTIFY_ICONS_DIR", &icons)
            .env("AGENTD_STATE_DIR", &state),
        Duration::from_secs(300),
    )
    .context("run the notifier builder")?;
    if !status.success() {
        // Icons are cosmetic; a failed build must not block the daemon.
        eprintln!("warning: building the notifier apps failed ({status}) — notifications fall back to osascript");
    }
    Ok(())
}

/// `gui/<uid>`, the per-user launchd domain.
fn gui_domain() -> Result<String> {
    let out = output_with_timeout(Command::new("id").arg("-u"), Duration::from_secs(10))
        .context("run `id -u`")?;
    let uid = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if !out.status.success() || uid.is_empty() {
        bail!("`id -u` failed — cannot address the user's launchd domain");
    }
    Ok(format!("gui/{uid}"))
}

/// Run launchctl quietly, returning its stdout on success.
fn launchctl(args: &[&str]) -> Result<String> {
    let out = output_with_timeout(
        Command::new("launchctl").args(args),
        Duration::from_secs(30),
    )
    .context("run launchctl")?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        bail!(
            "launchctl {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        )
    }
}

/// Wait for launchd to report a pid, failing loudly with launchd's last
/// exit code when none shows.
fn report_running(domain: &str) -> Result<()> {
    let pid = unit::wait_running(&System, domain, START_TIMEOUT, agent_core::ctl::name())?;
    println!("agentd running (pid {pid})");
    Ok(())
}

/// The real `launchctl`.
struct System;

impl Launchctl for System {
    fn run(&self, args: &[&str]) -> Result<String> {
        launchctl(args)
    }

    fn pause(&self, d: Duration) {
        std::thread::sleep(d);
    }
}
