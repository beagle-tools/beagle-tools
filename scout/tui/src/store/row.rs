//! A project as one row of `beagle scout list --json`.

use super::{Project, TaskStatus};

impl Project {
    /// The project as one row of `beagle scout list --json` (`beagle
    /// serve` answers the same row, so both views always agree).
    /// `changed` maps every open (working, waiting or blocked) task to
    /// when its file last changed, so a reader can tell which one the
    /// agent touched last (`beagle crew`'s window labels).
    #[must_use]
    pub fn list_json(&self) -> serde_json::Value {
        let changed: serde_json::Map<String, serde_json::Value> = self
            .tasks
            .iter()
            .filter(|t| {
                matches!(
                    t.meta.status,
                    TaskStatus::Working | TaskStatus::Waiting | TaskStatus::Blocked
                )
            })
            .filter_map(|t| {
                let at = t.meta.updated.unwrap_or(t.meta.created);
                let text = at
                    .format(&time::format_description::well_known::Rfc3339)
                    .ok()?;
                Some((t.id.clone(), serde_json::Value::String(text)))
            })
            .collect();
        serde_json::json!({
            "id": self.id.as_str(),
            "title": self.meta.title,
            "status": self.meta.status.as_str(),
            "tasks_closed": self.closed_count(),
            "tasks_total": self.tasks.len(),
            "working": self.working().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            "waiting": self.waiting().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            "blocked": self.with_status(TaskStatus::Blocked).map(|t| t.id.as_str()).collect::<Vec<_>>(),
            "changed": changed,
            "links": self.meta.links,
            "dir": self.dir,
        })
    }
}
