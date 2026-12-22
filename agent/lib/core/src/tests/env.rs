//! The thin functions that read the process environment (`paths`, the
//! guard and UI config, the daemon heartbeat, the push spool), each run in
//! a child test process with exactly the variables it needs (see
//! `tests/child.rs`). Every directory they resolve is a tempdir.

// Tests fail loudly on setup errors; unwrap is the clearest way to do that.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use crate::daemon::{self, DaemonStatus};
use crate::guard::{self, DaemonConfig};
use crate::paths;
use crate::state::Store;
use crate::test_child::enter;
use crate::types::{RunState, Trigger};
use crate::ui::{self, UiConfig};

/// The variable `name` as a path; the child's tempdir lives there.
fn var(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap())
}

#[test]
fn agentd_variables_win_over_xdg_and_home() {
    let tmp = tempfile::tempdir().unwrap();
    let t = tmp.path();
    let vars = [
        ("HOME", t.join("home")),
        ("AGENTD_STATE_DIR", t.join("state")),
        ("AGENTD_MANIFESTS_DIR", t.join("manifests")),
        ("AGENTD_CONFIG_DIR", t.join("config")),
        ("XDG_STATE_HOME", t.join("xdg-state")),
        ("AGENTD_PROTECTED_ORGS", PathBuf::from("acme, widgets")),
    ];
    let vars: Vec<(&str, &std::ffi::OsStr)> =
        vars.iter().map(|(k, v)| (*k, v.as_os_str())).collect();
    if !enter(
        module_path!(),
        "agentd_variables_win_over_xdg_and_home",
        &vars,
    ) {
        return;
    }
    let state = var("AGENTD_STATE_DIR");
    let config = var("AGENTD_CONFIG_DIR");
    assert_eq!(paths::state_dir().unwrap(), state);
    assert_eq!(paths::manifests_dir().unwrap(), var("AGENTD_MANIFESTS_DIR"));
    assert_eq!(paths::config_dir().unwrap(), config);
    assert_eq!(paths::db_path().unwrap(), state.join("state.db"));
    assert_eq!(paths::logs_dir().unwrap(), state.join("logs"));
    assert_eq!(paths::worktrees_dir().unwrap(), state.join("worktrees"));
    assert_eq!(paths::data_dir().unwrap(), state.join("data"));
    paths::ensure_state_dirs().unwrap();
    for sub in ["logs", "worktrees", "data"] {
        assert!(state.join(sub).is_dir());
    }
    assert_eq!(
        paths::expand_tilde(Path::new("~/x")).unwrap(),
        var("HOME").join("x")
    );

    // The variable beats the file for the guard.
    assert_eq!(guard::protected_orgs(), ["acme", "widgets"]);
    assert_eq!(guard::config_path(), Some(config.join("agentd.yaml")));

    // ui.yaml is read from the config dir.
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("ui.yaml"), "hidden_projects: [demo]\n").unwrap();
    assert_eq!(ui::config_path(), Some(config.join("ui.yaml")));
    assert!(UiConfig::load().hides("demo"));
    assert!(UiConfig::try_load().unwrap().hides("demo"));

    // The store opens at the default path.
    let store = Store::open_default().unwrap();
    assert!(state.join("state.db").is_file());

    // A run with no events falls back to the PR in its result.md.
    let run = store
        .create_pending_run("p", "impl", Trigger::Manual, None, None, None)
        .unwrap();
    let data = state.join("data").join(&run.id);
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(
        data.join("result.md"),
        "opened https://github.com/acme/widgets/pull/7.\n",
    )
    .unwrap();
    assert_eq!(
        crate::links::run_pr(&store, &run.id).as_deref(),
        Some("https://github.com/acme/widgets/pull/7")
    );
}

