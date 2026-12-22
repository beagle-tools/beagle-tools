//! The thin functions that read the process environment, each run in a
//! child test process with exactly the variables it needs (see
//! `tests/child.rs`). Their pure `_from` twins are tested beside them.

// Tests fail loudly on setup errors; unwrap is the clearest way to do that.
#![allow(clippy::unwrap_used)]

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::paths;
use crate::test_child::enter;

#[allow(clippy::unnecessary_wraps)] // the shape `enter` takes a value in
fn os(s: &str) -> Option<&OsStr> {
    Some(OsStr::new(s))
}

/// The variable `var` as a path; the child's tempdir lives there.
#[cfg(any(feature = "events", feature = "features", feature = "gh"))]
fn var(var: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(var).unwrap())
}

#[test]
fn xdg_variables_win_and_home_fills_the_rest() {
    let vars = [
        ("HOME", os("/home/t")),
        ("XDG_CONFIG_HOME", os("/cfg")),
        ("XDG_STATE_HOME", None),
        ("XDG_CACHE_HOME", os("")),
        ("XDG_DATA_HOME", None),
        ("XDG_RUNTIME_DIR", os("/run/t")),
    ];
    if !enter(
        module_path!(),
        "xdg_variables_win_and_home_fills_the_rest",
        &vars,
    ) {
        return;
    }
    assert_eq!(paths::home_dir(), Some(PathBuf::from("/home/t")));
    assert_eq!(paths::xdg_config_home(), Some(PathBuf::from("/cfg")));
    assert_eq!(
        paths::xdg_state_home(),
        Some(PathBuf::from("/home/t/.local/state"))
    );
    assert_eq!(
        paths::xdg_cache_home(),
        Some(PathBuf::from("/home/t/.cache"))
    );
    assert_eq!(
        paths::xdg_data_home(),
        Some(PathBuf::from("/home/t/.local/share"))
    );
    assert_eq!(paths::xdg_runtime_dir(), Some(PathBuf::from("/run/t")));
    assert_eq!(
        paths::expand_tilde(Path::new("~/x")),
        PathBuf::from("/home/t/x")
    );
}

#[test]
fn which_finds_an_executable_on_path_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let tool = dir.path().join("beagle-fake-tool");
    std::fs::write(&tool, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    // `true` as the login shell: its PATH probe adds nothing.
    let vars = [
        ("PATH", Some(dir.path().as_os_str())),
        ("SHELL", os("true")),
    ];
    if !enter(
        module_path!(),
        "which_finds_an_executable_on_path_and_nothing_else",
        &vars,
    ) {
        return;
    }
    let found = crate::process::which("beagle-fake-tool").unwrap();
    assert_eq!(found.file_name(), Some(OsStr::new("beagle-fake-tool")));
    assert_eq!(crate::process::which("beagle-no-such-tool"), None);
}

#[cfg(feature = "events")]
mod events {
    use super::*;
    use crate::events::{dir, emit, enabled, Record, VERSION};

    fn record() -> Record {
        Record {
            v: VERSION,
            id: "0b6c1a52-0000-4000-8000-000000000000".into(),
            time: "2026-12-08T10:00:00Z".into(),
            tool: "scout".into(),
            kind: "blocked".into(),
            project: "p".into(),
            project_title: "P".into(),
            task: None,
            task_title: None,
            title: "t".into(),
            subtitle: "s".into(),
            body: "b".into(),
            link: "beagle://scout".into(),
            rex: None,
        }
    }

    #[test]
    fn emit_appends_to_the_state_dir_spool() {
        let state = tempfile::tempdir().unwrap();
        let vars = [
            ("XDG_STATE_HOME", Some(state.path().as_os_str())),
            ("BEAGLE_EVENTS", None),
        ];
        if !enter(module_path!(), "emit_appends_to_the_state_dir_spool", &vars) {
            return;
        }
        assert!(enabled());
        let dir = dir().unwrap();
        assert_eq!(dir, var("XDG_STATE_HOME").join("beagle/events"));
        emit(&record());
        let text = std::fs::read_to_string(dir.join("scout.jsonl")).unwrap();
        assert_eq!(
            serde_json::from_str::<Record>(text.trim()).unwrap(),
            record()
        );
    }

