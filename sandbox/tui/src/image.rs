//! `beagle sandbox image build [--browser] [--toolchains <list>]`: builds
//! the agent image from the Containerfiles embedded in this binary
//! (`sandbox/deploy/`), so an installed `beagle` needs no checkout.
//! `--browser` also builds the browser variant on top of the base, for
//! plans with `browser = true`; `--toolchains go,rust` an image with
//! exactly those toolchains, on the base (or on the browser image with
//! `--browser`), for plans with `toolchains = ["go", "rust"]`. Each set is
//! its own image and its tag lists it.
//!
//! ```text
//! image build ──▶ temp dir ◀── CONTAINERFILE (+ .browser, + .toolchains)
//!                   │       ◀── policy/ (managed settings + hook source)
//!                   │
//!                   ▼
//!   base ─────────▶ beagle-sandbox:<version>
//!     ├─ browser ─▶ beagle-sandbox-browser:<version>
//!     │               └─ toolchains ─▶ beagle-sandbox-browser-<set>:<version>
//!     └─ toolchains ▶ beagle-sandbox-<set>:<version>    (<set>: e.g. go-rust)
//!   (each a `podman build --build-arg BASE=localhost/<parent>`, and
//!    `--build-arg TOOLCHAINS="go rust"` for a toolchains image)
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

pub(crate) mod policy;
mod stream;
#[cfg(test)]
mod tests;
mod variant;
#[cfg(test)]
mod variant_tests;

pub(crate) use variant::{Toolchains, Variant};

/// The Containerfile, embedded at compile time.
pub(crate) const CONTAINERFILE: &str = include_str!("../../deploy/Containerfile");

/// The browser variant's Containerfile (`FROM` the base image).
pub(crate) const CONTAINERFILE_BROWSER: &str = include_str!("../../deploy/Containerfile.browser");

/// The toolchains variant's Containerfile (`FROM` the base or the browser
/// image).
pub(crate) const CONTAINERFILE_TOOLCHAINS: &str =
    include_str!("../../deploy/Containerfile.toolchains");

/// The image name; the tag is the beagle version.
const IMAGE: &str = "beagle-sandbox";

/// The runtime binary (Podman, chosen in scout task 1).
const PODMAN: &str = "podman";

/// Runs a container-runtime command. The real one inherits stdio, so the
/// user watches the build; tests record the call instead.
pub(crate) trait Runtime {
    /// Runs `program args…` and returns its exit code (`None` when killed
    /// by a signal). `Err` when it can't be started at all.
    fn run(&mut self, program: &str, args: &[OsString]) -> io::Result<Option<i32>>;

    /// Like [`Runtime::run`], but captures stdout and stderr (together)
    /// instead of showing them. A fake that only records calls gets
    /// empty output.
    fn output(&mut self, program: &str, args: &[OsString]) -> io::Result<(Option<i32>, String)> {
        self.run(program, args).map(|code| (code, String::new()))
    }

    /// Runs a long command whose stdout is read line by line, such as one
    /// `claude -p` round through `podman exec`. `on_line` gets each line
    /// as `Some`, and `None` about once a second while the command is
    /// quiet; when it returns `false` the command is killed. A fake that
    /// only implements [`Runtime::output`] streams that output.
    fn stream(
        &mut self,
        program: &str,
        exec: &Exec,
        on_line: &mut dyn FnMut(Option<&str>) -> bool,
    ) -> io::Result<Option<i32>> {
        let (code, text) = self.output(program, &exec.args)?;
        for line in text.lines() {
            if !on_line(Some(line)) {
                break;
            }
        }
        Ok(code)
    }
}

/// One streamed command: its arguments, the environment it alone gets
/// (credentials: podman reads a value for each `--env NAME` in `args`
/// from here, so no value is on a command line), what to write to its
/// stdin, and where its stderr goes.
#[derive(Clone, Default)]
pub(crate) struct Exec {
    /// The arguments after the program.
    pub args: Vec<OsString>,
    /// `(name, value)` set on this process only. Never logged.
    pub env: Vec<(String, String)>,
    /// Written to stdin, which is then closed.
    pub stdin: String,
    /// Appends stderr to this file; `None` discards it.
    pub stderr: Option<std::path::PathBuf>,
}

