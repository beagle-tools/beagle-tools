// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use agent_core::types::{CodexSandbox, ConcurrencyPolicy, Isolation, Runner, ScheduleTz, Trigger};

use super::*;

fn spec(name: &str, triggers: &[&str], schedule: Option<&str>) -> AgentSpec {
    AgentSpec {
        project: "acme".to_owned(),
        name: name.to_owned(),
        source: PathBuf::new(),
        purpose: None,
        runner: Runner::Claude,
        model: Some("sonnet".to_owned()),
        schedule: schedule.map(str::to_owned),
        timezone: ScheduleTz::Utc,
        workdir: "/work".into(),
        prompt: Some("/work/prompt.md".into()),
        command: None,
        allowed_tools: None,
        disallowed_tools: None,
        append_system_prompt: None,
        add_dirs: Vec::new(),
        params: Vec::new(),
        requires_mcp: Vec::new(),
        mcp_config: None,
        // Must never reach the API.
        env: [("API_TOKEN".to_owned(), "hunter2-secret".to_owned())].into(),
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
        triggers: triggers.iter().map(|t| (*t).to_owned()).collect(),
        allow_github_writes: false,
        plan: None,
        feature: None,
    }
}

/// The ids of the fixture's runs: one chain `ticket → context → implement`
/// (the last failed) and a later `ticket` run still going.
pub(super) struct Ids {
    pub(super) root: String,
    pub(super) context: String,
    pub(super) implement: String,
    pub(super) live: String,
}

/// A state dir as agentd leaves it: the jobs `ticket → context →
/// {implement, investigate}`, one finished chain, one live run, a
/// heartbeat from a live process, and the write-ups on disk.
pub(super) fn fixture() -> (tempfile::TempDir, Ids) {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path();
    let mut store = Store::open(&state.join("state.db")).unwrap();
    store
        .reconcile_agents(&[
            spec("ticket", &["context"], None),
            spec("context", &["implement", "investigate"], None),
            spec("implement", &[], None),
            spec("investigate", &[], None),
            spec("nightly", &[], Some("0 7 * * *")),
        ])
        .unwrap();
    let run = |agent: &str, parent: Option<&str>, params: Option<&str>| {
        let id = store
            .create_pending_run("acme", agent, Trigger::Manual, parent, params, None)
            .unwrap()
            .id;
        // Distinct created_at instants keep "newest first" unambiguous.
        std::thread::sleep(std::time::Duration::from_millis(10));
        id
    };
    let root = run("ticket", None, Some(r#"{"ticket":"ABC-123"}"#));
    let context = run("context", Some(&root), None);
    let implement = run("implement", Some(&context), None);
    let live = run("ticket", None, None);
    let log = state.join("logs").join(format!("{implement}.jsonl"));
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::fs::write(&log, "{}\n").unwrap();
    for (id, end) in [
        (&root, Some(RunState::Succeeded)),
        (&context, Some(RunState::Succeeded)),
        (&implement, Some(RunState::Failed)),
        (&live, None),
    ] {
        store
            .mark_running(id, "tmux", &log, Path::new("/work"))
            .unwrap();
        if let Some(end) = end {
            store
                .finish_run(id, end, Some(i32::from(end == RunState::Failed)))
                .unwrap();
        }
    }
    for n in 0..30 {
        store
            .insert_event(&implement, "raw", Some(&format!("build: step {n}")))
            .unwrap();
    }
    let data = state.join("data").join(&implement);
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("summary.md"), "# Implement\n\nTests failed.\n").unwrap();
    std::fs::write(data.join("notify.txt"), "  build   failed \n").unwrap();
    std::fs::create_dir_all(state.join("summaries")).unwrap();
    std::fs::write(
        state.join("summaries").join(format!("{root}.md")),
        "# Chain\n",
    )
    .unwrap();
    std::fs::write(
        state.join("agentd.heartbeat"),
        format!("{} 5 {}\n", std::process::id(), Utc::now().timestamp()),
    )
    .unwrap();
    drop(store);
    (
        dir,
        Ids {
            root,
            context,
            implement,
            live,
        },
    )
}

pub(super) fn get(state: &Path, path: &str) -> ApiResult {
    let req = Request::get(path, None);
    let rest: Vec<&str> = req
        .path
        .split('/')
        .filter(|s| !s.is_empty())
        .skip(2)
        .collect();
    let dirs = Dirs {
        state,
        investigations: None,
    };
    route(&dirs, &rest, &req)
}

#[test]
fn no_state_dir_is_empty_with_the_daemon_stopped_and_nothing_is_created() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("agentd");
    let body = get(&state, "/v1/agent").unwrap();
    assert_eq!(body["jobs"], json!([]));
    assert_eq!(body["agents"], json!([]));
    assert_eq!(body["daemon"]["state"], "stopped");
    assert_eq!(body["daemon"]["running"], false);
    assert_eq!(body["daemon"]["last_heartbeat"], Value::Null);
    assert_eq!(
        get(&state, "/v1/agent/runs").unwrap(),
        json!({ "runs": [] })
    );
    assert_eq!(get(&state, "/v1/agent/runs/x-1").unwrap_err().status, 404);
    assert_eq!(
        get(&state, "/v1/agent/runs/x-1/log").unwrap_err().status,
        404
    );
    assert!(!state.exists());
}

