// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::*;

/// A fake `beagle` that records its arguments in `args` and prints
/// `stdout` with exit `code`. Never the real binary.
pub(crate) fn fake_beagle(dir: &Path, stdout: &str, code: i32) -> Switcher {
    let out = dir.join("out.json");
    std::fs::write(&out, stdout).unwrap();
    let program = dir.join("beagle");
    let script = format!(
        "#!/bin/sh\necho \"$@\" >> '{}'\ncat '{}'\necho 'step output' >&2\nexit {code}\n",
        dir.join("args").display(),
        out.display()
    );
    std::fs::write(&program, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    Switcher {
        program,
        timeout: Duration::from_secs(20),
    }
}

/// What the fake was run with, one line per run.
pub(crate) fn runs(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("args"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn off(tool: &str) -> Request<'_> {
    Request {
        tool,
        on: false,
        dry_run: false,
        force: false,
    }
}

#[test]
fn the_file_is_reread_only_when_it_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let file: PathBuf = tmp.path().join("beagle/features.toml");
    let features = Features::at(Some(file.clone()));
    assert!(features.is_on("rca"), "no file: everything is on");

    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "[features]\nrca = false\n").unwrap();
    assert!(!features.is_on("rca"), "picked up without a restart");
    assert!(features.is_on("scout"));
    assert!(features.is_on("serve"), "core is always on");

    std::fs::write(&file, "[features]\nrca = false\nstandup = false\n").unwrap();
    assert!(!features.is_on("standup"));

    std::fs::remove_file(&file).unwrap();
    assert!(features.is_on("rca") && features.is_on("standup"));

    std::fs::write(&file, "not [toml").unwrap();
    let broken = features.switches();
    assert!(broken.is_broken() && broken.is_on("rca"));
    assert!(Features::all_on().is_on("rca"));
}

#[test]
fn the_arguments_follow_the_request() {
    let args = |on, dry_run, force| {
        Switcher::args(&Request {
            tool: "rca",
            on,
            dry_run,
            force,
        })
        .join(" ")
    };
    assert_eq!(args(false, false, false), "features off --json");
    assert_eq!(
        args(false, true, true),
        "features off --json --dry-run --force"
    );
    assert_eq!(
        args(true, false, true),
        "features on --json",
        "--force is off-only"
    );
}

#[test]
fn a_report_an_error_body_and_garbage_are_told_apart() {
    let tmp = tempfile::tempdir().unwrap();
    let report = r#"{"features":[],"problems":[],"dry_run":true,"actions":[{"what":"note","ok":true,"message":"m"}]}"#;
    let Outcome::Done(done) = fake_beagle(tmp.path(), report, 0).run(&off("rca")) else {
        panic!("exit 0 with a report is done");
    };
    assert!(done.dry_run);
    assert_eq!(done.actions[0].what, "note");
    assert_eq!(runs(tmp.path()), ["features off --json rca"]);

    let busy = r#"{"error":{"code":"feature_busy","message":"1 run is live"}}"#;
    let Outcome::Refused(body) = fake_beagle(tmp.path(), busy, 1).run(&off("agent")) else {
        panic!("exit 1 with an error body is a refusal");
    };
    assert_eq!(
        (body.error.code.as_str(), body.error.message.as_str()),
        ("feature_busy", "1 run is live")
    );

    let Outcome::Failed(why) = fake_beagle(tmp.path(), "panic", 101).run(&off("rca")) else {
        panic!("garbage is a failure");
    };
    assert!(why.contains("step output"), "{why}");
    let Outcome::Failed(why) = fake_beagle(tmp.path(), "{", 0).run(&off("rca")) else {
        panic!("an unreadable report is a failure");
    };
    assert!(why.contains("unreadable"), "{why}");
}

#[test]
fn a_missing_or_slow_binary_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = Switcher {
        program: tmp.path().join("nope"),
        timeout: Duration::from_secs(5),
    };
    assert!(matches!(missing.run(&off("rca")), Outcome::Failed(_)));

    let mut slow = fake_beagle(tmp.path(), "{}", 0);
    let script = std::fs::read_to_string(&slow.program).unwrap();
    std::fs::write(
        &slow.program,
        script.replace("#!/bin/sh\n", "#!/bin/sh\nsleep 5\n"),
    )
    .unwrap();
    slow.timeout = Duration::from_millis(200);
    let Outcome::Failed(why) = slow.run(&off("rca")) else {
        panic!("a timeout is a failure");
    };
    assert!(why.contains("timed out"), "{why}");
}

#[test]
fn an_off_tool_answers_feature_off_by_its_name() {
    let e = off_error("rca");
    assert_eq!((e.status, e.code), (404, "feature_off"));
    assert_eq!(
        e.message,
        "RCA is turned off on this Mac — turn it on in Settings → Features, \
         or `beagle features on rca`"
    );
}
