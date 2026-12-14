//! `beagle features` and the gate, end to end on the real binary, with
//! `HOME` and every XDG directory pointed into a temp dir so no test reads
//! or writes the user's own `~/.config/beagle/features.toml`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// panicking is the correct failure mode in tests

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn config(&self) -> PathBuf {
        self.path("config/beagle/features.toml")
    }

    fn beagle(&self, args: &[&str]) -> Output {
        let root = self.dir.path();
        Command::new(env!("CARGO_BIN_EXE_beagle"))
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", root)
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_STATE_HOME", root.join("state"))
            .env("XDG_DATA_HOME", root.join("data"))
            .env("XDG_CACHE_HOME", root.join("cache"))
            .current_dir(root)
            .output()
            .unwrap()
    }

    fn write(&self, text: &str) {
        let path = self.config();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap()
}

fn json(o: &Output) -> serde_json::Value {
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{e}: {}", out(o)))
}

fn on(doc: &serde_json::Value, id: &str) -> bool {
    doc["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == id)
        .unwrap()["on"]
        .as_bool()
        .unwrap()
}

#[test]
fn everything_is_on_with_no_file_and_off_round_trips() {
    let h = Home::new();
    let list = h.beagle(&["features", "--json"]);
    assert_eq!(code(&list), 0, "{}", err(&list));
    assert!(on(&json(&list), "rca"));
    assert!(!h.config().exists(), "listing never writes");

    let off = h.beagle(&["features", "off", "rca"]);
    assert_eq!(code(&off), 0, "{}", err(&off));
    assert!(out(&off).contains("✓ rca is off."), "{}", out(&off));
    let text = std::fs::read_to_string(h.config()).unwrap();
    assert!(text.contains("[features]\nrca = false\n"), "{text}");
    assert!(h.path("state/beagle/features/features.lock").exists());

    let back = h.beagle(&["features", "on", "rca", "--json"]);
    assert_eq!(code(&back), 0, "{}", err(&back));
    let doc = json(&back);
    assert!(on(&doc, "rca"));
    assert_eq!(doc["actions"][0]["what"], "rca on");
    let text = std::fs::read_to_string(h.config()).unwrap();
    assert!(!text.contains("rca"), "{text}");
}

#[test]
fn dry_run_changes_nothing() {
    let h = Home::new();
    let o = h.beagle(&["features", "off", "rca", "--dry-run", "--json"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    let doc = json(&o);
    assert!(!on(&doc, "rca") && doc["dry_run"] == true);
    assert!(!h.config().exists());
}

#[test]
fn core_and_needed_tools_are_refused_with_codes() {
    let h = Home::new();
    let o = h.beagle(&["features", "off", "serve", "--json"]);
    assert_eq!(code(&o), 1);
    assert_eq!(json(&o)["error"]["code"], "feature_core");
    assert!(err(&o).contains("serve is core and can't be turned off"));

    let o = h.beagle(&["features", "off", "scout"]);
    assert_eq!(code(&o), 1);
    assert!(
        err(&o).contains("crew needs scout — turn crew off first: beagle features off crew scout"),
        "{}",
        err(&o)
    );
    assert!(!h.config().exists(), "a refusal writes nothing");

    let o = h.beagle(&["features", "off", "nope", "--json"]);
    assert_eq!(code(&o), 2);
    assert_eq!(json(&o)["error"]["code"], "not_found");
}

#[test]
fn turning_crew_on_turns_scout_on() {
    let h = Home::new();
    let o = h.beagle(&["features", "off", "crew", "scout"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    let o = h.beagle(&["features", "on", "crew"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(
        out(&o).contains("also turning on scout (crew needs it)"),
        "{}",
        out(&o)
    );
    let doc = json(&h.beagle(&["features", "--json"]));
    assert!(on(&doc, "crew") && on(&doc, "scout"));
}

#[test]
fn a_broken_file_leaves_everything_on_and_is_kept() {
    let h = Home::new();
    h.write("[features\nrca = false\n");
    let o = h.beagle(&["features"]);
    assert_eq!(code(&o), 0);
    assert!(err(&o).contains("not valid TOML"), "{}", err(&o));
    assert!(out(&o)
        .lines()
        .any(|l| l.starts_with("rca ") && l.contains(" on")));
    let o = h.beagle(&["features", "off", "standup"]);
    assert_eq!(code(&o), 1);
    assert!(err(&o).contains("nothing was changed"), "{}", err(&o));
    assert_eq!(
        std::fs::read_to_string(h.config()).unwrap(),
        "[features\nrca = false\n"
    );
}

#[test]
fn an_off_tool_refuses_and_hides_from_help() {
    let h = Home::new();
    h.write("[features]\nrca = false\nscout = false\ncrew = false\n");
    for args in [
        &["rca", "list"][..],
        &["rca", "--version"],
        &["help", "rca"],
    ] {
        let o = h.beagle(args);
        assert_eq!(code(&o), 1, "{args:?}");
        assert!(out(&o).is_empty(), "{args:?}");
        assert_eq!(
            err(&o),
            "beagle rca: rca is turned off on this Mac.\n\
             Turn it back on with `beagle features on rca` \
             (or in the Beagle app: Settings → Features).\n",
            "{args:?}"
        );
    }
    let help = out(&h.beagle(&["help"]));
    assert!(!help.contains("\n  rca "), "{help}");
    assert!(
        help.contains("\nOff: crew, rca, scout — beagle features\n"),
        "{help}"
    );
    // An on tool still runs.
    let o = h.beagle(&["standup", "--version"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
}

#[test]
fn hooks_for_off_tools_exit_quietly() {
    let h = Home::new();
    h.write("[features]\nscout = false\ncrew = false\nrex = false\n");
    let o = h.beagle(&["scout", "hook"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(out(&o).is_empty() && err(&o).is_empty());

    let o = h.beagle(&[
        "events",
        "emit",
        "--tool",
        "rex",
        "--kind",
        "done",
        "--project",
        "session:01",
    ]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(out(&o).is_empty() && err(&o).is_empty());
    assert!(no_files(&h.path("state")), "no event was written");
}

/// Whether `dir` holds no file at any depth (directories may exist).
fn no_files(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return true;
    };
    entries.flatten().all(|e| {
        let p = e.path();
        p.is_dir() && no_files(&p)
    })
}