#[test]
fn the_overview_has_the_daemon_every_job_as_a_dag_and_every_agent() {
    let (dir, ids) = fixture();
    let body = get(dir.path(), "/v1/agent").unwrap();
    assert_eq!(body["daemon"]["state"], "running");
    assert_eq!(body["daemon"]["tick_seconds"], 5);
    assert_eq!(body["daemon"]["message"], Value::Null);

    let jobs = body["jobs"].as_array().unwrap();
    let ticket = jobs.iter().find(|j| j["entry"] == "ticket").unwrap();
    assert_eq!(ticket["key"], "acme/ticket");
    assert_eq!(ticket["running"], true);
    assert_eq!(ticket["active_run_ids"], json!([ids.live]));
    assert_eq!(ticket["last_run"]["id"], ids.live);
    assert_eq!(
        ticket["steps"],
        json!(["ticket", "context", "implement", "investigate"])
    );
    assert_eq!(
        ticket["edges"],
        json!([
            { "from": "ticket", "to": "context" },
            { "from": "context", "to": "implement" },
            { "from": "context", "to": "investigate" },
        ])
    );
    assert_eq!(
        ticket["tree"][2],
        json!({ "agent": "implement", "depth": 2 })
    );
    // Steps are not jobs; the scheduled agent is.
    let entries: Vec<&str> = jobs.iter().map(|j| j["entry"].as_str().unwrap()).collect();
    assert!(entries.contains(&"nightly"));
    assert!(!entries.contains(&"context"));

    let agents = body["agents"].as_array().unwrap();
    assert_eq!(agents.len(), 5);
    let implement = agents.iter().find(|a| a["name"] == "implement").unwrap();
    assert_eq!(implement["entrypoint"], false);
    assert_eq!(implement["last_run"]["state"], "failed");
    assert_eq!(implement["running"], 0);
    let ticket = agents.iter().find(|a| a["name"] == "ticket").unwrap();
    assert_eq!(ticket["running"], 1);
    assert_eq!(ticket["triggers"], json!(["context"]));
}

