//! The loop tests' harness: a fake podman whose `claude -p` rounds are
//! scripted, a fake clock and a fake credential.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use time::OffsetDateTime;

use super::creds::Credential;
use super::folder::{self, Layout, Status};
use super::graceful::Graceful;
use super::hooks::{Clock, OnStop, StopReport, Stopping};
use super::runner::{Outcome, Runner};
use super::{check_plan, initial_state};
use crate::budget::Limits;
use crate::image::{Exec, Runtime};
use crate::net::Names;
use crate::stop::StopReason;

const PLAN: &str = include_str!("../../../examples/plan.md");
pub(super) const OK_STREAM: &str = include_str!("../stream/fixtures/ok.jsonl");
pub(super) const EXPIRED_STREAM: &str = include_str!("../stream/fixtures/auth_expired.jsonl");
const SECRET: &str = "fake-secret-value-123";

/// One scripted round: writes files in the run folder, returns its stream.
pub(super) type Round = Box<dyn FnMut(&Layout) -> String>;

pub(super) struct Fake {
    pub(super) layout: Layout,
    pub(super) rounds: VecDeque<Round>,
    pub(super) calls: Vec<Vec<String>>,
    pub(super) env_names: Vec<Vec<String>>,
    pub(super) prompts: Vec<String>,
    /// Exit of each Done-when command, in order; then 0.
    pub(super) checks: VecDeque<i32>,
    /// Time each round takes on the fake clock.
    pub(super) round_time: Duration,
    pub(super) clock: Rc<Cell<Duration>>,
    /// Lines the runner read before it cut a round.
    pub(super) lines_seen: usize,
    /// `/work` as `git` reports it.
    pub(super) git: FakeGit,
    /// Set the signal while streaming `claude` call number N (from 1).
    pub(super) signal_on_call: Option<usize>,
    pub(super) signal: Arc<AtomicBool>,
}

/// The repo in `/work`, for the fake's `git`.
pub(super) struct FakeGit {
    pub(super) branch: String,
    pub(super) dirty: String,
    pub(super) commits: String,
    /// `git rev-parse HEAD --all`; a round may change it.
    pub(super) refs: Rc<RefCell<String>>,
    pub(super) push_code: i32,
    /// Every `git` fails, as when the container is gone.
    pub(super) broken: bool,
}

impl Default for FakeGit {
    fn default() -> Self {
        Self {
            branch: "main".to_owned(),
            dirty: String::new(),
            commits: String::new(),
            refs: Rc::new(RefCell::new("aaaa\n".to_owned())),
            push_code: 0,
            broken: false,
        }
    }
}

impl FakeGit {
    /// `(exit, stdout)` for `git <args>`.
    fn answer(&mut self, args: &[String]) -> (i32, String) {
        if self.broken && args.first().is_none_or(|a| a != "clone") {
            return (125, String::new());
        }
        let words: Vec<&str> = args.iter().map(String::as_str).collect();
        let words: &[&str] = match words.as_slice() {
            ["-c", _, "-c", _, rest @ ..] => rest,
            all => all,
        };
        match words {
            ["rev-parse", "--abbrev-ref", "HEAD"] => (0, format!("{}\n", self.branch)),
            ["rev-parse", "--short", "HEAD"] => (0, "1234abc\n".to_owned()),
            ["rev-parse", "HEAD", "--all"] => (0, self.refs.borrow().clone()),
            ["status", ..] => (0, self.dirty.clone()),
            ["log", ..] => (0, self.commits.clone()),
            ["commit", ..] => {
                self.dirty.clear();
                self.commits.push_str("5678def WIP\n");
                (0, String::new())
            }
            ["push", ..] => (self.push_code, String::new()),
            ["bundle", ..] => (i32::from(self.commits.is_empty()) * 128, String::new()),
            _ => (0, String::new()),
        }
    }
}

