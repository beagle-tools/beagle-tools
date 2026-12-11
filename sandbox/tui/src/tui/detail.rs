//! The open run: an overview tab (status, PR stack, checkpoint, the tail
//! of `runner.log`) and a traffic tab (the proxy's rows, live).
//!
//! ```text
//! ┌ ‹ id · plan ───────────────── overview │ traffic ┐
//! │ status            │ checkpoint (rendered)        │
//! │ PR stack          ├──────────────────────────────┤
//! │                   │ runner.log (tail)            │
//! └───────────────────┴──────────────────────────────┘
//! ```

use beagle_tui::widgets::{truncate, LIST_HIGHLIGHT};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use super::app::{App, Open, Tab};
use super::data::{duration, strip_time, Row};
use super::view::{health_style, pane, spend};
use crate::net::watch;

pub(crate) fn draw(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let Some(open) = &app.open else { return };
    let Some(row) = app.rows.iter().find(|r| r.id == open.id) else {
        return;
    };
    let [tabs, body] = Layout::vertical([Constraint::Length(1), Constraint::Min(2)]).areas(area);
    frame.render_widget(Paragraph::new(tab_line(open, row)), tabs);
    match open.tab {
        Tab::Overview => overview(frame, open, row, app.now(), body),
        Tab::Traffic => traffic(frame, open, body),
    }
}

fn tab_line(open: &Open, row: &Row) -> Line<'static> {
    let tab = |name: &str, on: bool| {
        if on {
            Span::styled(
                format!(" {name} "),
                Style::new()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            Span::styled(format!(" {name} "), Style::new().fg(Color::DarkGray))
        }
    };
    Line::from(vec![
        Span::styled(
            format!(" ‹ {} ", row.id),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!("{}  ", row.title), Style::new().fg(Color::Gray)),
        tab("overview", open.tab == Tab::Overview),
        Span::raw(" "),
        tab("traffic", open.tab == Tab::Traffic),
    ])
}

fn overview(frame: &mut Frame<'_>, open: &Open, row: &Row, now: OffsetDateTime, area: Rect) {
    let [left, right] =
        Layout::horizontal([Constraint::Length(48), Constraint::Min(20)]).areas(area);
    let fields = status_lines(open, row, now);
    let status_h = u16::try_from(fields.len() + 2).unwrap_or(u16::MAX);
    let [status, stack] =
        Layout::vertical([Constraint::Length(status_h), Constraint::Min(3)]).areas(left);
    frame.render_widget(
        Paragraph::new(fields)
            .block(pane("status"))
            .wrap(Wrap { trim: false }),
        status,
    );
    let d = &open.detail;
    let mut stack_lines: Vec<Line<'_>> = d
        .stack
        .iter()
        .enumerate()
        .map(|(i, s)| Line::raw(format!("{:>2}. {s}", i + 1)))
        .collect();
    if stack_lines.is_empty() {
        stack_lines.push(Line::styled("no PRs yet", dim()));
    }
    let stack_title = if d.stack_planned && !d.stack.is_empty() {
        "PR stack (planned)"
    } else {
        "PR stack"
    };
    frame.render_widget(
        Paragraph::new(stack_lines)
            .block(pane(stack_title))
            .wrap(Wrap { trim: false }),
        stack,
    );

    let [checkpoint, log] =
        Layout::vertical([Constraint::Percentage(55), Constraint::Percentage(45)]).areas(right);
    let text = match &d.checkpoint {
        Some(md) => beagle_tui::markdown::to_text(body_of(md)),
        None => Text::styled("no checkpoint yet: the runner writes one at a stop", dim()),
    };
    let max_scroll = u16::try_from(text.lines.len())
        .unwrap_or(u16::MAX)
        .saturating_sub(1);
    frame.render_widget(
        Paragraph::new(text)
            .block(pane("checkpoint"))
            .wrap(Wrap { trim: false })
            .scroll((open.scroll.min(max_scroll), 0)),
        checkpoint,
    );
    let room = usize::from(log.height.saturating_sub(2));
    let width = usize::from(log.width.saturating_sub(2));
    let skip = d.log.len().saturating_sub(room);
    let lines: Vec<Line<'_>> = d.log[skip..]
        .iter()
        .map(|l| Line::raw(truncate(strip_time(l), width)))
        .collect();
    frame.render_widget(Paragraph::new(lines).block(pane("runner.log")), log);
}

/// The checkpoint without its `+++` frontmatter.
fn body_of(md: &str) -> &str {
    md.trim_start()
        .strip_prefix("+++")
        .and_then(|rest| rest.find("\n+++").map(|end| &rest[end + 4..]))
        .map_or(md, |b| b.trim_start_matches(['\r', '\n']))
}

