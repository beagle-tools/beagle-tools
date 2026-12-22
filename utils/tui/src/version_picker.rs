//! The interactive release picker behind `… version list`: a full-screen
//! list of versions; enter returns the chosen one.

use beagle_utils::update::{Channel, Version};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::backend::Backend;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, List, ListItem, ListState};
use ratatui::{Frame, Terminal};

/// Runs the picker over `versions` (newest first): j/k or arrows move,
/// enter returns the chosen version, q/esc/ctrl-c returns `None`. Sets up
/// and restores the terminal itself; `name` titles the list.
///
/// # Errors
/// Terminal draw or input failures.
pub fn pick_version(
    name: &str,
    channel: &Channel,
    versions: &[Version],
    current: Version,
) -> std::io::Result<Option<Version>> {
    if versions.is_empty() {
        return Ok(None);
    }
    let mut term = ratatui::init();
    let picked = run(&mut term, name, channel, versions, current, event::read);
    ratatui::restore();
    picked
}

/// The picker loop over any backend and event source (the terminal and
/// `event::read` in [`pick_version`]; a test backend and canned keys in
/// tests). `versions` must not be empty.
fn run<B: Backend>(
    terminal: &mut Terminal<B>,
    name: &str,
    channel: &Channel,
    versions: &[Version],
    current: Version,
    mut next_event: impl FnMut() -> std::io::Result<Event>,
) -> std::io::Result<Option<Version>> {
    let title = format!(" {name} versions — enter install · j/k move · q cancel ");
    let items: Vec<ListItem<'static>> = versions
        .iter()
        .enumerate()
        .map(|(i, v)| ListItem::new(release_line(&channel.tag(*v), *v == current, i == 0)))
        .collect();
    let last = versions.len() - 1;
    let mut selected = 0usize;
    loop {
        terminal.draw(|frame| draw(frame, &title, &items, selected))?;
        let Event::Key(key) = next_event()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        match step(key, selected, last) {
            Step::Move(to) => selected = to,
            Step::Pick => return Ok(versions.get(selected).copied()),
            Step::Cancel => return Ok(None),
        }
    }
}

/// What one key press does to the picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Select this row (unchanged for keys the picker ignores).
    Move(usize),
    /// Install the selected version.
    Pick,
    /// Leave without choosing.
    Cancel,
}

/// The picker's keys: j/k/arrows move, g/G/Home/End jump to the ends,
/// enter picks, q/esc/ctrl-c cancel; anything else stays put.
fn step(key: KeyEvent, selected: usize, last: usize) -> Step {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        return Step::Cancel;
    }
    match key.code {
        KeyCode::Char('j') | KeyCode::Down => Step::Move((selected + 1).min(last)),
        KeyCode::Char('k') | KeyCode::Up => Step::Move(selected.saturating_sub(1)),
        KeyCode::Char('g') | KeyCode::Home => Step::Move(0),
        KeyCode::Char('G') | KeyCode::End => Step::Move(last),
        KeyCode::Enter => Step::Pick,
        KeyCode::Char('q') | KeyCode::Esc => Step::Cancel,
        _ => Step::Move(selected),
    }
}

/// One frame: the rounded, titled list with `selected` highlighted.
fn draw(frame: &mut Frame<'_>, title: &str, items: &[ListItem<'static>], selected: usize) {
    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Yellow));
    let list = List::new(items.to_vec()).block(block).highlight_style(
        Style::default()
            .bg(Color::Rgb(40, 44, 60))
            .add_modifier(Modifier::BOLD),
    );
    let mut state = ListState::default();
    state.select(Some(selected));
    frame.render_stateful_widget(list, frame.area(), &mut state);
}

/// One picker row: the tag plus `latest` / `current` markers.
fn release_line(tag: &str, is_current: bool, is_latest: bool) -> Line<'static> {
    let mut spans = vec![Span::raw(format!(" {tag:<20}"))];
    if is_latest {
        spans.push(Span::styled(
            " latest",
            Style::default().fg(Color::LightGreen),
        ));
    }
    if is_current {
        spans.push(Span::styled(
            " ← current",
            Style::default().fg(Color::Yellow),
        ));
    }
    Line::from(spans)
}

/// The plain listing `… version list` prints when stdout is not a
/// terminal: one tag per line with `latest` / `current` markers.
#[must_use]
pub fn plain_listing(channel: &Channel, versions: &[Version], current: Version) -> String {
    let mut out = String::new();
    for (i, v) in versions.iter().enumerate() {
        out.push_str(&channel.tag(*v));
        if i == 0 {
            out.push_str("  latest");
        }
        if *v == current {
            out.push_str("  current");
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
#[path = "tests/version_picker.rs"]
mod tests;
