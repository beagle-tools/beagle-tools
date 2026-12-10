//! Tests for `image build` and the image a plan picks, with a fake
//! runtime: no podman.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::ffi::OsString;
use std::fs;
use std::process::ExitCode;

/// Frontmatter with a title and no image options: runs in the base.
const BARE: &str = "+++\ntitle = \"t\"\n+++\n";

/// The example plan with `front` instead of its own `toolchains` line.
fn example_with(front: &str) -> String {
    include_str!("../../../examples/plan.md")
        .replacen("toolchains = [\"rust\"]\n", "", 1)
        .replacen("+++\n", &format!("+++\n{front}\n"), 1)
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

/// Records each call; answers with `result` instead of running anything.
struct FakeRuntime {
    calls: Vec<(String, Vec<OsString>)>,
    /// Each call's Containerfile as it was in the build dir during the call.
    seen: Vec<String>,
    result: fn() -> std::io::Result<Option<i32>>,
}

impl super::Runtime for FakeRuntime {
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
    let (code, out, err) = capture(|o, e| super::build(&mut rt, false, false, o, e));
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    let tag = format!("beagle-sandbox:{}", env!("CARGO_PKG_VERSION"));
    assert_eq!(super::Variant::Base.tag(), tag);
    assert!(out.contains(&format!("built {tag}")), "{out}");
    let [(program, args)] = rt.calls.as_slice() else {
        panic!("one call expected: {:?}", rt.calls)
    };
    assert_eq!(program, "podman");
    assert_eq!(args[..3], ["build", "--tag", tag.as_str()]);
    let context = args.last().unwrap();
    assert_eq!(rt.seen, [super::CONTAINERFILE]);
    assert!(
        !std::path::Path::new(context).exists(),
        "temp build dir should be removed"
    );
}

#[test]
fn image_build_reports_a_failed_build() {
    let mut rt = fake(|| Ok(Some(125)));
    let (code, _, err) = capture(|o, e| super::build(&mut rt, false, false, o, e));
    assert_eq!(code, ExitCode::FAILURE);
    assert!(err.contains("exited 125"), "{err}");
    assert!(err.contains("podman machine start"), "{err}");
}

#[test]
fn image_build_explains_a_missing_podman() {
    let mut rt = fake(|| Err(std::io::ErrorKind::NotFound.into()));
    let (code, _, err) = capture(|o, e| super::build(&mut rt, false, false, o, e));
    assert_eq!(code, ExitCode::FAILURE);
    assert!(err.contains("podman not found"), "{err}");
}

#[test]
fn image_build_browser_builds_the_base_then_the_browser_image_on_it() {
    let mut rt = fake(|| Ok(Some(0)));
    let (code, out, err) = capture(|o, e| super::build(&mut rt, true, false, o, e));
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    let version = env!("CARGO_PKG_VERSION");
    let base = format!("beagle-sandbox:{version}");
    let browser = format!("beagle-sandbox-browser:{version}");
    assert_eq!(super::Variant::Browser.tag(), browser);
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
        [super::CONTAINERFILE, super::CONTAINERFILE_BROWSER]
    );
    assert!(out.contains(&format!("built {base}")), "{out}");
    assert!(out.contains(&format!("built {browser}")), "{out}");
}

#[test]
fn image_build_browser_stops_when_the_base_fails() {
    let mut rt = fake(|| Ok(Some(1)));
    let (code, _, err) = capture(|o, e| super::build(&mut rt, true, false, o, e));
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
    use super::Variant;
    let plan = |front: &str| BARE.replacen("+++\n", &format!("+++\n{front}\n"), 1);
    assert_eq!(Variant::for_plan(BARE), Variant::Base);
    assert_eq!(Variant::for_plan(&plan("browser = true")), Variant::Browser);
    let rust = plan("toolchains = [\"rust\"]");
    assert_eq!(Variant::for_plan(&rust), Variant::Toolchains);
    let both = plan("browser = true\ntoolchains = [\"python\", \"rust\"]");
    assert_eq!(Variant::for_plan(&both), Variant::BrowserToolchains);
    // An empty list and a malformed one run in the base (`plan check`
    // reports the malformed one).
    assert_eq!(Variant::for_plan(&plan("toolchains = []")), Variant::Base);
    assert_eq!(
        Variant::for_plan(&plan("toolchains = \"rust\"")),
        Variant::Base
    );
}

