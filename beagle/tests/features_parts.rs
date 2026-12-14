//! `beagle features off|on|sync` stopping and restoring background parts,
//! end to end on the real binary. `HOME` and every XDG directory are a
//! temp dir, and `launchctl`, `systemctl` and `id` are fakes first on
//! `PATH` that only log their arguments, so no real launchd unit, skill
//! folder or Claude Code setting is ever touched.
#![cfg(target_os = "macos")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// panicking is the correct failure mode in tests

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let home = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        let log = home.path("fake.log");
        for name in ["launchctl", "systemctl", "id"] {
            let script = format!(
                "#!/bin/sh\necho \"{name} $*\" >> '{}'\n[ \"{name}\" = id ] && echo 501\nexit 0\n",
                log.display()
            );
            home.write(&format!("fakebin/{name}"), &script);
            let path = home.path(&format!("fakebin/{name}"));
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        home
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.path(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.path("fake.log")).unwrap_or_default()
    }

    fn beagle(&self, args: &[&str]) -> Output {
        let root = self.dir.path();
        let path = format!("{}:/usr/bin:/bin", root.join("fakebin").display());
        Command::new(env!("CARGO_BIN_EXE_beagle"))
            .args(args)
            .env_clear()
            .env("PATH", path)
            .env("HOME", root)
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_STATE_HOME", root.join("state"))
            .env("XDG_DATA_HOME", root.join("data"))
            .env("XDG_CACHE_HOME", root.join("cache"))
            .current_dir(root)
            .output()
            .unwrap()
    }
}

fn json(o: &Output) -> serde_json::Value {
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| {
        panic!(
            "{e}: {}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
    })
}

fn whats(doc: &serde_json::Value) -> Vec<(String, bool)> {
    doc["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            (
                a["what"].as_str().unwrap().to_owned(),
                a["ok"].as_bool().unwrap(),
            )
        })
        .filter(|(what, _)| what != "note")
        .collect()
}

fn exists(p: &Path) -> bool {
    p.symlink_metadata().is_ok()
}

#[test]
fn rca_off_removes_its_unit_and_parks_its_skill_and_on_restores_them() {
    let home = Home::new();
    let plist = home.path("Library/LaunchAgents/com.beagle.agentd.plist");
    home.write("Library/LaunchAgents/com.beagle.agentd.plist", "<plist/>");
    home.write(".claude/skills/beagle/SKILL.md", "edited");
    home.write(".claude/skills/mine/SKILL.md", "the user's own");

    let dry = json(&home.beagle(&["features", "off", "rca", "--dry-run", "--json"]));
    assert!(plist.is_file(), "a dry run changes nothing");
    assert_eq!(whats(&dry).len(), 3, "{dry}");

    let off = home.beagle(&["features", "off", "rca", "--json"]);
    assert_eq!(off.status.code(), Some(0));
    let doc = json(&off);
    let steps = whats(&doc);
    assert_eq!(
        steps[0],
        (
            "beagle rca agent uninstall (com.beagle.agentd)".to_owned(),
            true
        )
    );
    assert!(
        steps[1].0.starts_with("park ~/.claude/skills/beagle"),
        "{steps:?}"
    );
    assert_eq!(steps[2], ("rca off".to_owned(), true));
    assert!(!plist.exists());
    assert!(!exists(&home.path(".claude/skills/beagle")));
    assert!(home.path(".claude/skills/mine/SKILL.md").is_file());
    let parked = home.path("state/beagle/features/parked/rca/.claude/skills/beagle/SKILL.md");
    assert_eq!(std::fs::read_to_string(parked).unwrap(), "edited");
    assert!(home
        .log()
        .contains("launchctl bootout gui/501/com.beagle.agentd"));

    // Off: `beagle setup` leaves rca's skills alone, doctor reports no drift.
    let setup = home.beagle(&["setup", "--yes", "--only", "rca-skills"]);
    assert!(String::from_utf8_lossy(&setup.stdout).contains("rca is off, skipped"));
    assert!(!exists(&home.path(".claude/skills/beagle")));

    let on = home.beagle(&["features", "on", "rca", "--json"]);
    assert_eq!(on.status.code(), Some(0));
    let steps = whats(&json(&on));
    assert_eq!(
        steps[0],
        (
            "beagle rca agent install (com.beagle.agentd)".to_owned(),
            true
        )
    );
    assert!(plist.is_file(), "a fresh plist for this beagle");
    assert_eq!(
        std::fs::read_to_string(home.path(".claude/skills/beagle/SKILL.md")).unwrap(),
        "edited"
    );
    assert!(home.log().contains("launchctl bootstrap gui/501"));
    assert!(!home.path("state/beagle/features/rca.json").exists());
}

#[test]
fn sync_applies_a_hand_edit_and_a_tool_never_installed_stays_so() {
    let home = Home::new();
    home.write(
        "Library/LaunchAgents/com.beagle.crew.watch.plist",
        "<plist/>",
    );
    home.write("config/beagle/features.toml", "[features]\ncrew = false\n");

    let sync = home.beagle(&["features", "sync"]);
    assert_eq!(sync.status.code(), Some(0));
    let text = String::from_utf8_lossy(&sync.stdout);
    assert!(text.contains("beagle crew watch uninstall"), "{text}");
    assert!(!home
        .path("Library/LaunchAgents/com.beagle.crew.watch.plist")
        .exists());

    let again = home.beagle(&["features", "sync"]);
    assert!(String::from_utf8_lossy(&again.stdout).contains("already matches"));

    // agent was never installed: off and on run nothing.
    let off = json(&home.beagle(&["features", "off", "agent", "--json"]));
    assert_eq!(whats(&off), [("agent off".to_owned(), true)]);
    let on = json(&home.beagle(&["features", "on", "agent", "--json"]));
    assert_eq!(whats(&on), [("agent on".to_owned(), true)]);
    assert!(!home
        .path("Library/LaunchAgents/com.agentd.daemon.plist")
        .exists());
}
