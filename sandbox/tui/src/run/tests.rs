//! The run commands' pure parts and the podman calls around a run.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::Path;
use std::process::ExitCode;

use super::engine::{self, agent_extra};
use super::folder::{self, Layout, Status};
use super::plan_info::{done_items, slug, DoneItem, Repo};
use super::{control, parse, prompt, Cmd};
use crate::budget::Limits;
use crate::image::Runtime;
use crate::net::Names;

const PLAN: &str = include_str!("../../../examples/plan.md");

fn args(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

#[test]
fn parses_the_run_commands() {
    let run = |w: &[&str]| parse(&args(w)).unwrap();
    assert_eq!(
        run(&["run", "p.md", "--detach", "--max-rounds", "1"]),
        Ok(Cmd::Run {
            plan: "p.md".into(),
            detach: true,
            max_rounds: Some(1),
            scout: None,
        })
    );
    assert_eq!(
        run(&["run", "p.md"]),
        Ok(Cmd::Run {
            plan: "p.md".into(),
            detach: false,
            max_rounds: None,
            scout: None,
        })
    );
    assert!(run(&["run"]).is_err());
    assert!(run(&["run", "p.md", "--max-rounds", "0"]).is_err());
    assert!(run(&["run", "a.md", "b.md"]).is_err());
    assert_eq!(run(&["ls"]), Ok(Cmd::Ls));
    assert_eq!(
        run(&["logs", "x-1a2b", "-f"]),
        Ok(Cmd::Logs {
            id: "x-1a2b".into(),
            follow: true
        })
    );
    assert_eq!(
        run(&["stop", "x-1a2b"]),
        Ok(Cmd::Stop {
            id: "x-1a2b".into()
        })
    );
    assert!(run(&["stop", "../etc"]).is_err());
    assert_eq!(run(&["doctor"]), Ok(Cmd::Doctor));
    assert!(parse(&args(&["plan", "check", "x.md"])).is_none());
}

#[test]
fn reads_the_repo_and_done_when_items() {
    let repo = Repo::from_plan(PLAN).unwrap();
    assert_eq!(repo.full(), "acme/widgets");
    assert_eq!(repo.base, "main");
    assert_eq!(repo.clone_url(), "https://github.com/acme/widgets.git");
    let other = PLAN.replace("acme/widgets, base main", "`me/tool` (base: release/2.x)");
    let repo = Repo::from_plan(&other).unwrap();
    assert_eq!(
        (repo.full().as_str(), repo.base.as_str()),
        ("me/tool", "release/2.x")
    );
    let bad = PLAN.replace("acme/widgets, base main", "acme/widgets, base `x;rm`");
    assert!(Repo::from_plan(&bad).is_err());
    assert_eq!(Repo::from_plan(PLAN).unwrap().login, None);
    let named = PLAN.replace(
        "acme/widgets, base main",
        "acme/widgets, base main, as octo-user",
    );
    assert_eq!(
        Repo::from_plan(&named).unwrap().login.as_deref(),
        Some("octo-user")
    );

    let items = done_items(PLAN);
    assert_eq!(items.len(), 4);
    assert_eq!(
        items[0],
        DoneItem::Command("cargo test -p widgets-client".into())
    );
    assert!(
        matches!(&items[3], DoneItem::Statement(s) if s.starts_with("`docs/http.md` documents"))
    );
}

#[test]
fn ids_are_the_slug_and_four_hex() {
    assert_eq!(slug(PLAN, Path::new("x.md")), "fix-retry");
    assert_eq!(
        slug("no frontmatter", Path::new("/a/My Plan_2.md")),
        "my-plan-2"
    );
    let id = folder::new_id(&"a".repeat(50), "0f3c");
    assert_eq!(id, format!("{}-0f3c", "a".repeat(35)));
    assert!(crate::plan::valid_name(&id));
    let hex = folder::random_hex4();
    assert!(hex.len() == 4 && hex.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn the_prompt_has_the_rules_budget_plan_checkpoint_and_note() {
    let p = prompt::build(&prompt::Inputs {
        id: "fix-retry-1a2b",
        round: 3,
        max_rounds: 15,
        usd_left: 7.5,
        time_left: std::time::Duration::from_mins(90),
        plan: PLAN,
        checkpoint: Some("## Next\n1. write the docs"),
        note: Some("You declared done, but"),
    });
    for want in [
        "round 3 of at most 15",
        "90 minutes and $7.50",
        "sandbox/fix-retry-1a2b/NN-slug",
        "`sbx-pr start NN-slug`",
        "`sbx-pr open`",
        "`sbx-pr restack`",
        "/sandbox/out/checkpoint.md",
        "\"reason\": \"done\"",
        "agent_blocked",
        "A refusal by the proxy is not an auth failure",
        "never `blocked_auth`",
        "## Note from the runner\n\nYou declared done, but",
        "## The plan",
        "1. write the docs",
    ] {
        assert!(p.contains(want), "missing `{want}`");
    }
}

#[test]
fn the_agent_gets_the_run_mounts_limits_and_hook_env() {
    let home = tempfile::tempdir().unwrap();
    let layout = Layout::new(home.path(), "x-1a2b");
    let n = Names::new("x-1a2b");
    let limits = Limits {
        memory: Some("8g".into()),
        ..Limits::default()
    };
    let a: Vec<String> = agent_extra(&n, &layout, &limits)
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    let joined = a.join(" ");
    for want in [
        "/out:/sandbox/out:U",
        "/scout:/sandbox/scout:U",
        "/plan.md:/sandbox/plan.md:ro",
        "sbx-x-1a2b-work:/work:U",
        "--memory 8g",
        "--cpus 4",
        "--pids-limit 512",
        "BEAGLE_SANDBOX_OUT=/sandbox/out",
        "BEAGLE_SANDBOX_ID=x-1a2b",
        "BEAGLE_SANDBOX_REPO=/work",
    ] {
        assert!(joined.contains(want), "missing `{want}` in {joined}");
    }
}

/// Answers podman from a script: `(first words, exit, output)`.
struct Scripted {
    calls: Vec<String>,
    answers: Vec<(&'static str, i32, &'static str)>,
}

impl Runtime for Scripted {
    fn run(&mut self, p: &str, a: &[OsString]) -> io::Result<Option<i32>> {
        self.output(p, a).map(|(c, _)| c)
    }
    fn output(&mut self, _: &str, a: &[OsString]) -> io::Result<(Option<i32>, String)> {
        let call = a
            .iter()
            .map(|s| s.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        self.calls.push(call.clone());
        let found = self.answers.iter().find(|(p, _, _)| call.starts_with(p));
        Ok(found.map_or((Some(0), String::new()), |(_, c, o)| {
            (Some(*c), (*o).to_owned())
        }))
    }
}

#[test]
fn the_machine_stops_only_when_no_sandbox_is_left() {
    let mut busy = Scripted {
        calls: Vec::new(),
        answers: vec![("pod ps", 0, "sbx-other-9f9f\nunrelated\n")],
    };
    let note = engine::stop_machine_if_idle(&mut busy);
    assert!(
        note.contains("1 other sandbox is still up (sbx-other-9f9f)"),
        "{note}"
    );
    assert!(!busy.calls.iter().any(|c| c == "machine stop"));

    let mut idle = Scripted {
        calls: Vec::new(),
        answers: vec![("pod ps", 0, "unrelated\n")],
    };
    assert!(engine::stop_machine_if_idle(&mut idle).starts_with("stopped the podman machine"));
    assert!(idle.calls.iter().any(|c| c == "machine stop"));
}

#[test]
fn up_refuses_a_missing_agent_image_with_the_command_to_build_it() {
    let home = tempfile::tempdir().unwrap();
    let layout = Layout::new(home.path(), "x-1a2b");
    let mut rt = Scripted {
        calls: Vec::new(),
        answers: vec![("image exists beagle-sandbox-browser", 1, "")],
    };
    let tag = crate::image::Variant::BROWSER.tag();
    let e = engine::up(
        &mut rt,
        &Names::new("x-1a2b"),
        &layout,
        PLAN,
        &tag,
        &Limits::default(),
    )
    .unwrap_err();
    assert!(e.contains("beagle sandbox image build --browser"), "{e}");
    assert!(!rt.calls.iter().any(|c| c.starts_with("network create")));
}

#[test]
fn a_live_allow_survives_bringing_the_network_up_again() {
    let home = tempfile::tempdir().unwrap();
    let run = home.path().join("run");
    crate::net::podman::write_run_files(&run, "x-1a2b", &[]).unwrap();
    let allow = run.join("net/allow.txt");
    let mut text = fs::read_to_string(&allow).unwrap();
    text.push_str("docs.rs\n");
    fs::write(&allow, &text).unwrap();
    crate::net::podman::write_run_files(&run, "x-1a2b", &[]).unwrap();
    assert_eq!(fs::read_to_string(&allow).unwrap(), text);
}

fn made_run(home: &Path, id: &str, pid: u32, status: Status) -> Layout {
    let layout = Layout::new(home, id);
    let toml = folder::RunToml {
        id: id.into(),
        plan: "p.md".into(),
        repo: "acme/widgets".into(),
        max_rounds: None,
        attempt: 1,
        image: "beagle-sandbox:test".into(),
        scout_project: None,
        scout_task: None,
        github_login: None,
        github_why: None,
    };
    folder::create(&layout, PLAN, &toml).unwrap();
    let mut state = super::initial_state(id, 30, &Limits::default());
    state.pid = pid;
    state.status = status;
    state.round = 2;
    folder::write_state(&layout, &mut state).unwrap();
    layout
}

#[test]
fn stop_with_its_runner_gone_tears_down_and_records_killed() {
    let home = tempfile::tempdir().unwrap();
    let layout = made_run(home.path(), "x-1a2b", 0, Status::Running);
    let mut rt = Scripted {
        calls: Vec::new(),
        answers: Vec::new(),
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = control::stop(&mut rt, home.path(), "x-1a2b", &mut out, &mut err);
    assert_eq!(code, ExitCode::SUCCESS, "{}", String::from_utf8_lossy(&err));
    assert!(rt
        .calls
        .iter()
        .any(|c| c.starts_with("pod rm --force --ignore --time 1 sbx-x-1a2b")));
    let state = folder::read_state(&layout).unwrap();
    assert_eq!(state.status, Status::Stopped);
    assert_eq!(state.stop_reason.as_deref(), Some("killed"));
    assert!(layout.stop_request().exists());
}

#[test]
fn ls_lists_runs_and_flags_one_whose_runner_is_gone() {
    let home = tempfile::tempdir().unwrap();
    made_run(home.path(), "a-0001", 0, Status::Running);
    let done = made_run(home.path(), "b-0002", 0, Status::Stopped);
    let mut s = folder::read_state(&done).unwrap();
    s.stop_reason = Some("done".into());
    folder::write_state(&done, &mut s).unwrap();
    let mut out = Vec::new();
    control::ls(home.path(), &mut out);
    let text = String::from_utf8(out).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "{text}");
    assert!(lines[1].starts_with("a-0001") && lines[1].contains("orphaned"));
    assert!(
        lines[2].contains("stopped") && lines[2].contains("2/30") && lines[2].ends_with("done")
    );
}

#[test]
fn logs_prints_the_runner_log() {
    let home = tempfile::tempdir().unwrap();
    let layout = made_run(home.path(), "a-0001", 0, Status::Stopped);
    folder::Log::new(&layout, false).line("round 1 started");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    control::logs(home.path(), "a-0001", true, &mut out, &mut err);
    assert!(String::from_utf8(out)
        .unwrap()
        .ends_with(" round 1 started\n"));
    let code = control::logs(home.path(), "nope-0000", false, &mut Vec::new(), &mut err);
    assert_eq!(code, ExitCode::FAILURE);
}

/// STS that hands out numbered keys valid for the asked duration.
struct CountingSts(std::cell::Cell<u32>);

impl crate::aws::sts::Sts for CountingSts {
    fn caller_arn(&self, _: &crate::aws::store::UserKey, _: &str) -> Result<String, String> {
        Ok("arn:aws:iam::000000000000:user/beagle-sandbox/beagle-sandbox-assumer".to_owned())
    }
    fn assume_role(
        &self,
        _: &crate::aws::store::UserKey,
        call: &crate::aws::sts::AssumeCall,
    ) -> Result<crate::aws::sts::Credentials, String> {
        self.0.set(self.0.get() + 1);
        let n = self.0.get();
        let expires = time::OffsetDateTime::now_utc()
            + time::Duration::seconds(i64::try_from(call.duration_secs).unwrap());
        let expires = expires
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap();
        crate::aws::sts::parse_assume_output(&format!(
            r#"{{"Credentials": {{"AccessKeyId": "ASIATEMP{n}", "SecretAccessKey": "s{n}", "SessionToken": "t{n}", "Expiration": "{expires}"}}}}"#
        ))
    }
}

#[test]
fn the_aws_provider_mints_once_then_refreshes_only_near_expiry() {
    use super::creds::Credential;
    let sts = CountingSts(std::cell::Cell::new(0));
    let key = crate::aws::store::UserKey::parse(
        "AKIAIOSFODNN7EXAMPLE wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
    )
    .unwrap();
    let access = crate::aws::Access {
        services: vec!["s3".into()],
        regions: vec!["eu-west-2".into()],
        s3_objects: false,
        profile: None,
    };
    let mut aws = super::providers::Aws::new(&sts, key, "x-1a2b", access);
    let names = |aws: &super::providers::Aws<'_>| -> Vec<String> {
        aws.env().into_iter().map(|(n, _)| n).collect()
    };
    assert!(!names(&aws).contains(&"AWS_ACCESS_KEY_ID".to_owned()));
    let now = time::OffsetDateTime::now_utc();
    let hour = std::time::Duration::from_hours(1);
    assert_eq!(aws.refresh(now, hour), Ok(true));
    assert_eq!(
        aws.refresh(now, hour),
        Ok(false),
        "an hour left: no new keys"
    );
    let env = aws.env();
    assert!(env.contains(&("AWS_ACCESS_KEY_ID".into(), "ASIATEMP1".into())));
    assert!(env
        .iter()
        .any(|(n, v)| n == "AWS_REGION" && v == "eu-west-2"));
    let later = now + time::Duration::minutes(50);
    assert_eq!(aws.refresh(later, hour), Ok(true), "under 15 minutes left");
    assert_eq!(sts.0.get(), 2);
}
