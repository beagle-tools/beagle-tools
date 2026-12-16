//! The command policy's files in the image build context: Claude Code's
//! managed settings (`sandbox/deploy/policy/`) and the source of the
//! `beagle-policy-hook` and `sbx-pr` binaries (`sandbox/lib/policy/`), which the
//! Containerfile compiles offline in its `policy` stage.
//!
//! ```text
//! <context>/policy/managed-settings.json
//! <context>/policy/hook/Cargo.toml        standalone (no workspace)
//! <context>/policy/hook/src/*.rs
//! ```

use std::fs;
use std::io;
use std::path::Path;

/// `/etc/claude-code/managed-settings.json` in the image.
pub(crate) const MANAGED_SETTINGS: &str =
    include_str!("../../../deploy/policy/managed-settings.json");

/// The hook crate's manifest outside the workspace: same names, no
/// dependencies, so `cargo build --offline` works.
pub(crate) const HOOK_MANIFEST: &str = r#"[package]
name = "beagle-sandbox-policy"
version = "0.1.0"
edition = "2021"
publish = false

[lib]
name = "beagle_sandbox_policy"
path = "src/lib.rs"

[[bin]]
name = "beagle-policy-hook"
path = "src/main.rs"

[[bin]]
name = "sbx-pr"
path = "src/sbx_pr.rs"

[profile.release]
lto = true
codegen-units = 1
strip = true
"#;

/// The hook crate's sources, by file name.
pub(crate) const HOOK_SOURCES: &[(&str, &str)] = &[
    ("lib.rs", include_str!("../../../lib/policy/src/lib.rs")),
    ("main.rs", include_str!("../../../lib/policy/src/main.rs")),
    ("aws.rs", include_str!("../../../lib/policy/src/aws.rs")),
    (
        "branches.rs",
        include_str!("../../../lib/policy/src/branches.rs"),
    ),
    ("gh.rs", include_str!("../../../lib/policy/src/gh.rs")),
    ("json.rs", include_str!("../../../lib/policy/src/json.rs")),
    (
        "netdeny.rs",
        include_str!("../../../lib/policy/src/netdeny.rs"),
    ),
    ("paths.rs", include_str!("../../../lib/policy/src/paths.rs")),
    ("rules.rs", include_str!("../../../lib/policy/src/rules.rs")),
    ("shell.rs", include_str!("../../../lib/policy/src/shell.rs")),
    ("stack.rs", include_str!("../../../lib/policy/src/stack.rs")),
    (
        "sbx_pr.rs",
        include_str!("../../../lib/policy/src/sbx_pr.rs"),
    ),
    (
        "restack.rs",
        include_str!("../../../lib/policy/src/restack.rs"),
    ),
    ("vcs.rs", include_str!("../../../lib/policy/src/vcs.rs")),
];

/// Writes the policy files under `<context>/policy/`.
pub(crate) fn write(context: &Path) -> io::Result<()> {
    let dir = context.join("policy");
    let src = dir.join("hook").join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        dir.join("requirements.toml"),
        include_str!("../../../deploy/policy/requirements.toml"),
    )?;
    fs::write(dir.join("managed-settings.json"), MANAGED_SETTINGS)?;
    fs::write(dir.join("hook").join("Cargo.toml"), HOOK_MANIFEST)?;
    for (name, text) in HOOK_SOURCES {
        fs::write(src.join(name), text)?;
    }
    Ok(())
}
