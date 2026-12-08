//! The event spool: every scout status event, one JSON line each, in
//! `$XDG_STATE_HOME/beagle/events/scout.jsonl`. `beagle serve` follows it
//! and pushes matching events to the phone (`docs/serve-push.md` at the
//! repo root is the contract). The record and the append are shared
//! (`beagle_utils::events`); scout renders its own text and kinds.
//!
//! Written at the same moment as the macOS banner ([`crate::notify`]) and
//! with the same wording, but whatever `notify` / `[notify_events]` say:
//! those switch the Mac's banners, and the phone has its own settings.
//! `BEAGLE_EVENTS=0` turns the spool off. Like a banner, writing it never
//! fails the agent's command.

use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use crate::config::{Config, NotifyEvents};
use crate::notify::{self, Event};

pub use beagle_utils::events::{
    append, dir, emit, spool, Kind, Record, MAX_BODY_CHARS, MAX_SPOOL_BYTES, VERSION,
};

/// The tool name in records and the spool's file name.
pub const TOOL: &str = "scout";

/// Scout's events, in the order the app lists them. The defaults equal
/// [`NotifyEvents::default`] (tested).
pub const CATALOG: [Kind; 6] = [
    Kind {
        kind: "blocked",
        label: "A task is blocked (needs you)",
        default: true,
        sound: true,
    },
    Kind {
        kind: "project_started",
        label: "A project starts",
        default: true,
        sound: false,
    },
    Kind {
        kind: "project_done",
        label: "A project is done",
        default: true,
        sound: false,
    },
    Kind {
        kind: "task_done",
        label: "Every finished task",
        default: false,
        sound: false,
    },
    Kind {
        kind: "task_started",
        label: "Every task an agent picks up (noisy)",
        default: false,
        sound: false,
    },
    Kind {
        kind: "task_paused",
        label: "A working task went quiet",
        default: true,
        sound: false,
    },
];

/// `event`'s kind name.
#[must_use]
pub fn kind(event: &Event) -> &'static str {
    match event {
        Event::ProjectStarted { .. } => "project_started",
        Event::ProjectDone { .. } => "project_done",
        Event::Blocked { .. } => "blocked",
        Event::TaskDone { .. } => "task_done",
        Event::TaskStarted { .. } => "task_started",
        Event::TaskPaused { .. } => "task_paused",
    }
}

/// The app link for a project, or one of its tasks.
#[must_use]
pub fn link(project: &str, task: Option<&str>) -> String {
    match task {
        Some(task) => format!("beagle://scout/projects/{project}/tasks/{task}"),
        None => format!("beagle://scout/projects/{project}"),
    }
}

/// The record for `event` in `project`; `task` is the task's `(id, title)`
/// for task events.
#[must_use]
pub fn record(
    project: (&str, &str),
    task: Option<(&str, &str)>,
    event: &Event,
    now: OffsetDateTime,
) -> Record {
    let (project_id, project_title) = project;
    let n = notify::render(&Config::default(), project_id, project_title, event);
    Record {
        v: VERSION,
        id: uuid::Uuid::new_v4().to_string(),
        time: now
            .replace_nanosecond(0)
            .ok()
            .and_then(|t| t.format(&Rfc3339).ok())
            .unwrap_or_default(),
        tool: TOOL.to_owned(),
        kind: kind(event).to_owned(),
        project: project_id.to_owned(),
        project_title: project_title.to_owned(),
        task: task.map(|(id, _)| id.to_owned()),
        task_title: task.map(|(_, title)| title.to_owned()),
        title: n.title,
        subtitle: n.subtitle,
        body: n.message.chars().take(MAX_BODY_CHARS).collect(),
        link: link(project_id, task.map(|(id, _)| id)),
        rex: None,
    }
}

/// Whether `kind` is on for a phone in scout's own defaults.
#[must_use]
pub fn default_for(events: &NotifyEvents, kind: &str) -> Option<bool> {
    Some(match kind {
        "blocked" => events.blocked,
        "project_started" => events.project_started,
        "project_done" => events.project_done,
        "task_done" => events.task_done,
        "task_started" => events.task_started,
        "task_paused" => events.task_paused,
        _ => return None,
    })
}

#[cfg(test)]
#[path = "tests/events.rs"]
mod tests;
