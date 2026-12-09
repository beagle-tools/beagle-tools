//! Tests for `push`: the records recap writes and what triggers them.
#![allow(clippy::expect_used, clippy::unwrap_used)] // panicking is the correct failure mode in tests

use time::macros::datetime;

use super::*;
use crate::comments::{Comment, ThreadKind};

fn now() -> OffsetDateTime {
    datetime!(2026-01-01 00:03:05.250 UTC)
}

pub(crate) fn pr(title: &str) -> RecapManifest {
    RecapManifest {
        repo: "acme/widgets".to_owned(),
        number: 12,
        title: title.to_owned(),
        url: "https://github.com/acme/widgets/pull/12".to_owned(),
        state: PrState::Open,
        author: Some("me".to_owned()),
        branch: None,
        base: None,
        ticket: None,
        ticket_url: None,
        additions: 1,
        deletions: 1,
        files: 1,
        created: None,
        updated: None,
        merged_at: None,
    }
}

fn id() -> RecapId {
    RecapId::new("widgets-12").unwrap()
}

fn said(id: &str, author: &str, context: bool) -> Comment {
    Comment {
        id: id.to_owned(),
        author: author.to_owned(),
        bot: false,
        context,
        created: "2026-01-01T00:00:00Z".to_owned(),
        body: "Why the new port?".to_owned(),
        url: format!("https://github.com/acme/widgets/pull/12#{id}"),
    }
}

fn thread(id: &str, comments: Vec<Comment>) -> Thread {
    Thread {
        id: id.to_owned(),
        kind: ThreadKind::Conversation,
        comments,
    }
}

#[test]
fn the_catalog_has_three_kinds_on_and_silent() {
    let kinds: Vec<_> = CATALOG
        .iter()
        .map(|k| (k.kind, k.default, k.sound))
        .collect();
    assert_eq!(
        kinds,
        [
            ("pr_closed", true, false),
            ("new_comments", true, false),
            ("ready", true, false)
        ]
    );
}

#[test]
fn a_merged_pr_names_the_pr_and_links_the_recap() {
    let r = record(
        &id(),
        &pr("Retry the uploader"),
        Event::Closed(PrState::Merged),
        now(),
    );
    assert_eq!((r.tool.as_str(), r.kind.as_str()), ("recap", "pr_closed"));
    assert_eq!(r.v, events::VERSION);
    assert_eq!(r.time, "2026-01-01T00:03:05Z");
    assert_eq!(
        (r.project.as_str(), r.project_title.as_str()),
        ("widgets-12", "Retry the uploader")
    );
    assert_eq!((r.task, r.task_title), (None, None));
    assert_eq!(r.title, "Recap · acme/widgets#12");
    assert_eq!(r.subtitle, "Retry the uploader");
    assert_eq!(r.body, "✔ Merged");
    assert_eq!(r.link, "beagle://recap/widgets-12");
    assert!(r.rex.is_none());

    let closed = record(&id(), &pr(" "), Event::Closed(PrState::Closed), now());
    assert_eq!(closed.body, "✖ Closed without merging");
    assert_eq!(
        closed.subtitle, "acme/widgets#12",
        "an untitled PR is named by its reference"
    );
}

#[test]
fn new_comments_and_ready_say_how_many_and_the_first_line() {
    let r = record(&id(), &pr("t"), Event::NewComments(3), now());
    assert_eq!(
        (r.kind.as_str(), r.body.as_str()),
        ("new_comments", "3 new comments")
    );
    assert_eq!(
        record(&id(), &pr("t"), Event::NewComments(1), now()).body,
        "1 new comment"
    );
    let r = record(
        &id(),
        &pr("t"),
        Event::Ready {
            line: " Uploads retry. ",
        },
        now(),
    );
    assert_eq!(
        (r.kind.as_str(), r.body.as_str()),
        ("ready", "Uploads retry.")
    );
}

#[test]
fn only_becoming_merged_or_closed_pushes() {
    assert!(closed(PrState::Open, PrState::Merged));
    assert!(closed(PrState::Draft, PrState::Closed));
    assert!(!closed(PrState::Merged, PrState::Merged));
    assert!(!closed(PrState::Draft, PrState::Open));
    assert!(!closed(PrState::Closed, PrState::Open));
}

#[test]
fn new_comments_counts_unseen_ones_from_people_other_than_the_author() {
    let before = vec![thread("c-1", vec![said("1", "bob", false)])];
    let after = vec![
        thread("c-1", vec![said("1", "bob", false), said("2", "me", false)]),
        thread(
            "t-3",
            vec![said("3", "lint-bot[bot]", true), said("4", "carol", false)],
        ),
        thread("c-5", vec![said("5", "bob", false)]),
    ];
    // 2 is the author's own reply, 3 a bot's context: only 4 and 5 count.
    assert_eq!(new_comments(&before, &after, "me"), 2);
    assert_eq!(new_comments(&after, &after, "me"), 0);
}

#[test]
fn the_first_line_skips_headings_and_list_markers() {
    let summary = "## TL;DR\n\n- Uploads retry three times, then fail.\n\n## The fix\nx\n";
    assert_eq!(
        first_line(summary).unwrap(),
        "Uploads retry three times, then fail."
    );
    assert_eq!(first_line("## TL;DR\n\n## The fix\n"), None);
    assert_eq!(first_line(""), None);
    let long = format!("## TL;DR\n{}", "x".repeat(MAX_LINE_CHARS + 5));
    let cut = first_line(&long).unwrap();
    assert_eq!(cut.chars().count(), MAX_LINE_CHARS + 1);
    assert!(cut.ends_with('…'));
}

#[test]
fn emit_appends_one_line_to_the_recap_spool_and_skips_without_a_dir() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let dir = tmp.path().join("events");
    let r = record(&id(), &pr("t"), Event::NewComments(2), now());
    emit(None, &r);
    assert!(!dir.exists());
    emit(Some(&dir), &r);
    let text = std::fs::read_to_string(events::spool(&dir, TOOL)).expect("spool");
    let lines: Vec<Record> = text
        .lines()
        .map(|l| serde_json::from_str(l).expect("record"))
        .collect();
    assert_eq!(lines, [r]);
}