#[test]
fn the_daemon_heartbeat_lives_in_the_state_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    if !enter(
        module_path!(),
        "the_daemon_heartbeat_lives_in_the_state_dir",
        &[("AGENTD_STATE_DIR", state.as_os_str())],
    ) {
        return;
    }
    let state = var("AGENTD_STATE_DIR");
    assert_eq!(
        daemon::heartbeat_path().unwrap(),
        state.join("agentd.heartbeat")
    );
    // No heartbeat: stopped, and no version to report.
    assert_eq!(daemon::status(), DaemonStatus::Stopped { last: None });
    assert_eq!(daemon::running_version(), None);

    // The first recorded version wins; this process stands in for agentd.
    daemon::set_version("9.9.9");
    daemon::set_version("1.0.0");
    assert_eq!(daemon::version(), "9.9.9");
    daemon::beat(5).unwrap();
    assert_eq!(daemon::status(), DaemonStatus::Running);
    assert!(daemon::status().is_running());
    assert_eq!(daemon::running_version().as_deref(), Some("9.9.9"));

    // The first control-command name wins too.
    crate::ctl::set_name("beagle agent");
    crate::ctl::set_name("other");
    assert_eq!(crate::ctl::name(), "beagle agent");
}

#[test]
fn xdg_dirs_are_used_when_agentd_variables_are_unset() {
    let tmp = tempfile::tempdir().unwrap();
    let t = tmp.path();
    let (home, xs, xc) = (t.join("home"), t.join("xs"), t.join("xc"));
    std::fs::create_dir_all(xc.join("agentd")).unwrap();
    std::fs::write(
        xc.join("agentd/agentd.yaml"),
        "protected_orgs: [from-file]\n",
    )
    .unwrap();
    if !enter(
        module_path!(),
        "xdg_dirs_are_used_when_agentd_variables_are_unset",
        &[
            ("HOME", home.as_os_str()),
            ("XDG_STATE_HOME", xs.as_os_str()),
            ("XDG_CONFIG_HOME", xc.as_os_str()),
        ],
    ) {
        return;
    }
    let (home, xs, xc) = (var("HOME"), var("XDG_STATE_HOME"), var("XDG_CONFIG_HOME"));
    assert_eq!(paths::state_dir().unwrap(), xs.join("agentd"));
    assert_eq!(paths::config_dir().unwrap(), xc.join("agentd"));
    assert_eq!(
        paths::manifests_dir().unwrap(),
        home.join(".config/agentd/manifests")
    );
    // No variable: the file decides.
    assert_eq!(DaemonConfig::load().protected_orgs, ["from-file"]);
    assert_eq!(guard::protected_orgs(), ["from-file"]);
    // No ui.yaml: the defaults.
    assert_eq!(UiConfig::load(), UiConfig::default());
    assert_eq!(UiConfig::try_load(), Ok(UiConfig::default()));
}

#[test]
fn home_alone_gives_the_dot_dirs() {
    let tmp = tempfile::tempdir().unwrap();
    if !enter(
        module_path!(),
        "home_alone_gives_the_dot_dirs",
        &[("HOME", tmp.path().as_os_str())],
    ) {
        return;
    }
    let home = var("HOME");
    assert_eq!(
        paths::state_dir().unwrap(),
        home.join(".local/state/agentd")
    );
    assert_eq!(paths::config_dir().unwrap(), home.join(".config/agentd"));
}

