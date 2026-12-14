use std::path::PathBuf;

use agent_core::types::{Runner, Trigger};

use super::plan::{fence, render, toml_str, Sources};
use super::*;

pub(super) fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("agentd-sandbox-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A sandbox step with this `plan:` block, loaded through the real
/// manifest loader (the daemon has no YAML of its own).
pub(super) fn spec(plan_yaml: &str) -> AgentSpec {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = temp(&format!("manifest-{n}"));
    let project = root.join("acme");
    std::fs::create_dir_all(project.join("jobs/fix")).unwrap();
    std::fs::write(project.join("jobs/fix/job-purpose.md"), "# p\n").unwrap();
    let mut manifest =
        String::from("kind: Agent\nname: fix\nrunner: sandbox\nworkdir: /tmp\nplan:\n");
    for line in plan_yaml.lines() {
        manifest.push_str("  ");
        manifest.push_str(line);
        manifest.push('\n');
    }
    std::fs::write(project.join("fix.yaml"), manifest).unwrap();
    let out = agent_core::manifest::load_root(&root).unwrap();
    assert!(out.issues.is_empty(), "{:?}", out.issues);
    let spec = out.agents.into_iter().next().unwrap();
    assert_eq!(spec.runner, Runner::Sandbox);
    assert_eq!(spec.timeout_minutes, 300, "sandbox steps default to 5h");
    spec
}

pub(super) fn run(params: Option<&str>, parent: Option<&str>) -> Run {
    let mut run: Run = serde_json::from_str(
        r#"{"id":"fix-1","project":"acme","agent":"fix","state":"pending","trigger":"manual",
           "parent_run_id":null,"params":null,"tmux_session":null,"log_path":null,"workdir":null,
           "model":null,"created_at":"2026-12-14T00:00:00Z","started_at":null,"finished_at":null,
           "exit_code":null,"cost_usd":null,"num_turns":null,"usage_json":null}"#,
    )
    .unwrap();
    run.params = params.map(str::to_owned);
    run.parent_run_id = parent.map(str::to_owned);
    run
}

const PLAN: &str = "repo: '{{repo}}'\n\
    goal: Fix {{ticket}} so the client retries 503s.\n\
    context: ['Tests use the fake server.']\n\
    done_when: ['`cargo test`', 'docs updated']\n\
    may_not: ['Add dependencies']\n\
    prs: ['01-retry: retry with backoff', '02-docs: document it']\n\
    network: [docs.rs]\n\
    budget: 2h, 15 iterations, $10\n\
    toolchains: [rust]\n\
    effort: high\n\
    login: octocat\n\
    inputs: [context.md]\n";

