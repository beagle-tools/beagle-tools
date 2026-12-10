//! Drawing: a pure function of [`App`], apart from clamping the scroll to
//! what the content's real height allows.

use std::time::{Duration, SystemTime};

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Borders, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;

use beagle_tui::chrome::{self, HelpFilter, Tone};

use crate::model::{ProjectStatus, TaskStatus};
use crate::store::{Project, Task};

use super::keys::HELP;
use super::{App, Focus, Screen, Tab, WrapLayout};

/// A working task whose files have been quiet this long gets a yellow
/// "quiet" — a crashed agent and a busy one look the same otherwise.
const QUIET_AFTER: Duration = Duration::from_mins(10);

const WORKING: Color = Color::Indexed(208); // orange; the 16-colour palette has none
/// Calm blue for a task waiting on CI, a review or a merge (nothing needed
/// from the user, unlike red `blocked`).
const WAITING: Color = Color::LightBlue;

fn dim() -> Style {
    Style::default().fg(Color::DarkGray)
}

pub(super) fn draw(frame: &mut Frame<'_>, app: &mut App) {
    let [main, bar] =
        Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(frame.area());
    let sidebar = app.side.width(main.width);
    let [side, content] =
        Layout::horizontal([Constraint::Length(sidebar), Constraint::Min(1)]).areas(main);
    match app.screen {
        Screen::Projects => {
            draw_project_list(frame, app, side);
            draw_overview(frame, app, content);
        }
        Screen::Tasks => {
            draw_task_list(frame, app, side);
            draw_task_pane(frame, app, content);
        }
    }
    draw_status_bar(frame, app, bar);
    if app.help {
        chrome::draw_help(frame, HELP, HelpFilter::Off);
    }
}

// ── glyphs ──────────────────────────────────────────────────────────────

fn task_glyph(status: TaskStatus, tick: usize) -> (&'static str, Style) {
    match status {
        TaskStatus::Todo => ("○", Style::default().fg(Color::Gray)),
        TaskStatus::Working => (
            beagle_tui::widgets::spinner(tick),
            Style::default().fg(WORKING).add_modifier(Modifier::BOLD),
        ),
        TaskStatus::Paused => ("‖", Style::default().fg(Color::Yellow)),
        TaskStatus::Waiting => ("◷", Style::default().fg(WAITING)),
        TaskStatus::Blocked => ("■", Style::default().fg(Color::LightRed)),
        TaskStatus::Done => ("✔", Style::default().fg(Color::Green)),
        TaskStatus::Skipped => ("–", dim()),
    }
}

/// A project spins while any of its tasks is being worked; otherwise its
/// status shows as a fixed glyph.
fn project_glyph(project: &Project, tick: usize) -> (&'static str, Style) {
    if project.working().next().is_some() {
        return task_glyph(TaskStatus::Working, tick);
    }
    if project.waiting().next().is_some() {
        return task_glyph(TaskStatus::Waiting, tick);
    }
    match project.meta.status {
        ProjectStatus::Planning => ("◇", Style::default().fg(Color::LightBlue)),
        ProjectStatus::Active => ("●", Style::default().fg(Color::Cyan)),
        ProjectStatus::Paused => ("‖", Style::default().fg(Color::Yellow)),
        ProjectStatus::Done => ("✔", Style::default().fg(Color::Green)),
        ProjectStatus::Dropped => ("✖", dim()),
    }
}

fn task_color(status: TaskStatus) -> Color {
    match status {
        TaskStatus::Todo => Color::Gray,
        TaskStatus::Working => WORKING,
        TaskStatus::Paused => Color::Yellow,
        TaskStatus::Waiting => WAITING,
        TaskStatus::Blocked => Color::LightRed,
        TaskStatus::Done => Color::Green,
        TaskStatus::Skipped => Color::DarkGray,
    }
}

// ── left pane ───────────────────────────────────────────────────────────

