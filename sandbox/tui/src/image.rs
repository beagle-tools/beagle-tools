//! `beagle sandbox image build`: builds the agent image from the
//! Containerfile embedded in this binary (`sandbox/deploy/Containerfile`),
//! so an installed `beagle` needs no checkout.
//!
//! ```text
//! image build ──▶ temp dir ◀── CONTAINERFILE (include_str!)
//!                   │
//!                   ▼
//!   Runtime::run("podman", build --tag beagle-sandbox:<version> …)
//! ```
//!
//! The container runtime sits behind [`Runtime`] so tests use a fake and
//! never touch podman.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, ExitCode};

use super::PROGRAM;

/// The Containerfile, embedded at compile time.
pub(crate) const CONTAINERFILE: &str = include_str!("../../deploy/Containerfile");

/// The image name; the tag is the beagle version.
const IMAGE: &str = "beagle-sandbox";

/// The runtime binary (Podman, chosen in scout task 1).
const PODMAN: &str = "podman";

/// The image reference `image build` produces, e.g. `beagle-sandbox:0.1.0`.
pub(crate) fn tag() -> String {
    format!("{IMAGE}:{}", env!("CARGO_PKG_VERSION"))
}

/// Runs a container-runtime command. The real one inherits stdio, so the
/// user watches the build; tests record the call instead.
pub(crate) trait Runtime {
    /// Runs `program args…` and returns its exit code (`None` when killed
    /// by a signal). `Err` when it can't be started at all.
    fn run(&mut self, program: &str, args: &[OsString]) -> io::Result<Option<i32>>;
}

/// The real runtime: spawns the process and waits for it.
pub(crate) struct System;

impl Runtime for System {
    fn run(&mut self, program: &str, args: &[OsString]) -> io::Result<Option<i32>> {
        Command::new(program).args(args).status().map(|s| s.code())
    }
}

/// The `podman build` arguments for a context dir holding `Containerfile`.
pub(crate) fn build_args(context: &Path, tag: &str) -> Vec<OsString> {
    vec![
        "build".into(),
        "--tag".into(),
        tag.into(),
        "--file".into(),
        context.join("Containerfile").into_os_string(),
        context.as_os_str().to_owned(),
    ]
}

/// `image build`: writes the Containerfile to a temp build context and
/// runs `podman build` on it. The temp dir is removed afterwards.
pub(crate) fn build(
    runtime: &mut dyn Runtime,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let context = match tempfile::Builder::new()
        .prefix("beagle-sandbox-image-")
        .tempdir()
    {
        Ok(dir) => dir,
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: create a build dir: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = fs::write(context.path().join("Containerfile"), CONTAINERFILE) {
        let _ = writeln!(err, "{PROGRAM}: write the Containerfile: {e}");
        return ExitCode::FAILURE;
    }
    let tag = tag();
    let _ = writeln!(out, "building {tag} with {PODMAN}");
    let _ = out.flush();
    match runtime.run(PODMAN, &build_args(context.path(), &tag)) {
        Ok(Some(0)) => {
            let _ = writeln!(out, "built {tag}");
            ExitCode::SUCCESS
        }
        Ok(code) => {
            let how = code.map_or_else(|| "was killed".to_owned(), |c| format!("exited {c}"));
            let _ = writeln!(
                err,
                "{PROGRAM}: {PODMAN} build {how}; is the machine up? `{PODMAN} machine start`"
            );
            ExitCode::FAILURE
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let _ = writeln!(
                err,
                "{PROGRAM}: {PODMAN} not found; install it (`brew install podman`), then `{PODMAN} machine init` and `{PODMAN} machine start`"
            );
            ExitCode::FAILURE
        }
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: run {PODMAN}: {e}");
            ExitCode::FAILURE
        }
    }
}