#[test]
fn the_plan_is_written_from_the_manifest_with_params_filled_in() {
    let dir = temp("render");
    let parent = dir.join("parent");
    std::fs::create_dir_all(&parent).unwrap();
    std::fs::write(
        parent.join("context.md"),
        "## Ticket ABC-1\n\nRetry on <status> 503.\n~~~\n",
    )
    .unwrap();
    let spec = spec(PLAN);
    let run = run(
        Some(r#"{"repo":"acme/widgets","ticket":"ABC-1"}"#),
        Some("parent"),
    );
    let src = Sources {
        model: Some("sonnet"),
        prompt: Some("Work carefully.\n".to_owned()),
        parent_dir: Some(&parent),
        now: "2026-12-14T00:00:00Z".to_owned(),
    };
    let plan = render(&spec, &run, &src).unwrap();
    for want in [
        "+++\ntitle = \"fix\"\ncreated = \"2026-12-14T00:00:00Z\"\nmodel = \"sonnet\"\neffort = \"high\"\ntoolchains = [\"rust\"]\n+++\n",
        "## Goal\n\nFix ABC-1 so the client retries 503s.\n",
        "## Repo\n\nacme/widgets, base main, as octocat\n",
        "- Started by agentd: step `acme/fix`, run `fix-1`.\n",
        "- Param `ticket`: `ABC-1`\n",
        "- Tests use the fake server.\n",
        "### The step's instructions\n\n~~~text\nWork carefully.\n~~~\n",
        "### Input `context.md` (from the step before)\n\n~~~text\n## Ticket ABC-1\n\nRetry on <status> 503.\n\\~~~\n~~~\n",
        "## Done when\n\n- [ ] `cargo test`\n- [ ] docs updated\n",
        "## May\n\n- nothing extra\n",
        "## May not\n\n- Add dependencies\n",
        "## Stop when\n\n- nothing extra\n",
        "## PRs\n\n- 01-retry: retry with backoff\n- 02-docs: document it\n",
        "## Network\n\ndocs.rs\n",
        "## Budget\n\n2h, 15 iterations, $10\n",
    ] {
        assert!(plan.contains(want), "missing {want:?} in\n{plan}");
    }
}

#[test]
fn defaults_fill_the_optional_sections() {
    let spec = spec("repo: acme/widgets\ngoal: g\ndone_when: [x]\nprs: ['01-a: b']\n");
    let src = Sources {
        model: None,
        prompt: None,
        parent_dir: None,
        now: "t".to_owned(),
    };
    let plan = render(&spec, &run(None, None), &src).unwrap();
    assert!(plan.contains("## Network\n\ndefaults only\n"), "{plan}");
    assert!(plan.contains("## Budget\n\nthe defaults\n"), "{plan}");
    assert!(!plan.contains("model ="), "{plan}");
    assert!(!plan.contains("login"), "{plan}");
    assert!(
        plan.contains("## Repo\n\nacme/widgets, base main\n"),
        "{plan}"
    );
}

/// The plan `beagle sandbox` is checked against: `sandbox/tui` runs
/// `plan check` on this file and reads its login, so the two sides can't
/// drift apart (a login agentd writes where the sandbox never reads it
/// would silently run as the default login).
const RENDERED: &str = include_str!("fixtures/sandbox-plan.md");

#[test]
fn a_plan_with_a_login_branches_and_an_author_renders_as_the_sandbox_reads_it() {
    let spec = spec(
        "title: Fix {{ticket}}\n\
         repo: acme/widgets\n\
         goal: Fix {{ticket}}.\n\
         done_when: ['`cargo test`']\n\
         prs:\n\
         \x20 - '01-retry: retry with backoff'\n\
         \x20 - pr: '02-docs: document it'\n\
         \x20   branch: docs/{{ticket}}\n\
         login: octocat\n\
         branch_prefix: fix/{{ticket}}\n\
         author: Pat Doe <pat@example.com>\n",
    );
    let src = Sources {
        model: None,
        prompt: None,
        parent_dir: None,
        now: "2026-12-14T00:00:00Z".to_owned(),
    };
    let params = Some(r#"{"ticket":"abc-1"}"#);
    let plan = render(&spec, &run(params, None), &src).unwrap();
    assert_eq!(
        plan, RENDERED,
        "update fixtures/sandbox-plan.md to:\n{plan}"
    );
}

#[test]
fn a_title_that_is_not_a_plan_name_is_written_as_one() {
    let src = Sources {
        model: None,
        prompt: None,
        parent_dir: None,
        now: "t".to_owned(),
    };
    let base = "repo: a/b\ngoal: g\ndone_when: [x]\nprs: ['01-a: b']\n";
    let title = |plan: &str, params: Option<&str>| {
        let plan = render(&spec(plan), &run(params, None), &src).unwrap();
        plan.lines().nth(1).unwrap().to_owned()
    };
    // Filled in past 40 characters: cut on a dash, not left for the
    // sandbox to replace with `plan-<hex>`.
    let long = format!("title: sandbox-pilot-{{{{stamp}}}}\n{base}");
    let stamp = Some(r#"{"stamp":"sandbox-pilot-20261214192117-f606e32a"}"#);
    assert_eq!(
        title(&long, stamp),
        r#"title = "sandbox-pilot-sandbox-pilot""#
    );
    let short = Some(r#"{"stamp":"20261214"}"#);
    assert_eq!(title(&long, short), r#"title = "sandbox-pilot-20261214""#);
    assert_eq!(
        title(&format!("title: Fix the Retry!\n{base}"), None),
        r#"title = "fix-the-retry""#
    );
    // Nothing usable left: the agent's name.
    assert_eq!(
        title(&format!("title: '!!'\n{base}"), None),
        r#"title = "fix""#
    );
}

#[test]
fn a_missing_param_or_input_fails_the_render_with_the_reason() {
    let spec = spec(PLAN);
    let src = Sources {
        model: None,
        prompt: None,
        parent_dir: None,
        now: "t".to_owned(),
    };
    let err = render(&spec, &run(Some(r#"{"repo":"a/b"}"#), None), &src).unwrap_err();
    assert!(err.contains("ticket"), "{err}");
    let params = Some(r#"{"repo":"a/b","ticket":"T"}"#);
    let err = render(&spec, &run(params, None), &src).unwrap_err();
    assert!(err.contains("no parent step"), "{err}");
    let empty = temp("no-input");
    let src = Sources {
        parent_dir: Some(&empty),
        ..src
    };
    let err = render(&spec, &run(params, Some("p")), &src).unwrap_err();
    assert!(err.contains("context.md"), "{err}");
}

#[test]
fn an_oversized_input_is_refused_not_truncated() {
    let dir = temp("big-input");
    std::fs::write(dir.join("context.md"), "x".repeat(70 * 1024)).unwrap();
    let spec = spec(PLAN);
    let src = Sources {
        model: None,
        prompt: None,
        parent_dir: Some(&dir),
        now: "t".to_owned(),
    };
    let params = Some(r#"{"repo":"a/b","ticket":"T"}"#);
    let err = render(&spec, &run(params, Some("p")), &src).unwrap_err();
    assert!(err.contains("bytes"), "{err}");
}

#[test]
fn fences_and_toml_strings_escape_what_would_break_the_plan() {
    assert_eq!(fence("a\n  ~~~ b\n"), "~~~text\na\n\\  ~~~ b\n~~~\n");
    assert_eq!(toml_str("say \"hi\"\\\n"), "\"say \\\"hi\\\"\\\\\\n\"");
}

#[test]
fn the_script_runs_or_resumes_in_the_foreground_and_marks_the_exit() {
    let plan = Path::new("/data/fix-1/plan.md");
    let log = Path::new("/logs/fix-1.jsonl");
    assert_eq!(
        body("/opt/bin/beagle", plan, log, None),
        "'/opt/bin/beagle' sandbox run '/data/fix-1/plan.md' >> '/logs/fix-1.jsonl' 2>&1; \
         printf \"__AGENTD_EXIT__:%s\\n\" \"$?\" >> '/logs/fix-1.jsonl'"
    );
    assert!(body("beagle", plan, log, Some("fix-3f9a"))
        .starts_with("'beagle' sandbox resume 'fix-3f9a' --plan '/data/fix-1/plan.md' >> "));
}

#[test]
fn beagle_comes_from_the_daemons_own_install() {
    assert_eq!(
        beagle_command("/opt/homebrew/bin/beagle agent"),
        "/opt/homebrew/bin/beagle"
    );
    assert_eq!(beagle_command("/Users/me/.cargo/bin/agentctl"), "beagle");
    assert_eq!(beagle_command("agentctl"), "beagle");
}

#[test]
fn the_start_line_links_the_sandbox_run_into_the_data_dir() {
    assert_eq!(
        started_line("sandbox fix-3f9a: /home/me/.local/state/beagle/sandbox/fix-3f9a"),
        Some((
            "fix-3f9a",
            Path::new("/home/me/.local/state/beagle/sandbox/fix-3f9a")
        ))
    );
    assert_eq!(started_line("sandbox fix-3f9a: relative/path"), None);
    assert_eq!(started_line("sandbox Fix 3f9a: /x"), None);
    assert_eq!(
        started_line("  logs: beagle sandbox logs fix-3f9a -f"),
        None
    );

    let dir = temp("link");
    let data = dir.join("data/fix-1");
    let folder = dir.join("sandbox/fix-3f9a");
    std::fs::create_dir_all(&folder).unwrap();
    let line = format!("sandbox fix-3f9a: {}", folder.display());
    assert!(link_from_line(&data, &line));
    assert!(!link_from_line(&data, "round 1"));
    assert_eq!(linked_id(&data).as_deref(), Some("fix-3f9a"));
    assert_eq!(std::fs::read_link(data.join(LINK)).unwrap(), folder);
    // Idempotent: the same line again changes nothing.
    assert!(link_from_line(&data, &line));
}

#[test]
fn a_resumed_step_continues_the_sandbox_run_its_original_reached() {
    let dir = temp("resume");
    let store = Store::open(&dir.join("state.db")).unwrap();
    let data = dir.join("data");
    let first = store
        .create_pending_run("acme", "fix", Trigger::Manual, None, None, None)
        .unwrap();
    let folder = dir.join("sandbox/fix-3f9a");
    std::fs::create_dir_all(&folder).unwrap();
    link(&data.join(&first.id), "fix-3f9a", &folder).unwrap();

    let again = store
        .create_pending_run("acme", "fix", Trigger::Manual, None, None, None)
        .unwrap();
    let note = format!("{RESUMED_FROM}{}", first.id);
    store.insert_event(&again.id, "note", Some(&note)).unwrap();
    assert_eq!(
        resume_target(&store, &again, &data).as_deref(),
        Some("fix-3f9a")
    );
    // The sandbox's spend so far is kept, so this run records only its own.
    assert!(data.join(&again.id).join("sandbox-before.json").exists());
    // The link came along, so this run can be resumed in turn.
    assert_eq!(
        linked_id(&data.join(&again.id)).as_deref(),
        Some("fix-3f9a")
    );

    // A fresh run, or one resumed from a run that never reached the
    // sandbox, starts a new sandbox run.
    let fresh = store
        .create_pending_run("acme", "fix", Trigger::Manual, None, None, None)
        .unwrap();
    assert_eq!(resume_target(&store, &fresh, &data), None);
    let never = store
        .create_pending_run("acme", "fix", Trigger::Manual, None, None, None)
        .unwrap();
    let note = format!("{RESUMED_FROM}{}", fresh.id);
    store.insert_event(&never.id, "note", Some(&note)).unwrap();
    assert_eq!(resume_target(&store, &never, &data), None);
}
