//! Tests for the local process runner: real `/bin/sh` fixture commands
//! (never a real agent CLI), each in its own temp run dir.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use std::collections::BTreeMap;
use tandem_core::agent::AuthMode;

fn spec_with_command(command: &str) -> AgentSpec {
    AgentSpec {
        name: "echo-agent".into(),
        runner: RunnerKind::Custom {
            command: command.to_owned(),
        },
        auth: AuthMode::CliSession,
        model: None,
        allowed_tools: vec![],
        append_system_prompt: None,
        prompt: String::new(),
        env: BTreeMap::new(),
        network_allowlist: vec![],
        timeout_minutes: 1,
        summary: true,
    }
}

async fn collect(handle: &mut RunHandle) -> Vec<RunEvent> {
    let mut events = Vec::new();
    while let Some(e) = handle.events.recv().await {
        events.push(e);
    }
    events
}

#[tokio::test]
async fn custom_agent_emits_comment_from_stdout() {
    let dir = std::env::temp_dir().join(format!("tandem-test-{}", uuid::Uuid::new_v4()));
    let cmd = r#"printf '%s\n' '{"type":"tandem_comment","path":"a.rs","line":1,"body":"hi"}'"#;
    let req = RunRequest {
        spec: spec_with_command(cmd),
        prompt: "ignored".into(),
        run_id: "run-test".into(),
        run_dir: dir.clone(),
        workdir: None,
    };
    let mut handle = LocalProcessRunner.start(req).unwrap();
    let events = collect(&mut handle).await;

    assert!(events.iter().any(|e| e.kind == RunEventKind::Comment));
    let last = events.last().expect("events");
    assert_eq!(last.kind, RunEventKind::Lifecycle);
    assert!(last.payload.contains("succeeded"));
    assert!(dir.join("events.jsonl").exists());
    std::fs::remove_dir_all(dir).ok();
}

