//! The stack's pure parts: reading the plan, `stack.json`, PR titles and
//! the stack table in each PR body.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use beagle_sandbox_policy::stack::{
    body, branch, check_pid1, id_in_environ, pr_number, valid_id, valid_name, Plan, Pr, Record,
};

const PLAN: &str = include_str!("../../../examples/plan.md");

#[test]
fn reads_the_example_plan() {
    let plan = Plan::parse(PLAN).unwrap();
    assert_eq!(plan.title, "fix-retry");
    assert_eq!(plan.repo.as_deref(), Some("acme/widgets"));
    assert_eq!(plan.base, "main");
    let names: Vec<&str> = plan.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["01-retry-policy", "02-client-retries", "03-docs"]);
    assert!(plan.entries[2]
        .scope
        .starts_with("`docs/http.md` describes"));
    assert_eq!(plan.index("02-client-retries"), Some(1));
    assert_eq!(plan.index("04-nope"), None);
}

#[test]
fn reads_other_repo_shapes() {
    let text = PLAN.replace("acme/widgets, base main", "`me/tool` (base: release/2.x)");
    let plan = Plan::parse(&text).unwrap();
    assert_eq!(plan.repo.as_deref(), Some("me/tool"));
    assert_eq!(plan.base, "release/2.x");
}

#[test]
fn refuses_bad_plans() {
    let no_base = PLAN.replace("acme/widgets, base main", "acme/widgets");
    assert!(Plan::parse(&no_base).unwrap_err().contains("base"));
    let bad_base = PLAN.replace("base main", "base `x;rm`");
    assert!(Plan::parse(&bad_base).is_err());
    let out_of_order = PLAN.replace("- 02-client-retries:", "- 03-client-retries:");
    assert!(Plan::parse(&out_of_order)
        .unwrap_err()
        .contains("expected PR 02"));
    let bad_slug = PLAN.replace("- 03-docs:", "- 03-Docs:");
    assert!(Plan::parse(&bad_slug).is_err());
    let none = PLAN.replace("## PRs", "## Other");
    assert!(Plan::parse(&none).unwrap_err().contains("no ## PRs"));
}

#[test]
fn titles_are_numbered_and_capped() {
    let mut plan = Plan::parse(PLAN).unwrap();
    assert!(plan.pr_title(0).starts_with("[01/03] a `RetryPolicy` type"));
    plan.entries[1].scope = "x".repeat(300);
    assert_eq!(plan.pr_title(1).chars().count(), 120);
}

#[test]
fn ids_and_branches() {
    assert!(valid_id("fix-retry-3f9a"));
    assert!(!valid_id(""));
    assert!(!valid_id("a/b"));
    assert!(!valid_id("../x"));
    assert!(!valid_id("-x"));
    assert_eq!(branch("x-1", "01-a"), "sandbox/x-1/01-a");
}

#[test]
fn pr_numbers_from_urls() {
    assert_eq!(
        pr_number("https://github.com/acme/widgets/pull/101"),
        Some(101)
    );
    assert_eq!(
        pr_number("https://github.com/acme/widgets/pull/7/\n"),
        Some(7)
    );
    assert_eq!(pr_number("https://github.com/acme/widgets/issues/7"), None);
    assert_eq!(pr_number(""), None);
}

fn opened(plan: &Plan) -> Record {
    let mut r = Record::default();
    for (i, n) in [(1, 101u64), (0, 100)] {
        let name = plan.entries[i].name.clone();
        let pr = r.entry(plan, "fix-3f9a", &name);
        pr.number = Some(n);
        pr.url = Some(format!("https://github.com/acme/widgets/pull/{n}"));
    }
    r
}

