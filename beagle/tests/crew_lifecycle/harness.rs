//! The scenario's world: a temp scout store driven by the real
//! `beagle scout` (this package's binary), a temp crew state folder and
//! crew.toml, and crew's fake Rex and host (`crew::fakes`) standing in for
//! the terminal and the `claude` processes.
//!
//! ```text
//! test ──▶ beagle scout … (real binary, temp store) ──▶ store files + event spool
//! test ──▶ crew::lead::Crew { fake Rex, fake host, ScoutCli(real binary) }
//!            ──▶ crew state (leads/, manager.json, STOP, audit.jsonl)
//! test ──▶ crew::watch::Watcher::tick (follows the real spool)
//! test ──▶ beagle crew … (real binary: config check, start, unstop, audit)
//! ```
//!
//! The fake host's clock starts at the real time, so ages crew computes
//! from scout's log (written with the real clock) stay small and positive.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crew::audit::{self, Line};
use crew::config::Config;
use crew::fakes::{FakeHost, FakeRex, World};
use crew::lead::{Actor, Crew, Timing};
use crew::state::{LeadRecord, StateDir};
use crew::system::ScoutCli;
use crew::watch::{Every, Hooks, NoHooks, Watcher};
use tempfile::TempDir;

/// The project the scenario runs; a second one proves STOP refuses starts.
pub const P: &str = "demo";
pub const OTHER: &str = "later";

/// The Rex session label crew uses in the scenario.
pub const REX: &str = "crew-e2e";

pub struct Harness {
    tmp: TempDir,
    pub world: RefCell<World>,
    pub config: Config,
    pub config_path: PathBuf,
    scout: ScoutCli,
    /// How many audit lines the last [`Harness::audit_since`] saw.
    audit_seen: RefCell<usize>,
}