    #[test]
    fn beagle_events_zero_turns_emit_off() {
        let state = tempfile::tempdir().unwrap();
        let vars = [
            ("XDG_STATE_HOME", Some(state.path().as_os_str())),
            ("BEAGLE_EVENTS", os("0")),
        ];
        if !enter(module_path!(), "beagle_events_zero_turns_emit_off", &vars) {
            return;
        }
        assert!(!enabled());
        emit(&record());
        assert!(!var("XDG_STATE_HOME").join("beagle").exists());
    }

    #[test]
    fn emit_without_a_home_writes_nothing() {
        let vars = [
            ("XDG_STATE_HOME", None),
            ("HOME", None),
            ("BEAGLE_EVENTS", None),
        ];
        if !enter(module_path!(), "emit_without_a_home_writes_nothing", &vars) {
            return;
        }
        assert_eq!(dir(), None);
        emit(&record()); // nowhere to write: silently nothing
    }
}

#[cfg(feature = "features")]
use crate::features;
#[cfg(feature = "gh")]
use crate::gh::mapping;

#[cfg(feature = "features")]
#[test]
fn features_live_under_the_xdg_dirs() {
    let root = tempfile::tempdir().unwrap();
    let cfg = root.path().join("cfg");
    let state = root.path().join("state");
    let vars = [
        ("XDG_CONFIG_HOME", Some(cfg.as_os_str())),
        ("XDG_STATE_HOME", Some(state.as_os_str())),
    ];
    if !enter(module_path!(), "features_live_under_the_xdg_dirs", &vars) {
        return;
    }
    let file = features::path().unwrap();
    assert_eq!(file, var("XDG_CONFIG_HOME").join("beagle/features.toml"));
    assert_eq!(
        features::state_dir(),
        Some(var("XDG_STATE_HOME").join("beagle/features"))
    );
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "[features]\nscout = false\n").unwrap();
    let loaded = features::Switches::load_default();
    assert_eq!(loaded.problems(), &[] as &[String]);
    assert!(!loaded.is_on("scout"));
}

#[cfg(feature = "gh")]
#[test]
fn the_github_mapping_resolves_from_the_config_dir() {
    let cfg = tempfile::tempdir().unwrap();
    let vars = [("XDG_CONFIG_HOME", Some(cfg.path().as_os_str()))];
    if !enter(
        module_path!(),
        "the_github_mapping_resolves_from_the_config_dir",
        &vars,
    ) {
        return;
    }
    let file = mapping::path().unwrap();
    assert_eq!(
        file,
        var("XDG_CONFIG_HOME")
            .join("beagle")
            .join(mapping::FILE_NAME)
    );
    assert_eq!(mapping::load().unwrap(), None);
    assert_eq!(mapping::resolve("acme/widgets").unwrap(), None);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "[orgs]\nacme = \"acme-bot\"\n").unwrap();
    let (repo, login, source) = mapping::resolve("acme/widgets#3").unwrap().unwrap();
    assert_eq!(
        (repo.to_string(), login.as_str()),
        ("acme/widgets".to_owned(), "acme-bot")
    );
    assert_eq!(source, mapping::Source::Org);
    assert_eq!(mapping::resolve("not a repo").unwrap(), None);
}

#[cfg(feature = "gh")]
#[test]
fn the_github_mapping_needs_a_home() {
    let vars = [("XDG_CONFIG_HOME", None), ("HOME", None)];
    if !enter(module_path!(), "the_github_mapping_needs_a_home", &vars) {
        return;
    }
    assert_eq!(mapping::path(), None);
    assert_eq!(mapping::load().unwrap(), None);
}
