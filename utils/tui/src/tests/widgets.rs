//! Tests for `widgets`.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use ratatui::backend::TestBackend;
use ratatui::Terminal;

use super::*;

#[test]
fn truncate_marks_a_cut_with_an_ellipsis() {
    assert_eq!(truncate("short", 10), "short");
    assert_eq!(truncate("a longer title", 8), "a longe…");
    assert_eq!(truncate("héllo wörld", 5), "héll…");
}

#[test]
fn centered_clamps_to_the_area() {
    let area = Rect::new(0, 0, 100, 40);
    assert_eq!(centered(area, 20, 10), Rect::new(40, 15, 20, 10));
    assert_eq!(centered(area, 200, 100), area);
}

#[test]
fn border_is_cyan_only_when_focused() {
    assert_eq!(border_style(true).fg, Some(Color::Cyan));
    assert_eq!(border_style(false).fg, Some(Color::DarkGray));
}

#[test]
fn the_spinner_cycles_through_its_frames() {
    assert_eq!(spinner(0), SPINNER[0]);
    assert_eq!(spinner(3), SPINNER[3]);
    assert_eq!(spinner(SPINNER.len() + 1), SPINNER[1]);
}

fn doc_view(rows: &[&str]) -> DocView {
    let mut view = DocView::new();
    view.set_doc(
        rows.iter()
            .map(|r| crate::wrap::DocLine::pre(Line::raw((*r).to_owned())))
            .collect(),
    );
    view.layout(100);
    view
}

fn row_text(buffer: &ratatui::buffer::Buffer, y: u16) -> String {
    (0..buffer.area.width)
        .map(|x| buffer[(x, y)].symbol())
        .collect()
}

#[test]
fn draw_doc_records_the_width_and_clamps_the_pan() {
    let mut terminal = Terminal::new(TestBackend::new(12, 4)).unwrap();
    let mut view = doc_view(&["abcdefghijklmnop", "xy"]);
    view.pan = 99;
    terminal
        .draw(|f| {
            let lines = view.visible();
            draw_doc(f, f.area(), Block::bordered(), &mut view, lines);
        })
        .unwrap();
    assert_eq!(view.content_width, 10);
    assert_eq!(view.pan, 6, "panned only as far as the widest line needs");
    let buffer = terminal.backend().buffer();
    assert_eq!(row_text(buffer, 1), "│ghijklmnop│");
}

#[test]
fn the_cursor_and_selection_paint_full_width_bars() {
    let mut terminal = Terminal::new(TestBackend::new(10, 5)).unwrap();
    let mut view = doc_view(&["a", "b", "c", "d"]);
    view.toggle_visual();
    view.move_cursor(2);
    view.viewport = 3;
    view.scroll = 1;
    terminal
        .draw(|f| {
            let area = f.area();
            paint_cursor(f, area, Block::bordered().inner(area), &view);
        })
        .unwrap();
    let buffer = terminal.backend().buffer();
    // Rows 1 and 2 of the doc are on screen at y 1 and 2: row 1 is selected,
    // row 2 holds the cursor; row 0 (selected) is scrolled off.
    assert_eq!(buffer[(1, 1)].bg, SELECTION_BG);
    assert_eq!(buffer[(8, 2)].bg, CURSOR_BG);
    assert_eq!(buffer[(1, 3)].bg, Color::Reset);
    assert_eq!(buffer[(0, 2)].bg, Color::Reset, "the border is left alone");
}

#[test]
fn an_empty_document_paints_no_cursor() {
    let mut terminal = Terminal::new(TestBackend::new(6, 3)).unwrap();
    let view = DocView::new();
    terminal
        .draw(|f| paint_cursor(f, f.area(), f.area(), &view))
        .unwrap();
    let buffer = terminal.backend().buffer();
    assert!(buffer.content().iter().all(|c| c.bg == Color::Reset));
}