impl Harness {
    pub fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        for d in [
            "home",
            "xdg-state",
            "xdg-config",
            "scout",
            "brain",
            P,
            OTHER,
        ] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let claude = root.join("claude");
        std::fs::write(&claude, "#!/bin/sh\necho '2.1.306 (Claude Code)'\n").unwrap();
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        let config_path = root.join("crew.toml");
        std::fs::write(&config_path, toml(root)).unwrap();
        let config = crew::config::load(&config_path).unwrap();
        let world = World::new();
        {
            let mut w = world.borrow_mut();
            w.clock = i64::try_from(
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_secs(),
            )
            .unwrap();
            // The fake lead runs `beagle crew ready` when asked for its handoff.
            w.writes_handoff = Some(root.join("state"));
        }
        let mut scout = ScoutCli::new(PathBuf::from(env!("CARGO_BIN_EXE_beagle")));
        for (k, v) in env(root) {
            scout = scout.with_env(k, &v);
        }
        Self {
            tmp,
            world,
            config,
            config_path,
            scout,
            audit_seen: RefCell::new(0),
        }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.tmp.path().join(name)
    }

    pub fn state(&self) -> StateDir {
        StateDir::new(self.path("state"))
    }

    /// Runs `f` with a crew on the fakes and the real scout, as `actor`.
    pub fn crew<R>(&self, actor: Actor, f: impl FnOnce(&Crew<'_>) -> R) -> R {
        let (rex, host) = (FakeRex(&self.world), FakeHost(&self.world));
        let crew = Crew {
            config: &self.config,
            config_path: &self.config_path,
            state: self.state(),
            rex: &rex,
            host: &host,
            scout: &self.scout,
            rex_label: REX.to_owned(),
            actor,
            timing: Timing {
                ready: Duration::from_secs(3),
                poll: Duration::from_millis(300),
                exit: Duration::from_secs(1),
                trust: Duration::from_secs(10),
            },
        };
        f(&crew)
    }

    /// The watcher `beagle crew watch` runs, on scout's real spool.
    pub fn watcher(&self) -> Watcher<NoHooks> {
        self.watcher_with(NoHooks)
    }

    /// The watcher with `hooks` (the sandbox workers' ones), following the
    /// real spools in the scenario's events folder.
    pub fn watcher_with<K: Hooks>(&self, hooks: K) -> Watcher<K> {
        Watcher::new(&self.state(), self.events(), hooks, Every::default())
    }

    /// The events folder every spool is in.
    pub fn events(&self) -> PathBuf {
        self.path("xdg-state").join("beagle").join("events")
    }

    /// One watcher round, `secs` after the last one.
    pub fn tick<K: Hooks>(&self, w: &mut Watcher<K>, secs: i64) -> Vec<String> {
        self.world.borrow_mut().clock += secs;
        let now = self.world.borrow().clock;
        self.crew(Actor::Watcher, |c| w.tick(c, now))
    }

    /// `beagle <args>` with only the scenario's environment.
    pub fn beagle(&self, args: &[&str]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_beagle"));
        cmd.env_clear().args(args);
        for (k, v) in env(self.tmp.path()) {
            cmd.env(k, v);
        }
        cmd.output().unwrap()
    }

    /// `beagle <args>`, which must succeed; its stdout.
    pub fn ok(&self, args: &[&str]) -> String {
        let out = self.beagle(args);
        assert!(
            out.status.success(),
            "beagle {args:?}: {}\n{}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    /// `beagle scout <args>` as the lead of [`P`] (its Claude session).
    pub fn scout_as_lead(&self, args: &[&str]) -> String {
        let session = self.lead(P).session_id;
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_beagle"));
        cmd.env_clear().arg("scout").args(args);
        for (k, v) in env(self.tmp.path()) {
            cmd.env(k, v);
        }
        let out = cmd.env("CLAUDE_CODE_SESSION_ID", session).output().unwrap();
        assert!(out.status.success(), "beagle scout {args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    /// A scout store file of [`P`].
    pub fn scout_file(&self, rel: &str) -> String {
        std::fs::read_to_string(self.path("scout").join(P).join(rel)).unwrap()
    }

    /// `status = "…"` from a store file's front matter (`project.md`,
    /// `tasks/01-first-task.md`).
    pub fn status_of(&self, rel: &str) -> String {
        let text = self.scout_file(rel);
        let line = text
            .lines()
            .find(|l| l.starts_with("status = "))
            .unwrap_or_default();
        line.trim_start_matches("status = ")
            .trim_matches('"')
            .to_owned()
    }

    pub fn lead(&self, project: &str) -> LeadRecord {
        self.state().read_lead(project).unwrap().unwrap()
    }

    pub fn manager(&self) -> LeadRecord {
        self.state().read_manager().unwrap().unwrap()
    }

    /// Labels of the open windows in crew's Rex session, sorted.
    pub fn labels(&self) -> Vec<String> {
        let w = self.world.borrow();
        let mut v: Vec<String> = w.open_windows().iter().map(|w| w.label.clone()).collect();
        v.sort();
        v
    }

    /// Everything typed into panes, in order.
    pub fn typed_text(&self) -> Vec<String> {
        self.world
            .borrow()
            .typed
            .iter()
            .map(|(_, t)| t.clone())
            .collect()
    }

    /// The argv a window was opened with.
    pub fn argv(&self, window: &str) -> Vec<String> {
        self.world.borrow().windows[window].spec.argv.clone()
    }

    /// Audit lines written since the last call, one string each:
    /// `<action> <result> by <actor> [<project>] [<detail>]`.
    pub fn audit_since(&self) -> Vec<String> {
        let lines = audit::read(&self.state());
        let mut seen = self.audit_seen.borrow_mut();
        let new: Vec<String> = lines[*seen..].iter().map(show).collect();
        *seen = lines.len();
        new
    }
}

fn show(l: &Line) -> String {
    let mut s = format!("{} {} by {}", l.action, l.result, l.actor.label());
    if !l.project.is_empty() {
        let _ = write!(s, " [{}]", l.project);
    }
    if !l.detail.is_null() {
        let _ = write!(s, " {}", l.detail);
    }
    s
}

/// The environment of every `beagle` the scenario runs: nothing of the
/// developer's (no real store, state, Rex or claude on PATH).
fn env(root: &Path) -> Vec<(&'static str, String)> {
    let p = |d: &str| root.join(d).display().to_string();
    vec![
        ("PATH", "/usr/bin:/bin".to_owned()),
        ("HOME", p("home")),
        ("XDG_STATE_HOME", p("xdg-state")),
        ("XDG_CONFIG_HOME", p("xdg-config")),
        ("BEAGLE_SCOUT_ROOT", p("scout")),
        ("BEAGLE_CREW_STATE", p("state")),
        ("BEAGLE_CREW_CONFIG", p("crew.toml")),
        ("BEAGLE_CREW_REX_SESSION", REX.to_owned()),
        ("SCOUT_NOTIFY", "0".to_owned()),
    ]
}

fn toml(root: &Path) -> String {
    let p = |d: &str| root.join(d).display().to_string();
    format!(
        r#"
[runners.claude]
path = "{claude}"
min_version = "2.1.300"

[roles.manager]
model = "sonnet"
effort = "medium"

[roles.lead]
model = "opus"
effort = "high"
deny = ["Bash(terraform apply:*)"]

[roles.worker]
model = "haiku"

[[brains]]
name = "personal"
path = "{brain}"
remote = "git@example.com:me/brains.git"
subdir = "personal"

[projects.{P}]
dir = "{p_dir}"
brains = ["personal"]

[projects.{OTHER}]
dir = "{o_dir}"
"#,
        claude = p("claude"),
        brain = p("brain"),
        p_dir = p(P),
        o_dir = p(OTHER),
    )
}

/// The audit lines since the last check, with prompt hashes masked.
pub fn audit(h: &Harness) -> Vec<String> {
    h.audit_since()
        .into_iter()
        .map(|l| match l.find("\"role_prompt_sha256\":\"") {
            Some(i) => {
                let start = i + "\"role_prompt_sha256\":\"".len();
                format!("{}<sha>{}", &l[..start], &l[start + 64..])
            }
            None => l,
        })
        .collect()
}
