//! `beagle crew sweep` and `beagle crew watch` on the real ports.

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use super::{BrainHooks, CrewHooks, Every, Hooks as _, Watcher};
use crate::config::{self, Config};
use crate::lead::{Actor, Crew, SweepOptions, Timing};
use crate::ports::Host;
use crate::state::{rfc3339, StateDir};
use crate::{audit, names, system};

const PROGRAM: &str = "beagle crew";

/// How often crew.toml is re-read while watching.
const CONFIG_EVERY: i64 = 60;

/// How often `watch.json` is rewritten.
pub const HEARTBEAT_EVERY: i64 = 60;

/// `--config`, else the default path.
fn config_path(config: Option<OsString>, err: &mut dyn Write) -> Option<PathBuf> {
    let path = config.map(PathBuf::from).or_else(config::default_path);
    if path.is_none() {
        let _ = writeln!(
            err,
            "{PROGRAM}: no config folder ($HOME is unset); pass --config"
        );
    }
    path
}

fn state_dir(err: &mut dyn Write) -> Option<StateDir> {
    let root = StateDir::default_root();
    if root.is_none() {
        let _ = writeln!(err, "{PROGRAM}: no state folder ($HOME is unset)");
    }
    root.map(StateDir::new)
}

/// `beagle crew sweep [--dry-run] [--json]`: one sweep that waits for
/// retiring leads, then the report.
pub fn sweep(
    config: Option<OsString>,
    dry_run: bool,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let Some(path) = config_path(config, err) else {
        return ExitCode::FAILURE;
    };
    let loaded = match config::load(&path) {
        Ok(c) => c,
        Err(problems) => {
            crate::killswitch_cli::print_config_problems(&path, &problems, err);
            return ExitCode::FAILURE;
        }
    };
    let Some(state) = state_dir(err) else {
        return ExitCode::FAILURE;
    };
    let (rex, host, scout) = (
        system::RexCli::default(),
        system::RealHost,
        system::ScoutCli::default(),
    );
    let actor = match Actor::from_env() {
        Actor::User => Actor::Sweep,
        other => other,
    };
    let crew = Crew {
        config: &loaded,
        config_path: &path,
        state,
        rex: &rex,
        host: &host,
        scout: &scout,
        rex_label: names::rex_session(),
        actor,
        timing: Timing::default(),
    };
    let findings = crew.sweep(SweepOptions {
        dry_run,
        wait: true,
    });
    if json {
        let text = serde_json::to_string_pretty(&findings).unwrap_or_else(|_| "[]".to_owned());
        let _ = writeln!(out, "{text}");
    } else if findings.is_empty() {
        let _ = writeln!(out, "no leads recorded; nothing to sweep");
    } else {
        for f in &findings {
            let _ = writeln!(out, "{:<24} {:<15} {}", f.subject, f.kind, f.detail);
        }
    }
    // Like the watcher's round: the brain outbox after the sweep.
    if !dry_run {
        let mut hooks = BrainHooks::real();
        for line in hooks.on_sweep(&crew) {
            if json {
                let _ = writeln!(err, "{line}");
            } else {
                let _ = writeln!(out, "{line}");
            }
        }
    }
    ExitCode::SUCCESS
}

