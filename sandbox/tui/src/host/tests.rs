//! Tests for host-user mode: pure detection and wrapping, setup.sh kept in
//! step, and doctor against a fake runtime (no sudo, no podman).
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::ffi::OsString;
use std::io;
use std::path::Path;

use super::{doctor_lines, kept, HostUser, Mode, Wrapped, CONFIG, KEPT_ENV, PODMAN, SHARED};

/// The script Matt runs as root; tests hold it to what this module expects.
const SETUP: &str = include_str!("../../../deploy/host-user/setup.sh");

fn user(name: &str, from: &str) -> Mode {
    Mode::User(HostUser {
        user: name.to_owned(),
        podman: PODMAN.into(),
        shared: SHARED.into(),
        from: from.to_owned(),
    })
}

fn os(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

#[test]
fn off_unless_the_switch_or_the_config_says_so() {
    assert_eq!(Mode::detect(None, None), Mode::Me);
    assert_eq!(
        Mode::detect(Some("off"), Some("user = \"beaglesbx\"")),
        Mode::Me
    );
    assert_eq!(Mode::detect(Some(""), None), Mode::Me);
    assert_eq!(
        Mode::detect(Some("beaglesbx"), None),
        user("beaglesbx", "BEAGLE_SANDBOX_HOST_USER=beaglesbx")
    );
    assert_eq!(
        Mode::detect(None, Some("user = \"beaglesbx\"\n")),
        user("beaglesbx", CONFIG)
    );
}

#[test]
fn the_config_sets_podman_and_the_shared_folder() {
    let text = "user = \"sbx\"\npodman = \"/usr/local/bin/podman\"\nshared = \"/Users/Shared/x\"\n";
    let Mode::User(h) = Mode::detect(None, Some(text)) else {
        panic!("host-user mode expected")
    };
    assert_eq!(h.podman, Path::new("/usr/local/bin/podman"));
    assert_eq!(h.runs(), Path::new("/Users/Shared/x/runs"));
    // The switch naming another user ignores the config's paths.
    let Mode::User(h) = Mode::detect(Some("other"), Some(text)) else {
        panic!("host-user mode expected")
    };
    assert_eq!(h.podman, Path::new(PODMAN));
}

#[test]
fn a_bad_config_or_name_is_invalid_not_silently_off() {
    for (switch, config) in [
        (None, Some("user = 3")),
        (None, Some("user = \"sbx\"\nextra = 1")),
        (None, Some("user = \"sbx\"\npodman = \"podman\"")),
        (Some("Bad Name"), None),
        (Some("root;id"), None),
    ] {
        assert!(
            matches!(Mode::detect(switch, config), Mode::Invalid(_)),
            "{switch:?} {config:?}"
        );
    }
}

#[test]
fn podman_goes_through_sudo_as_the_host_user() {
    let mode = user("beaglesbx", CONFIG);
    let w = mode.command("podman", &os(&["ps", "-a"]), &[]).unwrap();
    assert_eq!(
        w,
        Wrapped {
            program: "/usr/bin/sudo".into(),
            args: os(&["-n", "-H", "-u", "beaglesbx", "--", PODMAN, "ps", "-a"]),
            via_sudo: true,
        }
    );
    // Anything else, and every call in the default mode, runs as is.
    let tmux = mode.command("tmux", &os(&["-V"]), &[]).unwrap();
    assert_eq!((tmux.program.as_str(), tmux.via_sudo), ("tmux", false));
    let me = Mode::Me.command("podman", &os(&["ps"]), &[]).unwrap();
    assert_eq!((me.program.as_str(), me.args), ("podman", os(&["ps"])));
}

#[test]
fn only_kept_names_may_carry_values_across_sudo() {
    let mode = user("beaglesbx", CONFIG);
    let creds = [
        ("CLAUDE_CODE_OAUTH_TOKEN", "x"),
        ("GH_TOKEN", "x"),
        ("GIT_CONFIG_COUNT", "2"),
        ("AWS_SESSION_TOKEN", "x"),
    ]
    .map(|(n, v)| (n.to_owned(), v.to_owned()));
    assert!(mode.command("podman", &os(&["exec"]), &creds).is_ok());
    let dropped = [("NPM_TOKEN".to_owned(), "x".to_owned())];
    let e = mode
        .command("podman", &os(&["exec"]), &dropped)
        .unwrap_err();
    assert!(e.to_string().contains("NPM_TOKEN"), "{e}");
    assert!(!e.to_string().contains("=x"), "never the value: {e}");
    assert!(kept("AWS_REGION") && !kept("HOME") && !kept("CLAUDE_CODE_OAUTH_TOKEN2"));
}

#[test]
fn an_invalid_mode_fails_podman_and_keeps_the_home_run_folders() {
    let mode = Mode::Invalid("broken".into());
    assert!(mode.command("podman", &[], &[]).is_err());
    assert_eq!(
        mode.runs_root(Path::new("/h")),
        Path::new("/h/.local/state/beagle/sandbox")
    );
    assert_eq!(
        user("b", CONFIG).runs_root(Path::new("/h")),
        Path::new("/Users/Shared/beagle-sandbox/runs")
    );
    assert_eq!(
        user("b", CONFIG).build_parent().unwrap(),
        Path::new("/Users/Shared/beagle-sandbox/tmp")
    );
}

#[test]
fn setup_sh_keeps_the_same_env_and_a_narrow_rule() {
    let keep = SETUP
        .lines()
        .find_map(|l| l.strip_prefix("KEEP_ENV=\""))
        .and_then(|l| l.strip_suffix('"'))
        .expect("KEEP_ENV=\"…\" in setup.sh");
    assert_eq!(keep.split(' ').collect::<Vec<_>>(), KEPT_ENV);
    assert!(SETUP.contains("set -euo pipefail"));
    assert!(SETUP.contains("ALL=(${SBX_USER}) NOPASSWD: ${PODMAN}"));
    assert!(SETUP.contains("visudo -c"));
    assert!(SETUP.contains(&format!("PODMAN=\"${{PODMAN:-{PODMAN}}}\"")));
    assert!(SETUP.contains(&format!("SHARED=\"{SHARED}\"")));
    assert!(SETUP.contains(&format!("CONFIG=\"{CONFIG}\"")));
}

/// Answers `podman machine ssh -- ls <home>` with `code`.
struct Ssh(i32, Vec<Vec<OsString>>);

impl crate::image::Runtime for Ssh {
    fn run(&mut self, _: &str, args: &[OsString]) -> io::Result<Option<i32>> {
        self.1.push(args.to_vec());
        Ok(Some(self.0))
    }
}

#[test]
fn doctor_names_the_mode_and_checks_the_home_is_unreadable() {
    let home = Path::new("/Users/someone");
    let mut rt = Ssh(0, Vec::new());
    let lines = doctor_lines(&Mode::Me, &mut rt, home, true);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].0 && lines[0].2.contains("someone (host-user mode off"));
    assert!(rt.1.is_empty(), "no podman call in the default mode");

    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("runs")).unwrap();
    let mode = Mode::User(HostUser {
        shared: dir.path().to_owned(),
        ..match user("beaglesbx", CONFIG) {
            Mode::User(h) => h,
            _ => unreachable!(),
        }
    });
    let readable = doctor_lines(&mode, &mut rt, home, true);
    assert!(readable[0].2.contains("beaglesbx via sudo"));
    assert!(readable[1].0, "{:?}", readable[1]);
    assert!(!readable[2].0 && readable[2].1, "home readable must fail");
    assert_eq!(
        rt.1[0],
        os(&["machine", "ssh", "--", "ls", "/Users/someone"])
    );

    let mut rt = Ssh(2, Vec::new());
    let sealed = doctor_lines(&mode, &mut rt, home, true);
    assert!(sealed[2].0 && sealed[2].2.contains("can't read /Users/someone"));
    let stopped = doctor_lines(&mode, &mut rt, home, false);
    assert!(!stopped[2].0 && !stopped[2].1, "a warning while stopped");

    let invalid = doctor_lines(&Mode::Invalid("x".into()), &mut rt, home, true);
    assert!(!invalid[0].0 && invalid[0].1);
}
