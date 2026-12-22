//! The store when `SQLite` says no: a table gone, a write refused, a row
//! that does not parse. Every query surfaces the error instead of
//! pretending the store is empty.

// Tests fail loudly on setup errors; unwrap is the clearest way to do that.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use chrono::Utc;

use super::*;
use crate::types::Trigger;

fn temp() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("state.db")).unwrap();
    (dir, store)
}

#[allow(clippy::needless_pass_by_value)] // every call site hands over a fresh result
fn db_err<T>(result: Result<T, CoreError>) -> bool {
    matches!(result, Err(CoreError::Db(_)))
}

#[test]
fn a_store_under_a_file_cannot_be_created() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("file"), "").unwrap();
    let err = Store::open(&dir.path().join("file/state.db")).unwrap_err();
    assert!(matches!(err, CoreError::Io { .. }));
}

#[test]
fn an_unreadable_store_is_an_error_for_a_read_only_reader() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    drop(Store::open(&path).unwrap());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    assert!(db_err(Store::open_read_only(&path)));
}

#[test]
fn every_query_reports_a_missing_table() {
    let (_dir, mut store) = temp();
    store
        .conn
        .execute_batch("DROP TABLE events; DROP TABLE runs; DROP TABLE agents; DROP TABLE meta;")
        .unwrap();
    let cutoff = Utc::now();
    let p = Path::new("/");
    assert!(db_err(store.reconcile_agents(&[])));
    assert!(db_err(store.list_agents()));
    assert!(db_err(store.get_agent("p", "a")));
    assert!(db_err(store.create_pending_run(
        "p",
        "a",
        Trigger::Manual,
        None,
        None,
        None
    )));
    assert!(db_err(store.running_count("p", "a")));
    assert!(db_err(store.pending_runs()));
    assert!(db_err(store.active_run_count("p", "a")));
    assert!(db_err(store.mark_running("r", "s", p, p)));
    assert!(db_err(store.record_usage("r", Some(1.0), None, None)));
    assert!(db_err(store.finish_run("r", RunState::Failed, None)));
    assert!(db_err(store.get_run("r")));
    assert!(db_err(store.child_runs("r")));
    assert!(db_err(store.latest_run("p", "a")));
    assert!(db_err(store.list_runs(&RunFilter::default())));
    assert!(db_err(store.get_meta("k")));
    assert!(db_err(store.set_meta("k", "v")));
    assert!(db_err(store.insert_event("r", "raw", None)));
    assert!(db_err(store.events_after("r", 0, 10)));
    assert!(db_err(store.log_event_count("r")));
    assert!(db_err(store.last_events("r", 10)));
    assert!(db_err(store.recent_events(10)));
    assert!(db_err(store.prune_kept_events(cutoff)));
    assert!(db_err(store.prunable_runs(cutoff)));
    assert!(db_err(store.delete_run("r")));
    assert!(db_err(store.prune_run_artifacts("r")));
}

#[test]
fn the_second_statement_of_a_two_step_write_fails_on_its_own() {
    let (_dir, store) = temp();
    store.conn.execute_batch("DROP TABLE runs;").unwrap();
    // The events half works; the runs half reports the missing table.
    assert!(db_err(store.delete_run("r")));
    assert!(db_err(store.prune_run_artifacts("r")));
}

#[test]
fn a_bad_agent_spec_row_is_a_serde_error() {
    let (_dir, store) = temp();
    store
        .conn
        .execute(
            "INSERT INTO agents (project, name, spec_json, updated_at) VALUES ('p', 'a', 'nope', 'x')",
            [],
        )
        .unwrap();
    assert!(matches!(store.list_agents(), Err(CoreError::Serde(_))));
    assert!(matches!(
        store.get_agent("p", "a"),
        Err(CoreError::Serde(_))
    ));
}

/// Inserts a run row with the given `state`, `created_at` and `started_at`.
fn raw_run(store: &Store, id: &str, state: &str, created: &str, started: Option<&str>) {
    store
        .conn
        .execute(
            "INSERT INTO runs (id, project, agent, state, trigger, created_at, started_at)
             VALUES (?1, 'p', 'a', ?2, 'manual', ?3, ?4)",
            rusqlite::params![id, state, created, started],
        )
        .unwrap();
}

#[test]
fn a_run_row_that_does_not_parse_is_an_error_not_a_skip() {
    let now = Utc::now().to_rfc3339();
    for (state, created, started) in [
        ("bogus", now.as_str(), None),
        ("pending", "yesterday", None),
        ("running", now.as_str(), Some("soon")),
    ] {
        let (_dir, store) = temp();
        raw_run(&store, "r", state, created, started);
        assert!(db_err(store.get_run("r")));
        assert!(db_err(store.list_runs(&RunFilter::default())));
    }
}

#[test]
fn a_migration_that_fails_for_another_reason_is_an_error() {
    // An older store missing a column, opened where writes are refused.
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::schema::create_and_migrate(&conn).unwrap();
    conn.execute_batch("ALTER TABLE runs DROP COLUMN usage_json; PRAGMA query_only = ON;")
        .unwrap();
    let err = crate::schema::create_and_migrate(&conn).unwrap_err();
    assert!(err.to_string().contains("readonly"));
}

#[test]
fn counts_usage_and_filters() {
    let (_dir, store) = temp();
    let p = Path::new("/");
    let a = store
        .create_pending_run("p", "a", Trigger::Manual, None, None, None)
        .unwrap();
    let b = store
        .create_pending_run("q", "a", Trigger::Manual, None, None, None)
        .unwrap();
    store.mark_running(&a.id, "s", p, p).unwrap();
    assert_eq!(store.running_count("p", "a").unwrap(), 1);
    assert_eq!(store.running_count("q", "a").unwrap(), 0);

    store
        .record_usage(&a.id, Some(0.5), Some(3), Some(r#"{"in":1}"#))
        .unwrap();
    // A later partial report keeps what it does not repeat.
    store.record_usage(&a.id, None, Some(4), None).unwrap();
    let got = store.get_run(&a.id).unwrap().unwrap();
    assert_eq!(got.cost_usd, Some(0.5));
    assert_eq!(got.num_turns, Some(4));
    assert_eq!(got.usage_json.as_deref(), Some(r#"{"in":1}"#));

    assert_eq!(store.get_run("missing").unwrap(), None);
    assert_eq!(store.latest_run("q", "a").unwrap().unwrap().id, b.id);
    assert_eq!(store.latest_run("q", "zzz").unwrap(), None);
    let only_p = store
        .list_runs(&RunFilter {
            project: Some("p".to_owned()),
            agent: Some("a".to_owned()),
            ..RunFilter::default()
        })
        .unwrap();
    assert_eq!(only_p.len(), 1);
    assert_eq!(only_p[0].id, a.id);

    store.delete_run(&a.id).unwrap();
    assert_eq!(store.get_run(&a.id).unwrap(), None);
}
