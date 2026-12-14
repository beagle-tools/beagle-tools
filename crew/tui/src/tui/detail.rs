//! Drawing a lead's detail (`crew/docs/tui.md`, "Lead detail"): the tab
//! line, then Overview (the lead, its tasks, the chosen task's next
//! steps), Log, Session (the lead's pane as captured) or Workers.

use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Cell, Paragraph, Row, Wrap};
use ratatui::Frame;

use super::app::App;
use super::data::{LeadDetail, WorkerView};
use super::open::{Open, Tab};
use super::parts::{list, pane, seat};
use super::CrewView;
use crate::status::ProjectRow;

/// The footer's keys per tab.
pub(crate) fn hints(tab: Tab) -> &'static str {
    match tab {
        Tab::Overview => "esc:back  tab:tabs  j/k:task  o:scout  y/i:copy  q:quit  ?:help",
        Tab::Log => "esc:back  tab:tabs  j/k:scroll  G:follow  y:copy line  q:quit  ?:help",
        Tab::Session => "esc:back  tab:tabs  y:copy screen  i:copy session id  q:quit  ?:help",
        Tab::Workers => "esc:back  tab:tabs  j/k:run  v:runner log  Y:copy PR  i:copy id  ?:help",
    }
}

pub(crate) fn draw(frame: &mut Frame<'_>, app: &App, view: &CrewView, area: Rect) {
    let Some(open) = &app.open else {
        return;
    };
    let [tabs, body] = Layout::vertical([Constraint::Length(1), Constraint::Min(3)]).areas(area);
    let row = view
        .status
        .projects
        .iter()
        .find(|p| p.project == open.project);
    let detail = view.leads.get(&open.project);
    draw_tabs(frame, open, row, detail, tabs);
    let Some(detail) = detail else {
        let gone = Paragraph::new(" This project is no longer open in scout.");
        frame.render_widget(gone.block(pane(&open.project)), body);
        return;
    };
    match open.tab {
        Tab::Overview => overview(frame, open, row, detail, body),
        Tab::Log => log(frame, open, detail, body),
        Tab::Session => session(frame, app, row, body),
        Tab::Workers => workers(frame, open, detail, body),
    }
}

fn draw_tabs(
    frame: &mut Frame<'_>,
    open: &Open,
    row: Option<&ProjectRow>,
    detail: Option<&LeadDetail>,
    area: Rect,
) {
    let state = row.map_or("none", |r| r.lead.state);
    let mut spans = vec![
        Span::styled(
            format!(" {} ", open.project),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        seat(state),
        Span::raw(format!(" {state}  ")),
    ];
    for (i, tab) in Tab::ALL.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" │ ", Style::new().fg(Color::DarkGray)));
        }
        let style = if *tab == open.tab {
            Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(Color::Gray)
        };
        spans.push(Span::styled(tab.title(), style));
    }
    let left = Line::from(spans);
    let used = left.width();
    frame.render_widget(Paragraph::new(left), area);
    if let Some(rec) = detail.and_then(|d| d.record.as_ref()) {
        let mut right = rec.model.clone();
        if let Some(e) = &rec.effort {
            right = format!("{right} · effort {e} ");
        }
        // Only where it fits beside the tabs.
        if used + right.chars().count() < usize::from(area.width) {
            frame.render_widget(Paragraph::new(right).alignment(Alignment::Right), area);
        }
    }
}