#[test]
fn the_record_keeps_plan_order_and_round_trips() {
    let plan = Plan::parse(PLAN).unwrap();
    let mut r = opened(&plan);
    let names: Vec<&str> = r.prs.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["01-retry-policy", "02-client-retries"]);
    assert_eq!(r.prs[0].base, "main");
    assert_eq!(r.prs[1].base, "sandbox/fix-3f9a/01-retry-policy");
    assert_eq!(r.prs[1].branch, "sandbox/fix-3f9a/02-client-retries");
    r.sandbox = "fix-3f9a".into();
    r.base = "main".into();
    r.prs[0].base_sha = Some("abc\"def".into());
    let back = Record::parse(&r.to_json()).unwrap();
    assert_eq!(back, r);
    assert_eq!(
        Record::parse("{}").unwrap(),
        Record::default(),
        "an empty file is an empty stack"
    );
    assert!(Record::parse("{").is_err());
}

#[test]
fn the_body_has_the_title_scope_and_stack_with_this_pr_marked() {
    let plan = Plan::parse(PLAN).unwrap();
    let r = opened(&plan);
    let b = body(&plan, &r, "fix-3f9a", 1);
    assert!(b.starts_with("**Plan:** fix-retry (sandbox `fix-3f9a`)"));
    assert!(b.contains("## This PR\n\n`02-client-retries`: `Client::send` retries"));
    assert!(b.contains("| | `main` | the base branch |"));
    assert!(b.contains("| 01 | [#100](https://github.com/acme/widgets/pull/100) |"));
    assert!(
        b.contains("| **02 →** | **[#101](https://github.com/acme/widgets/pull/101) (this PR)** |")
    );
    assert!(b.contains("| 03 | not opened yet |"));
    assert!(b.contains("Branch `sandbox/fix-3f9a/02-client-retries`"));
    // Before it is opened, its own row has no link yet.
    let first = body(&plan, &Record::default(), "fix-3f9a", 0);
    assert!(first.contains("| **01 →** | **this PR** |"));
}

#[test]
fn table_cells_stay_one_cell() {
    let mut plan = Plan::parse(PLAN).unwrap();
    plan.entries[0].scope = "a | b".into();
    let b = body(&plan, &Record::default(), "x", 1);
    assert!(b.contains("| 01 | not opened yet | a \\| b |"));
    assert_eq!(Pr::default().number, None);
}

#[test]
fn a_name_needs_its_number_and_slug() {
    assert!(valid_name("01-retry"));
    assert!(!valid_name("01"));
    assert!(!valid_name("1-retry"));
    assert!(!valid_name("01-"));
}

#[test]
fn an_untitled_plan_is_named_by_its_sandbox_in_the_body() {
    let plan = Plan::parse(&PLAN.replace("title = \"fix-retry\"\n", "")).unwrap();
    assert_eq!(plan.title, "");
    let text = body(&plan, &Record::default(), "fix-3f9a", 0);
    assert!(
        text.starts_with("**Plan:** fix-3f9a (sandbox `fix-3f9a`)"),
        "{text}"
    );
}

#[test]
fn an_entry_outside_the_plan_gets_a_sandbox_branch_on_the_base() {
    let plan = Plan::parse(PLAN).unwrap();
    let mut record = Record::default();
    let pr = record.entry(&plan, "fix-3f9a", "09-extra").clone();
    assert_eq!(pr.branch, "sandbox/fix-3f9a/09-extra");
    assert_eq!(pr.base, "main");
}

#[test]
fn reads_the_id_from_an_environment_block() {
    let raw = b"PATH=/bin\0BEAGLE_SANDBOX_ID=fix-3f9a\0\xff\xfe\0HOME=/root";
    assert_eq!(id_in_environ(raw), Some("fix-3f9a".to_owned()));
    assert_eq!(id_in_environ(b"PATH=/bin\0HOME=/root"), None);
}

#[test]
fn the_id_must_match_pid_1s() {
    assert_eq!(check_pid1("fix-3f9a", None), Ok(()));
    assert_eq!(check_pid1("fix-3f9a", Some("fix-3f9a".to_owned())), Ok(()));
    assert_eq!(
        check_pid1("fix-3f9a", Some("other-0000".to_owned())),
        Err("BEAGLE_SANDBOX_ID is fix-3f9a, but this sandbox is other-0000".to_owned())
    );
}