#[test]
fn image_build_toolchains_builds_each_variant_on_its_parent() {
    let mut rt = fake(|| Ok(Some(0)));
    let (code, out, err) = capture(|o, e| super::build(&mut rt, true, true, o, e));
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    let v = env!("CARGO_PKG_VERSION");
    let tags_and_bases: Vec<(String, Option<String>)> = rt
        .calls
        .iter()
        .map(|(_, args)| {
            let base = args.iter().skip_while(|a| *a != "--build-arg").nth(1);
            (
                args[2].to_string_lossy().into_owned(),
                base.map(|b| b.to_string_lossy().into_owned()),
            )
        })
        .collect();
    let base_of = |parent: &str| Some(format!("BASE=localhost/{parent}:{v}"));
    assert_eq!(
        tags_and_bases,
        [
            (format!("beagle-sandbox:{v}"), None),
            (
                format!("beagle-sandbox-browser:{v}"),
                base_of("beagle-sandbox")
            ),
            (
                format!("beagle-sandbox-toolchains:{v}"),
                base_of("beagle-sandbox")
            ),
            (
                format!("beagle-sandbox-browser-toolchains:{v}"),
                base_of("beagle-sandbox-browser")
            ),
        ]
    );
    assert_eq!(
        rt.seen,
        [
            super::CONTAINERFILE,
            super::CONTAINERFILE_BROWSER,
            super::CONTAINERFILE_TOOLCHAINS,
            super::CONTAINERFILE_TOOLCHAINS
        ]
    );
    assert!(out.contains(&format!("built beagle-sandbox-browser-toolchains:{v}")));
    let mut rt = fake(|| Ok(Some(0)));
    let _ = capture(|o, e| super::build(&mut rt, false, true, o, e));
    assert_eq!(rt.calls.len(), 2, "base and toolchains only");
}

#[test]
fn toolchains_containerfile_keeps_its_promises() {
    let c = super::CONTAINERFILE_TOOLCHAINS;
    assert!(c.contains("FROM ${BASE}"), "built on another sandbox image");
    assert!(c.contains("--profile minimal"), "minimal rustup profile");
    assert!(
        c.contains("RUSTUP_HOME=/opt/rustup"),
        "root-owned toolchain"
    );
    assert!(
        c.contains("CARGO_HOME=/home/agent/.cargo"),
        "writable cache"
    );
    assert!(c.contains("python3-venv"));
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
fn check_names_the_image_a_variant_plan_runs_in() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ui.md");
    let v = env!("CARGO_PKG_VERSION");
    for (front, image) in [
        ("browser = true", "beagle-sandbox-browser"),
        ("toolchains = [\"rust\"]", "beagle-sandbox-toolchains"),
    ] {
        fs::write(&path, example_with(front)).unwrap();
        let (code, out, err) = capture(|o, e| crate::plan_check(&path, o, e));
        assert_eq!(code, ExitCode::SUCCESS, "{err}");
        assert_eq!(
            out,
            format!("{}: ok (runs in {image}:{v})\n", path.display())
        );
    }
}

#[test]
fn browser_containerfile_keeps_its_promises() {
    let c = super::CONTAINERFILE_BROWSER;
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
    let c = super::CONTAINERFILE;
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
    impl super::Runtime for Peek {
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
    let (code, _, err) = capture(|o, e| super::build(&mut rt, false, false, o, e));
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    assert_eq!(rt.0, [super::policy::MANAGED_SETTINGS]);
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
    let mut embedded: Vec<&str> = super::policy::HOOK_SOURCES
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
    let v = parse(super::policy::MANAGED_SETTINGS).unwrap();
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
    let c = super::CONTAINERFILE;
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
