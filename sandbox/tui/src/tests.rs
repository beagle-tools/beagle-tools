//! Tests for the CLI: parsing, and `plan new` / `plan check` against temp
//! dirs.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::ffi::OsString;
use std::fs;
use std::process::ExitCode;

use super::cli::{parse, Command};
use super::{image, plan, plan_check, plan_new};

const CREATED: &str = "2026-12-10T15:00:00Z";
const EXAMPLE: &str = include_str!("../../examples/plan.md");

fn p(args: &[&str]) -> Result<Command, String> {
    parse(args.iter().map(OsString::from).collect())
}

/// Runs `f` with in-memory stdout and stderr; returns the code and both.
fn capture(f: impl FnOnce(&mut Vec<u8>, &mut Vec<u8>) -> ExitCode) -> (ExitCode, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = f(&mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn parses_the_commands() {
    assert_eq!(p(&[]), Ok(Command::Help));
    assert_eq!(p(&["--help"]), Ok(Command::Help));
    assert_eq!(p(&["version"]), Ok(Command::Version));
    assert_eq!(
        p(&["plan", "new", "demo"]),
        Ok(Command::PlanNew {
            name: "demo".into()
        })
    );
    assert_eq!(
        p(&["plan", "check", "demo.md"]),
        Ok(Command::PlanCheck {
            file: "demo.md".into()
        })
    );
    assert!(p(&["plan", "new"])
        .unwrap_err()
        .contains("give the plan a name"));
    assert!(p(&["plan", "check"])
        .unwrap_err()
        .contains("give the plan file"));
    assert!(p(&["plan", "run", "x"])
        .unwrap_err()
        .contains("expected `new <name>` or `check <file>`"));
    assert!(p(&["run"]).unwrap_err().contains("unknown command `run`"));
}

#[test]
fn new_writes_the_template_then_check_fails_until_filled() {
    let dir = tempfile::tempdir().unwrap();
    let name = dir.path().join("demo");
    let (code, out, _) = capture(|o, e| plan_new(&name, CREATED, o, e));
    assert_eq!(code, ExitCode::SUCCESS);
    let path = dir.path().join("demo.md");
    assert!(
        out.starts_with(&format!("wrote {}", path.display())),
        "{out}"
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        plan::template("demo", CREATED)
    );

    let (code, _, err) = capture(|o, e| plan_check(&path, o, e));
    assert_eq!(code, ExitCode::FAILURE);
    assert!(
        err.contains("## Goal: still holds placeholder text <"),
        "{err}"
    );
    assert!(
        err.contains(&format!("{} problems;", plan::SECTIONS.len())),
        "{err}"
    );

    fs::write(&path, EXAMPLE).unwrap();
    let (code, out, err) = capture(|o, e| plan_check(&path, o, e));
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    assert_eq!(out, format!("{}: ok\n", path.display()));
}

#[test]
fn new_keeps_an_md_name_and_never_overwrites() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fix-retry.md");
    fs::write(&path, "mine").unwrap();
    let (code, _, err) = capture(|o, e| plan_new(&path, CREATED, o, e));
    assert_eq!(code, ExitCode::FAILURE);
    assert!(err.contains("already exists; not overwriting it"), "{err}");
    assert_eq!(fs::read_to_string(&path).unwrap(), "mine");
}

#[test]
fn new_refuses_a_bad_name() {
    let dir = tempfile::tempdir().unwrap();
    let (code, _, err) = capture(|o, e| plan_new(&dir.path().join("My Plan"), CREATED, o, e));
    assert_eq!(code, ExitCode::from(2));
    assert!(err.contains("`My Plan` is not a plan name"), "{err}");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn check_reports_an_unreadable_file() {
    let dir = tempfile::tempdir().unwrap();
    let (code, _, err) = capture(|o, e| plan_check(&dir.path().join("nope.md"), o, e));
    assert_eq!(code, ExitCode::FAILURE);
    assert!(err.contains("read "), "{err}");
}

#[test]
fn parses_image_build() {
    assert_eq!(p(&["image", "build"]), Ok(Command::ImageBuild));
    assert!(p(&["image"]).unwrap_err().contains("expected `build`"));
    assert!(p(&["image", "push"]).unwrap_err().contains("got `push`"));
}

/// Records each call; answers with `result` instead of running anything.
struct FakeRuntime {
    calls: Vec<(String, Vec<OsString>)>,
    /// The Containerfile as it was in the build dir during the call.
    seen: Option<String>,
    result: fn() -> std::io::Result<Option<i32>>,
}

impl image::Runtime for FakeRuntime {
    fn run(&mut self, program: &str, args: &[OsString]) -> std::io::Result<Option<i32>> {
        let file = args.iter().skip_while(|a| *a != "--file").nth(1).unwrap();
        self.seen = fs::read_to_string(file).ok();
        self.calls.push((program.to_owned(), args.to_vec()));
        (self.result)()
    }
}

fn fake(result: fn() -> std::io::Result<Option<i32>>) -> FakeRuntime {
    FakeRuntime {
        calls: Vec::new(),
        seen: None,
        result,
    }
}

#[test]
fn image_build_runs_podman_with_the_versioned_tag() {
    let mut rt = fake(|| Ok(Some(0)));
    let (code, out, err) = capture(|o, e| image::build(&mut rt, o, e));
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    let tag = format!("beagle-sandbox:{}", env!("CARGO_PKG_VERSION"));
    assert_eq!(image::tag(), tag);
    assert!(out.contains(&format!("built {tag}")), "{out}");
    let [(program, args)] = rt.calls.as_slice() else {
        panic!("one call expected: {:?}", rt.calls)
    };
    assert_eq!(program, "podman");
    assert_eq!(args[..3], ["build", "--tag", tag.as_str()]);
    let context = args.last().unwrap();
    assert_eq!(rt.seen.as_deref(), Some(image::CONTAINERFILE));
    assert!(
        !std::path::Path::new(context).exists(),
        "temp build dir should be removed"
    );
}

#[test]
fn image_build_reports_a_failed_build() {
    let mut rt = fake(|| Ok(Some(125)));
    let (code, _, err) = capture(|o, e| image::build(&mut rt, o, e));
    assert_eq!(code, ExitCode::FAILURE);
    assert!(err.contains("exited 125"), "{err}");
    assert!(err.contains("podman machine start"), "{err}");
}

#[test]
fn image_build_explains_a_missing_podman() {
    let mut rt = fake(|| Err(std::io::ErrorKind::NotFound.into()));
    let (code, _, err) = capture(|o, e| image::build(&mut rt, o, e));
    assert_eq!(code, ExitCode::FAILURE);
    assert!(err.contains("podman not found"), "{err}");
}

#[test]
fn containerfile_keeps_its_promises() {
    let c = image::CONTAINERFILE;
    assert!(c.contains("useradd --uid 1000"), "agent user is uid 1000");
    assert!(c.contains("\nUSER agent\n"), "runs as agent");
    for line in c.lines().filter(|l| !l.trim_start().starts_with('#')) {
        assert!(!line.contains("sudo"), "sudo must not be installed: {line}");
        assert!(
            !line.to_ascii_uppercase().contains("_PROXY"),
            "proxy is set at run time, not baked in: {line}"
        );
    }
}