#[test]
fn without_home_every_default_path_is_an_error() {
    if !enter(
        module_path!(),
        "without_home_every_default_path_is_an_error",
        &[],
    ) {
        return;
    }
    let missing = |r: Result<PathBuf, crate::CoreError>| r.unwrap_err().to_string();
    assert_eq!(missing(paths::state_dir()), "HOME is not set");
    assert_eq!(missing(paths::manifests_dir()), "HOME is not set");
    assert_eq!(missing(paths::config_dir()), "HOME is not set");
    assert_eq!(missing(paths::db_path()), "HOME is not set");
    assert_eq!(missing(paths::logs_dir()), "HOME is not set");
    assert_eq!(missing(paths::worktrees_dir()), "HOME is not set");
    assert_eq!(missing(paths::data_dir()), "HOME is not set");
    assert_eq!(
        missing(paths::expand_tilde(Path::new("~/x"))),
        "HOME is not set"
    );
    assert!(paths::ensure_state_dirs().is_err());
    // A path that needs no home still resolves.
    assert_eq!(
        paths::expand_tilde(Path::new("/abs/x")).unwrap(),
        PathBuf::from("/abs/x")
    );
    assert!(Store::open_default().is_err());

    // Config readers fall back to their defaults.
    assert_eq!(guard::config_path(), None);
    assert_eq!(DaemonConfig::load(), DaemonConfig::default());
    assert_eq!(guard::protected_orgs(), Vec::<String>::new());
    assert_eq!(ui::config_path(), None);
    assert_eq!(UiConfig::load(), UiConfig::default());
    assert_eq!(UiConfig::try_load(), Ok(UiConfig::default()));

    // The daemon has nowhere to beat, so it counts as stopped.
    assert!(daemon::heartbeat_path().is_err());
    assert!(daemon::beat(5).is_err());
    assert_eq!(daemon::status(), DaemonStatus::Stopped { last: None });
    assert_eq!(daemon::running_version(), None);
    assert_eq!(daemon::version(), env!("CARGO_PKG_VERSION"));
    assert_eq!(crate::ctl::name(), crate::ctl::STANDALONE);

    // A `-C ~/repo` that cannot expand is taken as written.
    let writes = crate::repotrace::writes_in("git -C ~/repo commit -m x", Path::new("/w"));
    assert_eq!(
        writes[0].target,
        crate::repotrace::Target::Local(PathBuf::from("~/repo"))
    );

    // No events dir: emitting is a silent no-op.
    crate::push::emit(&failed_record());

    // No events and no data dir: no PR.
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("s.db")).unwrap();
    assert_eq!(crate::links::run_pr(&store, "r-1"), None);
    // Nor when the events cannot be read.
    store.conn.execute_batch("DROP TABLE events;").unwrap();
    assert_eq!(crate::links::run_pr(&store, "r-1"), None);
}

#[test]
fn a_state_dir_that_is_a_file_cannot_be_created() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("file");
    std::fs::write(&file, "").unwrap();
    if !enter(
        module_path!(),
        "a_state_dir_that_is_a_file_cannot_be_created",
        &[("AGENTD_STATE_DIR", file.as_os_str())],
    ) {
        return;
    }
    assert!(matches!(
        paths::ensure_state_dirs(),
        Err(crate::CoreError::Io { .. })
    ));
    // Nor can the daemon beat into it.
    assert!(matches!(daemon::beat(5), Err(crate::CoreError::Io { .. })));
}

fn failed_record() -> beagle_utils::events::Record {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("s.db")).unwrap();
    let run = store
        .create_pending_run("ops", "triage", Trigger::Cron, None, None, None)
        .unwrap();
    crate::push::record(&run, RunState::Failed, Some(1), None, chrono::Utc::now()).unwrap()
}

#[test]
fn a_failed_run_is_spooled_once_unless_events_are_off() {
    let tmp = tempfile::tempdir().unwrap();
    if !enter(
        module_path!(),
        "a_failed_run_is_spooled_once_unless_events_are_off",
        &[("XDG_STATE_HOME", tmp.path().as_os_str())],
    ) {
        return;
    }
    let spool = var("XDG_STATE_HOME").join("beagle/events/agent.jsonl");
    let record = failed_record();
    crate::push::emit(&record);
    crate::push::emit(&record);
    assert_eq!(std::fs::read_to_string(&spool).unwrap().lines().count(), 1);
}

#[test]
fn events_off_writes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    if !enter(
        module_path!(),
        "events_off_writes_nothing",
        &[
            ("XDG_STATE_HOME", tmp.path().as_os_str()),
            ("BEAGLE_EVENTS", std::ffi::OsStr::new("0")),
        ],
    ) {
        return;
    }
    crate::push::emit(&failed_record());
    assert!(!var("XDG_STATE_HOME").join("beagle").exists());
}
