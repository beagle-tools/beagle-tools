//! Tests for PR retention: the purge deadline, archiving and forgetting.
#![allow(clippy::unwrap_used)]

use super::*;
use crate::test_fixtures::{repo, sample_pr};
use tandem_core::github::PrState;

fn utc(year: i32, month: u32, day: u32, hour: u32, min: u32, sec: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(year, month, day, hour, min, sec)
        .unwrap()
}

#[test]
fn deadline_is_est_eod_three_days_out_in_winter() {
    // 2026-01-14 10:00 EST (15:00 UTC) → 2026-01-17 23:59:59 EST.
    let deadline = purge_deadline(utc(2026, 1, 14, 15, 0, 0));
    assert_eq!(deadline, utc(2026, 1, 18, 4, 59, 59));
}

#[test]
fn deadline_is_edt_eod_in_summer() {
    // 2026-09-16 11:00 EDT (15:00 UTC) → 2026-09-19 23:59:59 EDT,
    // an hour earlier in UTC than a fixed UTC-5 gave.
    let deadline = purge_deadline(utc(2026, 9, 16, 15, 0, 0));
    assert_eq!(deadline, utc(2026, 9, 20, 3, 59, 59));
}

#[test]
fn deadline_handles_eastern_date_rollover() {
    // 2026-09-17 03:30 UTC is still 2026-09-16 23:30 EDT, so the
    // purge lands on the 19th.
    let deadline = purge_deadline(utc(2026, 9, 17, 3, 30, 0));
    assert_eq!(deadline, utc(2026, 9, 20, 3, 59, 59));
}

#[test]
fn deadline_follows_the_switch_days() {
    // DST 2026 runs from Sun 8 March to Sun 1 November.
    // Archived in EST, purged on the first EDT day.
    assert_eq!(
        purge_deadline(utc(2026, 3, 5, 15, 0, 0)),
        utc(2026, 3, 9, 3, 59, 59)
    );
    // Archived in EDT, purged on the first EST day.
    assert_eq!(
        purge_deadline(utc(2026, 10, 29, 15, 0, 0)),
        utc(2026, 11, 2, 4, 59, 59)
    );
}

#[test]
fn purge_expired_reports_repo_and_log_path_for_checkout_cleanup() {
    use crate::ReviewStore;
    use tandem_core::agent::{AgentRun, RunStatus};

    let mut cache = Cache::open_in_memory().unwrap();
    let repo = RepoRef::parse("o/r").unwrap();
    let pr = sample_pr(&repo, 7, PrState::Merged);
    // Archived well past its 3-day deadline, so it's due for purge.
    cache
        .archive_pr(&pr, Utc::now() - Duration::days(10))
        .unwrap();
    cache
        .put_agent_run(&AgentRun {
            run_id: "run1".into(),
            agent_name: "claude".into(),
            repo_slug: repo.slug(),
            pr_number: pr.number,
            head_sha: "abc123".into(),
            status: RunStatus::Succeeded,
            started_at: Utc::now(),
            finished_at: Some(Utc::now()),
            log_path: "/tmp/tandem-test-run1/events.jsonl".into(),
            comment_count: 0,
            purpose: "pr review".into(),
            target_comment_id: None,
            error: None,
        })
        .unwrap();

    let purged = cache.purge_expired(Utc::now()).unwrap();
    assert_eq!(purged.repos, vec![(repo.slug(), pr.number)]);
    assert_eq!(
        purged.log_paths,
        vec!["/tmp/tandem-test-run1/events.jsonl".to_owned()]
    );
}

#[test]
fn archived_prs_list_newest_first_and_archiving_twice_keeps_the_first() {
    let cache = Cache::open_in_memory().unwrap();
    let repo = repo();
    let t0 = utc(2026, 1, 14, 15, 0, 0);
    cache
        .archive_pr(&sample_pr(&repo, 1, PrState::Merged), t0)
        .unwrap();
    cache
        .archive_pr(
            &sample_pr(&repo, 2, PrState::Merged),
            t0 + Duration::hours(1),
        )
        .unwrap();
    // A second archive of PR 1 is ignored: its deadline doesn't move.
    cache
        .archive_pr(
            &sample_pr(&repo, 1, PrState::Merged),
            t0 + Duration::days(9),
        )
        .unwrap();

    let listed = cache.list_archived(&repo).unwrap();
    let numbers: Vec<_> = listed.iter().map(|a| a.pull_request.number).collect();
    assert_eq!(numbers, [2, 1]);
    assert_eq!(listed[1].archived_at, t0);
    assert_eq!(listed[1].purge_after, utc(2026, 1, 18, 4, 59, 59));
}

#[test]
fn forget_pr_drops_every_row_for_that_pr_only() {
    use crate::SummaryStore;
    let mut cache = Cache::open_in_memory().unwrap();
    let repo = repo();
    cache
        .put_pull_requests(
            &repo,
            &[
                sample_pr(&repo, 1, PrState::Open),
                sample_pr(&repo, 2, PrState::Open),
            ],
        )
        .unwrap();
    cache.put_diff(&repo, 1, "sha", "+x", &[]).unwrap();
    cache
        .archive_pr(&sample_pr(&repo, 1, PrState::Merged), Utc::now())
        .unwrap();

    let forgotten = cache.forget_pr(&repo, 1).unwrap();
    assert_eq!(forgotten.repos, vec![(repo.slug(), 1)]);
    assert_eq!(forgotten.log_paths, Vec::<String>::new());
    let left: Vec<_> = cache
        .get_pull_requests(&repo)
        .unwrap()
        .iter()
        .map(|pr| pr.number)
        .collect();
    assert_eq!(left, [2]);
    assert!(cache.get_diff(&repo, 1, "sha").unwrap().is_none());
    assert!(cache.list_archived(&repo).unwrap().is_empty());
    assert!(cache.get_pr_summary(&repo, 1).unwrap().is_none());
}

#[test]
fn a_corrupt_archive_timestamp_is_an_error() {
    let cache = Cache::open_in_memory().unwrap();
    let repo = repo();
    cache
        .archive_pr(&sample_pr(&repo, 1, PrState::Merged), Utc::now())
        .unwrap();
    cache
        .conn
        .execute("UPDATE archived_prs SET purge_after = 'soon'", [])
        .unwrap();
    let err = cache.list_archived(&repo).unwrap_err();
    assert!(
        err.to_string().contains("bad timestamp in archive"),
        "{err}"
    );
}
