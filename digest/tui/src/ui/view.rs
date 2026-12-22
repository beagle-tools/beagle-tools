//! Drawing. Reads [`App`] state; the only thing it writes back is layout
//! (viewport height and the width-dependent line wrap cache).

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Padding, Paragraph};
use ratatui::Frame;

use beagle_tui::chrome::{self, HelpFilter, Tone};
use beagle_tui::widgets::{self, border_style, truncate, LIST_HIGHLIGHT};

use super::doc::{tag_span, UNTITLED};
use super::keys::HELP;
use super::{App, Focus, Level};
use crate::model::Day;

/// The list's default width (`w` resizes it).
pub(super) const SIDEBAR_WIDTH: u16 = 34;

pub(super) fn draw(frame: &mut Frame<'_>, app: &mut App) {
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(frame.area());
    let [side, main] = Layout::horizontal([
        Constraint::Length(app.side.width(body.width)),
        Constraint::Min(10),
    ])
    .areas(body);

    draw_header(frame, app, header);
    draw_list(frame, app, side);
    draw_content(frame, app, main);
    draw_footer(frame, app, footer);
    if app.help {
        chrome::draw_help(frame, HELP, HelpFilter::Off);
    }
}

fn draw_header(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let dim = Style::default().fg(Color::DarkGray);
    let mut spans = vec![Span::styled(
        " digest ",
        Style::default()
            .fg(Color::Black)
            .bg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )];
    match (app.collection(), app.current_day()) {
        (Some(c), Some(day)) if app.level != Level::Collections => {
            spans.push(Span::styled(
                format!(" {c}  {} {day}", day.weekday()),
                Style::default().add_modifier(Modifier::BOLD),
            ));
            // Name the neighbours by day, so "back to Monday's" is obvious.
            let label = |i: Option<usize>| {
                i.and_then(|i| app.days.get(i))
                    .and_then(|d| Day::parse(&d.date).ok())
                    .map_or_else(|| "—".to_owned(), Day::short)
            };
            spans.push(Span::styled(
                format!(
                    "   digest {}/{}  ·  [ {}  ] {}",
                    app.day + 1,
                    app.days.len(),
                    label(Some(app.day + 1)),
                    label(app.day.checked_sub(1)),
                ),
                dim,
            ));
        }
        _ => spans.push(Span::styled(
            format!(
                " {} collections in {}",
                app.collections.len(),
                app.store.root().display()
            ),
            dim,
        )),
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn two_lines(top: Vec<Span<'static>>, bottom: String) -> ListItem<'static> {
    ListItem::new(vec![
        Line::from(top),
        Line::from(Span::styled(bottom, Style::default().fg(Color::DarkGray))),
    ])
}

fn draw_list(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let width = usize::from(area.width.saturating_sub(4));
    let bold = Style::default().add_modifier(Modifier::BOLD);
    let (title, items): (String, Vec<ListItem<'static>>) = match app.level {
        Level::Collections => (
            format!(" Collections · {} ", app.collections.len()),
            app.collections
                .iter()
                .map(|c| {
                    two_lines(
                        vec![Span::styled(c.name.clone(), bold)],
                        format!(
                            "  {} digests · latest {}",
                            c.digests,
                            c.latest.as_deref().unwrap_or("—")
                        ),
                    )
                })
                .collect(),
        ),
        Level::Days => (
            format!(
                " {} · {} days ",
                app.collection().map(|c| c.to_string()).unwrap_or_default(),
                app.days.len()
            ),
            app.days
                .iter()
                .map(|d| {
                    let label = Day::parse(&d.date).map_or_else(
                        |_| d.date.clone(),
                        |day| format!("{} {}", day.short(), d.date),
                    );
                    let title = d.title.as_deref().filter(|t| !t.trim().is_empty());
                    let top = match title {
                        Some(t) => Span::styled(truncate(t, width), bold),
                        None => Span::styled(
                            UNTITLED,
                            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                        ),
                    };
                    two_lines(vec![top], format!("  {label} · {} sections", d.sections))
                })
                .collect(),
        ),
        Level::Doc => {
            let mut items = vec![two_lines(
                vec![Span::styled("★ Overview", bold)],
                "  the big picture".to_owned(),
            )];
            if let Some(doc) = &app.doc {
                for s in &doc.sections {
                    let tag = s.header.tag.as_deref();
                    let mut top: Vec<Span<'static>> = tag_span(tag).into_iter().collect();
                    top.push(Span::styled(
                        s.id.clone(),
                        Style::default().fg(Color::DarkGray),
                    ));
                    items.push(two_lines(
                        top,
                        format!("  {}", truncate(s.title(), width.saturating_sub(2))),
                    ));
                }
            }
            let day = app.current_day().map(|d| d.to_string()).unwrap_or_default();
            (format!(" {day} · {} sections ", items.len() - 1), items)
        }
    };
    let list = List::new(items)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(border_style(app.focus == Focus::List))
                .title(title),
        )
        .highlight_style(
            Style::default()
                .bg(LIST_HIGHLIGHT)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▌");
    let mut state = ListState::default().with_selected(Some(app.selected()));
    frame.render_stateful_widget(list, area, &mut state);
}

fn draw_content(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    let title = match (app.selected_section(), app.level) {
        (Some(s), _) => format!(" {} ", s.id),
        (None, Level::Doc) => " Overview ".to_owned(),
        (None, _) => " Digest ".to_owned(),
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(border_style(app.focus == Focus::Content))
        .padding(Padding::left(1))
        .title(title);
    let inner = block.inner(area);
    app.view.viewport = inner.height;
    // Leave a column of breathing room on the right of wrapped prose.
    app.view.layout(inner.width.saturating_sub(1));
    app.view.scroll = app.view.scroll.min(app.view.max_scroll());

    let lines = if app.doc.is_none() {
        empty_state(app)
    } else {
        app.view.visible()
    };
    widgets::draw_doc(frame, area, block, &mut app.view, lines);

    // The line cursor and visual selection, only while the content has focus.
    if app.focus == Focus::Content && app.doc.is_some() {
        widgets::paint_cursor(frame, area, inner, &app.view);
    }
}

fn empty_state(app: &App) -> Vec<Line<'static>> {
    let dim = Style::default().fg(Color::DarkGray);
    let mut lines = vec![Line::default()];
    if let Some(e) = &app.load_error {
        lines.push(Line::styled(
            format!("  {e}"),
            Style::default().fg(Color::Red),
        ));
        return lines;
    }
    lines.extend([
        Line::styled(
            "  No digests yet.",
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Line::default(),
        Line::styled("  A job writes one digest per day into a collection:", dim),
        Line::styled(
            "    beagle digest new acme --title \"…\"",
            Style::default().fg(Color::Cyan),
        ),
        Line::styled(
            "    beagle digest section acme globex --title \"…\" --tag proposal",
            Style::default().fg(Color::Cyan),
        ),
        Line::default(),
        Line::styled(
            format!("  Digests live in {}", app.store.root().display()),
            dim,
        ),
        Line::styled("  This screen updates live as files are written.", dim),
    ]);
    lines
}

fn draw_footer(frame: &mut Frame<'_>, app: &App, area: Rect) {
    chrome::draw_footer(
        frame,
        area,
        "j/k move · enter open · esc back · [ ] older/newer · o link · y copy · i id · w resize · ? help · q quit",
        app.status.as_deref().map(|s| (s, Tone::Info)),
        app.side.is_active(),
    );
}
