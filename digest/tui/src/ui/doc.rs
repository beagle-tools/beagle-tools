//! Builds the content pane's document: a whole day's doc, its overview, or
//! one section.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use beagle_tui::doc::{blank, dim, link, push_warnings, rule};
use beagle_tui::markdown;
use beagle_tui::wrap::DocLine;

use crate::store::{Doc, Section};

/// A stable colour for a tag, so the same stage reads the same everywhere.
#[must_use]
pub fn tag_color(tag: &str) -> Color {
    const PALETTE: [Color; 6] = [
        Color::Yellow,
        Color::Magenta,
        Color::Green,
        Color::Blue,
        Color::Red,
        Color::Cyan,
    ];
    let sum = tag.to_ascii_lowercase().bytes().fold(0usize, |acc, b| {
        acc.wrapping_mul(31).wrapping_add(usize::from(b))
    });
    PALETTE[sum % PALETTE.len()]
}

/// `[tag] ` as a coloured span, or nothing.
#[must_use]
pub fn tag_span(tag: Option<&str>) -> Option<Span<'static>> {
    tag.map(|t| Span::styled(format!("[{t}] "), Style::default().fg(tag_color(t))))
}

fn push_body(out: &mut Vec<DocLine>, source: &str, empty_hint: &str) {
    if source.trim().is_empty() {
        out.push(DocLine::prose(Line::styled(empty_hint.to_owned(), dim())));
    } else {
        out.extend(markdown::to_lines(source));
    }
}

/// What a digest without a title shows, loudly: every digest should have one.
pub const UNTITLED: &str = "(untitled)";

fn push_head(out: &mut Vec<DocLine>, doc: &Doc) {
    let title = doc.header.title.as_deref().filter(|t| !t.trim().is_empty());
    out.push(DocLine::prose(match title {
        Some(t) => Line::styled(
            t.to_owned(),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        None => Line::styled(
            format!(
                "{UNTITLED} — set one with `beagle digest new {} --date {} --title …`",
                doc.collection, doc.date
            ),
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        ),
    }));
    out.push(DocLine::prose(Line::styled(
        format!(
            "{} · {} {} · {} sections",
            doc.collection,
            doc.date.weekday(),
            doc.date,
            doc.sections.len()
        ),
        dim(),
    )));
    out.push(blank());
}

fn push_section(out: &mut Vec<DocLine>, s: &Section) {
    let mut head: Vec<Span<'static>> = tag_span(s.header.tag.as_deref()).into_iter().collect();
    head.push(Span::styled(
        s.title().to_owned(),
        Style::default().add_modifier(Modifier::BOLD),
    ));
    out.push(DocLine::prose(Line::from(head)));
    if let Some(url) = &s.header.link {
        out.push(link("link", 5, "o", url));
    }
    out.push(blank());
    push_body(
        out,
        &s.body,
        "(empty — the job hasn't written this section yet)",
    );
}

/// The whole doc: the overview, then every section in full.
#[must_use]
pub fn whole(doc: &Doc) -> Vec<DocLine> {
    let mut out = Vec::new();
    push_head(&mut out, doc);
    push_body(
        &mut out,
        &doc.overview,
        "(overview.md is empty — the job hasn't written it yet)",
    );
    for s in &doc.sections {
        out.push(blank());
        out.push(rule(&s.id));
        push_section(&mut out, s);
    }
    push_warnings(&mut out, Some("load warnings"), &doc.warnings);
    out
}

/// The overview, then every section at a glance.
#[must_use]
pub fn overview(doc: &Doc) -> Vec<DocLine> {
    let mut out = Vec::new();
    push_head(&mut out, doc);
    push_body(
        &mut out,
        &doc.overview,
        "(overview.md is empty — the job hasn't written it yet)",
    );
    if !doc.sections.is_empty() {
        out.push(blank());
        out.push(rule("sections at a glance"));
        for s in &doc.sections {
            let mut line: Vec<Span<'static>> = vec![Span::styled("● ", dim())];
            line.extend(tag_span(s.header.tag.as_deref()));
            line.push(Span::raw(s.title().to_owned()));
            out.push(DocLine::prose(Line::from(line)));
        }
    }
    push_warnings(&mut out, Some("load warnings"), &doc.warnings);
    out
}

/// One section: its tag and title, its link, then its body.
#[must_use]
pub fn section(s: &Section) -> Vec<DocLine> {
    let mut out = Vec::new();
    push_section(&mut out, s);
    out
}

#[cfg(test)]
#[path = "../tests/doc.rs"]
mod tests;
