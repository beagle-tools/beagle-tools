//! `beagle sandbox image build [--browser]`: builds the agent image from
//! the Containerfiles embedded in this binary (`sandbox/deploy/`), so an
//! installed `beagle` needs no checkout. `--browser` also builds the
//! browser variant on top of the base, for plans with `browser = true`.
//!
//! ```text
//! image build ──▶ temp dir ◀── CONTAINERFILE (+ CONTAINERFILE_BROWSER)
//!                   │       ◀── policy/ (managed settings + hook source)
//!                   │
//!                   ▼
//!   Runtime::run("podman", build --tag beagle-sandbox:<version> …)
//!   Runtime::run("podman", build --tag beagle-sandbox-browser:<version>
//!                          --build-arg BASE=localhost/beagle-sandbox:<version> …)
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

/// The Containerfile, embedded at compile time.
pub(crate) const CONTAINERFILE: &str = include_str!("../../deploy/Containerfile");

/// The browser variant's Containerfile (`FROM` the base image).
pub(crate) const CONTAINERFILE_BROWSER: &str = include_str!("../../deploy/Containerfile.browser");

/// The image name; the tag is the beagle version.
const IMAGE: &str = "beagle-sandbox";

/// The browser variant's image name, same tag.
const BROWSER_IMAGE: &str = "beagle-sandbox-browser";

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

impl Runtime for System {
    fn run(&mut self, program: &str, args: &[OsString]) -> io::Result<Option<i32>> {
        Command::new(program).args(args).status().map(|s| s.code())
    }

    fn output(&mut self, program: &str, args: &[OsString]) -> io::Result<(Option<i32>, String)> {
        let o = Command::new(program).args(args).output()?;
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
        stream::run(program, exec, on_line)
    }
}

/// One image `image build` can make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Variant {
    /// `beagle-sandbox`: the agent image.
    Base,
    /// `beagle-sandbox-browser`: the base plus Playwright and headless
    /// Chromium, built `FROM` the base.
    Browser,
}

impl Variant {
    /// The image a plan runs in: [`Variant::Browser`] when its frontmatter
    /// has `browser = true`.
    pub(crate) fn for_plan(browser: bool) -> Self {
        if browser {
            Self::Browser
        } else {
            Self::Base
        }
    }

    /// The image reference, e.g. `beagle-sandbox-browser:0.1.0`.
    pub(crate) fn tag(self) -> String {
        match self {
            Self::Base => tag(),
            Self::Browser => format!("{BROWSER_IMAGE}:{}", env!("CARGO_PKG_VERSION")),
        }
    }

    /// The Containerfile's name in the build dir, and its text.
    fn containerfile(self) -> (&'static str, &'static str) {
        match self {
            Self::Base => ("Containerfile", CONTAINERFILE),
            Self::Browser => ("Containerfile.browser", CONTAINERFILE_BROWSER),
        }
    }
}

/// The `podman build` arguments for `variant`, from a context dir holding
/// its Containerfile. The browser image is told which base to build on.
pub(crate) fn build_args(context: &Path, variant: Variant) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["build".into(), "--tag".into(), variant.tag().into()];
    if variant == Variant::Browser {
        args.push("--build-arg".into());
        args.push(format!("BASE=localhost/{}", Variant::Base.tag()).into());
    }
    args.push("--file".into());
    args.push(context.join(variant.containerfile().0).into_os_string());
    args.push(context.as_os_str().to_owned());
    args
}

/// `image build`: writes the Containerfiles to a temp build context and
/// runs `podman build` on it: the base, then (with `--browser`) the browser
/// image on top of it. The temp dir is removed afterwards.
pub(crate) fn build(
    runtime: &mut dyn Runtime,
    browser: bool,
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
    let variants: &[Variant] = if browser {
        &[Variant::Base, Variant::Browser]
    } else {
        &[Variant::Base]
    };
    if let Err(e) = policy::write(context.path()) {
        let _ = writeln!(err, "{PROGRAM}: write the command policy: {e}");
        return ExitCode::FAILURE;
    }
    for &variant in variants {
        let (name, text) = variant.containerfile();
        if let Err(e) = fs::write(context.path().join(name), text) {
            let _ = writeln!(err, "{PROGRAM}: write the {name}: {e}");
            return ExitCode::FAILURE;
        }
    }
    for &variant in variants {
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
