//! Small drawing pieces the main screen and the lead detail share.

use beagle_tui::widgets::centered;
use beagle_tui::widgets::LIST_HIGHLIGHT;
use ratatui::layout::{Constraint, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Clear, HighlightSpacing, Paragraph, Row, Table, TableState, Wrap,
};

use super::confirm::Confirm;
use ratatui::Frame;

use crate::status::TaskView;

/// A rounded pane with a bold title, as the sandbox and scout TUIs draw.
pub(crate) fn pane(title: &str) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(Color::Cyan))
        .title(Span::styled(
            format!(" {title} "),
            Style::new().add_modifier(Modifier::BOLD),
        ))
}

/// A seat's mark and colour: `●` alive, `◌` dead, `○` anything else.
pub(crate) fn seat(state: &str) -> Span<'static> {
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
pub(crate) fn task_label(task: &TaskView) -> String {
    match &task.title {
        Some(t) => format!("{} {t}", task.number),
        None => task.id.clone(),
    }
}

/// A table in a pane, with the cursor's row highlighted when it is here.
pub(crate) fn list(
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

/// The confirm pane over the screen, as in `beagle sandbox`: yellow, or
/// red when it stops everything.
pub(crate) fn draw_confirm(frame: &mut Frame<'_>, confirm: &Confirm) {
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
        .chain([confirm.title.chars().count() + 4])
        .max()
        .unwrap_or(0)
        .clamp(40, 76);
    let w = u16::try_from(width + 4).unwrap_or(80);
    let h = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX);
    let area = centered(frame.area(), w, h);
    let color = if confirm.danger {
        Color::Red
    } else {
        Color::Yellow
    };
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines)
            .block(pane(&confirm.title).border_style(Style::new().fg(color)))
            .wrap(Wrap { trim: false }),
        area,
    );
}