fn draw_project_list(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let title = match app.archived {
        0 => format!(" Projects ({}) ", app.projects.len()),
        n => format!(" Projects ({} · {n} archived) ", app.projects.len()),
    };
    let block = pane_block(title, true);
    if app.projects.is_empty() {
        let hint = Text::from(vec![
            Line::styled(
                if app.archived == 0 {
                    "No projects yet."
                } else {
                    "No open projects."
                },
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Line::default(),
            Line::raw("Ask an agent to start one with"),
            Line::raw("the /scout skill, or run:"),
            Line::default(),
            Line::styled(
                "  beagle scout new <id> --title \"...\"",
                Style::default().fg(Color::Cyan),
            ),
        ]);
        frame.render_widget(
            Paragraph::new(hint).block(block).wrap(Wrap { trim: false }),
            area,
        );
        return;
    }
    let width = usize::from(area.width.saturating_sub(4));
    let items: Vec<ListItem<'static>> = app
        .projects
        .iter()
        .map(|p| project_item(p, app.tick, width))
        .collect();
    render_list(frame, area, block, items, app.project_sel);
}

fn project_item(project: &Project, tick: usize, width: usize) -> ListItem<'static> {
    let (glyph, style) = project_glyph(project, tick);
    let mut meta = vec![Span::styled(
        format!(
            "  {} · {}/{} done",
            project.meta.status.as_str(),
            project.closed_count(),
            project.tasks.len()
        ),
        dim(),
    )];
    if project.working().next().is_some() {
        if let Some((label, quiet)) = activity(project.last_activity) {
            meta.push(Span::styled(" · ", dim()));
            meta.push(Span::styled(
                label,
                if quiet {
                    Style::default().fg(Color::Yellow)
                } else {
                    dim()
                },
            ));
        }
    }
    let sandbox = is_sandbox(project);
    let room = width.saturating_sub(if sandbox { 12 } else { 2 });
    let mut title = vec![
        Span::styled(glyph, style),
        Span::raw(" "),
        Span::raw(truncate(&project.meta.title, room)),
    ];
    if sandbox {
        title.push(Span::raw(" "));
        title.push(Span::styled(
            " sandbox ",
            Style::default().fg(Color::Black).bg(Color::Magenta),
        ));
    }
    ListItem::new(vec![Line::from(title), Line::from(meta)])
}

/// A `beagle sandbox` run's mirror (`sandbox-<id>`, linked
/// `beagle://sandbox/<id>`): its agent writes it, `beagle sandbox` runs it.
pub(super) fn is_sandbox(project: &Project) -> bool {
    project.id.as_str().starts_with("sandbox-")
        || project
            .meta
            .links
            .iter()
            .any(|l| l.starts_with("beagle://sandbox/"))
}

fn draw_task_list(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let Some(project) = app.selected_project() else {
        return;
    };
    let width = usize::from(area.width.saturating_sub(4));
    let title = format!(
        " ‹ {} ",
        truncate(&project.meta.title, width.saturating_sub(4))
    );
    let block = pane_block(title, app.focus == Focus::List);
    if project.tasks.is_empty() {
        let hint = Text::from(vec![
            Line::styled(
                "No tasks yet.",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Line::default(),
            Line::styled(
                "  beagle scout task add <project> <slug> --title \"...\"",
                Style::default().fg(Color::Cyan),
            ),
        ]);
        frame.render_widget(
            Paragraph::new(hint).block(block).wrap(Wrap { trim: false }),
            area,
        );
        return;
    }
    let items: Vec<ListItem<'static>> = project
        .tasks
        .iter()
        .map(|t| task_item(t, app.tick, width))
        .collect();
    render_list(frame, area, block, items, app.task_sel);
}

fn task_item(task: &Task, tick: usize, width: usize) -> ListItem<'static> {
    let (glyph, style) = task_glyph(task.meta.status, tick);
    let closed = task.meta.status.is_closed();
    let title_style = if closed { dim() } else { Style::default() };
    let mut meta = vec![Span::styled(
        format!("     {}", task.meta.status.as_str()),
        Style::default().fg(task_color(task.meta.status)),
    )];
    let (checked, total) = task.checklist;
    if total > 0 {
        meta.push(Span::styled(format!(" · {checked}/{total} ☑"), dim()));
    }
    if task.meta.status == TaskStatus::Working {
        if let Some((label, quiet)) = activity(task.modified) {
            meta.push(Span::styled(" · ", dim()));
            meta.push(Span::styled(
                label,
                if quiet {
                    Style::default().fg(Color::Yellow)
                } else {
                    dim()
                },
            ));
        }
    }
    ListItem::new(vec![
        Line::from(vec![
            Span::styled(glyph, style),
            Span::styled(format!(" {:02} ", task.number), dim()),
            Span::styled(
                truncate(&task.meta.title, width.saturating_sub(5)),
                title_style,
            ),
        ]),
        Line::from(meta),
    ])
}

