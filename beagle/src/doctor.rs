//! `beagle doctor`: finds the old standalone binaries this command
//! replaces that are still on `PATH` — `scout`, `recap`, `standup`, the
//! agentd stack (`agentctl`, `agenttop`, `agentd`), and another `beagle`
//! (the standalone rca 0.x binary, or a second copy of this one) that shadows or duplicates the running `beagle`.
//!
//! On macOS it also reports whether the `beagle serve` launchd agent is
//! running (`launchctl print`, read-only), and it runs the setup checks in
//! `health` (gh, agent services, tmux, skills, scout hooks), which only
//! warn, and the exposure checks in `beagle_utils::exposure` (password SSH,
//! listeners on every network, stealth mode off, Screen Sharing or Remote
//! Management on, an old pairing token), which also only warn: the exit
//! code is non-zero only for old binaries, a down service, or a firewall
//! that drops connections to it (`beagle_utils::firewall`).
//!
//! The PATH scan only reads directory entries; it never runs what it finds.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Binaries that used to ship on their own, and the `beagle` command that
/// replaces each.
const RETIRED: &[(&str, &str)] = &[
    ("scout", "beagle scout"),
    ("recap", "beagle recap"),
    ("standup", "beagle standup"),
    ("agentctl", "beagle agent"),
    ("agenttop", "beagle agent top"),
    ("agentd", "beagle agent daemon run"),
    // `beagle-agentd` is not here: the beagle formula still ships it for one
    // release so rca services installed before `beagle rca agentd run` keep
    // working. `health.rs` warns while a service still runs it.
];

/// The `beagle` command that replaces the retired binary `name`.
fn replacement(name: &str) -> &'static str {
    RETIRED
        .iter()
        .find(|(old, _)| *old == name)
        .map_or("beagle", |(_, now)| now)
}

/// One binary on `PATH` worth telling the user about.
#[derive(Debug, PartialEq, Eq)]
pub enum Finding {
    /// A standalone tool binary now built into `beagle`.
    Retired {
        /// Its name, e.g. `scout`.
        name: &'static str,
        /// Where it is.
        path: PathBuf,
    },
    /// Another `beagle` that runs instead of this one (earlier on `PATH`).
    Shadowing(PathBuf),
    /// Another `beagle` later on `PATH`: harmless now, confusing later.
    Duplicate(PathBuf),
}

