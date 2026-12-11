// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use super::*;

/// A run folder under `home`: `run.toml`, a plan with a two-PR stack,
/// `state.json` from `state`, and a `runner.log` ending in `last`.
fn seed(home: &Path, id: &str, state: &str, last: &str) -> PathBuf {
    let root = home.join(".local/state/beagle/sandbox").join(id);
    fs::create_dir_all(root.join("logs")).unwrap();
    fs::create_dir_all(root.join("out")).unwrap();
    fs::write(
        root.join("run.toml"),
        format!("id = \"{id}\"\nplan = \"plan.md\"\nrepo = \"acme/widgets\"\nattempt = 1\nimage = \"img\"\n"),
    )
    .unwrap();
    fs::write(
        root.join("plan.md"),
        "+++\ntitle = \"Fix the retry loop\"\n+++\n\n## PRs\n- 01-retry-policy: the policy\n- 02-client-retries: the client\n",
    )
    .unwrap();
    fs::write(root.join("state.json"), state).unwrap();
    fs::write(
        root.join("logs/runner.log"),
        format!("2026-12-10T11:59:00Z {last}\n"),
    )
    .unwrap();
    root
}

const STOPPED: &str = r#"{"id":"fix-retry-3f9a","status":"stopped","round":4,"max_rounds":10,
 "turns":28,"cost_usd":2.1,"max_usd":5.0,"started":"2026-12-10T11:00:00Z",
 "updated":"2026-12-10T11:59:00Z","stop_reason":"blocked_auth","exit_code":10,
 "detail":"401 with secret=abcdef0123456789","pid":0,"attempt":2,
 "stack":[{"name":"01-retry-policy","branch":"sandbox/fix-retry-3f9a/01-retry-policy",
   "number":101,"url":"https://github.com/acme/widgets/pull/101"}]}"#;

fn get(home: &Path, path: &str) -> ApiResult {
    let req = Request::get(path, None);
    let rest: Vec<&str> = req
        .path
        .split('/')
        .filter(|s| !s.is_empty())
        .skip(2)
        .collect();
    route(home, &rest, &req)
}

#[test]
fn the_list_has_status_round_spend_and_last_event() {
    let home = tempfile::tempdir().unwrap();
    seed(
        home.path(),
        "fix-retry-3f9a",
        STOPPED,
        "stopped: blocked_auth, exit 10",
    );
    let body = get(home.path(), "/v1/sandbox").unwrap();
    let run = &body["runs"][0];
    assert_eq!(run["id"], "fix-retry-3f9a");
    assert_eq!(run["title"], "Fix the retry loop");
    assert_eq!(run["status"], "blocked");
    assert_eq!(run["live"], false);
    assert_eq!(run["attempt"], 2);
    assert_eq!(run["round"], 4);
    assert_eq!(run["max_rounds"], 10);
    assert_eq!(run["cost_usd"], 2.1);
    assert_eq!(run["max_usd"], 5.0);
    assert_eq!(run["started"], "2026-12-10T11:00:00Z");
    assert_eq!(run["last_event"], "stopped: blocked_auth, exit 10");
    assert_eq!(run["stop_reason"], "blocked_auth");
    assert_eq!(run["link"], "beagle://sandbox/fix-retry-3f9a");
    assert!(!run["detail"].as_str().unwrap().contains("abcdef0123456789"));
}

#[test]
fn no_run_folders_is_an_empty_list() {
    let home = tempfile::tempdir().unwrap();
    let body = get(home.path(), "/v1/sandbox").unwrap();
    assert_eq!(body["runs"], serde_json::json!([]));
}

#[test]
fn the_detail_has_checkpoint_prs_scout_and_traffic() {
    let home = tempfile::tempdir().unwrap();
    let root = seed(home.path(), "fix-retry-3f9a", STOPPED, "stopped");
    fs::write(
        root.join("checkpoint.md"),
        "+++\nprs = [101]\n+++\n\n## Blocked by\n- a 401\n",
    )
    .unwrap();
    fs::write(
        root.join("logs/proxy-access.log"),
        "{\"time\":\"2026-12-10T11:01:00Z\",\"method\":\"CONNECT\",\"host\":\"api.github.com\",\"port\":\"443\",\"status\":\"200\",\"result\":\"TCP_TUNNEL\",\"req_bytes\":812,\"reply_bytes\":5321}\n\
         {\"time\":\"2026-12-10T11:02:00Z\",\"method\":\"CONNECT\",\"host\":\"example.com\",\"port\":\"443\",\"status\":\"403\",\"result\":\"TCP_DENIED\",\"req_bytes\":0,\"reply_bytes\":3870}\n",
    )
    .unwrap();
    let body = get(home.path(), "/v1/sandbox/fix-retry-3f9a").unwrap();
    assert_eq!(body["status"], "blocked");
    assert!(body["checkpoint"]
        .as_str()
        .unwrap()
        .contains("## Blocked by"));
    assert_eq!(body["prs_planned"], false);
    assert_eq!(
        body["prs"],
        serde_json::json!([{
            "name": "01-retry-policy",
            "title": "the policy",
            "number": 101,
            "url": "https://github.com/acme/widgets/pull/101",
        }])
    );
    assert_eq!(body["scout_project"], "sandbox-fix-retry-3f9a");
    assert!(body["scout_task"].is_null(), "a run with its own project");
    assert_eq!(body["traffic"].as_array().unwrap().len(), 2);
    assert_eq!(body["traffic"][0]["host"], "api.github.com");
    assert_eq!(body["traffic"][0]["allowed"], true);
    assert_eq!(body["traffic"][1]["allowed"], false);
    assert_eq!(body["traffic"][1]["received"], 3870);
}

#[test]
fn the_detail_never_carries_env_or_tokens() {
    let home = tempfile::tempdir().unwrap();
    let root = seed(home.path(), "fix-retry-3f9a", STOPPED, "stopped");
    fs::write(
        root.join("env"),
        "CLAUDE_CODE_OAUTH_TOKEN=sk-secret-value\n",
    )
    .unwrap();
    let body = get(home.path(), "/v1/sandbox/fix-retry-3f9a").unwrap();
    let text = body.to_string();
    assert!(!text.contains("sk-secret-value"));
    assert!(!text.contains("abcdef0123456789"));
    assert!(body.get("env").is_none());
}

#[test]
fn bad_ids_are_400_and_unknown_runs_404() {
    let home = tempfile::tempdir().unwrap();
    let bad = get(home.path(), "/v1/sandbox/..hidden").unwrap_err();
    assert_eq!((bad.status, bad.code), (400, "bad_request"));
    let upper = get(home.path(), "/v1/sandbox/Nope").unwrap_err();
    assert_eq!(upper.status, 400);
    let missing = get(home.path(), "/v1/sandbox/nope-0000").unwrap_err();
    assert_eq!((missing.status, missing.code), (404, "not_found"));
    let deeper = get(home.path(), "/v1/sandbox/nope-0000/stop").unwrap_err();
    assert_eq!(deeper.status, 404);
}

#[test]
fn the_detail_names_the_leads_task_a_run_reports_into() {
    let home = tempfile::tempdir().unwrap();
    let state = STOPPED.replacen(
        '{',
        r#"{"scout_project":"alpha","scout_task":"03-add-api","#,
        1,
    );
    seed(home.path(), "fix-retry-3f9a", &state, "stopped");
    let body = get(home.path(), "/v1/sandbox/fix-retry-3f9a").unwrap();
    assert_eq!(body["scout_project"], "alpha");
    assert_eq!(body["scout_task"], "03-add-api");
}
