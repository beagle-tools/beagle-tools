// Tests panic on a broken fixture; that is the failure mode we want.
#![allow(clippy::unwrap_used, clippy::panic)]

use super::*;
use crate::state::{self, Stage};
use beagle_utils::events::{self, Record};
use tandem_core::diff_parse::parse_unified_diff;

const DIFF: &str = "diff --git a/a.rs b/a.rs
--- a/a.rs
+++ b/a.rs
@@ -1,2 +1,2 @@
 keep
-old
+new
";

fn running(cache: &Cache, run_id: &str) {
    let repo = RepoRef::parse("o/r").unwrap();
    let files = parse_unified_diff(DIFF).unwrap();
    cache.put_diff(&repo, 7, "sha1", DIFF, &files).unwrap();
    cache
        .put_agent_run(&AgentRun {
            run_id: run_id.into(),
            agent_name: "claude".into(),
            repo_slug: "o/r".into(),
            pr_number: 7,
            head_sha: "sha1".into(),
            status: RunStatus::Running,
            started_at: Utc::now(),
            finished_at: None,
            log_path: String::new(),
            comment_count: 0,
            purpose: PURPOSE.into(),
            target_comment_id: None,
            error: None,
        })
        .unwrap();
}

const COMMENT: &str = r#"{"type":"tandem_comment","path":"a.rs","line":2,"severity":"issue","tag":"duplicate","body":"bug","suggestion":"fixed","context":"history","duplicate_of":"@bot https://x"}"#;

