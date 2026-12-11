//! `beagle sandbox image build [--browser] [--toolchains]`: builds the
//! agent image from the Containerfiles embedded in this binary
//! (`sandbox/deploy/`), so an installed `beagle` needs no checkout.
//! `--browser` also builds the browser variant on top of the base, for
//! plans with `browser = true`; `--toolchains` the Rust + Python variant,
//! for plans with `toolchains = [...]`. With both, the toolchains file is
//! built a second time on the browser image, for plans that set both.
//!
//! ```text
//! image build ──▶ temp dir ◀── CONTAINERFILE (+ .browser, + .toolchains)
//!                   │       ◀── policy/ (managed settings + hook source)
//!                   │
//!                   ▼
//!   base ─────────▶ beagle-sandbox:<version>
//!     ├─ browser ─▶ beagle-sandbox-browser:<version>
//!     │               └─ toolchains ─▶ beagle-sandbox-browser-toolchains:<version>
//!     └─ toolchains ▶ beagle-sandbox-toolchains:<version>
//!   (each a `podman build --build-arg BASE=localhost/<parent>`)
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

/// One image `image build` can make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Variant {
    /// `beagle-sandbox`: the agent image.
    Base,
    /// `beagle-sandbox-browser`: the base plus Playwright and headless
    /// Chromium, built `FROM` the base.
    Browser,
    /// `beagle-sandbox-toolchains`: the base plus Rust and Python, built
    /// `FROM` the base.
    Toolchains,
    /// `beagle-sandbox-browser-toolchains`: the browser image plus Rust and
    /// Python (the toolchains file built `FROM` the browser image).
    BrowserToolchains,
}

impl Variant {
    /// The image a plan runs in: from its frontmatter's `browser = true`
    /// and `toolchains = [...]` (any language listed; one image has them
    /// all). A malformed plan gets the base; `plan check` reports why.
    pub(crate) fn for_plan(plan_text: &str) -> Self {
        Self::pick(
            crate::plan::browser(plan_text),
            !crate::plan::toolchains(plan_text).is_empty(),
        )
    }

    /// The image for the two choices.
    pub(crate) fn pick(browser: bool, toolchains: bool) -> Self {
        match (browser, toolchains) {
            (false, false) => Self::Base,
            (true, false) => Self::Browser,
            (false, true) => Self::Toolchains,
            (true, true) => Self::BrowserToolchains,
        }
    }

    /// The image name without the tag.
    fn name(self) -> String {
        match self {
            Self::Base => IMAGE.to_owned(),
            Self::Browser => format!("{IMAGE}-browser"),
            Self::Toolchains => format!("{IMAGE}-toolchains"),
            Self::BrowserToolchains => format!("{IMAGE}-browser-toolchains"),
        }
    }

    /// The image reference, e.g. `beagle-sandbox-browser:0.1.0`.
    pub(crate) fn tag(self) -> String {
        format!("{}:{}", self.name(), env!("CARGO_PKG_VERSION"))
    }

    /// The image this one is built `FROM`; `None` for the base.
    pub(crate) fn parent(self) -> Option<Self> {
        match self {
            Self::Base => None,
            Self::Browser | Self::Toolchains => Some(Self::Base),
            Self::BrowserToolchains => Some(Self::Browser),
        }
    }

    /// The Containerfile's name in the build dir, and its text.
    fn containerfile(self) -> (&'static str, &'static str) {
        match self {
            Self::Base => ("Containerfile", CONTAINERFILE),
            Self::Browser => ("Containerfile.browser", CONTAINERFILE_BROWSER),
            Self::Toolchains | Self::BrowserToolchains => {
                ("Containerfile.toolchains", CONTAINERFILE_TOOLCHAINS)
            }
        }
    }

    /// What `image build` makes for its flags, parents first.
    pub(crate) fn to_build(browser: bool, toolchains: bool) -> Vec<Self> {
        let mut out = vec![Self::Base];
        if browser {
            out.push(Self::Browser);
        }
        if toolchains {
            out.push(Self::Toolchains);
        }
        if browser && toolchains {
            out.push(Self::BrowserToolchains);
        }
        out
    }
}

/// The `podman build` arguments for `variant`, from a context dir holding
/// its Containerfile. A variant is told which image to build on.
pub(crate) fn build_args(context: &Path, variant: Variant) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["build".into(), "--tag".into(), variant.tag().into()];
    if let Some(parent) = variant.parent() {
        args.push("--build-arg".into());
        args.push(format!("BASE=localhost/{}", parent.tag()).into());
    }
    args.push("--file".into());
    args.push(context.join(variant.containerfile().0).into_os_string());
    args.push(context.as_os_str().to_owned());
    args
}

/// `image build`: writes the Containerfiles to a temp build context and
/// runs `podman build` on it: the base, then each variant the flags ask
/// for, parents first ([`Variant::to_build`]). The first failure stops it.
/// The temp dir is removed afterwards.
pub(crate) fn build(
    runtime: &mut dyn Runtime,
    browser: bool,
    toolchains: bool,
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
    let variants = Variant::to_build(browser, toolchains);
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
