//! Splitting a plan into its frontmatter and `##` sections. Pure: text in,
//! pieces out.

/// The frontmatter fence.
const FENCE: &str = "+++";

/// A plan cut into pieces.
#[derive(Debug, Default)]
pub(super) struct Parsed<'a> {
    /// The TOML between the `+++` fences; `None` when there are none.
    pub frontmatter: Option<&'a str>,
    /// Every `##` section in file order: heading, 1-based line, body.
    pub sections: Vec<RawSection<'a>>,
}

/// One `## Heading` and the lines under it, up to the next `#`/`##` heading.
#[derive(Debug)]
pub(super) struct RawSection<'a> {
    /// The heading text, trimmed.
    pub heading: &'a str,
    /// The heading's 1-based line number.
    pub line: usize,
    /// The body lines.
    pub body: Vec<&'a str>,
}

/// Cuts `text` into frontmatter and sections. Headings inside fenced code
/// blocks don't count.
pub(super) fn parse(text: &str) -> Parsed<'_> {
    let lines: Vec<&str> = text.lines().collect();
    let (frontmatter, start) = split_frontmatter(&lines, text);
    let mut sections: Vec<RawSection<'_>> = Vec::new();
    let mut fence: Option<&str> = None;
    for (i, line) in lines.iter().enumerate().skip(start) {
        let trimmed = line.trim_start();
        if let Some(open) = fence {
            if trimmed.starts_with(open) {
                fence = None;
            }
        } else if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = Some(&trimmed[..3]);
        } else if let Some(heading) = line.strip_prefix("## ") {
            sections.push(RawSection {
                heading: heading.trim(),
                line: i + 1,
                body: Vec::new(),
            });
            continue;
        } else if line.starts_with("# ") || *line == "#" || *line == "##" {
            // A title or an empty heading closes the current section.
            sections.push(RawSection {
                heading: "",
                line: i + 1,
                body: Vec::new(),
            });
            continue;
        }
        if let Some(current) = sections.last_mut() {
            current.body.push(line);
        }
    }
    // The stand-ins for `#` titles only ended the section before them.
    sections.retain(|s| !s.heading.is_empty());
    Parsed {
        frontmatter,
        sections,
    }
}

/// The frontmatter text and the index of the first line after it.
fn split_frontmatter<'a>(lines: &[&'a str], text: &'a str) -> (Option<&'a str>, usize) {
    if lines.first().map(|l| l.trim_end()) != Some(FENCE) {
        return (None, 0);
    }
    let Some(close) = lines.iter().skip(1).position(|l| l.trim_end() == FENCE) else {
        return (None, 0);
    };
    let close = close + 1;
    // Byte range of the lines between the fences, taken from `text` so the
    // TOML keeps its own line endings.
    let start = lines[0].len() + newline_len(text, lines[0].len());
    let mut end = start;
    for line in &lines[1..close] {
        end += line.len() + newline_len(text, end + line.len());
    }
    (text.get(start..end), close + 1)
}

/// Length of the line ending at byte `at`: 2 for `\r\n`, 1 for `\n`, else 0.
fn newline_len(text: &str, at: usize) -> usize {
    let rest = text.get(at..).unwrap_or("");
    if rest.starts_with("\r\n") {
        2
    } else {
        usize::from(rest.starts_with('\n'))
    }
}
