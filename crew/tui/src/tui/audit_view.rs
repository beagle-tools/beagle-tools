//! Drawing the Audit tab (`crew/docs/tui.md`, "Audit"): the tab line with
//! its filters, every action newest first, and with `Enter` the selected
//! record in full.

use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Wrap};
use ratatui::Frame;

use super::app::App;
use super::parts::{list, pane};
use crate::audit;

/// The footer's keys on the Audit tab.
pub(crate) const HINTS: &str =
    "tab:crew  /:filter  f:since  p:project  enter:record  o:scout  y/i:copy  q:quit  ?:help";

/// While `/` is typed.
pub(crate) const TYPING: &str = "type to filter  enter:keep  esc:clear";

pub(crate) fn draw(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let tab = &app.audit;
    let [tabs, body] = Layout::vertical([Constraint::Length(1), Constraint::Min(3)]).areas(area);
    let dim = Style::new().fg(Color::Gray);
    let on = Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD);
    let left = Line::from(vec![
        Span::raw(" "),
        Span::styled("Crew", dim),
        Span::styled(" │ ", Style::new().fg(Color::DarkGray)),
        Span::styled("Audit", on),
    ]);
    let used = left.width();
    frame.render_widget(Paragraph::new(left), tabs);
    let mut filters = format!(
        "since {} · project: {}",
        tab.window.label(),
        tab.project.as_deref().unwrap_or("all")
    );
    if !tab.query.is_empty() || tab.typing {
        let cursor = if tab.typing { "▏" } else { "" };
        filters = format!("{filters} · /{}{cursor}", tab.query);
    }
    filters.push(' ');
    if used + filters.chars().count() < usize::from(tabs.width) {
        frame.render_widget(Paragraph::new(filters).alignment(Alignment::Right), tabs);
    }

    let lines = app.audit_lines();
    let (table, record) = if tab.detail {
        let [t, r] = Layout::vertical([Constraint::Min(4), Constraint::Percentage(45)]).areas(body);
        (t, Some(r))
    } else {
        (body, None)
    };
    let title = format!("Audit · {} actions", lines.len());
    match &tab.lines {
        None => {
            let reading = Paragraph::new(Span::styled(" reading the audit log…", dim));
            frame.render_widget(reading.block(pane("Audit")), table);
        }
        Some(Err(e)) => {
            let error = Paragraph::new(Span::styled(format!(" {e}"), Style::new().fg(Color::Red)));
            frame.render_widget(error.block(pane("Audit")), table);
        }
        Some(Ok(_)) if lines.is_empty() => {
            let none = Paragraph::new(Span::styled(" nothing in this window", dim));
            frame.render_widget(none.block(pane(&title)), table);
        }
        Some(Ok(_)) => {
            let mut rows = vec![Row::new([
                "TIME", "ACTOR", "ACTION", "RESULT", "PROJECT", "DETAIL",
            ])
            .style(Style::new().add_modifier(Modifier::BOLD))];
            rows.extend(lines.iter().map(|l| audit_row(l)));
            let widths = [
                Constraint::Length(11),
                Constraint::Max(18),
                Constraint::Max(16),
                Constraint::Length(7),
                Constraint::Max(16),
                Constraint::Fill(1),
            ];
            // Row 0 is the header.
            list(frame, table, &title, rows, &widths, Some(tab.sel + 1));
        }
    }
    if let (Some(area), Some(line)) = (record, app.audit_line()) {
        let json = serde_json::to_string_pretty(line).unwrap_or_default();
        let text = Paragraph::new(json).wrap(Wrap { trim: false });
        frame.render_widget(text.block(pane("Record")), area);
    }
}

fn audit_row(l: &audit::Line) -> Row<'static> {
    // `2026-12-14T20:41:15Z` → `12-14 20:41` (Enter shows the second).
    let time = l.time.get(5..16).unwrap_or(&l.time).replace('T', " ");
    let result = match l.result.as_str() {
        "ok" => Style::new().fg(Color::Green),
        "refused" => Style::new().fg(Color::Yellow),
        _ => Style::new().fg(Color::Red),
    };
    let detail = if l.detail.is_null() {
        String::new()
    } else {
        l.detail.to_string()
    };
    Row::new([
        Cell::from(time),
        Cell::from(crate::names::clean(&l.actor.label(), 40)),
        Cell::from(crate::names::clean(&l.action, 40)),
        Cell::from(Span::styled(crate::names::clean(&l.result, 16), result)),
        Cell::from(if l.project.is_empty() {
            "—".to_owned()
        } else {
            crate::names::clean(&l.project, 40)
        }),
        Cell::from(crate::names::clean(&detail, 300)),
    ])
}
