//! `--scout-project P --scout-task T`: the run reports into a task someone
//! else owns (a crew lead's) instead of mirroring into a `sandbox-<id>`
//! project of its own ([`super::mirror`]).
//!
//! ```text
//! run/resume ─▶ resolve(P, T): both exist, P not done|dropped, T not done|skipped
//!            ─▶ run.toml + state.json: scout_project = P, scout_task = <T's stem>
//! every sync ─▶ <run>/scout/sandbox-<id>/ (the agent's own project, checked as ever)
//!   ├─ log.md + runner events + net changes ─▶ new lines only, cleaned, capped
//!   ├─ the agent's tasks ─▶ a "steps 2/5 done; on 03-…" line, once per new summary
//!   │                       ─▶ append `- **<now>** `T` sbx-<id>: …` to <store>/P/log.md
//!   └─ beagle://sandbox/<id> + the PR stack ─▶ T's `links` (only if missing)
//! ```
//!
//! What is mirrored: log lines (the agent's, the runner's, net changes), a
//! step summary, and links. What is not: the agent's project file, its
//! task files and their statuses, its sessions. Nothing here writes a
//! status, so a sandbox can't mark the lead's task done or blocked, and P
//! gets no files: only lines appended to its `log.md` and links on T.
//!
//! The forwarding itself is [`super::forward`].
//!
//! Everything forwarded is the agent's text, so it is untrusted: terminal
//! escapes, control characters and bidi or zero-width characters are
//! removed, it becomes one line of at most [`super::forward::MAX_LINE`] characters, and
//! the stamp is the host's, not the agent's. At most [`super::forward::MAX_PER_SYNC`] lines
//! go per sync and [`super::forward::MAX_FORWARDED`] per run, so a chatty agent can't
//! flood the lead's log.

use std::fs;
use std::path::{Path, PathBuf};

use super::folder::{RunToml, State};
use super::mirror;
use super::mirror_check::{slug_ok, split, task_name};

/// A lead's scout task the run reports into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    /// The project's slug.
    pub project: String,
    /// The task's file stem, `03-add-retry`.
    pub task: String,
}

impl Target {
    /// The target `state` names, if it names one.
    pub(crate) fn of(state: &State) -> Option<Self> {
        Some(Self {
            project: state.scout_project.clone()?,
            task: state.scout_task.clone()?,
        })
    }
}

/// The flags' values, before the store is read: both or neither.
pub(crate) fn flags(
    project: Option<String>,
    task: Option<String>,
) -> Result<Option<(String, String)>, String> {
    match (project, task) {
        (None, None) => Ok(None),
        (Some(p), Some(t)) => {
            if !slug_ok(&p) {
                return Err(format!(
                    "--scout-project: `{p}` is not a scout project slug"
                ));
            }
            if !task_ref_ok(&t) {
                return Err(format!(
                    "--scout-task: `{t}` is not a scout task (its number, slug or `NN-slug`)"
                ));
            }
            Ok(Some((p, t)))
        }
        _ => Err("--scout-project and --scout-task go together".to_owned()),
    }
}

/// The store `beagle scout root` names (this binary asks), as the mirror
/// finds it.
pub(crate) fn store_root() -> Result<PathBuf, String> {
    use super::mirror::Store as _;
    mirror::BeagleScout {
        beagle: std::env::current_exe().unwrap_or_else(|_| "beagle".into()),
        found: None,
    }
    .root()
}

/// The target a new run reports into: the flags' project and task,
/// checked against the store; `None` without them.
pub(crate) fn for_run(flags: Option<(String, String)>) -> Result<Option<Target>, String> {
    flags
        .map(|(p, t)| resolve(&store_root()?, &p, &t))
        .transpose()
}

/// The target a resume of `run` reports into: the flags when given, else
/// the one the run had, checked again (it may have closed since). `None`
/// for a run with its own project.
pub(crate) fn for_resume(
    run: &RunToml,
    flags: Option<(String, String)>,
    root: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<Option<Target>, String> {
    let wanted = flags.or_else(|| Some((run.scout_project.clone()?, run.scout_task.clone()?)));
    let Some((project, task)) = wanted else {
        return Ok(None);
    };
    resolve(&root()?, &project, &task).map(Some)
}

/// A task reference: its number, its slug, or its file stem.
fn task_ref_ok(t: &str) -> bool {
    (!t.is_empty() && t.len() <= 4 && t.bytes().all(|b| b.is_ascii_digit()))
        || slug_ok(t)
        || task_name(&format!("{t}.md")).is_ok()
}

/// Checks project `project` and its task `task` exist in the store at
/// `root` and are open; returns the target with the task's file stem.
pub(crate) fn resolve(root: &Path, project: &str, task: &str) -> Result<Target, String> {
    let dir = root.join(project);
    let status = |path: &Path| -> Result<String, String> {
        let text = read_small(path)?;
        let (front, _) = split(&text).ok_or("no `+++` frontmatter")?;
        let table: toml::Table = front
            .parse()
            .map_err(|e: toml::de::Error| e.message().to_owned())?;
        table
            .get("status")
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| "no `status`".to_owned())
    };
    let p = status(&dir.join("project.md")).map_err(|e| {
        format!(
            "no open scout project `{project}` in {}: {e}",
            root.display()
        )
    })?;
    if matches!(p.as_str(), "done" | "dropped") {
        return Err(format!(
            "scout project `{project}` is {p}; a run can only report into an open project"
        ));
    }
    let stems: Vec<String> = fs::read_dir(dir.join("tasks"))
        .map(|d| {
            d.flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| task_name(n).is_ok())
                .map(|n| n.trim_end_matches(".md").to_owned())
                .collect()
        })
        .unwrap_or_default();
    let matches: Vec<&String> = stems.iter().filter(|s| task_matches(s, task)).collect();
    let stem = match matches.as_slice() {
        [one] => (*one).clone(),
        [] => return Err(format!("scout project `{project}` has no task `{task}`")),
        _ => {
            return Err(format!(
                "`{task}` matches more than one task of `{project}`; give its full `NN-slug`"
            ))
        }
    };
    let t = status(&dir.join("tasks").join(format!("{stem}.md")))
        .map_err(|e| format!("scout task `{project}/{stem}`: {e}"))?;
    if matches!(t.as_str(), "done" | "skipped") {
        return Err(format!(
            "scout task `{project}/{stem}` is {t}; a run can only report into an open task"
        ));
    }
    Ok(Target {
        project: project.to_owned(),
        task: stem,
    })
}

/// Whether file stem `stem` (`03-add-retry`) is the task `reference` names.
fn task_matches(stem: &str, reference: &str) -> bool {
    let Some((number, slug)) = stem.split_once('-') else {
        return false;
    };
    stem == reference
        || slug == reference
        || (reference.bytes().all(|b| b.is_ascii_digit())
            && number.parse::<u32>().ok() == reference.parse::<u32>().ok())
}

pub(crate) fn read_small(path: &Path) -> Result<String, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > super::mirror_check::MAX_FILE {
        return Err("not a regular scout file".to_owned());
    }
    fs::read_to_string(path).map_err(|e| e.to_string())
}
