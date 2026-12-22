//! The enums' string forms and the `AgentSpec` helpers.

// Tests fail loudly on setup errors; unwrap is the clearest way to do that.
#![allow(clippy::unwrap_used)]

use super::*;
use crate::CoreError;

#[test]
fn every_runner_round_trips_and_displays_lowercase() {
    for (runner, name) in [
        (Runner::Claude, "claude"),
        (Runner::Codex, "codex"),
        (Runner::Script, "script"),
        (Runner::Sandbox, "sandbox"),
    ] {
        assert_eq!(runner.as_str(), name);
        assert_eq!(runner.to_string(), name);
        assert_eq!(name.parse::<Runner>().unwrap(), runner);
    }
}

#[test]
fn every_run_state_and_trigger_displays_as_stored() {
    for state in [
        RunState::Pending,
        RunState::Running,
        RunState::Succeeded,
        RunState::Failed,
        RunState::TimedOut,
        RunState::Killed,
    ] {
        assert_eq!(state.to_string(), state.as_str());
    }
    assert_eq!(RunState::TimedOut.to_string(), "timedout");
    assert_eq!(Trigger::Cron.to_string(), "cron");
    assert_eq!("cron".parse::<Trigger>().unwrap(), Trigger::Cron);
}

#[test]
fn notify_policies_parse() {
    assert_eq!("all".parse::<NotifyPolicy>().unwrap(), NotifyPolicy::All);
    assert_eq!(
        "failures".parse::<NotifyPolicy>().unwrap(),
        NotifyPolicy::Failures
    );
    assert_eq!("off".parse::<NotifyPolicy>().unwrap(), NotifyPolicy::Off);
}

#[test]
fn unknown_strings_name_the_enum_and_the_value() {
    let err = |r: Result<(), CoreError>| r.unwrap_err().to_string();
    assert_eq!(
        err("gpt".parse::<Runner>().map(drop)),
        r#"unknown runner value: "gpt""#
    );
    assert_eq!(
        err("done".parse::<RunState>().map(drop)),
        r#"unknown run state value: "done""#
    );
    assert_eq!(
        err("hook".parse::<Trigger>().map(drop)),
        r#"unknown trigger value: "hook""#
    );
    assert_eq!(
        err("some".parse::<NotifyPolicy>().map(drop)),
        r#"unknown notify policy value: "some""#
    );
}

#[test]
fn codex_sandbox_flags() {
    assert_eq!(CodexSandbox::Off.flag(), None);
    assert_eq!(CodexSandbox::ReadOnly.flag(), Some("read-only"));
    assert_eq!(CodexSandbox::WorkspaceWrite.flag(), Some("workspace-write"));
}

/// A spec stored before most fields existed: every default applies.
fn minimal(runner: &str, feature: Option<&str>) -> AgentSpec {
    let feature = feature.map_or(String::new(), |f| format!(r#","feature":"{f}""#));
    serde_json::from_str(&format!(
        r#"{{"project":"p","name":"n","runner":"{runner}","workdir":"/w"{feature}}}"#
    ))
    .unwrap()
}

#[test]
fn a_minimal_stored_spec_gets_the_defaults() {
    let spec = minimal("claude", None);
    assert_eq!(spec.timeout_minutes, 30);
    assert!(spec.enabled);
    assert_eq!(spec.qualified_name(), "p/n");
}

#[test]
fn a_job_belongs_to_its_feature_and_sandbox_jobs_to_the_sandbox() {
    assert!(minimal("claude", Some("recap")).belongs_to("recap"));
    assert!(!minimal("claude", Some("recap")).belongs_to("tandem"));
    assert!(minimal("sandbox", None).belongs_to("sandbox"));
    assert!(!minimal("claude", None).belongs_to("sandbox"));
}

#[test]
fn the_switched_off_tool_that_stops_a_job_is_named() {
    let off = |tool: &str| tool != "recap" && tool != "sandbox";
    assert_eq!(
        minimal("claude", Some("recap")).switched_off_by(off),
        Some("recap")
    );
    assert_eq!(
        minimal("sandbox", None).switched_off_by(off),
        Some("sandbox")
    );
    assert_eq!(minimal("claude", Some("tandem")).switched_off_by(off), None);
    assert_eq!(minimal("sandbox", None).switched_off_by(|_| true), None);
}