#[test]
fn runs_list_newest_first_and_filter() {
    let (dir, ids) = fixture();
    let all = get(dir.path(), "/v1/agent/runs").unwrap();
    let got: Vec<&str> = all["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(got, [&ids.live, &ids.implement, &ids.context, &ids.root]);
    let first = &all["runs"][1];
    assert_eq!(first["parent_run_id"], ids.context.as_str());
    assert_eq!(first["exit_code"], 1);
    assert!(first["duration_seconds"].is_i64());
    assert!(first.get("params").is_none());

    let failed = get(dir.path(), "/v1/agent/runs?state=failed").unwrap();
    assert_eq!(failed["runs"].as_array().unwrap().len(), 1);
    let one = get(
        dir.path(),
        "/v1/agent/runs?project=acme&agent=ticket&limit=1",
    )
    .unwrap();
    assert_eq!(one["runs"][0]["id"], ids.live.as_str());
    assert_eq!(one["runs"].as_array().unwrap().len(), 1);
    for bad in [
        "/v1/agent/runs?state=done",
        "/v1/agent/runs?limit=x",
        "/v1/agent/runs?agent=../x",
        "/v1/agent/runs/..",
        "/v1/agent/runs/a%2Fb/log",
        "/v1/agent/runs/x/log?lines=lots",
    ] {
        assert_eq!(get(dir.path(), bad).unwrap_err().status, 400, "{bad}");
    }
    assert_eq!(get(dir.path(), "/v1/agent/other").unwrap_err().status, 404);
}

#[test]
fn a_log_is_the_tail_of_the_feed_capped_and_says_when_it_was_pruned() {
    let (dir, ids) = fixture();
    let path = format!("/v1/agent/runs/{}/log?lines=5", ids.implement);
    let body = get(dir.path(), &path).unwrap();
    assert_eq!(body["run_id"], ids.implement.as_str());
    assert_eq!(body["state"], "failed");
    assert_eq!(body["pruned"], false);
    assert_eq!(body["truncated"], true);
    let entries = body["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 5);
    assert_eq!(entries[4]["body"], "step 29");
    assert_eq!(entries[4]["tag"], "info");
    // A huge ask is capped.
    let big = format!("/v1/agent/runs/{}/log?lines=100000", ids.implement);
    let all = get(dir.path(), &big).unwrap();
    assert!(all["entries"].as_array().unwrap().len() <= MAX_LOG);
    assert_eq!(all["truncated"], false);

    // Retention took the log files: pruned, whatever feed is left.
    std::fs::remove_dir_all(dir.path().join("logs")).unwrap();
    let gone = get(dir.path(), &format!("/v1/agent/runs/{}/log", ids.root)).unwrap();
    assert_eq!(gone["pruned"], true);
    assert_eq!(gone["entries"], json!([]));
    let kept = get(dir.path(), &format!("/v1/agent/runs/{}/log", ids.implement)).unwrap();
    assert_eq!(kept["pruned"], true);
    assert_eq!(kept["entries"].as_array().unwrap().len(), 30);
    // A live run with nothing logged yet is not pruned.
    let live = get(dir.path(), &format!("/v1/agent/runs/{}/log", ids.live)).unwrap();
    assert_eq!(live["live"], true);
    assert_eq!(live["pruned"], false);
}

#[test]
fn reading_never_writes_the_store_or_leaks_the_environment() {
    let (dir, ids) = fixture();
    let db = dir.path().join("state.db");
    let before = std::fs::read(&db).unwrap();
    let mut seen = String::new();
    for path in [
        "/v1/agent".to_owned(),
        "/v1/agent/runs".to_owned(),
        format!("/v1/agent/runs/{}", ids.root),
        format!("/v1/agent/runs/{}/log", ids.implement),
    ] {
        seen.push_str(&get(dir.path(), &path).unwrap().to_string());
    }
    assert_eq!(std::fs::read(&db).unwrap(), before);
    assert!(!seen.contains("hunter2-secret"));
    assert!(!seen.contains("API_TOKEN"));
}

#[test]
fn a_stale_heartbeat_is_a_stopped_or_stalled_daemon() {
    let (dir, _) = fixture();
    let beat = dir.path().join("agentd.heartbeat");
    // No live process has this pid (pids are far below this on macOS and Linux).
    std::fs::write(&beat, "99999999 5 1700000000\n").unwrap();
    let body = get(dir.path(), "/v1/agent").unwrap();
    assert_eq!(body["daemon"]["state"], "stopped");
    assert_eq!(body["daemon"]["last_heartbeat"], "2023-11-14T22:13:20Z");
    assert!(body["daemon"]["heartbeat_age_seconds"].as_i64().unwrap() > 0);
    assert!(body["daemon"]["message"]
        .as_str()
        .unwrap()
        .contains("STOPPED"));
}

#[test]
fn the_router_serves_agent_routes_with_the_token() {
    use crate::auth::Token;
    use crate::router::{handle, tests::TOKEN, Ctx};

    let (dir, _) = fixture();
    let mut stores = crate::router::tests::unavailable();
    stores.agent = Ok(dir.path().to_path_buf());
    let ctx = Ctx::new(Token::parse(TOKEN).unwrap(), stores);
    let bearer = format!("Bearer {TOKEN}");
    let ok = handle(&ctx, &Request::get("/v1/agent", Some(&bearer)));
    assert_eq!(ok.status, 200);
    assert_eq!(ok.body["daemon"]["state"], "running");
    assert_eq!(handle(&ctx, &Request::get("/v1/agent", None)).status, 401);
    let down = Ctx::new(
        Token::parse(TOKEN).unwrap(),
        crate::router::tests::unavailable(),
    );
    let r = handle(&down, &Request::get("/v1/agent/runs", Some(&bearer)));
    assert_eq!(r.status, 500);
}
