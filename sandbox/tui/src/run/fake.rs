//! The loop tests' harness: a fake podman whose `claude -p` rounds are
//! scripted, a fake clock and a fake credential.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::cell::Cell;
use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use time::OffsetDateTime;

use super::creds::Credential;
use super::folder::{self, Layout, Status};
use super::hooks::{Clock, OnStop, Stopping};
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

struct FakeCred {
    fail: bool,
}

impl Credential for FakeCred {
    fn name(&self) -> &'static str {
        "fake"
    }
    fn refresh(&mut self, _: OffsetDateTime, _: Duration) -> Result<bool, String> {
        if self.fail {
            Err("the session expired".to_owned())
        } else {
            Ok(false)
        }
    }
    fn env(&self) -> Vec<(String, String)> {
        vec![("FAKE_TOKEN".to_owned(), SECRET.to_owned())]
    }
}

#[derive(Default)]
struct SeenStop(Option<StopReason>);

impl OnStop for SeenStop {
    fn on_stop(&mut self, stopping: Stopping<'_>) {
        self.0 = Some(stopping.reason);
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
    };
    setup(&mut fake);
    let signal = AtomicBool::new(false);
    let mut seen = SeenStop::default();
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
        creds: vec![Box::new(FakeCred { fail: fail_cred })],
        clock: &fake_clock,
        signal: &signal,
        on_stop: &mut seen,
        log: folder::Log::new(&layout, false),
        manage_machine: false,
        check_timeout: Duration::from_secs(60),
        retry_wait: Duration::ZERO,
    };
    let outcome = runner.run();
    Run {
        outcome,
        fake,
        layout,
        seen: seen.0,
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