/// [`COMMENT`] at severity `severity`.
fn at(severity: &str) -> String {
    COMMENT.replace(
        r#""severity":"issue""#,
        &format!(r#""severity":"{severity}""#),
    )
}

#[test]
fn a_review_loads_once_with_its_history_replies() {
    let cache = Cache::open_in_memory().unwrap();
    running(&cache, "r1");
    let text = format!(
        "{}\n{}\n{}\n",
        r#"{"type":"tandem_verdict","verdict":"not-mergeable","reason":"a bug"}"#,
        r###"{"type":"tandem_summary","body":"## What is the problem\nX"}"###,
        at("blocker"),
    );
    assert_eq!(ingest(&cache, "r1", &text, None).unwrap(), 1);

    let repo = RepoRef::parse("o/r").unwrap();
    let comments = cache.list_comments(&repo, 7).unwrap();
    assert_eq!(comments.len(), 2);
    let root = comments.iter().find(|c| c.parent_id.is_none()).unwrap();
    let reply = comments.iter().find(|c| c.parent_id.is_some()).unwrap();
    assert_eq!(reply.parent_id.as_deref(), Some(root.id.as_str()));
    assert_eq!(root.suggestion.as_deref(), Some("fixed"));
    assert!(reply
        .body
        .starts_with("**Duplicate of** @bot https://x\n\nhistory"));

    let summary = cache.get_pr_summary(&repo, 7).unwrap().unwrap();
    assert_eq!(
        Verdict::from_summary(&summary.body),
        Some(Verdict::NotMergeable)
    );
    assert!(summary.body.contains("## What is the problem"));

    let run = cache.get_agent_run("r1").unwrap().unwrap();
    assert_eq!(run.status, RunStatus::Succeeded);
    assert_eq!(run.comment_count, 1);
    assert!(matches!(
        ingest(&cache, "r1", &text, None),
        Err(IngestError::Run(_))
    ));
}

#[test]
fn a_re_review_keeps_the_summary_and_swaps_the_verdict() {
    let cache = Cache::open_in_memory().unwrap();
    running(&cache, "r1");
    let first = format!(
        "{}\n{}\n{}",
        r#"{"type":"tandem_verdict","verdict":"not-mergeable","reason":"a bug"}"#,
        r#"{"type":"tandem_summary","body":"the story"}"#,
        at("blocker"),
    );
    ingest(&cache, "r1", &first, None).unwrap();
    running(&cache, "r2");
    let second = r#"{"type":"tandem_verdict","verdict":"mergeable","reason":"fixed"}"#;
    ingest(&cache, "r2", second, None).unwrap();
    let repo = RepoRef::parse("o/r").unwrap();
    let body = cache.get_pr_summary(&repo, 7).unwrap().unwrap().body;
    assert_eq!(body, "**Mergeable** — fixed\n\nthe story");
}

#[test]
fn a_bad_review_writes_nothing() {
    let cache = Cache::open_in_memory().unwrap();
    running(&cache, "r1");
    let errors = match ingest(&cache, "r1", COMMENT, None) {
        Err(IngestError::Review(errors)) => errors,
        other => panic!("{other:?}"),
    };
    assert!(errors.iter().any(|e| e.contains("tandem_verdict")));
    let repo = RepoRef::parse("o/r").unwrap();
    assert!(cache.list_comments(&repo, 7).unwrap().is_empty());
    assert_eq!(
        cache.get_agent_run("r1").unwrap().unwrap().status,
        RunStatus::Running
    );
}

#[test]
fn fail_marks_the_run() {
    let cache = Cache::open_in_memory().unwrap();
    running(&cache, "r1");
    fail(&cache, "r1", "timed out", None).unwrap();
    let run = cache.get_agent_run("r1").unwrap().unwrap();
    assert_eq!(run.status, RunStatus::Failed);
    assert_eq!(run.error.as_deref(), Some("timed out"));
}

/// The records in the tandem spool under `dir`.
fn pushed(dir: &Path) -> Vec<Record> {
    let Ok(text) = std::fs::read_to_string(events::spool(dir, push::TOOL)) else {
        return Vec::new();
    };
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn ingest_pushes_one_review_ready_record_and_a_refused_one_pushes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("events");
    let cache = Cache::open_in_memory().unwrap();
    running(&cache, "r1");
    assert!(ingest(&cache, "r1", COMMENT, Some(&dir)).is_err());
    assert!(pushed(&dir).is_empty(), "a bad review pushes nothing");

    let text = format!(
        "{}\n{}\n{COMMENT}\n",
        r#"{"type":"tandem_verdict","verdict":"mergeable-with-suggestions","reason":"nits"}"#,
        r#"{"type":"tandem_summary","body":"the story"}"#,
    );
    ingest(&cache, "r1", &text, Some(&dir)).unwrap();
    assert!(ingest(&cache, "r1", &text, Some(&dir)).is_err());
    let records = pushed(&dir);
    assert_eq!(records.len(), 1, "{records:?}");
    let r = &records[0];
    assert_eq!(
        (r.tool.as_str(), r.kind.as_str()),
        ("tandem", "review_ready")
    );
    assert_eq!(r.title, "Tandem · o/r#7");
    assert_eq!(r.body, "Mergeable with suggestions · 1 comment");
    assert_eq!(r.task.as_deref(), Some("r1"));
    assert_eq!(r.link, "beagle://tandem/o/r/7");
}

#[test]
fn fail_pushes_one_review_failed_record_with_the_errors_first_line() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("events");
    let cache = Cache::open_in_memory().unwrap();
    assert!(fail(&cache, "nope", "x", Some(&dir)).is_err());
    assert!(pushed(&dir).is_empty(), "an unknown run pushes nothing");

    running(&cache, "r1");
    fail(&cache, "r1", "gate failed: cargo test\n…", Some(&dir)).unwrap();
    let records = pushed(&dir);
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(records[0].kind, "review_failed");
    assert_eq!(records[0].body, "gate failed: cargo test");
}

#[test]
fn a_pr_that_cannot_be_fetched_fails_its_run_and_pushes_review_failed() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("events");
    let cache = Cache::open_in_memory().unwrap();
    running(&cache, "r1");
    let run = cache.get_agent_run("r1").unwrap().unwrap();
    unfetched(
        &cache,
        run,
        "job1",
        "could not fetch o/r#7: 404",
        Some(&dir),
    )
    .unwrap();
    let run = cache.get_agent_run("r1").unwrap().unwrap();
    assert_eq!(run.status, RunStatus::Failed);
    assert_eq!(run.error.as_deref(), Some("could not fetch o/r#7: 404"));
    let records = pushed(&dir);
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(records[0].kind, "review_failed");
    assert_eq!(records[0].body, "could not fetch o/r#7: 404");
}

