//! [`Status`] as a compact table for people, or JSON for the manager.
//!
//! ```text
//! manager: alive · crew · manager
//!
//! PROJECT  LEAD   TASK            STATUS   AGE  LAST LOG
//! alpha    alive  03 Add retry    working  12m  `03-add-retry` tests pass
//! beta     none   -               -        2d   planned
//!
//! Waiting on you (1)
//!   alpha 04 Pick a runtime (2h ago)
//!     Which container runtime?
//!     go to: crew · alpha · 03 add-retry
//! ```

use std::fmt::Write;

use super::{ProjectRow, Status};

/// Column caps, in characters.
const PROJECT_MAX: usize = 28;
const TASK_MAX: usize = 36;
const LOG_MAX: usize = 64;
const QUESTION_MAX: usize = 300;

/// The report as pretty JSON.
pub fn json(status: &Status) -> String {
    serde_json::to_string_pretty(status).unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"))
}

/// The report as text.
pub fn table(status: &Status) -> String {
    let mut out = String::new();
    let _ = write_table(&mut out, status);
    out
}

fn write_table(out: &mut String, status: &Status) -> std::fmt::Result {
    let m = &status.manager;
    match (&m.window, m.state) {
        (Some(w), "alive") => writeln!(out, "manager: alive · {w}")?,
        (_, "none") => writeln!(out, "manager: none (`beagle crew manager` starts it)")?,
        (_, state) => writeln!(out, "manager: {state} (`beagle crew manager` resumes it)")?,
    }
    writeln!(out)?;
    if status.projects.is_empty() {
        writeln!(out, "No open scout projects.")?;
    } else {
        let rows: Vec<[String; 6]> = status.projects.iter().map(cells).collect();
        let header = ["PROJECT", "LEAD", "TASK", "STATUS", "AGE", "LAST LOG"].map(str::to_owned);
        let mut widths = [0usize; 6];
        for row in std::iter::once(&header).chain(&rows) {
            for (w, cell) in widths.iter_mut().zip(row) {
                *w = (*w).max(cell.chars().count());
            }
        }
        for row in std::iter::once(&header).chain(&rows) {
            let mut line = String::new();
            for (i, (cell, w)) in row.iter().zip(widths).enumerate() {
                if i + 1 == row.len() {
                    line.push_str(cell);
                } else {
                    line.push_str(&pad(cell, w));
                    line.push_str("  ");
                }
            }
            writeln!(out, "{}", line.trim_end())?;
        }
    }
    writeln!(out)?;
    if status.waiting_on_you.is_empty() {
        writeln!(out, "Waiting on you: nothing")?;
    } else {
        writeln!(out, "Waiting on you ({})", status.waiting_on_you.len())?;
        for w in &status.waiting_on_you {
            let when = w
                .asked
                .as_ref()
                .map(|a| format!(" ({} ago)", age(a.age_secs)))
                .unwrap_or_default();
            let title = w.task.title.as_deref().unwrap_or(&w.task.id);
            let title = cut(title, TASK_MAX * 2);
            writeln!(out, "  {} {} {title}{when}", w.project, w.task.number)?;
            let question = w.question.as_deref().map_or_else(
                || "(no reason given; see the task's log)".to_owned(),
                |q| cut(q, QUESTION_MAX),
            );
            writeln!(out, "    {question}")?;
            writeln!(out, "    go to: {}", cut(&w.go_to, LOG_MAX))?;
        }
    }
    for warning in &status.warnings {
        writeln!(out, "warning: {}", cut(warning, 300))?;
    }
    Ok(())
}

fn cells(p: &ProjectRow) -> [String; 6] {
    let (task, status) = match &p.task {
        Some(t) => (
            task_cell(&t.number, t.title.as_deref(), &t.id),
            t.status.to_owned(),
        ),
        None => ("-".to_owned(), "-".to_owned()),
    };
    let (when, text) = match &p.last_log {
        Some(l) => {
            let task = l
                .task
                .as_deref()
                .map(|t| format!("{} ", t.split('-').next().unwrap_or(t)))
                .unwrap_or_default();
            (age(l.age_secs), cut(&format!("{task}{}", l.text), LOG_MAX))
        }
        None => ("-".to_owned(), "-".to_owned()),
    };
    [
        cut(&p.project, PROJECT_MAX),
        p.lead.state.to_owned(),
        task,
        status,
        when,
        text,
    ]
}

/// `NN Title`, cut to [`TASK_MAX`].
fn task_cell(number: &str, title: Option<&str>, id: &str) -> String {
    let title = title.map_or_else(
        || id.split_once('-').map_or(id, |(_, s)| s).to_owned(),
        str::to_owned,
    );
    cut(&format!("{number} {title}"), TASK_MAX)
}

/// `45s`, `12m`, `3h`, `2d`.
pub fn age(secs: i64) -> String {
    match secs.max(0) {
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h", s / 3600),
        s => format!("{}d", s / 86_400),
    }
}

/// `text` on one line with no escape sequences or control characters, at
/// most `max` characters, ending in `…` when cut: every cell reaches the
/// user's terminal.
fn cut(text: &str, max: usize) -> String {
    crate::names::clean(text, max)
}

fn pad(text: &str, width: usize) -> String {
    let n = text.chars().count();
    format!("{text}{}", " ".repeat(width.saturating_sub(n)))
}