/// A runner that ignores stdin and exits immediately leaves us
/// writing into a closed pipe. With a prompt past the ~64KB pipe
/// buffer the EPIPE is guaranteed rather than a race, and the run
/// must still be reported on its exit status.
#[tokio::test]
async fn prompt_write_to_a_closed_stdin_is_not_a_failure() {
    let dir = std::env::temp_dir().join(format!("tandem-test-{}", uuid::Uuid::new_v4()));
    let req = RunRequest {
        spec: spec_with_command("exit 0"),
        prompt: "x".repeat(512 * 1024),
        run_id: "run-epipe".into(),
        run_dir: dir.clone(),
        workdir: None,
    };
    let mut handle = LocalProcessRunner.start(req).unwrap();
    let events = collect(&mut handle).await;

    let last = events.last().expect("events");
    assert_eq!(last.kind, RunEventKind::Lifecycle);
    assert!(last.payload.contains("succeeded"), "got {}", last.payload);
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn failing_agent_reports_failure() {
    let dir = std::env::temp_dir().join(format!("tandem-test-{}", uuid::Uuid::new_v4()));
    let req = RunRequest {
        spec: spec_with_command("exit 3"),
        prompt: String::new(),
        run_id: "run-fail".into(),
        run_dir: dir.clone(),
        workdir: None,
    };
    let mut handle = LocalProcessRunner.start(req).unwrap();
    let events = collect(&mut handle).await;
    let last = events.last().expect("events");
    assert!(last.payload.contains("failed"));
    std::fs::remove_dir_all(dir).ok();
}

fn temp_run_dir() -> PathBuf {
    std::env::temp_dir().join(format!("tandem-test-{}", uuid::Uuid::new_v4()))
}

fn request(spec: AgentSpec, prompt: &str, run_dir: &std::path::Path) -> RunRequest {
    RunRequest {
        spec,
        prompt: prompt.into(),
        run_id: "run-x".into(),
        run_dir: run_dir.to_path_buf(),
        workdir: None,
    }
}

/// A spec for a built-in runner whose PATH holds only `bin` — so the
/// program it names resolves to a fixture script there, or to nothing.
fn builtin_spec(runner: RunnerKind, bin: &std::path::Path) -> AgentSpec {
    let mut spec = spec_with_command("");
    spec.runner = runner;
    spec.model = Some("m1".into());
    spec.env
        .insert("PATH".into(), bin.to_string_lossy().into_owned());
    spec
}

/// Write an executable `/bin/sh` script named `name` into `bin`.
fn fake_program(bin: &std::path::Path, name: &str, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(bin).unwrap();
    let path = bin.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn final_status(events: &[RunEvent]) -> serde_json::Value {
    let last = events.last().expect("events");
    assert_eq!(last.kind, RunEventKind::Lifecycle);
    serde_json::from_str(&last.payload).unwrap()
}

fn payloads(events: &[RunEvent], kind: RunEventKind) -> Vec<&str> {
    events
        .iter()
        .filter(|e| e.kind == kind)
        .map(|e| e.payload.as_str())
        .collect()
}

#[tokio::test]
async fn cancel_kills_the_run_and_reports_cancelled() {
    let dir = temp_run_dir();
    let handle = LocalProcessRunner
        .start(request(spec_with_command("exec sleep 30"), "", &dir))
        .unwrap();
    let (mut events, mut cancel) = handle.split();
    let mut seen = Vec::new();
    while let Some(e) = events.recv().await {
        let started = e.payload.contains("process started");
        seen.push(e);
        if started {
            cancel.cancel();
            cancel.cancel(); // a second cancel is a no-op
        }
    }
    assert_eq!(final_status(&seen)["status"], "cancelled");
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn a_run_past_its_timeout_is_killed_and_timed_out() {
    let dir = temp_run_dir();
    let mut spec = spec_with_command("exec sleep 30");
    spec.timeout_minutes = 0;
    let mut handle = LocalProcessRunner.start(request(spec, "", &dir)).unwrap();
    let events = collect(&mut handle).await;
    assert_eq!(final_status(&events)["status"], "timed_out");
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn drop_box_comments_are_collected_once_even_when_also_printed() {
    let dir = temp_run_dir();
    let comment = r#"{"type":"tandem_comment","path":"a.rs","line":2,"body":"dup"}"#;
    let other = r#"{"type":"tandem_comment","path":"b.rs","line":5,"body":"file only"}"#;
    let cmd = format!(
        "printf '%s\\n' '{comment}' '{other}' >> \"$TANDEM_COMMENTS_FILE\"; printf '%s\\n' '{comment}'"
    );
    let mut handle = LocalProcessRunner
        .start(request(spec_with_command(&cmd), "", &dir))
        .unwrap();
    assert_eq!(handle.comments_path, dir.join("comments.jsonl"));
    let events = collect(&mut handle).await;
    let comments = payloads(&events, RunEventKind::Comment);
    assert_eq!(comments.len(), 2, "{comments:?}");
    assert!(comments[0].contains("\"dup\""));
    assert!(comments[1].contains("\"file only\""));
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn runner_envelopes_are_forwarded_with_their_embedded_comments() {
    let dir = temp_run_dir();
    let envelope = serde_json::json!({
        "type": "result",
        "result": r#"{"type":"tandem_comment","path":"c.rs","line":9,"body":"inside"}"#
    })
    .to_string();
    let cmd = format!("printf '%s\\n' '{envelope}'; echo plain >&2");
    let mut handle = LocalProcessRunner
        .start(request(spec_with_command(&cmd), "", &dir))
        .unwrap();
    let events = collect(&mut handle).await;
    assert_eq!(
        payloads(&events, RunEventKind::Runner),
        vec![envelope.as_str()]
    );
    let comments = payloads(&events, RunEventKind::Comment);
    assert_eq!(comments.len(), 1);
    assert!(comments[0].contains("\"inside\""));
    assert_eq!(payloads(&events, RunEventKind::Raw), vec!["plain"]);
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn codex_gets_the_run_dir_before_its_stdin_marker_and_the_prompt_on_stdin() {
    let dir = temp_run_dir();
    let bin = dir.join("bin");
    fake_program(
        &bin,
        "codex",
        r#"echo "args: $*"; IFS= read -r p; echo "stdin: $p""#,
    );
    let spec = builtin_spec(RunnerKind::CodexHeadless, &bin);
    let mut handle = LocalProcessRunner
        .start(request(spec, "review this", &dir))
        .unwrap();
    let events = collect(&mut handle).await;
    let raw = payloads(&events, RunEventKind::Raw);
    let args = raw.iter().find(|l| l.starts_with("args: ")).unwrap();
    assert!(
        args.ends_with(&format!("-m m1 --add-dir {} -", dir.display())),
        "{args}"
    );
    assert!(raw.contains(&"stdin: review this"), "{raw:?}");
    assert_eq!(final_status(&events)["status"], "succeeded");
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn grok_gets_the_prompt_as_its_last_argument() {
    let dir = temp_run_dir();
    let bin = dir.join("bin");
    fake_program(
        &bin,
        "grok",
        r#"for a in "$@"; do last="$a"; done; echo "last: $last""#,
    );
    let spec = builtin_spec(RunnerKind::GrokHeadless, &bin);
    let mut handle = LocalProcessRunner
        .start(request(spec, "review this", &dir))
        .unwrap();
    let events = collect(&mut handle).await;
    assert!(payloads(&events, RunEventKind::Raw).contains(&"last: review this"));
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn a_missing_runner_cli_fails_the_run_with_an_install_hint() {
    let dir = temp_run_dir();
    let bin = dir.join("empty-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let spec = builtin_spec(RunnerKind::ClaudeHeadless, &bin);
    let mut handle = LocalProcessRunner.start(request(spec, "", &dir)).unwrap();
    let status = final_status(&collect(&mut handle).await);
    assert_eq!(status["status"], "failed");
    let detail = status["detail"].as_str().unwrap();
    assert!(
        detail.contains("can't find `claude` — is it installed?"),
        "{detail}"
    );
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn a_runner_that_cannot_be_executed_fails_the_run() {
    let dir = temp_run_dir();
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("claude"), "not executable").unwrap();
    let spec = builtin_spec(RunnerKind::ClaudeHeadless, &bin);
    let mut handle = LocalProcessRunner.start(request(spec, "", &dir)).unwrap();
    let status = final_status(&collect(&mut handle).await);
    assert_eq!(status["status"], "failed");
    let detail = status["detail"].as_str().unwrap();
    assert!(
        detail.starts_with("agent runner error: failed to spawn `claude`: "),
        "{detail}"
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn only_a_broken_pipe_on_stdin_is_tolerated() {
    use std::io::{Error, ErrorKind};
    assert!(tolerate_closed_stdin(Ok(()), "r").is_ok());
    assert!(tolerate_closed_stdin(Err(Error::from(ErrorKind::BrokenPipe)), "r").is_ok());
    let err = tolerate_closed_stdin(Err(Error::other("disk on fire")), "r").unwrap_err();
    assert!(matches!(err, TandemError::Io(ref e) if e.to_string() == "disk on fire"));
}
