//! Drawing the main screen (`crew/docs/tui.md`, "Main screen"): the
//! header (or the red STOP bar), three lists (waiting on you, leads, the
//! manager) sharing one cursor, the selected row's pane, the footer and the
//! `?` sheet. The help sheet and footer are `beagle_tui::chrome`'s.

use beagle_tui::chrome::{self, HelpFilter, Tone};
use beagle_tui::widgets::LIST_HIGHLIGHT;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Cell, HighlightSpacing, Paragraph, Row, Table, TableState,
};
use ratatui::Frame;

use super::app::{App, Item};
use super::CrewView;
use crate::status::{ProjectRow, SeatView, TaskView};

const HINTS: &str = "j/k:move  r:refresh  q:quit  ?:help";

/// The most waiting rows shown before that list scrolls.
const WAITING_MAX: u16 = 8;

/// Log lines in the selected row's pane.
const PANE_LOG: usize = 3;

pub(crate) fn draw(frame: &mut Frame<'_>, app: &App) {
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(frame.area());
    match &app.view {
        None => {
            draw_header(frame, None, header);
            let text = Paragraph::new(" Reading the crew…").block(pane("beagle crew"));
            frame.render_widget(text, body);
        }
        Some(view) => {
            draw_header(frame, Some(view), header);
            draw_body(frame, app, view, body);
        }
    }
    let warning = app.view.as_ref().and_then(|v| {
        let w = &v.status.warnings;
        let more = if w.len() > 1 {
            format!(" (+{} more)", w.len() - 1)
        } else {
            String::new()
        };
        w.first()
            .map(|first| (format!("⚠ {first}{more}"), Tone::Info))
    });
    let status = app.status.as_ref().or(warning.as_ref());
    chrome::draw_footer(
        frame,
        footer,
        HINTS,
        status.map(|(m, t)| (m.as_str(), *t)),
        false,
    );
    if app.show_help {
        chrome::draw_help(frame, super::keys::HELP, HelpFilter::Off);
    }
}

/// A rounded pane with a bold title, as the sandbox and scout TUIs draw.
fn pane(title: &str) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(Color::Cyan))
        .title(Span::styled(
            format!(" {title} "),
            Style::new().add_modifier(Modifier::BOLD),
        ))
}

/// A seat's mark and colour: `●` alive, `◌` dead, `○` anything else.
fn seat(state: &str) -> Span<'static> {
    let (mark, color) = match state {
        "alive" => ("●", Color::Green),
        "dead" => ("◌", Color::Red),
        _ => ("○", Color::DarkGray),
    };
    Span::styled(mark, Style::new().fg(color))
}

/// `45s`, `4m`, `2h`, `3d`.
pub(crate) fn ago(secs: i64) -> String {
    match secs {
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h", s / 3600),
        s => format!("{}d", s / 86_400),
    }
}

/// `03 Add retry to the fetcher`.
fn task_label(task: &TaskView) -> String {
    match &task.title {
        Some(t) => format!("{} {t}", task.number),
        None => task.id.clone(),
    }
}

fn draw_header(frame: &mut Frame<'_>, view: Option<&CrewView>, area: Rect) {
    if let Some(stop) = view.and_then(|v| v.stop.as_ref()) {
        let bar = Style::new()
            .bg(Color::Red)
            .fg(Color::White)
            .add_modifier(Modifier::BOLD);
        let text = format!(" STOP {stop}");
        frame.render_widget(Paragraph::new(text).style(bar), area);
        return;
    }
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let dim = Style::new().fg(Color::DarkGray);
    let mut spans = vec![Span::styled(" beagle crew", bold)];
    let Some(view) = view else {
        frame.render_widget(Paragraph::new(Line::from(spans)), area);
        return;
    };
    let m = &view.status.manager;
    spans.extend([
        Span::raw("   manager "),
        seat(m.state),
        Span::raw(format!(" {}", m.state)),
        Span::raw("   watcher "),
    ]);
    let w = &view.watcher;
    let red = Style::new().fg(Color::Red);
    spans.push(match (w.pid, w.age_secs) {
        _ if w.healthy() => Span::styled(
            format!("● {} ago", ago(w.age_secs.unwrap_or(0))),
            Style::new().fg(Color::Green),
        ),
        (None, _) => Span::styled("✗ not running", red),
        (Some(_), _) if !w.running => Span::styled("✗ not running", red),
        (Some(_), age) => Span::styled(format!("● {} ago, late", ago(age.unwrap_or(0))), red),
    });
    spans.push(Span::styled("   STOP off", dim));
    let left = Line::from(spans);
    let used = left.width();
    frame.render_widget(Paragraph::new(left), area);

    let p = &view.status.projects;
    let alive = p.iter().filter(|r| r.lead.state == "alive").count();
    let counts = format!(
        "{} projects · {alive} alive · {} waiting ",
        p.len(),
        view.status.waiting_on_you.len()
    );
    // Only where it fits beside the rest: a narrow terminal drops it.
    if used + counts.chars().count() < usize::from(area.width) {
        frame.render_widget(Paragraph::new(counts).alignment(Alignment::Right), area);
    }
}

