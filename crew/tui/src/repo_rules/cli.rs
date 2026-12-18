//! `beagle crew rules [<project>]` (`rules apply` is `apply.rs`), and the repo rules part of `config
//! check`: which rule file each project's lead gets, and its mode; then a
//! warning for each repo with no `gh_user` when gh holds several logins.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::config::{self, Config};
use crate::ports::Host;
use crate::state::StateDir;

/// `rules [<project>] [--config P]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    /// One project, else every `[projects.*]` entry.
    pub project: Option<String>,
    /// `--config`.
    pub config: Option<OsString>,
}

/// Parses the words after `rules`.
pub(crate) fn parse(rest: &[OsString]) -> Result<crate::cli::Command, String> {
    if rest.first().is_some_and(|w| w == "apply") {
        return super::apply::parse_args(&rest[1..]);
    }
    let mut args = Args {
        project: None,
        config: None,
    };
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy();
        let config = if text == "--config" {
            Some(it.next().cloned().ok_or("--config: needs a value")?)
        } else {
            text.strip_prefix("--config=").map(OsString::from)
        };
        if let Some(c) = config {
            if args.config.replace(c).is_some() {
                return Err("--config: given twice".to_owned());
            }
        } else if text.starts_with('-') {
            return Err(format!("rules: unknown flag `{text}`"));
        } else if args.project.replace(text.into_owned()).is_some() {
            return Err("rules: give at most one project".to_owned());
        }
    }
    Ok(crate::cli::Command::Rules(args))
}

/// Runs `rules`: one line per project on `out`, or the problems on `err`.
pub(crate) fn run(args: Args, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    run_on(args, &crate::system::RealHost, out, err)
}

/// [`run`] with `host` for `gh auth status` (the unmapped-repo warnings).
pub(crate) fn run_on(
    args: Args,
    host: &dyn Host,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let Some(path) = args.config.map(PathBuf::from).or_else(config::default_path) else {
        let _ = writeln!(
            err,
            "beagle crew: no config folder ($HOME is unset); pass --config"
        );
        return ExitCode::FAILURE;
    };
    let loaded = match config::load(&path) {
        Ok(c) => c,
        Err(problems) => {
            crate::killswitch_cli::print_config_problems(&path, &problems, err);
            return ExitCode::FAILURE;
        }
    };
    let projects = match args.project {
        None => super::configured(&loaded),
        Some(slug) => {
            // Not in crew.toml: the folder its lead was started in.
            let dir = loaded.project_dir(&slug).or_else(|| {
                let root = StateDir::default_root()?;
                Some(StateDir::new(root).read_lead(&slug).ok()??.dir)
            });
            let Some(dir) = dir else {
                let _ = writeln!(
                    err,
                    "beagle crew: `{slug}` has no folder: not in crew.toml and no lead record"
                );
                return ExitCode::FAILURE;
            };
            vec![(slug, dir)]
        }
    };
    let Some(lines) = lines(&loaded, &path, &projects, err) else {
        return ExitCode::FAILURE;
    };
    let _ = writeln!(out, "repo rules: {}", super::dir(&loaded, &path).display());
    if projects.is_empty() {
        let _ = writeln!(out, "(no [projects.*] in crew.toml)");
    }
    for l in lines {
        let _ = writeln!(out, "{l}");
    }
    for w in warnings(&loaded, &path, &projects, host) {
        let _ = writeln!(out, "warning: {w}");
    }
    ExitCode::SUCCESS
}

/// [`super::login_warnings`] for `projects`; gh is asked only when some
/// repo has no login, and a failure to ask warns of nothing.
pub(crate) fn warnings(
    config: &Config,
    path: &Path,
    projects: &[(String, PathBuf)],
    host: &dyn Host,
) -> Vec<String> {
    let unmapped = super::unmapped(config, path, projects).unwrap_or_default();
    if unmapped.is_empty() {
        return Vec::new();
    }
    host.gh_logins()
        .map(|logins| super::login_warnings(&unmapped, &logins))
        .unwrap_or_default()
}

/// `config check`'s repo rules block (`# repo rules: <dir>`, then one
/// `# <project>: …` line each), or `None` after printing every rule file
/// problem on `err`.
pub(crate) fn check_report(config: &Config, path: &Path, err: &mut dyn Write) -> Option<String> {
    let lines = lines(config, path, &super::configured(config), err)?;
    let mut text = format!("# repo rules: {}\n", super::dir(config, path).display());
    for l in lines {
        text.push_str("# ");
        text.push_str(&l);
        text.push('\n');
    }
    Some(text)
}

fn lines(
    config: &Config,
    path: &Path,
    projects: &[(String, PathBuf)],
    err: &mut dyn Write,
) -> Option<Vec<String>> {
    match super::report(config, path, projects) {
        Ok(lines) => Some(lines),
        Err(problems) => {
            let dir = super::dir(config, path);
            for p in &problems {
                let _ = writeln!(err, "beagle crew: {}: {p}", dir.display());
            }
            let _ = writeln!(
                err,
                "beagle crew: {} repo rule problem(s); crew starts no lead until they are fixed",
                problems.len()
            );
            None
        }
    }
}
