//! Tests for the GitHub-data side of the cache: PR lists, detail
//! bundles, diffs and sync stamps.
#![allow(clippy::unwrap_used)]

use crate::test_fixtures::{repo, sample_pr};
use crate::Cache;
use tandem_core::github::{PrDetail, PrState, RepoRef};

#[test]
fn roundtrips_pull_requests() {
    let mut cache = Cache::open_in_memory().unwrap();
    let repo = RepoRef::parse("o/r").unwrap();
    cache
        .put_pull_requests(
            &repo,
            &[
                sample_pr(&repo, 1, PrState::Open),
                sample_pr(&repo, 2, PrState::Open),
            ],
        )
        .unwrap();

    let got = cache.get_pull_requests(&repo).unwrap();
    assert_eq!(got.len(), 2);
    assert!(cache
        .last_synced(&format!("prs:{}", repo.slug()))
        .unwrap()
        .is_some());

    // replace semantics: a new put wins wholesale
    cache
        .put_pull_requests(&repo, &[sample_pr(&repo, 3, PrState::Open)])
        .unwrap();
    let got = cache.get_pull_requests(&repo).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].number, 3);
}

#[test]
fn diff_cache_keyed_by_sha() {
    let cache = Cache::open_in_memory().unwrap();
    let repo = RepoRef::parse("o/r").unwrap();
    cache.put_diff(&repo, 1, "sha1", "+ raw", &[]).unwrap();
    assert!(cache.get_diff(&repo, 1, "sha1").unwrap().is_some());
    assert!(cache.get_diff(&repo, 1, "sha2").unwrap().is_none());
    assert_eq!(
        cache.get_raw_diff(&repo, 1, "sha1").unwrap().unwrap(),
        "+ raw"
    );
}

#[test]
fn appending_a_page_merges_without_dropping_earlier_rows() {
    let mut cache = Cache::open_in_memory().unwrap();
    let repo = repo();
    cache
        .put_pull_requests(&repo, &[sample_pr(&repo, 1, PrState::Open)])
        .unwrap();
    let mut renamed = sample_pr(&repo, 1, PrState::Open);
    renamed.title = "renamed".into();
    cache
        .append_pull_requests(&repo, &[renamed, sample_pr(&repo, 2, PrState::Open)])
        .unwrap();
    let mut got = cache.get_pull_requests(&repo).unwrap();
    got.sort_by_key(|pr| pr.number);
    let titles: Vec<_> = got.iter().map(|pr| pr.title.as_str()).collect();
    assert_eq!(titles, ["renamed", "PR 2"]);
    // Other repos are untouched.
    let other = RepoRef::parse("o/other").unwrap();
    assert!(cache.get_pull_requests(&other).unwrap().is_empty());
}

#[test]
fn pr_detail_round_trips_and_is_none_until_synced() {
    let cache = Cache::open_in_memory().unwrap();
    let repo = repo();
    assert!(cache.get_pr_detail(&repo, 5).unwrap().is_none());
    let detail = PrDetail {
        pull_request: sample_pr(&repo, 5, PrState::Open),
        checks: vec![],
        reviews: vec![],
        comments: vec![],
        review_bodies: vec![],
        review_threads: vec![],
    };
    cache.put_pr_detail(&repo, &detail).unwrap();
    let got = cache.get_pr_detail(&repo, 5).unwrap().unwrap();
    assert_eq!(got.pull_request.number, 5);
    assert_eq!(got.pull_request.title, "PR 5");
}

#[test]
fn a_key_never_synced_has_no_timestamp_and_a_corrupt_one_errors() {
    let cache = Cache::open_in_memory().unwrap();
    assert!(cache.last_synced("prs:o/r").unwrap().is_none());
    cache
        .conn
        .execute(
            "INSERT INTO meta (key, value) VALUES ('synced:k', 'yesterday')",
            [],
        )
        .unwrap();
    let err = cache.last_synced("k").unwrap_err();
    assert!(err.to_string().contains("bad timestamp in meta"), "{err}");
}

#[test]
fn opening_creates_missing_parent_dirs_and_read_only_needs_the_file() {
    let dir = std::env::temp_dir().join(format!("tandem-store-{}", uuid::Uuid::new_v4()));
    let path = dir.join("nested").join("cache.db");
    drop(Cache::open(&path).unwrap());
    assert!(path.exists());
    let missing = dir.join("absent.db");
    let err = Cache::open_read_only(&missing).unwrap_err();
    assert!(matches!(err, tandem_core::TandemError::Cache(_)), "{err}");
    std::fs::remove_dir_all(dir).ok();
}