fn render_list(
    frame: &mut Frame<'_>,
    area: Rect,
    block: Block<'static>,
    items: Vec<ListItem<'static>>,
    selected: usize,
) {
    let list = List::new(items).block(block).highlight_style(
        Style::default()
            .bg(Color::Rgb(45, 45, 60))
            .add_modifier(Modifier::BOLD),
    );
    let mut state = ListState::default().with_selected(Some(selected));
    frame.render_stateful_widget(list, area, &mut state);
}

// ── chrome ──────────────────────────────────────────────────────────────

fn draw_status_bar(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let hints = match (app.screen, app.focus) {
        (Screen::Projects, _) => {
            "j/k select · enter open · ctrl-d/u scroll · i copy id · E edit · w resize · ? help · q quit"
        }
        (Screen::Tasks, Focus::List) => {
            "j/k select · enter read · tab/1-5 tabs · b back · F follow · i copy id · E edit · w resize · ? help · q quit"
        }
        (Screen::Tasks, Focus::Content) => {
            "j/k scroll · space page · g/G top/bottom · tab/1-5 tabs · b back · F follow · E edit · ? help"
        }
    };
    let line = chrome::footer_line(
        hints,
        app.status.as_deref().map(|s| (s, Tone::Info)),
        app.side.is_active(),
    );
    let mut spans = Vec::new();
    if app.follow {
        spans.push(Span::styled(
            " FOLLOW ",
            Style::default().fg(Color::Black).bg(Color::Cyan),
        ));
    }
    spans.extend(line.spans);
    if !app.warnings.is_empty() {
        spans.push(Span::styled(
            format!(
                "  ⚠ {} file(s) failed to load — `beagle scout list` shows why",
                app.warnings.len()
            ),
            Style::default().fg(Color::LightRed),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn pane_block(title: String, focused: bool) -> Block<'static> {
    let border = if focused {
        Color::Yellow
    } else {
        Color::DarkGray
    };
    Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border))
}

/// `active 2m ago`, or `quiet 12m` (flagged) once past [`QUIET_AFTER`].
fn activity(last: Option<SystemTime>) -> Option<(String, bool)> {
    let age = SystemTime::now().duration_since(last?).unwrap_or_default();
    let minutes = age.as_secs() / 60;
    let span = if minutes < 60 {
        format!("{minutes}m")
    } else {
        format!("{}h{:02}m", minutes / 60, minutes % 60)
    };
    let quiet = age >= QUIET_AFTER;
    Some(if quiet {
        (format!("quiet {span}"), true)
    } else {
        (format!("active {span} ago"), false)
    })
}

use beagle_utils::text::truncate_chars as truncate;

mod pane;

pub(in crate::ui) use pane::extend_layout;
use pane::{draw_overview, draw_task_pane};

#[cfg(test)]
mod tests;
