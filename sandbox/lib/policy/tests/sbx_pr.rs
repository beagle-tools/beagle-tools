//! `sbx-pr` end to end against a temp bare repo (real git) and a fake
//! `gh` on `PATH` that records its calls and hands out PR numbers from 101.
//! No GitHub.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

mod sbx_world;

use std::fs;

use sbx_world::{b, World, ID, SERIAL};

#[test]
fn three_stacked_drafts_each_based_on_the_one_before() {
    let _g = SERIAL.lock();
    let w = World::new();
    w.three();
    let main = w.remote_sha("main");
    let one = w.remote_sha(&b("01-retry-policy"));
    let two = w.remote_sha(&b("02-client-retries"));
    let three = w.remote_sha(&b("03-docs"));
    assert_eq!(w.sha(&format!("{one}~1")), main, "01 is one commit on main");
    assert_eq!(w.sha(&format!("{two}~1")), one, "02 is one commit on 01");
    assert_eq!(w.sha(&format!("{three}~1")), two, "03 is one commit on 02");

    let creates: Vec<String> = w
        .calls()
        .into_iter()
        .filter(|c| c.starts_with("pr create"))
        .collect();
    assert_eq!(
        creates,
        [
            format!("pr create num= base=main head={}", b("01-retry-policy")),
            format!(
                "pr create num= base={} head={}",
                b("01-retry-policy"),
                b("02-client-retries")
            ),
            format!(
                "pr create num= base={} head={}",
                b("02-client-retries"),
                b("03-docs")
            ),
        ]
    );
    // Opening 03 rewrote every body, so 01 lists all three.
    let first = w.body(101);
    assert!(first.contains("**Plan:** fix-retry"), "{first}");
    assert!(first.contains("(this PR)"));
    for n in [101, 102, 103] {
        assert!(first.contains(&format!("[#{n}](https://github.com/acme/widgets/pull/{n})")));
    }
    assert!(w.body(103).contains("| **03 →** | **[#103]("));

    let r = w.record();
    assert_eq!(r.sandbox, ID);
    let urls: Vec<String> = r.prs.iter().filter_map(|p| p.url.clone()).collect();
    assert_eq!(urls.len(), 3);
    assert!(urls[2].ends_with("/pull/103"));
    let status = w.ok(&["status"]);
    assert!(
        status.contains("sandbox/fix-3f9a/02-client-retries: draft #102"),
        "{status}"
    );
}

#[test]
fn start_needs_the_previous_branch_and_a_plan_entry() {
    let _g = SERIAL.lock();
    let w = World::new();
    let (ok, text) = w.sbx(&["start", "02-client-retries"]);
    assert!(
        !ok && text.contains("sbx-pr start 01-retry-policy"),
        "{text}"
    );
    let (ok, text) = w.sbx(&["start", "09-nope"]);
    assert!(!ok && text.contains("not a ## PRs line"), "{text}");
    w.ok(&["start", "01-retry-policy"]);
    let (ok, text) = w.sbx(&["open"]);
    assert!(!ok && text.contains("no commits"), "{text}");
    w.commit("a.rs", "a");
    w.ok(&["start", "02-client-retries"]);
    w.commit("b.rs", "b");
    let (ok, text) = w.sbx(&["open"]);
    assert!(!ok && text.contains("open 01-retry-policy first"), "{text}");
    // Starting an existing branch just checks it out.
    let again = w.ok(&["start", "01-retry-policy"]);
    assert!(again.contains("already existed"), "{again}");
    assert!(w.calls().is_empty(), "no PR was opened");
}

#[test]
fn restack_rebases_later_branches_and_force_pushes_only_them() {
    let _g = SERIAL.lock();
    let w = World::new();
    w.three();
    let main = w.remote_sha("main");
    // A review fix on 01 leaves 02 and 03 behind.
    w.git(&w.work(), &["checkout", "--quiet", &b("01-retry-policy")]);
    w.commit("policy.rs", "01 fixed");
    let out = w.ok(&["restack"]);
    assert!(out.contains("restacked 2 branch(es)"), "{out}");
    let one = w.remote_sha(&b("01-retry-policy"));
    let two = w.remote_sha(&b("02-client-retries"));
    let three = w.remote_sha(&b("03-docs"));
    assert_eq!(one, w.sha(&b("01-retry-policy")), "the fix was pushed");
    assert_eq!(w.sha(&format!("{two}~1")), one, "02 sits on the new 01");
    assert_eq!(w.sha(&format!("{three}~1")), two, "03 sits on the new 02");
    assert_eq!(w.remote_sha("main"), main, "the base never moves");
    let head = w.git(&w.work(), &["symbolic-ref", "--short", "HEAD"]);
    assert_eq!(head, b("01-retry-policy"), "back where it started");
    let again = w.ok(&["restack"]);
    assert!(
        again.contains("restacked 0 branch(es); pushed nothing"),
        "{again}"
    );
}

#[test]
fn restack_stops_on_a_conflict_without_pushing() {
    let _g = SERIAL.lock();
    let w = World::new();
    w.three();
    let two = w.remote_sha(&b("02-client-retries"));
    w.git(&w.work(), &["checkout", "--quiet", &b("01-retry-policy")]);
    w.commit("client.rs", "01 touches the client too");
    let (ok, text) = w.sbx(&["restack"]);
    assert!(
        !ok && text.contains("conflicts; nothing was pushed"),
        "{text}"
    );
    assert_eq!(w.remote_sha(&b("02-client-retries")), two);
    let status = w.git(&w.work(), &["status", "--porcelain"]);
    assert!(status.is_empty(), "the rebase was aborted: {status}");
}

#[test]
fn refuses_a_stack_file_from_another_sandbox() {
    let _g = SERIAL.lock();
    let w = World::new();
    fs::write(
        w.root.join("out/stack.json"),
        "{\"sandbox\": \"other-0000\", \"base\": \"main\", \"prs\": []}",
    )
    .unwrap();
    let (ok, text) = w.sbx(&["status"]);
    assert!(
        !ok && text.contains("belongs to sandbox other-0000"),
        "{text}"
    );
    let (ok, text) = w.sbx(&["merge"]);
    assert!(!ok && text.contains("usage"), "{text}");
}

#[test]
fn a_proxy_denial_is_retried_once_then_named_as_the_proxy() {
    let _g = SERIAL.lock();
    let w = World::new();
    w.ok(&["start", "01-retry-policy"]);
    w.commit("policy.rs", "01");
    // Refused once (the proxy mid-change): the retry goes through.
    fs::write(w.root.join("gh/deny"), "1").unwrap();
    let out = w.ok(&["open"]);
    assert!(out.contains("opened draft #101"), "{out}");
    assert_eq!(w.calls()[0], "pr list denied");

    // Refused every time: the error is the proxy's, not the login's.
    w.ok(&["start", "02-client-retries"]);
    w.commit("client.rs", "02");
    fs::write(w.root.join("gh/deny"), "99").unwrap();
    let (ok, text) = w.sbx(&["open"]);
    assert!(!ok, "{text}");
    assert!(
        text.contains("proxy refused the connection to api.github.com"),
        "{text}"
    );
    assert!(text.contains("not blocked_auth"), "{text}");
    assert!(
        text.contains(&format!("beagle sandbox net {ID} allow api.github.com")),
        "{text}"
    );
    let denied = w.calls().iter().filter(|c| c.ends_with("denied")).count();
    assert_eq!(denied, 3, "one refusal, then two for 02 (one retry)");
}
