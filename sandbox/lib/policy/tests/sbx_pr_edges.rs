//! `sbx-pr` paths the main end-to-end file (`sbx_pr.rs`) doesn't take:
//! help, a missing id, branches that exist only on origin or only locally,
//! a lost `stack.json`, an already-open PR, failed body edits, a gh error
//! that isn't the proxy's, and restack's skips. Same temp world: a bare
//! repo and a fake `gh`.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

mod sbx_world;

use std::fs;

use sbx_world::{b, World, PLAN, SERIAL};

#[test]
fn help_and_a_missing_id() {
    let _g = SERIAL.lock();
    let w = World::new();
    for args in [&[][..], &["--help"][..]] {
        let (ok, text) = w.sbx(args);
        assert!(ok && text.starts_with("usage: sbx-pr start"), "{text}");
    }
    let (ok, text) = w.sbx_with(&["status"], &[("BEAGLE_SANDBOX_ID", "")]);
    assert!(!ok && text.contains("not set to a sandbox id"), "{text}");
}

#[test]
fn a_base_only_known_locally_is_used_as_is() {
    let _g = SERIAL.lock();
    let w = World::with_plan(&PLAN.replace("base main", "base dev"));
    w.git(&w.work(), &["branch", "dev"]);
    let out = w.ok(&["start", "01-retry-policy"]);
    assert!(out.contains("new from dev"), "{out}");
    w.commit("policy.rs", "01");
    let out = w.ok(&["open"]);
    assert!(out.contains("(base dev)"), "{out}");
    assert_eq!(
        w.calls(),
        [
            format!("pr list num= base= head={}", b("01-retry-policy")),
            format!("pr create num= base=dev head={}", b("01-retry-policy")),
            "pr edit num=101 base= head=".to_owned(),
        ]
    );
}

#[test]
fn branches_that_only_exist_on_origin() {
    let _g = SERIAL.lock();
    let w = World::new();
    w.ok(&["start", "01-retry-policy"]);
    w.commit("policy.rs", "01");
    w.ok(&["open"]);
    w.git(&w.work(), &["checkout", "--quiet", "main"]);
    w.git(
        &w.work(),
        &["branch", "-D", "--quiet", &b("01-retry-policy")],
    );
    // 02 starts from 01 as pushed.
    let out = w.ok(&["start", "02-client-retries"]);
    assert!(
        out.contains(&format!("new from origin/{}", b("01-retry-policy"))),
        "{out}"
    );
    // 01 itself comes back from origin.
    let out = w.ok(&["start", "01-retry-policy"]);
    assert!(out.contains("from origin"), "{out}");
    assert_eq!(
        w.sha(&b("01-retry-policy")),
        w.remote_sha(&b("01-retry-policy"))
    );
}

#[test]
fn a_lost_stack_file_gets_its_base_back() {
    let _g = SERIAL.lock();
    let w = World::new();
    w.ok(&["start", "01-retry-policy"]);
    let main = w.sha("main");
    fs::remove_file(w.root.join("out/stack.json")).unwrap();
    let out = w.ok(&["start", "01-retry-policy"]);
    assert!(out.contains("already existed"), "{out}");
    let pr = w.record().get("01-retry-policy").cloned().unwrap();
    assert_eq!(pr.base_sha.as_deref(), Some(main.as_str()));
}

#[test]
fn open_needs_a_stack_branch_that_exists() {
    let _g = SERIAL.lock();
    let w = World::new();
    let (ok, text) = w.sbx(&["open"]);
    assert!(!ok && text.contains("main is not a stack branch"), "{text}");
    let (ok, text) = w.sbx(&["open", "02-client-retries"]);
    assert!(
        !ok && text.contains("doesn't exist: `sbx-pr start 02-client-retries` first"),
        "{text}"
    );
    let status = w.ok(&["status"]);
    assert!(
        status.contains(&format!("{}: not started", b("01-retry-policy"))),
        "{status}"
    );
    w.ok(&["start", "01-retry-policy"]);
    let status = w.ok(&["status"]);
    assert!(
        status.contains(&format!("{}: started, not opened", b("01-retry-policy"))),
        "{status}"
    );
}

#[test]
fn an_open_pr_is_found_not_duplicated_and_reopening_only_pushes() {
    let _g = SERIAL.lock();
    let w = World::new();
    w.ok(&["start", "01-retry-policy"]);
    w.commit("policy.rs", "01");
    fs::write(
        w.root.join("gh/list"),
        "https://github.com/acme/widgets/pull/77",
    )
    .unwrap();
    w.git(&w.work(), &["checkout", "--quiet", "main"]);
    let out = w.ok(&["open", "01-retry-policy"]);
    assert!(out.contains("opened draft #77"), "{out}");
    assert!(!w.calls().iter().any(|c| c.starts_with("pr create")));
    let out = w.ok(&["open", "01-retry-policy"]);
    assert!(out.contains("its draft PR is already open"), "{out}");
}

