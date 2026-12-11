//! The stop's push note when origin already has `HEAD`: nothing to push
//! and no redundant `out/wip.bundle`, and a real push once a WIP commit
//! moves `HEAD`.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use super::fake::{assert_stopped, run_opts, Fake, FakeCred, Opts, Round, Run};
use super::folder::Layout;
use super::tests_stop::{claude, github, saved, state, stops, turn, AGENT_CHECKPOINT, WIP};
use crate::budget::Limits;
use crate::stop::StopReason;

const STACK: &str = "sandbox/fix-retry-1a2b/02-browser-test";

fn graceful(rounds: Vec<Round>, setup: impl FnOnce(&mut Fake), creds: Vec<FakeCred>) -> Run {
    run_opts(rounds, Limits::default(), setup, Opts::graceful(creds))
}

/// The `git <sub> …` calls the stop made.
fn git_calls(r: &Run, sub: &str) -> Vec<String> {
    r.fake
        .calls
        .iter()
        .filter_map(|c| {
            c.iter()
                .position(|a| a == "git")
                .map(|at| c[at + 1..].join(" "))
        })
        .filter(|c| c.contains(sub))
        .collect()
}

#[test]
fn a_clean_tree_already_on_origin_is_up_to_date_not_pushed() {
    let r = graceful(
        vec![stops("agent_blocked"), turn(AGENT_CHECKPOINT)],
        |f| f.git.on_origin = true,
        vec![claude(), github()],
    );
    assert_stopped(&r, StopReason::AgentBlocked);
    assert_eq!(git_calls(&r, "commit"), Vec::<String>::new());
    assert_eq!(git_calls(&r, "push"), Vec::<String>::new());
    assert_eq!(git_calls(&r, "bundle"), Vec::<String>::new());
    assert!(git_calls(&r, "rev-parse HEAD")
        .contains(&format!("rev-parse HEAD refs/remotes/origin/{WIP}")));
    let st = state(&r);
    assert_eq!(st.pushed.as_deref(), Some(WIP), "the branch is on origin");
    let note = st.push.unwrap();
    assert_eq!(
        note,
        format!("Nothing to push: `{WIP}` is up to date on origin.")
    );
    let text = saved(&r);
    assert!(text.contains("is up to date on origin"), "{text}");
    assert!(!text.contains("WIP pushed"), "{text}");
    let log = std::fs::read_to_string(r.layout.runner_log()).unwrap();
    assert!(log.contains("stop: Nothing to push"), "{log}");
}

#[test]
fn github_blocked_auth_skips_a_bundle_of_commits_origin_already_has() {
    let r = graceful(
        vec![
            Box::new(|_: &Layout| include_str!("../stream/fixtures/tool_gh_401.jsonl").to_owned()),
            turn(AGENT_CHECKPOINT),
        ],
        |f| {
            f.git.branch = STACK.to_owned();
            f.git.commits = "cbc5d69 browser test\n".to_owned();
            f.git.on_origin = true;
        },
        vec![claude(), github()],
    );
    assert_stopped(&r, StopReason::BlockedAuth);
    assert_eq!(git_calls(&r, "push"), Vec::<String>::new());
    assert_eq!(git_calls(&r, "bundle"), Vec::<String>::new(), "redundant");
    assert!(!r.layout.out().join("wip.bundle").exists());
    let st = state(&r);
    assert_eq!(st.pushed.as_deref(), Some(STACK), "resume fetches it");
    assert!(st.push.unwrap().contains("up to date on origin"));
}

#[test]
fn a_wip_commit_moves_head_so_it_is_pushed() {
    let r = graceful(
        vec![stops("agent_blocked"), turn(AGENT_CHECKPOINT)],
        |f| {
            f.git.on_origin = true;
            f.git.dirty = " M src/client.rs\n".to_owned();
        },
        vec![claude(), github()],
    );
    assert_eq!(git_calls(&r, "commit").len(), 1);
    assert_eq!(
        git_calls(&r, "push"),
        [format!("push --no-verify origin HEAD:refs/heads/{WIP}")]
    );
    let note = state(&r).push.unwrap();
    assert_eq!(note, format!("WIP pushed to `{WIP}`."));
}
