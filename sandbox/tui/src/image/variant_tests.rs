//! Tests for the image a plan picks and the toolchains images, with a fake
//! runtime: no podman.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::fs;
use std::process::ExitCode;

use super::tests::{capture, example_with, fake, FakeRuntime, BARE};

/// The image with `browser` and the `toolchains`.
fn variant(browser: bool, toolchains: &[&str]) -> super::Variant {
    super::Variant {
        browser,
        toolchains: super::Toolchains::of(toolchains).unwrap(),
    }
}

#[test]
fn a_plan_picks_its_image() {
    use super::Variant;
    let plan = |front: &str| BARE.replacen("+++\n", &format!("+++\n{front}\n"), 1);
    assert_eq!(Variant::for_plan(BARE), Variant::BASE);
    assert_eq!(Variant::for_plan(&plan("browser = true")), Variant::BROWSER);
    let rust = plan("toolchains = [\"rust\"]");
    assert_eq!(Variant::for_plan(&rust), variant(false, &["rust"]));
    let both = plan("browser = true\ntoolchains = [\"rust\", \"python\"]");
    assert_eq!(Variant::for_plan(&both), variant(true, &["python", "rust"]));
    // An empty list and a malformed one run in the base (`plan check`
    // reports the malformed one).
    assert_eq!(Variant::for_plan(&plan("toolchains = []")), Variant::BASE);
    assert_eq!(
        Variant::for_plan(&plan("toolchains = \"rust\"")),
        Variant::BASE
    );
}

#[test]
fn a_toolchains_tag_lists_the_set_in_one_order() {
    let v = env!("CARGO_PKG_VERSION");
    for (browser, set, name) in [
        (false, &["rust"][..], "beagle-sandbox-rust"),
        (false, &["rust", "go"][..], "beagle-sandbox-go-rust"),
        (false, &["go", "rust", "go"][..], "beagle-sandbox-go-rust"),
        (
            false,
            &["terraform", "pnpm", "python", "go", "rust"][..],
            "beagle-sandbox-go-pnpm-python-rust-terraform",
        ),
        (true, &["pnpm"][..], "beagle-sandbox-browser-pnpm"),
    ] {
        assert_eq!(
            variant(browser, set).tag(),
            format!("{name}:{v}"),
            "{set:?}"
        );
    }
    assert!(super::Toolchains::of(&["java"])
        .unwrap_err()
        .contains("unknown toolchain `java`"));
    assert_eq!(
        variant(true, &["terraform", "go"]).build_command(),
        "beagle sandbox image build --browser --toolchains go,terraform"
    );
    for v in [
        super::Variant::BASE,
        super::Variant::BROWSER,
        variant(true, &["rust", "go"]),
        variant(false, &["pnpm"]),
    ] {
        assert_eq!(super::Variant::from_tag(&v.tag()), Some(v));
    }
    assert_eq!(super::Variant::from_tag("beagle-sandbox-proxy:1"), None);
    assert_eq!(super::Variant::from_tag("debian:12"), None);
    assert_eq!(
        super::Variant::BASE.build_command(),
        "beagle sandbox image build"
    );
}

/// Each call's `(tag, BASE build-arg, TOOLCHAINS build-arg)`.
fn tags_and_args(rt: &FakeRuntime) -> Vec<(String, Option<String>, Option<String>)> {
    rt.calls
        .iter()
        .map(|(_, args)| {
            let arg = |name: &str| {
                args.windows(2)
                    .filter(|w| w[0] == "--build-arg")
                    .map(|w| w[1].to_string_lossy().into_owned())
                    .find(|a| a.starts_with(name))
            };
            (
                args[2].to_string_lossy().into_owned(),
                arg("BASE="),
                arg("TOOLCHAINS="),
            )
        })
        .collect()
}

#[test]
fn image_build_toolchains_builds_the_set_on_its_parents() {
    let v = env!("CARGO_PKG_VERSION");
    let base_of = |parent: &str| Some(format!("BASE=localhost/{parent}:{v}"));
    let set = Some("TOOLCHAINS=go pnpm terraform".to_owned());

    let mut rt = fake(|| Ok(Some(0)));
    let image = variant(false, &["terraform", "go", "pnpm"]);
    let (code, out, err) = capture(|o, e| super::build(&mut rt, image, o, e));
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    assert_eq!(
        tags_and_args(&rt),
        [
            (format!("beagle-sandbox:{v}"), None, None),
            (
                format!("beagle-sandbox-go-pnpm-terraform:{v}"),
                base_of("beagle-sandbox"),
                set.clone()
            ),
        ]
    );
    assert_eq!(
        rt.seen,
        [super::CONTAINERFILE, super::CONTAINERFILE_TOOLCHAINS]
    );
    assert!(out.contains(&format!("built beagle-sandbox-go-pnpm-terraform:{v}")));

    let mut rt = fake(|| Ok(Some(0)));
    let image = variant(true, &["terraform", "go", "pnpm"]);
    let (code, _, err) = capture(|o, e| super::build(&mut rt, image, o, e));
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    assert_eq!(
        tags_and_args(&rt),
        [
            (format!("beagle-sandbox:{v}"), None, None),
            (
                format!("beagle-sandbox-browser:{v}"),
                base_of("beagle-sandbox"),
                None
            ),
            (
                format!("beagle-sandbox-browser-go-pnpm-terraform:{v}"),
                base_of("beagle-sandbox-browser"),
                set
            ),
        ]
    );
    assert_eq!(
        rt.seen,
        [
            super::CONTAINERFILE,
            super::CONTAINERFILE_BROWSER,
            super::CONTAINERFILE_TOOLCHAINS
        ]
    );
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
    assert!(c.contains("GOPATH=/home/agent/go"), "writable module cache");
    assert!(c.contains("CHECKPOINT_DISABLE=1"), "no terraform check-in");
    assert!(c.contains("python3-venv"));
    // Every toolchain is installed only when the set names it, and every
    // download but rustup's is pinned and checked.
    for t in crate::plan::TOOLCHAINS {
        assert!(
            c.contains(&format!("*\" {t} \"*")),
            "{t} is gated on TOOLCHAINS"
        );
    }
    for pin in ["GO", "TERRAFORM", "PNPM"] {
        assert!(c.contains(&format!("ARG {pin}_VERSION=")), "{pin} pinned");
        for arch in ["AMD64", "ARM64"] {
            let arg = format!("ARG {pin}_SHA256_{arch}=");
            let line = c.lines().find(|l| l.starts_with(&arg)).unwrap();
            let sum = &line[arg.len()..];
            assert!(
                sum.len() == 64 && sum.chars().all(|ch| ch.is_ascii_hexdigit()),
                "{arg} is a sha256"
            );
        }
    }
    assert_eq!(
        c.matches("sha256sum -c -").count(),
        3,
        "each download checked"
    );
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
    for (front, image, flags) in [
        ("browser = true", "beagle-sandbox-browser", " --browser"),
        (
            "toolchains = [\"rust\"]",
            "beagle-sandbox-rust",
            " --toolchains rust",
        ),
        (
            "toolchains = [\"terraform\", \"go\"]",
            "beagle-sandbox-go-terraform",
            " --toolchains go,terraform",
        ),
    ] {
        fs::write(&path, example_with(front)).unwrap();
        let (code, out, err) = capture(|o, e| crate::plan_check(&path, o, e));
        assert_eq!(code, ExitCode::SUCCESS, "{err}");
        assert_eq!(
            out,
            format!(
                "{}: ok (runs in {image}:{v}; build it with `beagle sandbox image build{flags}`)\n",
                path.display()
            )
        );
    }
}