/// `beagle doctor` (no arguments).
pub fn run() -> ExitCode {
    // Not knowing where we run from only weakens the report: every other
    // `beagle` is then listed as a duplicate rather than a shadow.
    let this = std::env::current_exe().ok().map(|p| resolve(&p));
    // No PATH means nothing on it to report.
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    let findings = scan(&path_var, this.as_deref());
    let serve_ok = report_serve();
    // Setup checks only warn: each matters to some tools, not all.
    let switches = beagle_utils::features::Switches::load_default();
    if let Some(home) = beagle_utils::paths::home_dir() {
        for check in crate::health::checks(&home, &path_var, &switches) {
            println!("{}", check.line());
        }
    }
    let agentd = agent_core::daemon::running_version();
    if let Some(check) = crate::health::agentd_version(agentd.as_deref(), env!("CARGO_PKG_VERSION"))
    {
        println!("{}", check.line());
    }
    let paths =
        beagle_utils::features::state_dir().and_then(crate::features::parts::Paths::from_env);
    for check in paths
        .map(|p| crate::health::drift(&switches, &p))
        .unwrap_or_default()
    {
        println!("{}", check.line());
    }
    for problem in switches.problems() {
        println!("⚠ features.toml: {problem}");
    }
    for line in exposure_lines(&beagle_utils::exposure::gather(serve_token_created())) {
        println!("{line}");
    }
    // A `--lid` session's setting outliving it (a reboot): the Mac never sleeps.
    if let Some(warning) = server_mode::lid_warning() {
        println!("⚠ server mode: {warning}");
    }
    let known = || {
        beagle_utils::gh::accounts(beagle_utils::gh::DEFAULT_TIMEOUT)
            .map(|a| a.into_iter().map(|a| a.login).collect())
            .map_err(|e| e.to_string())
    };
    for line in github_lines(beagle_utils::gh::mapping::load(), &known) {
        println!("{line}");
    }
    if findings.is_empty() {
        println!("✓ no old standalone binaries on PATH — `beagle` is the only one");
        return if serve_ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    for finding in &findings {
        println!("{}", describe(finding));
    }
    println!("\nRemove them with whatever installed them (`brew uninstall …`, `cargo uninstall …`, or `rm`).");
    ExitCode::FAILURE
}

/// Prints whether the `beagle serve` background service is running (macOS
/// only). Returns `false` only for a service that is installed but down:
/// not installing it is a choice, not a problem, and so is one that runs
/// only under `beagle server-mode` while server mode is off.
fn report_serve() -> bool {
    if !cfg!(target_os = "macos") {
        return true;
    }
    let status = beagle_serve::service::status();
    let (line, ok) = match &status {
        Ok(status) => serve_line(status),
        Err(e) => (format!("? beagle serve: could not ask launchd: {e}"), true),
    };
    println!("{line}");
    let mut firewall_ok = true;
    // The firewall and push only matter once the server runs in the background.
    if status.is_ok_and(|s| !matches!(s, beagle_serve::service::Status::NotInstalled)) {
        let (lines, allowed) = firewall_lines(&beagle_serve::service::firewall());
        for line in lines {
            println!("{line}");
        }
        firewall_ok = allowed;
        println!("{}", push_line(&beagle_serve::push::status()));
    }
    ok && firewall_ok
}

/// The doctor's lines for the macOS firewall, and whether it lets the
/// phone reach serve: a block fails (the server is unreachable), stale
/// entries only warn.
pub fn firewall_lines(problems: &[beagle_utils::firewall::Problem]) -> (Vec<String>, bool) {
    use beagle_utils::firewall::Problem;
    let blocked = problems.iter().any(|p| matches!(p, Problem::Blocks(_)));
    let mut lines: Vec<String> = problems
        .iter()
        .map(|p| match p {
            Problem::Blocks(text) => format!("✗ beagle serve: {text}"),
            Problem::Stale(text) => format!("⚠ beagle serve: {text}"),
        })
        .collect();
    if !blocked {
        lines.insert(
            0,
            "✓ beagle serve: the macOS firewall lets the phone connect (or is off)".to_owned(),
        );
    }
    (lines, !blocked)
}

/// When `beagle serve`'s pairing token was made, if its config records it.
fn serve_token_created() -> Option<std::time::SystemTime> {
    let path = beagle_serve::config::path().ok()?;
    beagle_serve::config::load(&path).ok()?.token_created_at()
}

/// The doctor's lines for the GitHub account mapping
/// (`~/.config/beagle/github.toml`): nothing without one; a warning for a
/// file that doesn't read, and for each account in it `gh` doesn't hold
/// (`known` asks `gh auth status`, only when there is a file). Never a
/// failure: a run mapped to a missing account uses gh's own.
pub fn github_lines(
    mapping: Result<Option<beagle_utils::gh::mapping::Mapping>, beagle_utils::gh::mapping::Error>,
    known: &dyn Fn() -> Result<Vec<String>, String>,
) -> Vec<String> {
    let mapping = match mapping {
        Ok(Some(m)) => m,
        Ok(None) => return Vec::new(),
        Err(e) => return vec![format!("⚠ github accounts: {e}")],
    };
    let known = match known() {
        Ok(k) => k,
        Err(e) => {
            return vec![format!(
                "⚠ github accounts: can't ask gh which accounts it holds: {e}"
            )]
        }
    };
    let known: Vec<&str> = known.iter().map(String::as_str).collect();
    let missing = mapping.unknown_accounts(&known);
    if missing.is_empty() {
        return vec!["✓ github accounts: gh holds every account github.toml names".to_owned()];
    }
    missing
        .iter()
        .map(|a| format!("⚠ github accounts: github.toml names `{a}`, which gh doesn't hold (`gh auth status`); runs mapped to it use gh's own account until you `gh auth login` as it"))
        .collect()
}

/// The doctor's lines for the exposure warnings: one `⚠` each, or one `✓`.
pub fn exposure_lines(warnings: &[String]) -> Vec<String> {
    if warnings.is_empty() {
        return vec![
            "✓ exposure: nothing found answering beyond this Mac and its tailnet".to_owned(),
        ];
    }
    warnings
        .iter()
        .map(|w| format!("⚠ exposure: {w}"))
        .collect()
}

/// The doctor's line for push notifications: a warning (never a failure)
/// when they are not set up or the key doesn't load.
pub fn push_line(status: &Result<String, String>) -> String {
    match status {
        Ok(summary) => format!("✓ beagle serve push: {summary}"),
        Err(why) => format!("⚠ beagle serve push: {why}"),
    }
}

/// The doctor's line for a service status, and whether it is healthy.
pub fn serve_line(status: &beagle_serve::service::Status) -> (String, bool) {
    use beagle_serve::service::Status;
    match status {
        Status::NotInstalled | Status::ServerModeOnly(_) => {
            (format!("· {}", status.describe()), true)
        }
        Status::Loaded { pid: Some(_), .. } => (format!("✓ {}", status.describe()), true),
        Status::Loaded { pid: None, .. } | Status::NotLoaded(_) => {
            (format!("✗ {}", status.describe()), false)
        }
    }
}

/// Every [`Finding`] in the `PATH`-style `path_var`, in `PATH` order.
/// `this` is the running binary, resolved through symlinks.
pub fn scan(path_var: &OsStr, this: Option<&Path>) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut seen_self = false;
    let mut seen = Vec::new();
    for dir in std::env::split_paths(path_var) {
        let beagle = dir.join("beagle");
        if is_executable(&beagle) {
            let resolved = resolve(&beagle);
            if Some(resolved.as_path()) == this {
                seen_self = true;
            } else if !seen.contains(&resolved) {
                findings.push(if seen_self || this.is_none() {
                    Finding::Duplicate(beagle)
                } else {
                    Finding::Shadowing(beagle)
                });
            }
            seen.push(resolved);
        }
        for (name, _) in RETIRED {
            let path = dir.join(name);
            if is_executable(&path) && !seen.contains(&resolve(&path)) {
                seen.push(resolve(&path));
                findings.push(Finding::Retired { name, path });
            }
        }
    }
    findings
}

fn describe(finding: &Finding) -> String {
    match finding {
        Finding::Retired { name, path } => format!(
            "• {} — the old standalone `{name}`; it is `{}` now",
            path.display(),
            replacement(name)
        ),
        Finding::Shadowing(path) => format!(
            "• {} — another `beagle` EARLIER on PATH runs instead of this one; likely \
             the old standalone rca binary (0.x), which `beagle rca` replaces",
            path.display()
        ),
        Finding::Duplicate(path) => format!(
            "• {} — another `beagle` later on PATH (an old standalone rca binary, or a \
             second copy of this one)",
            path.display()
        ),
    }
}

/// `path` through symlinks; unresolvable paths compare as given.
fn resolve(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
#[path = "doctor_tests.rs"]
mod tests;
