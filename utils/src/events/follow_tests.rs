//! Following spools: start at the end, pick up new and late spools, finish
//! a rotated file, survive truncation and keep the cursor on disk.

// Tests fail loudly on setup errors; unwrap is the clearest way to do that.
#![allow(clippy::unwrap_used)]

use std::io::Write as _;

use super::*;

/// One record line for `tool` with event id `id`.
fn line(tool: &str, id: &str) -> String {
    let r: Record = serde_json::from_str(&format!(
        r#"{{"v":1,"id":"{id}","time":"t","tool":"{tool}","kind":"k","project":"p","project_title":"P","task":null,"task_title":null,"title":"","subtitle":"","body":"","link":""}}"#
    ))
    .unwrap();
    format!("{}\n", serde_json::to_string(&r).unwrap())
}

fn append(path: &Path, text: &str) {
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    f.write_all(text.as_bytes()).unwrap();
}

fn ids(records: &[Record]) -> Vec<&str> {
    records.iter().map(|r| r.id.as_str()).collect()
}

struct Setup {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    cursor: PathBuf,
}

fn setup() -> Setup {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("events");
    std::fs::create_dir_all(&dir).unwrap();
    let cursor = tmp.path().join("cursor.json");
    Setup {
        dir,
        cursor,
        _tmp: tmp,
    }
}

fn follower(s: &Setup) -> Follower {
    Follower::new(
        s.dir.clone(),
        s.cursor.clone(),
        vec!["scout".into(), "rex".into()],
    )
}

#[test]
fn history_is_skipped_and_new_events_arrive_once() {
    let s = setup();
    let scout = spool(&s.dir, "scout");
    append(&scout, &line("scout", "old"));
    let mut f = follower(&s);
    assert_eq!(ids(&f.poll().0), Vec::<&str>::new());
    append(&scout, &line("scout", "a"));
    append(&scout, &line("scout", "b"));
    assert_eq!(ids(&f.poll().0), ["a", "b"]);
    assert_eq!(ids(&f.poll().0), Vec::<&str>::new());
    // A new follower picks up where the saved cursor stopped.
    append(&scout, &line("scout", "c"));
    assert_eq!(ids(&follower(&s).poll().0), ["c"]);
}

#[test]
fn a_spool_that_appears_later_is_read_from_its_start() {
    let s = setup();
    let mut f = follower(&s);
    assert_eq!(f.poll().0.len(), 0);
    append(&spool(&s.dir, "rex"), &line("rex", "first"));
    assert_eq!(ids(&f.poll().0), ["first"]);
}

#[test]
fn a_rotation_finishes_the_old_file_first() {
    let s = setup();
    let scout = spool(&s.dir, "scout");
    append(&scout, "");
    let mut f = follower(&s);
    f.poll();
    append(&scout, &line("scout", "a"));
    assert_eq!(ids(&f.poll().0), ["a"]);
    append(&scout, &line("scout", "b"));
    std::fs::rename(&scout, rotated(&scout)).unwrap();
    append(&scout, &line("scout", "c"));
    assert_eq!(ids(&f.poll().0), ["b", "c"]);
}

#[test]
fn a_truncated_spool_is_read_again_from_the_start() {
    let s = setup();
    let scout = spool(&s.dir, "scout");
    append(&scout, &line("scout", "a"));
    append(&scout, &line("scout", "b"));
    let mut f = follower(&s);
    f.poll();
    // Same file, shorter than the cursor.
    std::fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(&scout)
        .unwrap();
    append(&scout, "x\n");
    let (records, problems) = f.poll();
    assert_eq!(records, []);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("unreadable event"), "{problems:?}");
}

#[test]
fn a_half_written_line_waits_for_the_next_poll() {
    let s = setup();
    let scout = spool(&s.dir, "scout");
    append(&scout, "");
    let mut f = follower(&s);
    f.poll();
    let whole = line("scout", "a");
    let (head, tail) = whole.split_at(10);
    append(&scout, head);
    assert_eq!(f.poll().0, []);
    append(&scout, tail);
    assert_eq!(ids(&f.poll().0), ["a"]);
}

#[test]
fn a_broken_cursor_file_starts_at_the_end() {
    let s = setup();
    let scout = spool(&s.dir, "scout");
    append(&scout, &line("scout", "old"));
    std::fs::write(&s.cursor, "not json").unwrap();
    let mut f = follower(&s);
    assert_eq!(f.poll().0, []);
    append(&scout, &line("scout", "new"));
    assert_eq!(ids(&f.poll().0), ["new"]);
}

#[test]
fn unreadable_files_yield_nothing_and_keep_the_offset() {
    let tmp = tempfile::tempdir().unwrap();
    let mut out = Vec::new();
    assert_eq!(read_lines(&tmp.path().join("gone"), 7, &mut out), 7);
    // A directory opens but can't be read.
    assert_eq!(read_lines(tmp.path(), 3, &mut out), 3);
    let blank = tmp.path().join("blank");
    std::fs::write(&blank, "\n  \nnot yet").unwrap();
    assert_eq!(read_lines(&blank, 0, &mut out), 4);
    assert_eq!(out, Vec::<String>::new());
    assert_eq!(identity_of(&tmp.path().join("gone")), None);
}