fn overview(
    frame: &mut Frame<'_>,
    open: &Open,
    row: Option<&ProjectRow>,
    detail: &LeadDetail,
    area: Rect,
) {
    let [lead, tasks, next] = Layout::vertical([
        Constraint::Length(4),
        Constraint::Min(4),
        Constraint::Percentage(40),
    ])
    .areas(area);
    let mut lines = Vec::new();
    match &detail.record {
        Some(r) => {
            let started = r
                .started_at
                .get(..16)
                .unwrap_or(&r.started_at)
                .replace('T', " ");
            lines.push(Line::raw(format!(
                "session {}   started {started} UTC   restarts {}",
                r.session_id.get(..8).unwrap_or(&r.session_id),
                r.restarts.len()
            )));
            lines.push(Line::raw(format!("window {}", r.window_label)));
        }
        None => lines.push(Line::styled(
            "no lead has run for this project yet",
            Style::new().fg(Color::DarkGray),
        )),
    }
    let title = row.map_or_else(|| open.project.clone(), |r| r.title.clone());
    frame.render_widget(Paragraph::new(lines).block(pane(&title)), lead);

    let rows: Vec<Row> = detail
        .tasks
        .iter()
        .map(|t| {
            let done = matches!(t.status.as_str(), "done" | "skipped");
            let style = match t.status.as_str() {
                "working" => Style::new().fg(Color::Green),
                "blocked" => Style::new().fg(Color::Yellow),
                "waiting" => Style::new().fg(Color::Cyan),
                _ => Style::new().fg(Color::DarkGray),
            };
            Row::new([
                Cell::from(format!(
                    "[{}] {} {}",
                    if done { "x" } else { " " },
                    t.id.split('-').next().unwrap_or(&t.id),
                    t.title.as_deref().unwrap_or(&t.id)
                )),
                Cell::from(Span::styled(t.status.clone(), style)),
                Cell::from(t.question.clone().unwrap_or_default()),
            ])
        })
        .collect();
    let widths = [
        Constraint::Fill(3),
        Constraint::Length(9),
        Constraint::Fill(2),
    ];
    list(frame, tasks, "Tasks", rows, &widths, Some(open.task));

    let task = detail.tasks.get(open.task);
    let title = task.map_or_else(
        || "Next steps".to_owned(),
        |t| format!("{} · Next steps", t.id.split('-').next().unwrap_or(&t.id)),
    );
    let text = match task.and_then(|t| t.next_steps.as_deref()) {
        Some(md) => beagle_tui::markdown::to_text(md),
        None => Text::styled("(not written yet)", Style::new().fg(Color::DarkGray)),
    };
    let next_steps = Paragraph::new(text).wrap(Wrap { trim: false });
    frame.render_widget(next_steps.block(pane(&title)), next);
}

fn log(frame: &mut Frame<'_>, open: &Open, detail: &LeadDetail, area: Rect) {
    let height = usize::from(area.height.saturating_sub(2));
    let end = detail.log.len().saturating_sub(open.log_back);
    let start = end.saturating_sub(height);
    let lines: Vec<Line> = detail.log[start..end]
        .iter()
        .map(|l| {
            let when = l.at.get(5..16).unwrap_or("").replace('T', " ");
            let mut spans = vec![Span::styled(
                format!("{when}  "),
                Style::new().fg(Color::DarkGray),
            )];
            if let Some(t) = &l.task {
                spans.push(Span::styled(format!("{t} "), Style::new().fg(Color::Cyan)));
            }
            spans.push(Span::raw(l.text.clone()));
            Line::from(spans)
        })
        .collect();
    let title = if open.log_back == 0 {
        "Log · following".to_owned()
    } else {
        format!("Log · {} newer below (G follows)", open.log_back)
    };
    frame.render_widget(Paragraph::new(lines).block(pane(&title)), area);
}

fn session(frame: &mut Frame<'_>, app: &App, row: Option<&ProjectRow>, area: Rect) {
    let dim = Style::new().fg(Color::DarkGray);
    let title = "Session · the lead's pane, captured every 2 s";
    let text: Text = if app.capture_target().is_none() {
        let state = row.map_or("none", |r| r.lead.state);
        Text::styled(
            format!("The lead is {state}: there is no pane to show."),
            dim,
        )
    } else {
        match &app.session {
            None => Text::styled("capturing…", dim),
            Some(Err(e)) => Text::styled(format!("rex capture: {e}"), Style::new().fg(Color::Red)),
            Some(Ok(screen)) => {
                let height = usize::from(area.height.saturating_sub(2));
                let lines: Vec<&str> = screen.lines().collect();
                let start = lines.len().saturating_sub(height);
                Text::from(
                    lines[start..]
                        .iter()
                        .map(|l| Line::raw((*l).to_owned()))
                        .collect::<Vec<_>>(),
                )
            }
        }
    };
    frame.render_widget(Paragraph::new(text).block(pane(title)), area);
}