fn status_lines(open: &Open, row: &Row, now: OffsetDateTime) -> Vec<Line<'static>> {
    let s = &row.state;
    let v = &open.detail.status;
    let mut out = Vec::new();
    let mut field = |k: &str, value: Span<'static>| {
        out.push(Line::from(vec![
            Span::styled(format!("{k:<10}"), dim()),
            value,
        ]));
    };
    let status = match &s.stop_reason {
        Some(reason) => format!("{} ({reason})", row.health.label()),
        None => row.health.label().to_owned(),
    };
    field("status", Span::styled(status, health_style(row.health)));
    field("attempt", Span::raw(s.attempt.max(1).to_string()));
    if s.model.is_some() || s.effort.is_some() {
        let choice = crate::plan::Claude {
            model: s.model.clone(),
            effort: s.effort.clone(),
        };
        field("claude", Span::raw(choice.describe()));
    }
    field(
        "round",
        Span::raw(format!("{}/{} · {} turns", s.round, s.max_rounds, s.turns)),
    );
    field("spend", Span::raw(spend(row)));
    field("runtime", Span::raw(duration(row.runtime)));
    if let Some(beat) = v.heartbeat.as_deref().and_then(|h| age(h, now)) {
        field("heartbeat", Span::raw(format!("{beat} ago")));
    }
    if let Some(t) = &v.task {
        field("task", Span::raw(format!("{} ({})", t.id, t.status)));
    }
    if v.tasks[1] > 0 {
        field(
            "tasks",
            Span::raw(format!("{}/{} closed", v.tasks[0], v.tasks[1])),
        );
    }
    if let Some(p) = &v.progress {
        field("progress", Span::raw(p.clone()));
    }
    if let Some(p) = s.pushed.as_ref().or(s.push.as_ref()) {
        field("push", Span::raw(p.clone()));
    }
    if let Some(d) = &s.detail {
        field("detail", Span::raw(d.clone()));
    }
    let project = v
        .scout_project
        .clone()
        .or_else(|| s.scout_project.clone())
        .unwrap_or_else(|| format!("sandbox-{}", row.id));
    let scout = match v.scout_task.as_ref().or(s.scout_task.as_ref()) {
        Some(task) => format!("{project} · task {task} (the lead's)"),
        None => project,
    };
    field("scout", Span::raw(scout));
    if let Some(e) = &v.mirror_error {
        field(
            "mirror",
            Span::styled(e.clone(), Style::new().fg(Color::LightRed)),
        );
    }
    out
}

/// How long ago RFC 3339 `stamp` was.
fn age(stamp: &str, now: OffsetDateTime) -> Option<String> {
    let then = OffsetDateTime::parse(stamp, &Rfc3339).ok()?;
    let secs = (now - then).whole_seconds();
    Some(duration(u64::try_from(secs).unwrap_or(0)))
}

fn traffic(frame: &mut Frame<'_>, open: &Open, area: Rect) {
    let lines = &open.feed.lines;
    let denied = lines.iter().filter(|l| !l.allowed).count();
    let follow = if open.follow { " · following" } else { "" };
    let title = format!(
        "traffic · {} allowed · {denied} denied{follow}",
        lines.len() - denied
    );
    let block = pane(&title);
    if lines.is_empty() {
        let text = vec![
            Line::styled(watch::header(), dim()),
            Line::styled("no traffic yet (logs/proxy-access.log is empty)", dim()),
        ];
        frame.render_widget(Paragraph::new(text).block(block), area);
        return;
    }
    let [head, list] =
        Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).areas(block.inner(area));
    frame.render_widget(block, area);
    frame.render_widget(
        Paragraph::new(Line::styled(format!("  {}", watch::header()), dim())),
        head,
    );
    let items: Vec<ListItem<'_>> = lines
        .iter()
        .map(|l| {
            let style = if l.allowed {
                Style::new()
            } else {
                Style::new().fg(Color::LightRed)
            };
            ListItem::new(Line::styled(l.text.clone(), style))
        })
        .collect();
    let mut state = ListState::default().with_selected(Some(open.cursor));
    frame.render_stateful_widget(
        List::new(items)
            .highlight_style(Style::new().bg(LIST_HIGHLIGHT).add_modifier(Modifier::BOLD))
            .highlight_symbol("▶ "),
        list,
        &mut state,
    );
}

fn dim() -> Style {
    Style::new().fg(Color::DarkGray)
}
