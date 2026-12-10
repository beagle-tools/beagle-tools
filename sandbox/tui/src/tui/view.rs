//! Drawing: the list of runs, or the open run's detail (`detail.rs`), the
//! confirm pane over either, the footer, and the `?` sheet. The help sheet
//! and footer are `beagle_tui::chrome`'s, the same in every beagle TUI.

use beagle_tui::chrome::{self, HelpFilter};
use beagle_tui::widgets::{centered, truncate, LIST_HIGHLIGHT};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Cell, Clear, Paragraph, Row as TableRow, Table, Wrap};
use ratatui::Frame;

use super::app::{App, Confirm};
use super::data::{duration, Health, Row};

const LIST_HINTS: &str =
    "enter:open  n:traffic  s:stop  R:resume  o:scout  r:reload  y/i:copy  q:quit  ?:help";
const DETAIL_HINTS: &str =
    "esc:back  tab:overview/traffic  j/k:scroll  s:stop  R:resume  o:scout  q:quit  ?:help";
const TRAFFIC_HINTS: &str =
    "esc:back  tab:overview  j/k:move  G:follow  d:block  a:allow  y:copy row  q:quit  ?:help";

pub(crate) fn draw(frame: &mut Frame<'_>, app: &mut App) {
    let [body, footer] =
        Layout::vertical([Constraint::Min(3), Constraint::Length(1)]).areas(frame.area());
    let hints = match &app.open {
        None => {
            draw_list(frame, app, body);
            LIST_HINTS
        }
        Some(open) => {
            let traffic = open.tab == super::app::Tab::Traffic;
            super::detail::draw(frame, app, body);
            if traffic {
                TRAFFIC_HINTS
            } else {
                DETAIL_HINTS
            }
        }
    };
    if let Some(confirm) = &app.confirm {
        draw_confirm(frame, confirm);
    }
    let status = app.status.as_ref().map(|(m, t)| (m.as_str(), *t));
    chrome::draw_footer(frame, footer, hints, status, false);
    if app.show_help {
        chrome::draw_help(frame, super::keys::HELP, HelpFilter::Off);
    }
}

/// A rounded pane with a bold title, as scout and agenttop draw them.
pub(crate) fn pane(title: &str) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(Color::Cyan))
        .title(Span::styled(
            format!(" {title} "),
            Style::new().add_modifier(Modifier::BOLD),
        ))
}

pub(crate) fn health_style(h: Health) -> Style {
    let color = match h {
        Health::Starting | Health::Stopping => Color::Yellow,
        Health::Running => Color::Green,
        Health::Blocked => Color::LightRed,
        Health::Done => Color::Blue,
        Health::Stopped => Color::Magenta,
        Health::Killed => Color::DarkGray,
        Health::Failed => Color::Red,
        Health::Orphaned => Color::LightYellow,
    };
    Style::new().fg(color)
}

/// `$0.42 / $5.00`.
pub(crate) fn spend(row: &Row) -> String {
    format!("${:.2} / ${:.2}", row.state.cost_usd, row.state.max_usd)
}

fn draw_list(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let live = app.rows.iter().filter(|r| r.health.live()).count();
    let title = format!("sandboxes · {} runs · {live} live", app.rows.len());
    let block = pane(&title);
    if app.rows.is_empty() {
        let hint = vec![
            Line::styled(
                "No sandboxes yet.",
                Style::new().add_modifier(Modifier::BOLD),
            ),
            Line::default(),
            Line::styled(
                "  beagle sandbox run <plan> --detach",
                Style::new().fg(Color::Cyan),
            ),
        ];
        frame.render_widget(Paragraph::new(hint).block(block), area);
        return;
    }
    let id_w = app
        .rows
        .iter()
        .map(|r| r.id.chars().count())
        .max()
        .unwrap_or(2)
        .clamp(2, 28);
    let title_w = app
        .rows
        .iter()
        .map(|r| r.title.chars().count())
        .max()
        .unwrap_or(4)
        .clamp(4, 28);
    let header = TableRow::new(
        [
            "ID",
            "PLAN",
            "STATUS",
            "ATT",
            "ROUND",
            "SPEND / BUDGET",
            "RUNTIME",
            "LAST EVENT",
        ]
        .map(|h| Cell::from(h).style(Style::new().fg(Color::DarkGray))),
    );
    let rows: Vec<TableRow<'_>> = app
        .rows
        .iter()
        .map(|r| {
            TableRow::new(vec![
                Cell::from(truncate(&r.id, id_w)),
                Cell::from(truncate(&r.title, title_w)),
                Cell::from(r.health.label()).style(health_style(r.health)),
                Cell::from(r.state.attempt.max(1).to_string()),
                Cell::from(format!("{}/{}", r.state.round, r.state.max_rounds)),
                Cell::from(spend(r)),
                Cell::from(duration(r.runtime)),
                Cell::from(r.last_event.clone()).style(Style::new().fg(Color::Gray)),
            ])
        })
        .collect();
    let widths = [
        Constraint::Length(u16::try_from(id_w).unwrap_or(28)),
        Constraint::Length(u16::try_from(title_w).unwrap_or(28)),
        Constraint::Length(8),
        Constraint::Length(3),
        Constraint::Length(5),
        Constraint::Length(15),
        Constraint::Length(7),
        Constraint::Fill(1),
    ];
    let table = Table::new(rows, widths)
        .header(header)
        .block(block)
        .row_highlight_style(Style::new().bg(LIST_HIGHLIGHT).add_modifier(Modifier::BOLD))
        .highlight_symbol("▶ ");
    let mut state = ratatui::widgets::TableState::default().with_selected(Some(app.sel));
    frame.render_stateful_widget(table, area, &mut state);
}

fn draw_confirm(frame: &mut Frame<'_>, confirm: &Confirm) {
    let mut lines: Vec<Line<'_>> = confirm.body.iter().map(|l| Line::raw(l.as_str())).collect();
    lines.push(Line::raw(""));
    lines.push(Line::from(vec![
        Span::styled(
            " y ",
            Style::new()
                .fg(Color::Black)
                .bg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" yes   "),
        Span::styled(" n ", Style::new().add_modifier(Modifier::REVERSED)),
        Span::raw(" cancel"),
    ]));
    let width = confirm
        .body
        .iter()
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0)
        .clamp(40, 76);
    let w = u16::try_from(width + 4).unwrap_or(80);
    let h = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX);
    let area = centered(frame.area(), w, h);
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines)
            .block(pane(&confirm.title).border_style(Style::new().fg(Color::Yellow)))
            .wrap(Wrap { trim: false }),
        area,
    );
}