#[test]
fn failed_body_edits_are_reported_together() {
    let _g = SERIAL.lock();
    let w = World::new();
    w.ok(&["start", "01-retry-policy"]);
    w.commit("policy.rs", "01");
    fs::write(w.root.join("gh/edit-fail"), "").unwrap();
    let (ok, text) = w.sbx(&["open"]);
    assert!(!ok, "{text}");
    assert!(
        text.contains("couldn't update the stack table in #101: `gh pr edit 101 --body"),
        "{text}"
    );
    assert!(text.contains("edit refused"), "{text}");
}

#[test]
fn a_retry_that_fails_for_another_reason_reports_that_reason() {
    let _g = SERIAL.lock();
    let w = World::new();
    w.ok(&["start", "01-retry-policy"]);
    w.commit("policy.rs", "01");
    fs::write(w.root.join("gh/deny"), "1").unwrap();
    fs::write(w.root.join("gh/fail"), "").unwrap();
    let (ok, text) = w.sbx(&["open"]);
    assert!(!ok, "{text}");
    assert!(text.contains("gh: boom"), "{text}");
    assert!(!text.contains("proxy refused"), "{text}");
}

#[test]
fn restack_needs_a_clean_tree_and_skips_unpushed_branches() {
    let _g = SERIAL.lock();
    let w = World::new();
    w.ok(&["start", "01-retry-policy"]);
    w.commit("policy.rs", "01");
    fs::write(w.work().join("policy.rs"), "dirty").unwrap();
    let (ok, text) = w.sbx(&["restack"]);
    assert!(
        !ok && text.contains("commit or stash your changes first"),
        "{text}"
    );
    w.git(&w.work(), &["checkout", "--quiet", "--", "policy.rs"]);
    // 01 is local only and 02 doesn't exist: nothing to rebase or push.
    let out = w.ok(&["restack"]);
    assert!(
        out.contains("restacked 0 branch(es); pushed nothing"),
        "{out}"
    );
}

#[test]
fn restack_without_a_recorded_base_uses_the_merge_base() {
    let _g = SERIAL.lock();
    let w = World::new();
    w.three();
    w.git(&w.work(), &["checkout", "--quiet", &b("01-retry-policy")]);
    w.commit("policy.rs", "01 fixed");
    fs::remove_file(w.root.join("out/stack.json")).unwrap();
    let out = w.ok(&["restack"]);
    assert!(out.contains("restacked 2 branch(es)"), "{out}");
    let one = w.remote_sha(&b("01-retry-policy"));
    let two = w.remote_sha(&b("02-client-retries"));
    assert_eq!(w.sha(&format!("{two}~1")), one, "02 sits on the new 01");
}

#[test]
fn an_unreadable_plan_or_stack_file_is_an_error() {
    let _g = SERIAL.lock();
    let w = World::new();
    let missing = w.root.join("no-plan.md");
    let (ok, text) = w.sbx_with(
        &["status"],
        &[("BEAGLE_SANDBOX_PLAN", missing.to_str().unwrap())],
    );
    assert!(!ok && text.contains("can't read the plan"), "{text}");
    fs::write(w.root.join("out/stack.json"), "not json").unwrap();
    let (ok, text) = w.sbx(&["status"]);
    assert!(!ok && text.contains("stack.json: "), "{text}");
}

#[test]
fn a_stack_file_it_cannot_write_is_an_error() {
    let _g = SERIAL.lock();
    let w = World::new();
    let gone = w.root.join("gone");
    let (ok, text) = w.sbx_with(
        &["start", "01-retry-policy"],
        &[("BEAGLE_SANDBOX_OUT", gone.to_str().unwrap())],
    );
    assert!(!ok && text.contains("can't write"), "{text}");
}

#[test]
fn a_rejected_push_points_at_restack() {
    let _g = SERIAL.lock();
    let w = World::new();
    w.ok(&["start", "01-retry-policy"]);
    w.commit("policy.rs", "01");
    w.ok(&["open"]);
    // Rewrite the pushed branch: a plain push is now rejected.
    w.git(
        &w.work(),
        &["commit", "--quiet", "--amend", "-m", "rewritten"],
    );
    let (ok, text) = w.sbx(&["open"]);
    assert!(!ok, "{text}");
    assert!(text.contains("run `sbx-pr restack`"), "{text}");
}

#[test]
fn gh_output_without_a_pr_url_is_an_error() {
    let _g = SERIAL.lock();
    let w = World::new();
    w.ok(&["start", "01-retry-policy"]);
    w.commit("policy.rs", "01");
    fs::write(w.root.join("gh/list"), "no pull requests here").unwrap();
    let (ok, text) = w.sbx(&["open"]);
    assert!(!ok, "{text}");
    assert!(
        text.contains("gh didn't print a PR URL (got `no pull requests here`)"),
        "{text}"
    );
}
