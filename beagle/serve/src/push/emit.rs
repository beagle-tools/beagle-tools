//! Records written from outside a tool's own crate: `beagle events emit`
//! (a hook in Rex today). The tool and kind are checked against the push
//! catalog, so nothing lands in a spool that no phone could ever get, and
//! whatever text the caller leaves out is filled in.

use beagle_utils::events::{terminal_tail, Record, Rex, VERSION};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use super::{rex, settings};

/// What the caller gave; `None` and empty strings get the defaults.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Emit {
    /// The tool (`rex`).
    pub tool: String,
    /// One of the tool's catalog kinds (or state-only kinds).
    pub kind: String,
    /// The project id (Rex: the session id, `session:…`).
    pub project: String,
    /// The project title (Rex: the session name).
    pub project_title: String,
    /// The task title (Rex: the tab name).
    pub task_title: Option<String>,
    /// The bold line; default `<Tool> · <project title>`.
    pub title: Option<String>,
    /// The second line; default per kind.
    pub subtitle: Option<String>,
    /// The body, raw terminal output welcome (cleaned and cut to its tail;
    /// for Rex, to one short line: [`rex::summary`]).
    pub body: String,
    /// The app link; default the tool's link for the project.
    pub link: Option<String>,
    /// Rex's block id.
    pub rex_block: Option<String>,
    /// Rex's host label.
    pub rex_host: Option<String>,
}

/// The record for `e` at `now`, with a fresh id.
///
/// # Errors
/// What is wrong, for a person: an unknown tool or kind, no project, or
/// Rex-only details on another tool.
pub fn record(e: Emit, now: OffsetDateTime) -> Result<Record, String> {
    let Some(tool) = settings::tool(&e.tool) else {
        let known: Vec<&str> = settings::CATALOG.iter().map(|t| t.tool).collect();
        return Err(format!(
            "unknown tool {:?} (one of: {})",
            e.tool,
            known.join(", ")
        ));
    };
    if settings::kind(&e.tool, &e.kind).is_none() && !tool.state_kinds.contains(&e.kind.as_str()) {
        let known: Vec<&str> = (tool.kinds.iter().map(|k| k.kind))
            .chain(tool.state_kinds.iter().copied())
            .collect();
        return Err(format!(
            "unknown {} kind {:?} (one of: {})",
            e.tool,
            e.kind,
            known.join(", ")
        ));
    }
    if e.project.trim().is_empty() {
        return Err("--project is required".into());
    }
    let is_rex = e.tool == rex::TOOL;
    let extras = Rex {
        block: given(e.rex_block),
        host: given(e.rex_host),
    };
    if !is_rex && extras != Rex::default() {
        return Err("--rex-block-id and --rex-host only go with --tool rex".into());
    }
    let tab = given(e.task_title);
    let shown = if e.project_title.is_empty() {
        &e.project
    } else {
        &e.project_title
    };
    let title = given(e.title).unwrap_or_else(|| format!("{} · {shown}", tool.name));
    let subtitle = given(e.subtitle).unwrap_or_else(|| {
        if is_rex {
            rex::subtitle(&e.kind, tab.as_deref().unwrap_or_default())
        } else {
            settings::kind(&e.tool, &e.kind).map_or_else(String::new, |k| k.label.to_owned())
        }
    });
    let link = given(e.link).unwrap_or_else(|| {
        if is_rex {
            rex::link(&e.project)
        } else {
            format!("beagle://{}/projects/{}", e.tool, e.project)
        }
    });
    Ok(Record {
        v: VERSION,
        id: super::random_uuid(),
        time: now
            .replace_nanosecond(0)
            .ok()
            .and_then(|t| t.format(&Rfc3339).ok())
            .unwrap_or_default(),
        kind: e.kind,
        project: e.project,
        project_title: e.project_title,
        task: None,
        task_title: tab,
        title,
        subtitle,
        body: if is_rex {
            rex::summary(&e.body)
        } else {
            terminal_tail(&e.body)
        },
        link,
        rex: (is_rex && extras != Rex::default()).then_some(extras),
        tool: e.tool,
    })
}

/// [`record`] at the current time.
///
/// # Errors
/// As [`record`].
pub fn record_now(e: Emit) -> Result<Record, String> {
    record(e, OffsetDateTime::now_utc())
}

/// `value` unless it is missing or blank.
fn given(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.trim().is_empty())
}

#[cfg(test)]
#[path = "../tests/push_emit.rs"]
mod tests;