fn draw_body(frame: &mut Frame<'_>, app: &App, view: &CrewView, area: Rect) {
    let s = &view.status;
    let pane_h = u16::try_from(PANE_LOG).unwrap_or(3) + 4;
    // The waiting list takes at most half of what the manager and the
    // pane leave, so the leads stay in sight on a short terminal.
    let room = area.height.saturating_sub(3 + pane_h + 4) / 2;
    let waiting_h = u16::try_from(s.waiting_on_you.len())
        .unwrap_or(u16::MAX)
        .min(WAITING_MAX)
        .min(room)
        .max(1)
        + 2;
    let [waiting, leads, manager, selected] = Layout::vertical([
        Constraint::Length(waiting_h),
        Constraint::Min(3),
        Constraint::Length(3),
        Constraint::Length(pane_h),
    ])
    .areas(area);
    let sel = app.selected();
    let pick = |want: fn(Item) -> Option<usize>| sel.and_then(want);

    let rows: Vec<Row> = s
        .waiting_on_you
        .iter()
        .map(|w| {
            Row::new([
                Cell::from(w.project.clone()),
                Cell::from(task_label(&w.task)),
                Cell::from(w.question.clone().unwrap_or_else(|| "—".to_owned())),
                Cell::from(
                    w.asked
                        .as_ref()
                        .map(|a| ago(a.age_secs))
                        .unwrap_or_default(),
                ),
                Cell::from(seat(w.lead)),
            ])
        })
        .collect();
    let widths = [
        Constraint::Length(16),
        Constraint::Fill(2),
        Constraint::Fill(3),
        Constraint::Length(4),
        Constraint::Length(1),
    ];
    let index = pick(|i| match i {
        Item::Waiting(n) => Some(n),
        _ => None,
    });
    if rows.is_empty() {
        let none = Paragraph::new(Span::styled("  nothing", Style::new().fg(Color::DarkGray)));
        frame.render_widget(none.block(pane("Waiting on you")), waiting);
    } else {
        list(frame, waiting, "Waiting on you", rows, &widths, index);
    }

    let rows: Vec<Row> = s.projects.iter().map(|p| lead_row(view, p)).collect();
    let widths = [
        Constraint::Length(16),
        Constraint::Length(9),
        Constraint::Fill(1),
        Constraint::Length(8),
        Constraint::Length(6),
        Constraint::Length(6),
        Constraint::Length(4),
    ];
    let index = pick(|i| match i {
        Item::Lead(n) => Some(n),
        _ => None,
    });
    list(frame, leads, "Leads", rows, &widths, index);

    let m = &s.manager;
    let row = Row::new([
        Cell::from("manager"),
        Cell::from(Line::from(vec![
            seat(m.state),
            Span::raw(format!(" {}", m.state)),
        ])),
        Cell::from(m.window.clone().unwrap_or_else(|| "—".to_owned())),
    ]);
    let widths = [
        Constraint::Length(16),
        Constraint::Length(9),
        Constraint::Fill(1),
    ];
    let index = (sel == Some(Item::Manager)).then_some(0);
    list(frame, manager, "Manager", vec![row], &widths, index);

    draw_selected(frame, app, view, selected);
}

