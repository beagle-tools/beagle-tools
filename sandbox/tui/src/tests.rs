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
    assert_eq!(
        p(&["image", "build"]),
        Ok(Command::ImageBuild { browser: false })
    );
    assert_eq!(
        p(&["image", "build", "--browser"]),
        Ok(Command::ImageBuild { browser: true })
    );
    assert!(p(&["image"]).unwrap_err().contains("expected `build`"));
    assert!(p(&["image", "build", "--chrome"])
        .unwrap_err()
        .contains("got `build --chrome`"));
    assert!(p(&["image", "push"]).unwrap_err().contains("got `push`"));
}

/// Records each call; answers with `result` instead of running anything.
struct FakeRuntime {
    calls: Vec<(String, Vec<OsString>)>,
    /// Each call's Containerfile as it was in the build dir during the call.
    seen: Vec<String>,
    result: fn() -> std::io::Result<Option<i32>>,
}

impl image::Runtime for FakeRuntime {
    fn run(&mut self, program: &str, args: &[OsString]) -> std::io::Result<Option<i32>> {
        let file = args.iter().skip_while(|a| *a != "--file").nth(1).unwrap();
        self.seen.push(fs::read_to_string(file).unwrap_or_default());
        self.calls.push((program.to_owned(), args.to_vec()));
        (self.result)()
    }
}

fn fake(result: fn() -> std::io::Result<Option<i32>>) -> FakeRuntime {
    FakeRuntime {
        calls: Vec::new(),
        seen: Vec::new(),
        result,
    }
}

#[test]
fn image_build_runs_podman_with_the_versioned_tag() {
    let mut rt = fake(|| Ok(Some(0)));
    let (code, out, err) = capture(|o, e| image::build(&mut rt, false, o, e));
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
    assert_eq!(rt.seen, [image::CONTAINERFILE]);
    assert!(
        !std::path::Path::new(context).exists(),
        "temp build dir should be removed"
    );
}

#[test]
fn image_build_reports_a_failed_build() {
    let mut rt = fake(|| Ok(Some(125)));
    let (code, _, err) = capture(|o, e| image::build(&mut rt, false, o, e));
    assert_eq!(code, ExitCode::FAILURE);
    assert!(err.contains("exited 125"), "{err}");
    assert!(err.contains("podman machine start"), "{err}");
}

#[test]
fn image_build_explains_a_missing_podman() {
    let mut rt = fake(|| Err(std::io::ErrorKind::NotFound.into()));
    let (code, _, err) = capture(|o, e| image::build(&mut rt, false, o, e));
    assert_eq!(code, ExitCode::FAILURE);
    assert!(err.contains("podman not found"), "{err}");
}

#[test]
fn image_build_browser_builds_the_base_then_the_browser_image_on_it() {
    let mut rt = fake(|| Ok(Some(0)));
    let (code, out, err) = capture(|o, e| image::build(&mut rt, true, o, e));
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    let version = env!("CARGO_PKG_VERSION");
    let base = format!("beagle-sandbox:{version}");
    let browser = format!("beagle-sandbox-browser:{version}");
    assert_eq!(image::Variant::Browser.tag(), browser);
    let [(_, first), (program, args)] = rt.calls.as_slice() else {
        panic!("two calls expected: {:?}", rt.calls)
    };
    assert_eq!(first[..3], ["build", "--tag", base.as_str()]);
    assert_eq!(program, "podman");
    let base_arg = format!("BASE=localhost/{base}");
    assert_eq!(
        args[..5],
        [
            "build",
            "--tag",
            browser.as_str(),
            "--build-arg",
            base_arg.as_str()
        ]
    );
    assert_eq!(
        rt.seen,
        [image::CONTAINERFILE, image::CONTAINERFILE_BROWSER]
    );
    assert!(out.contains(&format!("built {base}")), "{out}");
    assert!(out.contains(&format!("built {browser}")), "{out}");
}

#[test]
fn image_build_browser_stops_when_the_base_fails() {
    let mut rt = fake(|| Ok(Some(1)));
    let (code, _, err) = capture(|o, e| image::build(&mut rt, true, o, e));
    assert_eq!(code, ExitCode::FAILURE);
    assert_eq!(
        rt.calls.len(),
        1,
        "browser build must not run on a failed base"
    );
    assert!(err.contains("build of beagle-sandbox:"), "{err}");
}

