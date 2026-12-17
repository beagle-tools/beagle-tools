//! `beagle crew stop --all`, `unstop`, `audit` and `ready` on the real
//! ports, and the audit lines written before a crew is built.

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::{audit, config, lead, ports, state, system, PROGRAM};

/// Asks before `stop --all` on a terminal; refuses without one.
pub(crate) fn confirm(out: &mut dyn Write, err: &mut dyn Write) -> bool {
    use std::io::{BufRead as _, IsTerminal as _};
    if !io::stdin().is_terminal() {
        let _ = writeln!(
            err,
            "{PROGRAM}: stop --all stops every lead and the manager and sets STOP; pass --yes \
             to confirm (stdin is not a terminal)"
        );
        return false;
    }
    let _ = write!(
        out,
        "Stop every lead and the manager, and set STOP so nothing starts until \
         `beagle crew unstop`? [y/N] "
    );
    let _ = out.flush();
    let mut answer = String::new();
    let _ = io::stdin().lock().read_line(&mut answer);
    if matches!(answer.trim(), "y" | "Y" | "yes") {
        return true;
    }
    let _ = writeln!(err, "{PROGRAM}: not confirmed; nothing done");
    false
}

/// `stop --all` and `unstop`: they must work with a broken crew.toml (the
/// kill switch can't depend on it), so a config that doesn't load is a
/// warning and the defaults are used (`quiet`: `unstop`, which reads none
/// of it, says nothing).
pub(crate) fn killswitch(
    config: Option<OsString>,
    quiet: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
    f: impl FnOnce(&lead::Crew<'_>) -> Result<lead::Report, String>,
) -> ExitCode {
    let path = config
        .map(PathBuf::from)
        .or_else(config::default_path)
        .unwrap_or_default();
    let loaded = config::load(&path).unwrap_or_else(|problems| {
        if quiet {
            return config::Config::default();
        }
        let _ = writeln!(
            err,
            "{PROGRAM}: warning: {}: {} (going on with the defaults)",
            path.display(),
            problems.first().map_or("invalid", String::as_str)
        );
        config::Config::default()
    });
    crate::with_crew(&loaded, &path, err, |crew, err| match f(crew) {
        Ok(lines) => {
            for l in lines {
                let _ = writeln!(out, "{l}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: {e}");
            ExitCode::FAILURE
        }
    })
}

/// `beagle crew audit`: the audit log, filtered.
pub(crate) fn audit(
    since: Option<u64>,
    project: Option<String>,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let Some(root) = state::StateDir::default_root() else {
        let _ = writeln!(err, "{PROGRAM}: no state folder ($HOME is unset)");
        return ExitCode::FAILURE;
    };
    let now = ports::Host::now(&system::RealHost);
    let filter = audit::Filter {
        since: since.map(|s| now - i64::try_from(s).unwrap_or(i64::MAX)),
        project,
    };
    let lines = audit::query(&state::StateDir::new(root), &filter);
    let text = if json {
        lines
            .iter()
            .filter_map(|l| serde_json::to_string(l).ok())
            .map(|l| l + "\n")
            .collect()
    } else if lines.is_empty() {
        "no audit lines\n".to_owned()
    } else {
        audit::render(&lines)
    };
    let _ = out.write_all(text.as_bytes());
    ExitCode::SUCCESS
}

/// Records `config.invalid` when a command refuses to act on crew.toml.
pub(crate) fn audit_invalid_config(path: &Path, problems: &[String]) {
    let Some(root) = state::StateDir::default_root() else {
        return;
    };
    let now = ports::Host::now(&system::RealHost);
    let mut line = audit::Line::new(
        now,
        "config.invalid",
        "refused",
        audit::ActorView::of(crate::authority::caller()),
    );
    line.config = Some(path.display().to_string());
    line.detail = serde_json::json!({ "problems": problems.len() });
    let _ = audit::append(&state::StateDir::new(root), &line);
}

/// Records a command refused before it loaded anything (`--config` or the
/// watcher from a crew session): `limit.refused`, limit `role`.
pub(crate) fn audit_refused(state: &state::StateDir, actor: lead::Actor, verb: &str) {
    let now = ports::Host::now(&system::RealHost);
    let mut line = audit::Line::new(now, "limit.refused", "refused", audit::ActorView::of(actor));
    line.detail = serde_json::json!({ "limit": "role", "verb": verb });
    let _ = audit::append(state, &line);
}

/// `beagle crew ready <project>`: needs no crew.toml.
pub(crate) fn ready(project: &str, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    let Some(root) = state::StateDir::default_root() else {
        let _ = writeln!(err, "{PROGRAM}: no state folder ($HOME is unset)");
        return ExitCode::FAILURE;
    };
    let state = state::StateDir::new(root);
    match state.mark_ready(project, ports::Host::now(&system::RealHost)) {
        Ok(()) => {
            let _ = writeln!(out, "{project}: handoff marked ready");
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: {e}");
            ExitCode::FAILURE
        }
    }
}

/// crew.toml's problems, one line each; a lone problem is the whole
/// message, several end with what to do.
pub(crate) fn print_config_problems(
    path: &std::path::Path,
    problems: &[String],
    err: &mut dyn std::io::Write,
) {
    for p in problems {
        let _ = writeln!(err, "{PROGRAM}: {}: {p}", path.display());
    }
    if problems.len() > 1 {
        let _ = writeln!(
            err,
            "{PROGRAM}: crew won't act until crew.toml is fixed (`beagle crew setup` checks it)"
        );
    }
}

/// Parses `audit [--since DUR] [--project P] [--json]`.
pub(crate) fn parse_audit(rest: &[OsString]) -> Result<crate::cli::Command, String> {
    let (mut since, mut project, mut json) = (None, None, false);
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy().into_owned();
        let (flag, inline) = match text.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_owned(), Some(v.to_owned())),
            _ => (text.clone(), None),
        };
        let mut value = |flag: &str| -> Result<String, String> {
            inline.clone().map_or_else(
                || {
                    it.next()
                        .map(|v| v.to_string_lossy().into_owned())
                        .ok_or(format!("{flag}: needs a value"))
                },
                Ok,
            )
        };
        match flag.as_str() {
            "--json" => json = true,
            "--since" => {
                let v = value("--since")?;
                let days = v
                    .strip_suffix('d')
                    .and_then(|n| n.parse::<u64>().ok())
                    .and_then(|n| n.checked_mul(86_400));
                let secs = days
                    .or_else(|| crate::config::parse_duration(&v))
                    .ok_or(format!("--since: `{v}` is not a duration like 30m, 2h, 1d"))?;
                since = Some(secs);
            }
            "--project" => project = Some(value("--project")?),
            t => return Err(format!("audit: unexpected `{t}`")),
        }
    }
    Ok(crate::cli::Command::Audit {
        since,
        project,
        json,
    })
}
