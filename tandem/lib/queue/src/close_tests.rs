// Tests panic on a broken fixture; that is the failure mode we want.
#![allow(clippy::unwrap_used)]

use chrono::Utc;
use tandem_cache::{Cache, ReviewStore, ReviewTriage};
use tandem_core::agent::{AgentRun, RunStatus};

use super::*;

fn pr(n: u64) -> PrRef {
    PrRef::parse(&format!("o/r#{n}")).unwrap()
}

fn row(cache: &Cache, n: u64) -> state::Row {
    state::rows(cache)
        .unwrap()
        .into_iter()
        .find(|r| r.pr.number == n)
        .unwrap()
}

/// `o/r#n` reviewed by the agent and waiting for you.
fn ready(cache: &Cache, n: u64) {
    cache.enqueue_review("o/r", n, None, "tui").unwrap();
    let job = cache.claim_review_job().unwrap().unwrap();
    let run_id = format!("r{n}");
    cache
        .put_agent_run(&AgentRun {
            run_id: run_id.clone(),
            agent_name: "claude".into(),
            repo_slug: "o/r".into(),
            pr_number: n,
            head_sha: "s".into(),
            status: RunStatus::Succeeded,
            started_at: Utc::now(),
            finished_at: Some(Utc::now()),
            log_path: String::new(),
            comment_count: 0,
            purpose: "pr review".into(),
            target_comment_id: None,
            error: None,
        })
        .unwrap();
    cache
        .finish_review_job(&job.id, Some(&run_id), None)
        .unwrap();
}

#[test]
fn closing_a_ready_review_dismisses_it_with_the_reason() {
    let cache = Cache::open_in_memory().unwrap();
    ready(&cache, 1);
    assert_eq!(row(&cache, 1).stage, Stage::Ready);

    let closed = close(&cache, &pr(1), Some("merged upstream")).unwrap();
    assert_eq!(closed, Closed::Now);
    let r = row(&cache, 1);
    assert_eq!(r.stage, Stage::Dismissed);
    assert_eq!(r.dismiss_reason.as_deref(), Some("merged upstream"));
    assert!(r.dismissed_at.is_some());
}

#[test]
fn closing_a_queued_review_keeps_reviewers_from_claiming_it() {
    let cache = Cache::open_in_memory().unwrap();
    cache.enqueue_review("o/r", 2, None, "tui").unwrap();
    close(&cache, &pr(2), None).unwrap();
    assert_eq!(row(&cache, 2).stage, Stage::Dismissed);
    assert!(cache.claim_review_job().unwrap().is_none());
}

#[test]
fn closing_twice_changes_nothing() {
    let cache = Cache::open_in_memory().unwrap();
    ready(&cache, 3);
    close(&cache, &pr(3), Some("first")).unwrap();
    let before = row(&cache, 3);
    assert_eq!(
        close(&cache, &pr(3), Some("second")).unwrap(),
        Closed::Already
    );
    let after = row(&cache, 3);
    assert_eq!(after.stage, Stage::Dismissed);
    assert_eq!(after.dismiss_reason.as_deref(), Some("first"));
    assert_eq!(after.dismissed_at, before.dismissed_at);
}

#[test]
fn a_pr_never_queued_is_an_error() {
    let cache = Cache::open_in_memory().unwrap();
    ready(&cache, 4);
    let err = close(&cache, &pr(5), None).unwrap_err().to_string();
    assert!(err.contains("o/r#5 is not in the review queue"), "{err}");
}

#[test]
fn queueing_it_again_brings_it_back() {
    let cache = Cache::open_in_memory().unwrap();
    ready(&cache, 6);
    close(&cache, &pr(6), Some("stale")).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    crate::jobs::add(&cache, &pr(6), "cli").unwrap();
    let r = row(&cache, 6);
    assert_eq!(r.stage, Stage::Queued);
    assert_eq!((r.dismissed_at, r.dismiss_reason), (None, None));
    // And it can be closed again.
    assert_eq!(close(&cache, &pr(6), None).unwrap(), Closed::Now);
}

#[test]
fn dismissed_sorts_after_waiting_reviews() {
    let cache = Cache::open_in_memory().unwrap();
    ready(&cache, 7);
    ready(&cache, 8);
    close(&cache, &pr(7), None).unwrap();
    let order: Vec<u64> = state::rows(&cache)
        .unwrap()
        .iter()
        .map(|r| r.pr.number)
        .collect();
    assert_eq!(order, vec![8, 7]);
}

#[test]
fn list_shows_the_stage_and_reason() {
    let cache = Cache::open_in_memory().unwrap();
    ready(&cache, 9);
    close(&cache, &pr(9), Some("approved by others")).unwrap();
    let line = crate::list_line(&row(&cache, 9));
    assert!(line.starts_with("dismissed"), "{line}");
    assert!(line.contains("o/r#9"), "{line}");
    assert!(line.ends_with("(approved by others)"), "{line}");

    let json = crate::read::queue(&cache).unwrap();
    let pr = &json["prs"][0];
    assert_eq!(pr["stage"], "dismissed");
    assert_eq!(pr["dismiss_reason"], "approved by others");
    assert!(pr["dismissed_at"].as_str().unwrap().ends_with('Z'));
}