fn strings(args: &[OsString]) -> Vec<String> {
    args.iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

impl Runtime for Fake {
    fn run(&mut self, _: &str, args: &[OsString]) -> io::Result<Option<i32>> {
        self.calls.push(strings(args));
        Ok(Some(0))
    }

    fn stream(
        &mut self,
        _: &str,
        exec: &Exec,
        on_line: &mut dyn FnMut(Option<&str>) -> bool,
    ) -> io::Result<Option<i32>> {
        let args = strings(&exec.args);
        self.env_names
            .push(exec.env.iter().map(|(n, _)| n.clone()).collect());
        self.calls.push(args.clone());
        if args.contains(&"claude".to_owned()) {
            self.prompts.push(exec.stdin.clone());
            if self.signal_on_call == Some(self.prompts.len()) {
                self.signal.store(true, Ordering::Relaxed);
            }
            let mut round = self.rounds.pop_front().expect("an unscripted round");
            let text = round(&self.layout);
            self.clock.set(self.clock.get() + self.round_time);
            for line in text.lines() {
                self.lines_seen += 1;
                if !on_line(Some(line)) {
                    return Ok(None);
                }
            }
            return Ok(Some(0));
        }
        if let Some(at) = args.iter().position(|a| a == "git") {
            let (code, out) = self.git.answer(&args[at + 1..]);
            for line in out.lines() {
                on_line(Some(line));
            }
            return Ok(Some(code));
        }
        if args.contains(&"sh".to_owned()) {
            let code = self.checks.pop_front().unwrap_or(0);
            on_line(Some(if code == 0 { "ok" } else { "test failed" }));
            return Ok(Some(code));
        }
        Ok(Some(0))
    }
}

struct FakeClock(Rc<Cell<Duration>>);

impl Clock for FakeClock {
    fn elapsed(&self) -> Duration {
        self.0.get()
    }
}

pub(super) struct FakeCred {
    pub(super) name: &'static str,
    pub(super) var: &'static str,
    pub(super) fail: bool,
}

impl Credential for FakeCred {
    fn name(&self) -> &'static str {
        self.name
    }
    fn refresh(&mut self, _: OffsetDateTime, _: Duration) -> Result<bool, String> {
        if self.fail {
            Err("the session expired".to_owned())
        } else {
            Ok(false)
        }
    }
    fn env(&self) -> Vec<(String, String)> {
        vec![(self.var.to_owned(), SECRET.to_owned())]
    }
}

/// Records the reason; runs the real graceful stop when given one.
#[derive(Default)]
struct SeenStop {
    reason: Option<StopReason>,
    graceful: Option<Graceful>,
    panic: bool,
}

impl OnStop for SeenStop {
    fn on_stop(&mut self, stopping: Stopping<'_>) -> StopReport {
        self.reason = Some(stopping.reason);
        assert!(!self.panic, "a bug in the stop");
        match &mut self.graceful {
            Some(g) => g.on_stop(stopping),
            None => StopReport::default(),
        }
    }
}

/// How a test run is set up beyond its rounds and limits.
pub(super) struct Opts {
    pub(super) creds: Vec<FakeCred>,
    /// Use the real graceful stop.
    pub(super) graceful: bool,
    /// The stop panics.
    pub(super) panic: bool,
}

impl Opts {
    /// A working fake credential.
    pub(super) fn cred(name: &'static str, var: &'static str, fail: bool) -> FakeCred {
        FakeCred { name, var, fail }
    }

    /// The graceful stop with these credentials.
    pub(super) fn graceful(creds: Vec<FakeCred>) -> Self {
        Self {
            creds,
            graceful: true,
            panic: false,
        }
    }
}

pub(super) fn result_line(cost: f64) -> String {
    format!(
        r#"{{"type":"result","subtype":"success","is_error":false,"num_turns":3,"total_cost_usd":{cost}}}"#
    )
}

pub(super) fn write_out(layout: &Layout, name: &str, text: &str) {
    fs::write(layout.out().join(name), text).unwrap();
}

pub(super) struct Run {
    pub(super) outcome: Outcome,
    pub(super) fake: Fake,
    pub(super) layout: Layout,
    pub(super) seen: Option<StopReason>,
    pub(super) _home: tempfile::TempDir,
}