/// A job for o/r#7, claimed into the running `run_id`, as `claim` leaves it.
fn claimed(cache: &Cache, run_id: &str) {
    cache.enqueue_review("o/r", 7, None, "test").unwrap();
    let job = cache.claim_review_job().unwrap().unwrap();
    running(cache, run_id);
    cache
        .finish_review_job(&job.id, Some(run_id), None)
        .unwrap();
}

/// Ingests `verdict` with `comments` into a fresh queue; returns the PR's
/// stage and the one record pushed.
fn outcome(verdict: &str, comments: &[String]) -> (Stage, Record) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("events");
    let cache = Cache::open_in_memory().unwrap();
    claimed(&cache, "r1");
    let mut text = format!(
        r#"{{"type":"tandem_verdict","verdict":"{verdict}","reason":"why"}}
{{"type":"tandem_summary","body":"the story"}}"#
    );
    for c in comments {
        text.push('\n');
        text.push_str(c);
    }
    ingest(&cache, "r1", &text, Some(&dir)).unwrap();
    let mut records = pushed(&dir);
    assert_eq!(records.len(), 1, "{records:?}");
    (state::rows(&cache).unwrap()[0].stage, records.remove(0))
}

#[test]
fn an_lgtm_review_is_done_at_once_and_pushes_lgtm() {
    let (stage, r) = outcome("mergeable", &[]);
    assert_eq!(stage, Stage::Done, "an LGTM never waits to be reviewed");
    assert_eq!(
        (r.kind.as_str(), r.subtitle.as_str()),
        ("review_lgtm", "✔ LGTM")
    );
    assert_eq!(r.body, "Mergeable · nothing to review");
    assert_eq!(r.link, "beagle://tandem/o/r/7");
}

#[test]
fn info_only_comments_are_still_lgtm_and_stay_on_the_review() {
    let (stage, r) = outcome("mergeable", &[at("info")]);
    assert_eq!(stage, Stage::Done);
    assert_eq!(r.kind, "review_lgtm");
    assert_eq!(r.body, "Mergeable · 1 info note");
}

#[test]
fn a_suggestion_keeps_the_review_waiting_for_you() {
    for verdict in ["mergeable", "mergeable-with-suggestions"] {
        let (stage, r) = outcome(verdict, &[at("info"), at("suggestion")]);
        assert_eq!(stage, Stage::Ready, "{verdict}");
        assert_eq!(r.kind, "review_ready", "{verdict}");
    }
    let (stage, r) = outcome("not-mergeable", &[at("blocker")]);
    assert_eq!((stage, r.kind.as_str()), (Stage::Ready, "review_ready"));
}

#[test]
fn a_verdict_that_contradicts_its_comments_loads_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("events");
    let cache = Cache::open_in_memory().unwrap();
    claimed(&cache, "r1");
    let text = format!(
        "{}\n{}\n{}",
        r#"{"type":"tandem_verdict","verdict":"mergeable","reason":"fine"}"#,
        r#"{"type":"tandem_summary","body":"the story"}"#,
        at("blocker"),
    );
    let errors = match ingest(&cache, "r1", &text, Some(&dir)) {
        Err(IngestError::Review(errors)) => errors,
        other => panic!("{other:?}"),
    };
    assert!(errors[0].contains("blocker"), "{errors:?}");
    let repo = RepoRef::parse("o/r").unwrap();
    assert!(cache.list_comments(&repo, 7).unwrap().is_empty());
    assert!(cache.get_pr_summary(&repo, 7).unwrap().is_none());
    assert!(pushed(&dir).is_empty(), "a refused review pushes nothing");
    assert_eq!(state::rows(&cache).unwrap()[0].stage, Stage::Reviewing);
}
