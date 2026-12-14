//! Plan-named stack branches: `branch_prefix` and `-> branch`, what the
//! policy hook lets the agent push, and `sbx-pr` stacking on them.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

mod sbx_world;

use beagle_sandbox_policy::branches::split_branch;
use beagle_sandbox_policy::stack::Plan;
use beagle_sandbox_policy::{classify_command, Context, Outcome};
use sbx_world::{World, ID, PLAN, SERIAL};

fn prefixed() -> String {
    PLAN.replace(
        "title = \"fix-retry\"",
        "title = \"fix-retry\"\nbranch_prefix = \"feature/retry\"",
    )
}

fn named() -> String {
    PLAN.replace("unit-tested\n", "unit-tested -> branch fix/retry-policy\n")
}

#[test]
fn default_branches_are_the_sandboxs_own() {
    let plan = Plan::parse(PLAN).unwrap();
    assert_eq!(plan.branch(ID, 0), format!("sandbox/{ID}/01-retry-policy"));
    assert_eq!(plan.named_branches(), Vec::<String>::new());
}

#[test]
fn a_prefix_names_every_branch() {
    let plan = Plan::parse(&prefixed()).unwrap();
    assert_eq!(
        plan.branches(ID),
        [
            "feature/retry/01-retry-policy",
            "feature/retry/02-client-retries",
            "feature/retry/03-docs"
        ]
    );
    assert_eq!(plan.named_branches().len(), 3);
    assert_eq!(
        plan.name_of(ID, "feature/retry/02-client-retries"),
        Some("02-client-retries")
    );
}

#[test]
fn a_line_names_its_own_branch_and_keeps_its_scope() {
    let plan = Plan::parse(&named()).unwrap();
    assert_eq!(plan.branch(ID, 0), "fix/retry-policy");
    assert!(plan.entries[0].scope.ends_with("unit-tested"));
    assert_eq!(
        plan.branch(ID, 1),
        format!("sandbox/{ID}/02-client-retries")
    );
    assert_eq!(plan.named_branches(), ["fix/retry-policy"]);
    let (scope, b) = split_branch("docs -> branch `docs/http`");
    assert_eq!((scope.as_str(), b.as_deref()), ("docs", Some("docs/http")));
}

#[test]
fn refuses_main_the_base_duplicates_and_odd_names() {
    for (from, to, says) in [
        (
            "unit-tested\n",
            "unit-tested -> branch main\n",
            "main branch",
        ),
        (
            "unit-tested\n",
            "unit-tested -> branch master\n",
            "main branch",
        ),
        (
            "unit-tested\n",
            "unit-tested -> branch x;rm\n",
            "plain branch",
        ),
        (
            "unit-tested\n",
            "unit-tested -> branch refs/heads/x\n",
            "plain branch",
        ),
        (
            "- 01-retry-policy: a `RetryPolicy` type with backoff, jitter and a cap, unit-tested\n",
            "- 01-retry-policy: -> branch fix/a\n",
            "nothing",
        ),
    ] {
        let text = PLAN.replace(from, to);
        assert_ne!(text, PLAN);
        let err = Plan::parse(&text).unwrap_err();
        assert!(err.contains(says), "{to}: {err}");
    }
    let twice = named().replace(
        "fake-server test\n",
        "fake-server test -> branch fix/retry-policy\n",
    );
    assert!(Plan::parse(&twice).unwrap_err().contains("two PRs"));
    let base = PLAN
        .replace("base main", "base develop")
        .replace("unit-tested\n", "unit-tested -> branch develop\n");
    assert!(Plan::parse(&base).unwrap_err().contains("base"));
    let bad_prefix = PLAN.replace(
        "title = \"fix-retry\"",
        "title = \"fix-retry\"\nbranch_prefix = \"main\"",
    );
    assert!(Plan::parse(&bad_prefix)
        .unwrap_err()
        .contains("branch_prefix"));
}

fn ctx(plan: &str) -> Context {
    let plan = Plan::parse(plan).unwrap();
    Context {
        sandbox_id: Some(ID.to_owned()),
        branch: Some("fix/retry-policy".to_owned()),
        plan_branches: plan.named_branches(),
        base: Some(plan.base),
        ..Context::default()
    }
}

#[test]
fn the_hook_allows_only_the_plans_branches() {
    let ctx = ctx(&named());
    let verdict = |cmd: &str| classify_command(cmd, &ctx).outcome;
    assert_eq!(
        verdict("git push -u origin fix/retry-policy"),
        Outcome::Allow
    );
    assert_eq!(verdict("git push"), Outcome::Allow, "bare push from it");
    assert_eq!(
        verdict("git push --force-with-lease=fix/retry-policy origin fix/retry-policy"),
        Outcome::Allow
    );
    assert_eq!(
        verdict(&format!("git push origin sandbox/{ID}/02-client-retries")),
        Outcome::Allow
    );
    assert_eq!(verdict("git push origin fix/other"), Outcome::Stop);
    assert_eq!(verdict("git push origin main"), Outcome::Stop);
    assert_eq!(
        verdict("git push --force-with-lease origin fix/other"),
        Outcome::Stop
    );
    // A base that was somehow named is still refused.
    let odd = Context {
        plan_branches: vec!["main".to_owned(), "develop".to_owned()],
        base: Some("develop".to_owned()),
        ..ctx.clone()
    };
    assert_eq!(
        classify_command("git push origin main", &odd).outcome,
        Outcome::Stop
    );
    assert_eq!(
        classify_command("git push origin develop", &odd).outcome,
        Outcome::Stop
    );
}

#[test]
fn sbx_pr_stacks_on_the_plans_branches() {
    let _g = SERIAL.lock();
    let w = World::with_plan(&prefixed().replace(
        "its defaults\n",
        "its defaults -> branch docs/http-retries\n",
    ));
    w.three();
    let one = w.remote_sha("feature/retry/01-retry-policy");
    let two = w.remote_sha("feature/retry/02-client-retries");
    let three = w.remote_sha("docs/http-retries");
    assert_eq!(w.sha(&format!("{two}~1")), one);
    assert_eq!(w.sha(&format!("{three}~1")), two);
    let creates: Vec<String> = w
        .calls()
        .into_iter()
        .filter(|c| c.starts_with("pr create"))
        .collect();
    assert_eq!(
        creates[2],
        "pr create num= base=feature/retry/02-client-retries head=docs/http-retries"
    );
    assert!(w.body(103).contains("Branch `docs/http-retries`"));
    let r = w.record();
    assert_eq!(r.prs[0].branch, "feature/retry/01-retry-policy");
    assert_eq!(r.prs[1].base, "feature/retry/01-retry-policy");
    assert!(w.ok(&["status"]).contains("docs/http-retries: draft #103"));
    // A fix on 01, then restack, moves the plan-named branches.
    w.ok(&["start", "01-retry-policy"]);
    w.commit("fix.rs", "fix");
    let said = w.ok(&["restack"]);
    assert!(said.contains("restacked 2"), "{said}");
    let new_one = w.remote_sha("feature/retry/01-retry-policy");
    assert_eq!(w.sha("feature/retry/02-client-retries~1"), new_one);
}
