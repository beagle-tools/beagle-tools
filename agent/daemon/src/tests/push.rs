use agent_core::types::{CodexSandbox, ConcurrencyPolicy, Isolation, Runner, ScheduleTz, Trigger};
use chrono::TimeZone as _;

use super::*;

fn spec() -> AgentSpec {
    AgentSpec {
        project: "ops".to_owned(),
        name: "triage".to_owned(),
        source: std::path::PathBuf::new(),
        purpose: None,
        runner: Runner::Script,
        model: None,
        schedule: None,
        timezone: ScheduleTz::Utc,
        workdir: "/tmp".into(),
        prompt: None,
        command: Some("triage".to_owned()),
        allowed_tools: None,
        disallowed_tools: None,
        append_system_prompt: None,
        add_dirs: Vec::new(),
        params: Vec::new(),
        requires_mcp: Vec::new(),
        mcp_config: None,
        env: std::collections::BTreeMap::default(),
        env_file: None,
        database: false,
        max_concurrent: None,
        noop_retention_minutes: None,
        notify: None,
        notify_icon: None,
        notify_icon_failure: None,
        timeout_minutes: 30,
        concurrency: ConcurrencyPolicy::Forbid,
        isolation: Isolation::None,
        sandbox: CodexSandbox::Off,
        enabled: true,
        entrypoint: None,
        triggers: Vec::new(),
        allow_github_writes: false,
        plan: None,
        feature: None,
    }
}

fn run() -> Run {
    let at = Utc
        .with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
        .single()
        .unwrap_or_default();
    Run {
        id: "triage-20260101000000-0a1b2c3d".to_owned(),
        project: "ops".to_owned(),
        agent: "triage".to_owned(),
        state: RunState::Running,
        trigger: Trigger::Cron,
        parent_run_id: None,
        params: None,
        tmux_session: None,
        log_path: None,
        workdir: None,
        model: None,
        created_at: at,
        started_at: Some(at),
        finished_at: None,
        exit_code: None,
        cost_usd: None,
        num_turns: None,
        usage_json: None,
    }
}

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 1, 0, 1, 0)
        .single()
        .unwrap_or_default()
}

#[test]
fn a_failed_run_gets_a_record_whatever_the_daemon_wide_policy() {
    let got = event(
        Some(&spec()),
        &run(),
        RunState::Failed,
        Some(1),
        None,
        now(),
    );
    assert_eq!(got.map(|r| r.kind), Some("run_failed".to_owned()));
    // Failed before its spec loaded (never spawned): still one.
    assert!(event(None, &run(), RunState::Failed, None, None, now()).is_some());
    assert!(event(
        Some(&spec()),
        &run(),
        RunState::Succeeded,
        Some(0),
        None,
        now()
    )
    .is_none());
}

#[test]
fn an_agent_with_notify_off_stays_silent_on_the_phone() {
    let mut off = spec();
    off.notify = Some(NotifyPolicy::Off);
    assert!(event(Some(&off), &run(), RunState::Failed, Some(1), None, now()).is_none());
    let mut all = spec();
    all.notify = Some(NotifyPolicy::All);
    assert!(event(Some(&all), &run(), RunState::Failed, Some(1), None, now()).is_some());
}

#[test]
fn a_noop_pollers_silent_timeout_is_skipped_unless_it_said_something() {
    let mut poller = spec();
    poller.noop_retention_minutes = Some(1);
    assert!(event(Some(&poller), &run(), RunState::TimedOut, None, None, now()).is_none());
    assert!(event(
        Some(&poller),
        &run(),
        RunState::Failed,
        Some(1),
        None,
        now()
    )
    .is_some());
    let said = event(
        Some(&poller),
        &run(),
        RunState::TimedOut,
        None,
        Some("auth failed"),
        now(),
    );
    assert_eq!(said.map(|r| r.body), Some("auth failed".to_owned()));
}