fn workers(frame: &mut Frame<'_>, open: &Open, detail: &LeadDetail, area: Rect) {
    if detail.workers.is_empty() {
        let none = Paragraph::new(Span::styled(
            "  no sandbox workers",
            Style::new().fg(Color::DarkGray),
        ));
        frame.render_widget(none.block(pane("Sandbox workers")), area);
        return;
    }
    let [table, selected] =
        Layout::vertical([Constraint::Min(4), Constraint::Length(8)]).areas(area);
    let mut rows = vec![
        Row::new(["RUN", "TASK", "STATUS", "ATT", "BUDGET", "PRS", "STARTED"])
            .style(Style::new().add_modifier(Modifier::BOLD)),
    ];
    rows.extend(detail.workers.iter().map(worker_row));
    let widths = [
        Constraint::Fill(2),
        Constraint::Fill(1),
        Constraint::Length(14),
        Constraint::Length(4),
        Constraint::Length(8),
        Constraint::Length(4),
        Constraint::Length(12),
    ];
    // Row 0 is the header.
    list(
        frame,
        table,
        "Sandbox workers",
        rows,
        &widths,
        Some(open.worker + 1),
    );

    let Some(w) = detail.workers.get(open.worker) else {
        return;
    };
    let mut lines = vec![Line::raw(format!(
        "crew: {} · attempt {} · resumes {} · auto-resumes {} · no-progress {}",
        w.worker.status,
        w.worker.attempts,
        w.worker.resumes,
        w.worker.auto_resumes,
        w.worker.no_progress
    ))];
    match &w.run {
        Some(run) => {
            let mut line = format!("run: {} · attempt {}", run.status, run.attempt);
            if let Some(r) = &run.stop_reason {
                line = format!("{line} · stopped: {r}");
            }
            lines.push(Line::raw(line));
            if let Some(d) = &run.detail {
                lines.push(Line::raw(crate::names::clean(d, 300)));
            }
            lines.extend(
                run.prs
                    .iter()
                    .map(|p| Line::styled(p.clone(), Style::new().fg(Color::Cyan))),
            );
            if let Some(c) = &run.checkpoint {
                lines.push(Line::styled(
                    format!("checkpoint: {c}"),
                    Style::new().fg(Color::DarkGray),
                ));
            }
        }
        None => lines.push(Line::styled(
            format!("run folder unreadable: {}", w.worker.run_dir),
            Style::new().fg(Color::DarkGray),
        )),
    }
    frame.render_widget(
        Paragraph::new(lines).block(pane(&w.worker.sandbox_id)),
        selected,
    );
}

fn worker_row(w: &WorkerView) -> Row<'static> {
    let status = w.run.as_ref().map_or_else(
        || w.worker.status.clone(),
        |r| r.stop_reason.clone().unwrap_or_else(|| r.status.clone()),
    );
    let started = w
        .worker
        .started_at
        .get(5..16)
        .unwrap_or("")
        .replace('T', " ");
    Row::new([
        w.worker.sandbox_id.clone(),
        w.worker.task.clone(),
        status,
        w.run
            .as_ref()
            .map_or(w.worker.attempts, |r| r.attempt)
            .to_string(),
        format!("${:.0}", w.worker.budget_usd + w.worker.extra_spend_usd),
        w.run.as_ref().map_or(0, |r| r.prs.len()).to_string(),
        started,
    ])
}
