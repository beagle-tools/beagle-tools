//! The watcher's PR check (`watch/pr_state.rs`): a waiting task whose
//! wait reason names `PR #n` gets one status line when the PR merges or
//! goes green, asked at most every 5 minutes, as the repo's login.

use std::collections::BTreeSet;

use super::lead::H;
use super::repo_identity::harness;
use crate::lead::gh_user::with_token;
use crate::lead::Actor;
use crate::ports::ScoutRow;
use crate::watch::pr_state::ASK_EVERY;
use crate::watch::reports::Reports;

const GH: &str = "/opt/fake/bin/gh";
const GREEN: &str = r#"{"state":"OPEN","mergedAt":null,"statusCheckRollup":[
    {"__typename":"CheckRun","status":"COMPLETED","conclusion":"SUCCESS"},
    {"__typename":"CheckRun","status":"COMPLETED","conclusion":"SKIPPED"},
    {"__typename":"StatusContext","state":"SUCCESS"}]}"#;
const MERGED: &str =
    r#"{"state":"MERGED","mergedAt":"2026-12-11T15:31:00Z","statusCheckRollup":[]}"#;

/// A manager and alpha's lead (a clone of acme/widgets whose rule file
/// names `your-login`) running, and alpha's scout log saying `04-b`
/// waits on `PR #12`.
fn setup() -> (H, ScoutRow) {
    let h = harness("gh_user = \"your-login\"", &["your-login"]);
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    h.start("alpha").unwrap();
    let dir = h.fx.path("scout-alpha");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("log.md"),
        "- **2026-12-11 15:00 UTC** `04-b` waiting: on review\n\
         - **2026-12-11 15:31 UTC** `03-a` waiting: PR #99 ships first\n\
         - **2026-12-11 15:32 UTC** `04-b` waiting: CI on PR #12 (then PR #13)\n",
    )
    .unwrap();
    let row = ScoutRow {
        id: "alpha".to_owned(),
        status: "active".to_owned(),
        tasks_closed: 3,
        tasks_total: 9,
        waiting: vec!["04-b".to_owned()],
        dir,
        ..ScoutRow::default()
    };
    (h, row)
}

fn check(h: &H, r: &mut Reports, row: &ScoutRow) -> Vec<String> {
    let leads: BTreeSet<String> = ["alpha".to_owned()].into();
    let now = h.world.borrow().clock;
    h.run(Actor::Watcher, |c| {
        r.check(c, std::slice::from_ref(row), &leads, now)
    })
}

fn pr(h: &H, json: &str) {
    h.world.borrow_mut().gh_prs.insert(12, json.to_owned());
}

fn later(h: &H) {
    h.world.borrow_mut().clock += ASK_EVERY;
}

/// The `pr view` calls gh got.
fn asks(h: &H) -> Vec<Vec<String>> {
    h.world
        .borrow()
        .gh_runs
        .iter()
        .filter(|a| a.windows(2).any(|w| w == ["pr", "view"]))
        .cloned()
        .collect()
}

fn told(h: &H) -> Vec<String> {
    h.typed()
        .into_iter()
        .filter(|t| t.starts_with("[crew] status:"))
        .collect()
}

#[test]
fn a_green_then_merged_pr_is_told_once_each() {
    let (h, row) = setup();
    let mut r = Reports::default();
    pr(&h, GREEN);
    check(&h, &mut r, &row);
    let plain = [
        GH,
        "pr",
        "view",
        "12",
        "--repo",
        "acme/widgets",
        "--json",
        "state,mergedAt,statusCheckRollup",
    ]
    .map(str::to_owned)
    .to_vec();
    assert_eq!(
        asks(&h),
        vec![with_token(plain, Some(("your-login".into(), GH.into())))],
        "the first PR number in the newest wait reason, as the repo's login"
    );
    assert_eq!(
        told(&h),
        [
            "[crew] status: alpha 04-b: PR #12 is green. Tell the user in one line; nudge an \
          idle lead or check its PR."
        ]
    );

    check(&h, &mut r, &row);
    assert_eq!(asks(&h).len(), 1, "not asked again within 5 minutes");
    later(&h);
    check(&h, &mut r, &row);
    assert_eq!(asks(&h).len(), 2);
    assert_eq!(told(&h).len(), 1, "green is told once");

    pr(&h, MERGED);
    later(&h);
    check(&h, &mut r, &row);
    assert_eq!(told(&h).len(), 2);
    assert!(told(&h)[1].contains("alpha 04-b: PR #12 is merged"));
    later(&h);
    check(&h, &mut r, &row);
    assert_eq!(asks(&h).len(), 3, "a merged PR is never asked about again");
    assert_eq!(told(&h).len(), 2);
}

#[test]
fn pending_failing_or_no_checks_and_errors_tell_nothing() {
    let (h, row) = setup();
    let mut r = Reports::default();
    let mut logs = Vec::new();
    for json in [
        r#"{"state":"OPEN","statusCheckRollup":[{"conclusion":"SUCCESS"},
            {"status":"IN_PROGRESS","conclusion":""}]}"#,
        r#"{"state":"OPEN","statusCheckRollup":[{"conclusion":"FAILURE"}]}"#,
        r#"{"state":"OPEN","statusCheckRollup":[{"state":"PENDING"}]}"#,
        r#"{"state":"OPEN","statusCheckRollup":[]}"#,
        r#"{"state":"CLOSED","statusCheckRollup":null}"#,
        "not json",
    ] {
        pr(&h, json);
        logs.extend(check(&h, &mut r, &row));
        later(&h);
    }
    h.world.borrow_mut().gh_prs.clear();
    logs.extend(check(&h, &mut r, &row));
    assert_eq!(asks(&h).len(), 7, "one ask per 5 minutes");
    assert_eq!(told(&h), Vec::<String>::new());
    let errors: Vec<&String> = logs.iter().filter(|l| l.starts_with("pr state:")).collect();
    assert_eq!(errors.len(), 2, "{logs:?}");
    assert!(
        errors[1].contains("alpha PR #12: no pull requests found"),
        "{logs:?}"
    );
}

#[test]
fn a_task_not_waiting_or_with_no_pr_is_not_asked_about() {
    let (h, row) = setup();
    let mut r = Reports::default();
    pr(&h, GREEN);
    let working = ScoutRow {
        waiting: Vec::new(),
        working: vec!["04-b".to_owned()],
        ..row.clone()
    };
    check(&h, &mut r, &working);
    let no_pr = ScoutRow {
        waiting: vec!["05-c".to_owned()],
        ..row
    };
    check(&h, &mut r, &no_pr);
    assert_eq!(asks(&h), Vec::<Vec<String>>::new());
    let told = told(&h);
    assert!(!told.iter().any(|t| t.contains("PR #")), "{told:?}");
}