impl std::fmt::Debug for Exec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.env.iter().map(|(n, _)| n.as_str()).collect();
        f.debug_struct("Exec")
            .field("args", &self.args)
            .field("env", &names)
            .finish_non_exhaustive()
    }
}

/// The real runtime: spawns the process and waits for it.
pub(crate) struct System;

/// Podman goes through sudo in host-user mode ([`crate::host`]).
impl Runtime for System {
    fn run(&mut self, program: &str, args: &[OsString]) -> io::Result<Option<i32>> {
        let w = crate::host::active().command(program, args, &[])?;
        Command::new(&w.program)
            .args(&w.args)
            .status()
            .map(|s| s.code())
    }

    fn output(&mut self, program: &str, args: &[OsString]) -> io::Result<(Option<i32>, String)> {
        let w = crate::host::active().command(program, args, &[])?;
        let o = Command::new(&w.program).args(&w.args).output()?;
        let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&o.stderr));
        Ok((o.status.code(), text))
    }

    fn stream(
        &mut self,
        program: &str,
        exec: &Exec,
        on_line: &mut dyn FnMut(Option<&str>) -> bool,
    ) -> io::Result<Option<i32>> {
        let w = crate::host::active().command(program, &exec.args, &exec.env)?;
        let exec = Exec {
            args: w.args,
            ..exec.clone()
        };
        stream::run(&w.program, &exec, w.via_sudo, on_line)
    }
}

/// The `podman build` arguments for `variant`, from a context dir holding
/// its Containerfile. A variant is told which image to build on, and a
/// toolchains image which toolchains to install (`TOOLCHAINS="go rust"`).
pub(crate) fn build_args(context: &Path, variant: Variant) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["build".into(), "--tag".into(), variant.tag().into()];
    if let Some(parent) = variant.parent() {
        args.push("--build-arg".into());
        args.push(format!("BASE=localhost/{}", parent.tag()).into());
    }
    if !variant.toolchains.is_empty() {
        args.push("--build-arg".into());
        args.push(format!("TOOLCHAINS={}", variant.toolchains.names().join(" ")).into());
    }
    args.push("--file".into());
    args.push(context.join(variant.containerfile().0).into_os_string());
    args.push(context.as_os_str().to_owned());
    args
}

/// `image build`: writes the Containerfiles to a temp build context and
/// runs `podman build` on it: `image` and the images it is built on,
/// parents first ([`Variant::to_build`]). The first failure stops it.
/// The temp dir is removed afterwards.
pub(crate) fn build(
    runtime: &mut dyn Runtime,
    image: Variant,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let context = match crate::host::build_dir("beagle-sandbox-image-") {
        Ok(dir) => dir,
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: create a build dir: {e}");
            return ExitCode::FAILURE;
        }
    };
    let variants = image.to_build();
    if let Err(e) = policy::write(context.path()) {
        let _ = writeln!(err, "{PROGRAM}: write the command policy: {e}");
        return ExitCode::FAILURE;
    }
    for &variant in &variants {
        let (name, text) = variant.containerfile();
        if let Err(e) = fs::write(context.path().join(name), text) {
            let _ = writeln!(err, "{PROGRAM}: write the {name}: {e}");
            return ExitCode::FAILURE;
        }
    }
    for &variant in &variants {
        if !build_one(runtime, context.path(), variant, out, err) {
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

/// Runs one `podman build`; `false` (after saying why) when it fails.
fn build_one(
    runtime: &mut dyn Runtime,
    context: &Path,
    variant: Variant,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> bool {
    let tag = variant.tag();
    let _ = writeln!(out, "building {tag} with {PODMAN}");
    let _ = out.flush();
    match runtime.run(PODMAN, &build_args(context, variant)) {
        Ok(Some(0)) => {
            let _ = writeln!(out, "built {tag}");
            true
        }
        Ok(code) => {
            let how = code.map_or_else(|| "was killed".to_owned(), |c| format!("exited {c}"));
            let _ = writeln!(
                err,
                "{PROGRAM}: {PODMAN} build of {tag} {how}; is the machine up? `{PODMAN} machine start`"
            );
            false
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let _ = writeln!(
                err,
                "{PROGRAM}: {PODMAN} not found; install it (`brew install podman`), then `{PODMAN} machine init` and `{PODMAN} machine start`"
            );
            false
        }
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: run {PODMAN}: {e}");
            false
        }
    }
}
