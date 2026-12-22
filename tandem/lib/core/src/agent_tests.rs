//! Tests for agent specs: the auth modes that were removed still load.
#![allow(clippy::unwrap_used)]

use super::{AgentSpec, AuthMode};

fn spec_with_auth(auth: &str) -> String {
    format!(
        r#"{{"name":"a","runner":{{"kind":"claude_headless"}},"auth":{auth},
            "model":null,"append_system_prompt":null,"prompt":"p"}}"#
    )
}

#[test]
fn cli_session_round_trips() {
    let spec: AgentSpec =
        serde_json::from_str(&spec_with_auth(r#"{"kind":"cli_session"}"#)).unwrap();
    assert_eq!(spec.auth, AuthMode::CliSession);
    let json = serde_json::to_value(&spec).unwrap();
    assert_eq!(json["auth"], serde_json::json!({ "kind": "cli_session" }));
}

#[test]
fn removed_auth_modes_load_as_cli_login() {
    for old in [
        r#"{"kind":"api_key","env_var":"ANTHROPIC_API_KEY"}"#,
        r#"{"kind":"endpoint","base_url":"https://llm.example.com","env_var":null}"#,
        r#"{"kind":"endpoint","base_url":"https://llm.example.com","env_var":"KEY"}"#,
    ] {
        let spec: AgentSpec = serde_json::from_str(&spec_with_auth(old)).unwrap();
        assert_eq!(spec.auth, AuthMode::CliSession, "{old}");
    }
}

#[test]
fn run_rows_saved_before_purpose_existed_default_to_pr_review() {
    let json = r#"{"run_id":"r1","agent_name":"a","repo_slug":"acme/widgets",
        "pr_number":7,"head_sha":"abc","status":"succeeded",
        "started_at":"2026-01-02T03:04:05Z","finished_at":null,
        "log_path":"/tmp/r1.jsonl","comment_count":0}"#;
    let run: super::AgentRun = serde_json::from_str(json).unwrap();
    assert_eq!(run.purpose, "pr review");
    assert_eq!(run.target_comment_id, None);
    assert_eq!(run.error, None);
}
