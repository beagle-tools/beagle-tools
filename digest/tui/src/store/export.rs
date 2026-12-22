//! `beagle digest show`: a whole doc as one markdown document.

use std::fmt::Write as _;

use super::Doc;

/// Renders a whole doc as one markdown document (for agents, pasting, or
/// archiving): the overview, then each section with its tag and link.
#[must_use]
// `write!` into a `String` is infallible, so its `fmt::Result`s are dropped.
pub fn export_markdown(doc: &Doc) -> String {
    let mut out = String::new();
    let heading = doc.header.title.as_deref().map_or_else(
        || format!("{} — {}", doc.collection, doc.date),
        |t| format!("{} — {} — {t}", doc.collection, doc.date),
    );
    let _ = write!(out, "# {heading}\n\n");
    out.push_str(doc.overview.trim_end());
    out.push_str("\n\n");
    for s in &doc.sections {
        let _ = write!(out, "---\n\n## {}\n\n", s.title());
        if let Some(tag) = &s.header.tag {
            let _ = writeln!(out, "- tag: {tag}");
        }
        if let Some(link) = &s.header.link {
            let _ = writeln!(out, "- link: {link}");
        }
        if s.header.tag.is_some() || s.header.link.is_some() {
            out.push('\n');
        }
        out.push_str(s.body.trim_end());
        out.push_str("\n\n");
    }
    out
}
