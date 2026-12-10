//! Tests for the CLI: parsing, and `plan new` / `plan check` against temp
//! dirs.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::ffi::OsString;
use std::fs;
use std::process::ExitCode;

use super::cli::{parse, Command};
use super::{plan, plan_check, plan_new};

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
    assert_eq!(p(&[]), Ok(Command::Tui));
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
    assert!(p(&["run"]).unwrap_err().contains("give the plan file"));
    assert!(p(&["launch"])
        .unwrap_err()
        .contains("unknown command `launch`"));
    assert_eq!(
        p(&["net", "up", "demo"]),
        Ok(Command::NetUp {
            id: "demo".into(),
            plan: None
        })
    );
    assert_eq!(
        p(&["net", "up", "demo", "demo.md"]),
        Ok(Command::NetUp {
            id: "demo".into(),
            plan: Some("demo.md".into())
        })
    );
    assert_eq!(
        p(&["net", "down", "demo"]),
        Ok(Command::NetDown { id: "demo".into() })
    );
    assert!(p(&["net", "up"]).unwrap_err().contains("expected `<id>`"));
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
    let image = format!("beagle-sandbox-toolchains:{}", env!("CARGO_PKG_VERSION"));
    assert_eq!(out, format!("{}: ok (runs in {image})\n", path.display()));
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
    let build = |browser, toolchains| {
        Ok(Command::ImageBuild {
            browser,
            toolchains,
        })
    };
    assert_eq!(p(&["image", "build"]), build(false, false));
    assert_eq!(p(&["image", "build", "--browser"]), build(true, false));
    assert_eq!(p(&["image", "build", "--toolchains"]), build(false, true));
    assert_eq!(
        p(&["image", "build", "--toolchains", "--browser"]),
        build(true, true)
    );
    assert!(p(&["image", "build", "--browser", "--browser"]).is_err());
    assert!(p(&["image"]).unwrap_err().contains("expected `build`"));
    assert!(p(&["image", "build", "--chrome"])
        .unwrap_err()
        .contains("got `build --chrome`"));
    assert!(p(&["image", "push"]).unwrap_err().contains("got `push`"));
}