/// `beagle crew watch`: runs until SIGTERM or SIGINT. One at a time
/// (`locks/watch.lock`).
pub fn watch(config: Option<OsString>, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    let Some(path) = config_path(config, err) else {
        return ExitCode::FAILURE;
    };
    let Some(state) = state_dir(err) else {
        return ExitCode::FAILURE;
    };
    let _lock = match state.try_lock("watch") {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            let _ = writeln!(
                err,
                "{PROGRAM}: another `beagle crew watch` is running ({} is held)",
                state.root().join("locks/watch.lock").display()
            );
            return ExitCode::FAILURE;
        }
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: lock watch: {e}");
            return ExitCode::FAILURE;
        }
    };
    let Some(events) = beagle_utils::events::dir() else {
        let _ = writeln!(err, "{PROGRAM}: no events folder ($HOME is unset)");
        return ExitCode::FAILURE;
    };
    let term = Arc::new(AtomicBool::new(false));
    for sig in [signal_hook::consts::SIGTERM, signal_hook::consts::SIGINT] {
        if let Err(e) = signal_hook::flag::register(sig, Arc::clone(&term)) {
            let _ = writeln!(err, "{PROGRAM}: signal handler: {e}");
            return ExitCode::FAILURE;
        }
    }
    let (rex, host, scout) = (
        system::RexCli::default(),
        system::RealHost,
        system::ScoutCli::default(),
    );
    let rex_label = names::rex_session();
    let mut watcher = Watcher::new(&state, events, CrewHooks::real(), Every::default());
    let started = host.now();
    let mut log = |line: &str| {
        let _ = writeln!(out, "{} {line}", rfc3339(host.now()));
        let _ = out.flush();
    };
    log(&format!(
        "watching: pid {}, state {}, Rex session `{rex_label}`, config {}",
        std::process::id(),
        state.root().display(),
        path.display()
    ));
    let mut config = Reloader::default();
    let mut next_beat = 0;
    // A `brew upgrade` swaps the binary under a running watcher: exit with
    // EXIT_UPGRADED so launchd's KeepAlive starts the new one.
    let mut binary = beagle_utils::binwatch::Watch::this_process();
    tell_if_upgraded(&state, &mut log);
    while !term.load(Ordering::Relaxed) {
        if let Some(why) = binary
            .as_mut()
            .and_then(beagle_utils::binwatch::Watch::poll)
        {
            log(&format!("{why}: exiting so launchd starts the new binary"));
            return ExitCode::from(EXIT_UPGRADED);
        }
        let now = host.now();
        config.refresh(&path, &state, now, &mut log);
        if let Some(loaded) = &config.current {
            let crew = Crew {
                config: loaded,
                config_path: &path,
                state: state.clone(),
                rex: &rex,
                host: &host,
                scout: &scout,
                rex_label: rex_label.clone(),
                actor: Actor::Watcher,
                timing: Timing::default(),
            };
            for line in watcher.tick(&crew, now) {
                log(&line);
            }
            for line in tell_upgrade(&crew) {
                log(&line);
            }
        }
        if now >= next_beat {
            next_beat = now + HEARTBEAT_EVERY;
            if let Err(e) = state.write_heartbeat(std::process::id(), now, started) {
                log(&format!("heartbeat: {e}"));
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    log("signal received: exiting");
    ExitCode::SUCCESS
}

/// crew.toml, re-read every [`CONFIG_EVERY`] seconds while watching. An
/// invalid file leaves the watcher idle; its problems are logged, and
/// audited as `config.invalid` (actor `watcher`), once per change.
#[derive(Default)]
pub(crate) struct Reloader {
    pub(crate) current: Option<Config>,
    problems: Vec<String>,
    next: i64,
}

impl Reloader {
    pub(crate) fn refresh(
        &mut self,
        path: &std::path::Path,
        state: &StateDir,
        now: i64,
        log: &mut dyn FnMut(&str),
    ) {
        if now < self.next {
            return;
        }
        self.next = now + CONFIG_EVERY;
        match config::load(path) {
            Ok(c) => {
                if !self.problems.is_empty() {
                    log("crew.toml is valid again: acting again");
                    self.problems.clear();
                }
                self.current = Some(c);
            }
            Err(found) => {
                if found != self.problems {
                    for p in &found {
                        log(&format!("{}: {p}", path.display()));
                    }
                    log("doing nothing until crew.toml is fixed");
                    let mut line = audit::Line::new(
                        now,
                        "config.invalid",
                        "refused",
                        audit::ActorView::of(Actor::Watcher),
                    );
                    line.config = Some(path.display().to_string());
                    line.detail = serde_json::json!({ "problems": found.len() });
                    if let Err(e) = audit::append(state, &line) {
                        log(&format!("audit: {e}"));
                    }
                }
                self.problems = found;
                self.current = None;
            }
        }
    }
}

/// [`beagle_utils::binwatch::EXIT_UPGRADED`], as an exit code.
const EXIT_UPGRADED: u8 = 75;

/// When this watcher runs a crew version other than the last one that
/// ran, says so in the log and leaves a note in `<state>/watch-version`
/// for the next start; the watcher's first round tells the manager
/// (`watch::Watcher`). Best effort.
pub(crate) fn tell_if_upgraded(state: &crate::state::StateDir, log: &mut dyn FnMut(&str)) {
    let path = state.root().join("watch-version");
    let now = env!("CARGO_PKG_VERSION");
    let before = std::fs::read_to_string(&path).unwrap_or_default();
    let before = before.trim();
    if before == now {
        return;
    }
    if !before.is_empty() {
        log(&format!("crew upgraded: {before} -> {now}"));
        let _ = std::fs::write(state.root().join("upgraded-from"), before);
    }
    let _ = std::fs::write(&path, now);
}

/// Once crew was upgraded (the note [`tell_if_upgraded`] left): queues
/// every live session for a refresh onto the new rules
/// ([`super::refresh::queue`]; the watcher works through it, see
/// `refresh_step.rs`) and tells the manager once that crew is doing it.
/// The note stays while the manager is busy, and goes when it is told or
/// there is no manager. Log lines.
pub(crate) fn tell_upgrade(crew: &Crew<'_>) -> Vec<String> {
    let note = crew.state.root().join("upgraded-from");
    let Ok(before) = std::fs::read_to_string(&note) else {
        return Vec::new();
    };
    let before = crate::names::clean(before.trim(), 40);
    let now = env!("CARGO_PKG_VERSION");
    let mut log = super::refresh::queue(crew, &before, now);
    let line = format!(
        "[crew] crew was upgraded from {before} to {now}. Crew is moving every lead onto the \
         new rules by itself, one at a time when it is idle (handoff first), then you, once \
         your input box is empty. Tell the user that in one line and do nothing else."
    );
    match crew.tell_manager("upgrade", &line, &mut log) {
        crate::lead::manager::Told::Busy => {}
        told => {
            let _ = std::fs::remove_file(&note);
            if matches!(told, crate::lead::manager::Told::Sent) {
                log.push("upgrade: told the manager".to_owned());
            }
        }
    }
    log
}