#[test]
fn a_plan_picks_its_image() {
    assert_eq!(image::Variant::for_plan(false), image::Variant::Base);
    assert_eq!(image::Variant::for_plan(true), image::Variant::Browser);
}

#[test]
fn check_names_the_browser_image_for_a_browser_plan() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ui.md");
    let text = EXAMPLE.replacen("+++\n", "+++\nbrowser = true\n", 1);
    fs::write(&path, text).unwrap();
    let (code, out, err) = capture(|o, e| plan_check(&path, o, e));
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    let tag = format!("beagle-sandbox-browser:{}", env!("CARGO_PKG_VERSION"));
    assert_eq!(out, format!("{}: ok (runs in {tag})\n", path.display()));
}

#[test]
fn browser_containerfile_keeps_its_promises() {
    let c = image::CONTAINERFILE_BROWSER;
    assert!(c.contains("FROM ${BASE}"), "built on the base image");
    assert!(c.contains("PLAYWRIGHT_BROWSERS_PATH=/opt/ms-playwright"));
    assert!(c.contains("--only-shell chromium"), "headless shell only");
    assert!(
        c.trim_end().lines().any(|l| l == "USER agent"),
        "back to agent"
    );
    for line in c.lines().filter(|l| !l.trim_start().starts_with('#')) {
        assert!(!line.contains("sudo"), "sudo must not be installed: {line}");
        assert!(
            !line.to_ascii_uppercase().contains("_PROXY"),
            "proxy is set at run time, not baked in: {line}"
        );
    }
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

#[test]
fn image_build_puts_the_policy_in_the_context() {
    struct Peek(Vec<String>);
    impl image::Runtime for Peek {
        fn run(&mut self, _: &str, args: &[OsString]) -> std::io::Result<Option<i32>> {
            let context = std::path::PathBuf::from(args.last().unwrap());
            let settings = context.join("policy/managed-settings.json");
            self.0
                .push(fs::read_to_string(settings).unwrap_or_default());
            let main = context.join("policy/hook/src/main.rs");
            assert!(main.exists(), "hook source in the context");
            assert!(context.join("policy/hook/Cargo.toml").exists());
            Ok(Some(0))
        }
    }
    let mut rt = Peek(Vec::new());
    let (code, _, err) = capture(|o, e| image::build(&mut rt, false, o, e));
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    assert_eq!(rt.0, [image::policy::MANAGED_SETTINGS]);
}

#[test]
fn the_image_carries_every_hook_source_file() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../lib/policy/src");
    let mut on_disk: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| {
            std::path::Path::new(n)
                .extension()
                .is_some_and(|x| x == "rs")
        })
        .collect();
    on_disk.sort();
    let mut embedded: Vec<&str> = image::policy::HOOK_SOURCES
        .iter()
        .map(|(n, _)| *n)
        .collect();
    embedded.sort_unstable();
    assert_eq!(
        on_disk, embedded,
        "add new hook source files to image/policy.rs"
    );
}

#[test]
fn managed_settings_register_the_hook_and_lock_themselves() {
    use beagle_sandbox_policy::json::{parse, Value};
    let v = parse(image::policy::MANAGED_SETTINGS).unwrap();
    assert_eq!(v.get("allowManagedHooksOnly"), Some(&Value::Bool(true)));
    assert_eq!(
        v.get("allowManagedPermissionRulesOnly"),
        Some(&Value::Bool(true))
    );
    let Some(Value::Array(pre)) = v.get("hooks").and_then(|h| h.get("PreToolUse")) else {
        panic!("no PreToolUse hooks");
    };
    let matcher = pre[0].get("matcher").and_then(Value::as_str).unwrap();
    for tool in ["Bash", "Write", "Edit"] {
        assert!(matcher.split('|').any(|m| m == tool), "{tool} not hooked");
    }
    let Some(Value::Array(hooks)) = pre[0].get("hooks") else {
        panic!("no hook commands");
    };
    let cmd = hooks[0].get("command").and_then(Value::as_str).unwrap();
    assert_eq!(cmd, "/usr/local/bin/beagle-policy-hook");
    let c = image::CONTAINERFILE;
    assert!(
        c.contains(cmd),
        "the Containerfile installs the hook binary"
    );
    assert!(c.contains("/etc/claude-code/managed-settings.json"));
    assert!(c.contains("chmod 0644 /etc/claude-code/managed-settings.json"));
    let user = c.find("\nUSER agent\n").unwrap();
    assert!(
        c.find("/etc/claude-code/managed-settings.json").unwrap() < user,
        "installed as root"
    );
}