pub(super) fn run_with(
    rounds: Vec<Round>,
    limits: Limits,
    setup: impl FnOnce(&mut Fake),
    fail_cred: bool,
) -> Run {
    let opts = Opts {
        creds: vec![Opts::cred("fake", "FAKE_TOKEN", fail_cred)],
        graceful: false,
        panic: false,
    };
    run_opts(rounds, limits, setup, opts)
}

pub(super) fn run_opts(
    rounds: Vec<Round>,
    limits: Limits,
    setup: impl FnOnce(&mut Fake),
    opts: Opts,
) -> Run {
    let home = tempfile::tempdir().unwrap();
    let id = "fix-retry-1a2b";
    let layout = Layout::new(home.path(), id);
    let checked = check_plan(&{
        let p = home.path().join("plan.md");
        fs::write(&p, PLAN).unwrap();
        p
    })
    .unwrap();
    let toml = folder::RunToml {
        id: id.to_owned(),
        plan: "plan.md".to_owned(),
        repo: checked.repo.full(),
        max_rounds: None,
        attempt: 1,
        image: "beagle-sandbox:test".to_owned(),
    };
    folder::create(&layout, PLAN, &toml).unwrap();
    let clock = Rc::new(Cell::new(Duration::ZERO));
    let mut fake = Fake {
        layout: layout.clone(),
        rounds: rounds.into(),
        calls: Vec::new(),
        env_names: Vec::new(),
        prompts: Vec::new(),
        checks: VecDeque::new(),
        round_time: Duration::from_mins(1),
        clock: Rc::clone(&clock),
        lines_seen: 0,
        git: FakeGit::default(),
        signal_on_call: None,
        signal: Arc::new(AtomicBool::new(false)),
    };
    setup(&mut fake);
    let signal = Arc::clone(&fake.signal);
    let mut seen = SeenStop {
        reason: None,
        graceful: opts.graceful.then(Graceful::default),
        panic: opts.panic,
    };
    let fake_clock = FakeClock(clock);
    let max_rounds = limits.iterations;
    let runner = Runner {
        rt: &mut fake,
        layout: layout.clone(),
        names: Names::new(id),
        plan: checked.text,
        repo: checked.repo,
        image: "beagle-sandbox:test".to_owned(),
        state: initial_state(id, max_rounds, &limits),
        limits,
        max_rounds,
        creds: opts
            .creds
            .into_iter()
            .map(|c| Box::new(c) as Box<dyn Credential>)
            .collect(),
        clock: &fake_clock,
        signal: &signal,
        on_stop: &mut seen,
        log: folder::Log::new(&layout, false),
        manage_machine: false,
        check_timeout: Duration::from_secs(60),
        retry_wait: Duration::ZERO,
        auth: None,
        hard: false,
    };
    let outcome = runner.run();
    Run {
        outcome,
        fake,
        layout,
        seen: seen.reason,
        _home: home,
    }
}

pub(super) fn run(rounds: Vec<Round>, limits: Limits) -> Run {
    run_with(rounds, limits, |_| {}, false)
}

/// Asserts the run stopped with `reason`, recorded it and tore down.
pub(super) fn assert_stopped(r: &Run, reason: StopReason) {
    assert_eq!(r.outcome, Outcome::Stopped(reason));
    assert_eq!(r.seen, Some(reason), "the OnStop hook ran");
    let state = folder::read_state(&r.layout).unwrap();
    assert_eq!(state.status, Status::Stopped);
    assert_eq!(state.stop_reason.as_deref(), Some(reason.as_str()));
    assert_eq!(state.exit_code, Some(reason.exit_code()));
    let firsts: Vec<String> = r.fake.calls.iter().map(|c| c[..2].join(" ")).collect();
    for step in ["pod rm", "rm --force", "volume rm"] {
        assert!(
            firsts.contains(&step.to_owned()),
            "teardown runs `{step}`: {firsts:?}"
        );
    }
    for call in &r.fake.calls {
        assert!(
            !call.join(" ").contains(SECRET),
            "a secret on a command line: {call:?}"
        );
    }
}
