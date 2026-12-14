//! Which tools are turned on (`features.toml`, read through
//! `beagle_utils::features`), and the switch the phone flips through
//! `PUT /v1/features/{tool}`.
//!
//! The file is read on each request and each push tick, but only re-parsed
//! when its modification time or size changes, so `beagle features off
//! rca` on the Mac shows here without a restart. serve never writes it:
//! a switch runs `<beagle> features on|off <tool> --json` as a child, so
//! the phone and the CLI share one code path and one lock.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use beagle_utils::events::Record;
use beagle_utils::features::{find, ErrorBody, SwitchReport, Switches};
use beagle_utils::process::output_with_timeout;

/// The switches as `features.toml` says, cached by mtime and size.
#[derive(Debug)]
pub struct Features {
    /// The file, or `None` for "every tool is on" (tests, no home).
    path: Option<PathBuf>,
    cache: Mutex<Option<(Stamp, Switches)>>,
}

/// What a cached read is keyed by: `None` when the file is missing.
type Stamp = Option<(SystemTime, u64)>;

impl Features {
    /// Every tool on, always: no file is read.
    #[must_use]
    pub fn all_on() -> Self {
        Self::at(None)
    }

    /// The switches in the file at `path` (`None`: every tool is on).
    #[must_use]
    pub fn at(path: Option<PathBuf>) -> Self {
        Self {
            path,
            cache: Mutex::new(None),
        }
    }

    /// `features.toml` where `beagle features` keeps it
    /// (`beagle_utils::features::path`).
    #[must_use]
    pub fn system() -> Self {
        Self::at(beagle_utils::features::path())
    }

    /// The switches as the file says now.
    #[must_use]
    pub fn switches(&self) -> Switches {
        let Some(path) = &self.path else {
            return Switches::default();
        };
        let stamp = stamp(path);
        let mut cache = self
            .cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((cached, switches)) = cache.as_ref() {
            if *cached == stamp {
                return switches.clone();
            }
        }
        let switches = Switches::load(path);
        *cache = Some((stamp, switches.clone()));
        switches
    }

    /// Whether `tool` is on now (core and unknown names always are).
    #[must_use]
    pub fn is_on(&self, tool: &str) -> bool {
        self.switches().is_on(tool)
    }
}

/// The file's mtime and size, `None` when it can't be stat'ed (missing).
fn stamp(path: &Path) -> Stamp {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    Some((modified, meta.len()))
}

/// `records` without the events of tools that are off, logging each one
/// dropped (`push: rca fix_pr_opened skipped (rca is off)`).
#[must_use]
pub fn drop_off(records: Vec<Record>, features: &Features) -> Vec<Record> {
    if records.is_empty() {
        return records;
    }
    let switches = features.switches();
    records
        .into_iter()
        .filter(|r| {
            let on = switches.is_on(&r.tool);
            if !on {
                eprintln!(
                    "beagle serve: push: {} {} skipped ({} is off)",
                    r.tool, r.kind, r.tool
                );
            }
            on
        })
        .collect()
}

/// The body of an off tool's routes: `404 feature_off`.
#[must_use]
pub fn off_error(id: &str) -> crate::api::ApiError {
    let name = find(id).map_or(id, |f| f.name);
    crate::api::ApiError {
        status: 404,
        code: "feature_off",
        message: format!(
            "{name} is turned off on this Mac — turn it on in Settings → Features, \
             or `beagle features on {id}`"
        ),
    }
}

/// How long one switch may take: each of its steps is a child `beagle`
/// capped at 120 s, and a tool has a few.
pub const SWITCH_TIMEOUT: Duration = Duration::from_secs(600);

/// Runs `<program> features on|off <tool> --json`.
#[derive(Debug, Clone)]
pub struct Switcher {
    /// The `beagle` binary.
    pub program: PathBuf,
    /// How long it may take.
    pub timeout: Duration,
}

/// What a switch asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request<'a> {
    /// The tool's id (already checked against the registry).
    pub tool: &'a str,
    /// Turn it on (else off).
    pub on: bool,
    /// Only say what would happen.
    pub dry_run: bool,
    /// Turn it off despite live work (ignored for `on`).
    pub force: bool,
}

/// How a switch ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Exit 0: the list as it now stands and the steps.
    Done(SwitchReport),
    /// A refusal or failure `beagle features` reported (`code`, `message`).
    Refused(ErrorBody),
    /// It couldn't run, timed out, or printed something unreadable.
    Failed(String),
}

impl Switcher {
    /// The `beagle` binary this server runs in, by its stable path (a
    /// Homebrew keg path would vanish on upgrade).
    ///
    /// # Errors
    /// When the running binary's path is unknown.
    pub fn system() -> std::io::Result<Self> {
        Ok(Self {
            program: beagle_utils::paths::stable_exe(&std::env::current_exe()?),
            timeout: SWITCH_TIMEOUT,
        })
    }

    /// The arguments for `req`.
    #[must_use]
    pub fn args(req: &Request<'_>) -> Vec<&'static str> {
        let mut args = vec!["features", if req.on { "on" } else { "off" }];
        args.push("--json");
        if req.dry_run {
            args.push("--dry-run");
        }
        if req.force && !req.on {
            args.push("--force");
        }
        args
    }

    /// Runs the child. A launch that finds the binary "busy" (ETXTBSY,
    /// errno 26: something still had it open for writing, as right after
    /// an upgrade) is retried a few times; it clears in milliseconds.
    fn output(&self, req: &Request<'_>) -> std::io::Result<std::process::Output> {
        let mut retries = 0;
        loop {
            let mut cmd = Command::new(&self.program);
            cmd.args(Self::args(req)).arg(req.tool);
            match output_with_timeout(&mut cmd, self.timeout) {
                Err(e) if cfg!(unix) && e.raw_os_error() == Some(26) && retries < 5 => {
                    retries += 1;
                    std::thread::sleep(Duration::from_millis(20));
                }
                result => return result,
            }
        }
    }

    /// Runs the switch and reads what it printed.
    #[must_use]
    pub fn run(&self, req: &Request<'_>) -> Outcome {
        let out = match self.output(req) {
            Ok(out) => out,
            Err(e) => return Outcome::Failed(format!("couldn't run beagle features: {e}")),
        };
        let stdout = String::from_utf8_lossy(&out.stdout);
        if out.status.success() {
            return serde_json::from_str(&stdout).map_or_else(
                |e| Outcome::Failed(format!("beagle features printed something unreadable: {e}")),
                Outcome::Done,
            );
        }
        serde_json::from_str(&stdout).map_or_else(
            |_| {
                let stderr = String::from_utf8_lossy(&out.stderr);
                let why = stderr.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
                Outcome::Failed(format!("beagle features failed ({}): {why}", out.status))
            },
            Outcome::Refused,
        )
    }
}

#[cfg(test)]
#[path = "tests/features.rs"]
pub(crate) mod tests;