fn lead_row(view: &CrewView, p: &ProjectRow) -> Row<'static> {
    let (task, status) = p
        .task
        .as_ref()
        .map_or(("—".to_owned(), ""), |t| (task_label(t), t.status));
    let running = view.leads.get(&p.project).map_or(0, |l| {
        l.workers
            .iter()
            .filter(|w| w.worker.status == crate::worker::RUNNING)
            .count()
    });
    Row::new([
        Cell::from(p.project.clone()),
        Cell::from(Line::from(vec![
            seat(p.lead.state),
            Span::raw(format!(" {}", p.lead.state)),
        ])),
        Cell::from(task),
        Cell::from(status),
        Cell::from(format!("{}/{}", p.tasks_closed, p.tasks_total)),
        Cell::from(if running > 0 {
            format!("{running} sbx")
        } else {
            String::new()
        }),
        Cell::from(
            p.last_log
                .as_ref()
                .map(|l| ago(l.age_secs))
                .unwrap_or_default(),
        ),
    ])
}

/// A table in a pane, with the cursor's row highlighted when it is here.
fn list(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    rows: Vec<Row<'_>>,
    widths: &[Constraint],
    selected: Option<usize>,
) {
    let table = Table::new(rows, widths)
        .block(pane(title))
        .row_highlight_style(Style::new().bg(LIST_HIGHLIGHT))
        .highlight_symbol("▶ ")
        .highlight_spacing(HighlightSpacing::Always);
    let mut state = TableState::default().with_selected(selected);
    frame.render_stateful_widget(table, area, &mut state);
}

/// The selected row's pane: its question, last log lines and lead.
fn draw_selected(frame: &mut Frame<'_>, app: &App, view: &CrewView, area: Rect) {
    let Some(item) = app.selected() else {
        frame.render_widget(pane(""), area);
        return;
    };
    let Some(project) = app.project_of(item) else {
        let m = &view.status.manager;
        let lines = vec![seat_line(
            "manager",
            m,
            view.manager.as_ref().map(|r| r.model.as_str()),
        )];
        frame.render_widget(Paragraph::new(lines).block(pane("manager")), area);
        return;
    };
    let s = &view.status;
    let row = s.projects.iter().find(|p| p.project == project);
    let waiting = match item {
        Item::Waiting(i) => s.waiting_on_you.get(i),
        _ => s.waiting_on_you.iter().find(|w| {
            w.project == project
                && row
                    .and_then(|r| r.task.as_ref())
                    .is_some_and(|t| t.id == w.task.id)
        }),
    };
    let task = waiting
        .map(|w| &w.task)
        .or_else(|| row.and_then(|r| r.task.as_ref()));
    let title = match task {
        Some(t) => format!("{project} · {}", task_label(t)),
        None => project.to_owned(),
    };
    let mut lines = Vec::new();
    if let Some(w) = waiting {
        let when = w
            .asked
            .as_ref()
            .map(|a| format!(" {} ago", ago(a.age_secs)));
        lines.push(Line::styled(
            format!(
                "blocked{}: {}",
                when.unwrap_or_default(),
                w.question.as_deref().unwrap_or("(no question logged)")
            ),
            Style::new().fg(Color::Yellow),
        ));
    }
    let detail = view.leads.get(project);
    for l in detail
        .map(|d| d.log.as_slice())
        .unwrap_or_default()
        .iter()
        .rev()
        .take(PANE_LOG)
    {
        let time = l.at.get(11..16).unwrap_or("");
        lines.push(Line::from(vec![
            Span::styled(format!("{time}  "), Style::new().fg(Color::DarkGray)),
            Span::raw(l.text.clone()),
        ]));
    }
    if let Some(r) = row {
        let model = detail
            .and_then(|d| d.record.as_ref())
            .map(|r| r.model.as_str());
        lines.push(seat_line("lead", &r.lead, model));
    }
    frame.render_widget(Paragraph::new(lines).block(pane(&title)), area);
}

/// `lead ● alive · opus · session 41e310e7 · window crew · …`.
fn seat_line(who: &str, s: &SeatView, model: Option<&str>) -> Line<'static> {
    let mut parts = vec![s.state.to_owned()];
    parts.extend(model.filter(|m| !m.is_empty()).map(str::to_owned));
    parts.extend(
        s.session_id
            .as_ref()
            .map(|id| format!("session {}", id.get(..8).unwrap_or(id))),
    );
    parts.extend(s.window.as_ref().map(|w| format!("window {w}")));
    let text = format!(" {}", parts.join(" · "));
    Line::from(vec![
        Span::raw(format!("{who} ")),
        seat(s.state),
        Span::raw(text),
    ])
}
