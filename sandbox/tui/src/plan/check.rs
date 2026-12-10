//! `beagle sandbox plan check`: every problem that would stop a plan from
//! running, each with the section and line it is about.

use std::fmt;

use super::parse::{parse, RawSection};
use super::SECTIONS;

/// One thing wrong with a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The 1-based line it is about, when there is one.
    pub line: Option<usize>,
    /// What is wrong, starting with the section (`## Goal: …`) when it is
    /// about one.
    pub message: String,
}

impl Problem {
    fn at(line: usize, message: String) -> Self {
        Self {
            line: Some(line),
            message,
        }
    }

    fn general(message: String) -> Self {
        Self {
            line: None,
            message,
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "line {line}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

/// Every problem in the plan `text`; empty means it is ready to run.
#[must_use]
pub fn check(text: &str) -> Vec<Problem> {
    let parsed = parse(text);
    let mut problems = frontmatter_problems(parsed.frontmatter);

    for raw in &parsed.sections {
        if !SECTIONS.iter().any(|s| s.heading == raw.heading) {
            problems.push(Problem::at(
                raw.line,
                format!(
                    "## {}: not a plan section (the sections are {})",
                    raw.heading,
                    SECTIONS
                        .iter()
                        .map(|s| s.heading)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ));
        }
    }

    for section in SECTIONS {
        let found: Vec<&RawSection<'_>> = parsed
            .sections
            .iter()
            .filter(|r| r.heading == section.heading)
            .collect();
        match found.as_slice() {
            [] => problems.push(Problem::general(format!(
                "## {}: missing (add the heading and fill it in)",
                section.heading
            ))),
            [raw] => problems.extend(body_problems(raw)),
            [first, rest @ ..] => {
                for dup in rest {
                    problems.push(Problem::at(
                        dup.line,
                        format!(
                            "## {}: appears again (first at line {}); keep one",
                            section.heading, first.line
                        ),
                    ));
                }
            }
        }
    }
    if let Err(e) = crate::aws::plan::access(text) {
        problems.push(Problem::general(e));
    }
    problems.sort_by_key(|p| p.line.unwrap_or(0));
    problems
}

/// The frontmatter must parse as TOML and give the plan a `title`; an
/// optional `browser` must be a boolean.
fn frontmatter_problems(frontmatter: Option<&str>) -> Vec<Problem> {
    let Some(source) = frontmatter else {
        return vec![Problem::at(
            1,
            "frontmatter: missing; the plan must start with TOML between `+++` lines holding `title = \"…\"`".to_owned(),
        )];
    };
    let table = match source.parse::<toml::Table>() {
        Ok(table) => table,
        Err(e) => {
            return vec![Problem::at(
                1,
                format!("frontmatter: not valid TOML: {}", e.message()),
            )]
        }
    };
    let mut problems = title_problems(&table);
    match table.get("browser") {
        None | Some(toml::Value::Boolean(_)) => {}
        Some(_) => problems.push(Problem::at(
            1,
            "frontmatter: `browser` must be `true` or `false` (true runs the plan in the browser image)"
                .to_owned(),
        )),
    }
    problems
}

/// The frontmatter's `title`: a string, not empty, no placeholder.
fn title_problems(table: &toml::Table) -> Vec<Problem> {
    match table.get("title") {
        Some(toml::Value::String(title)) if title.trim().is_empty() => {
            vec![Problem::at(1, "frontmatter: `title` is empty".to_owned())]
        }
        Some(toml::Value::String(title)) => placeholders(title)
            .into_iter()
            .map(|p| {
                Problem::at(
                    1,
                    format!("frontmatter: `title` still holds placeholder text {p}"),
                )
            })
            .collect(),
        Some(_) => vec![Problem::at(
            1,
            "frontmatter: `title` must be a string".to_owned(),
        )],
        None => vec![Problem::at(1, "frontmatter: `title` is missing".to_owned())],
    }
}

/// A present section's problems: empty, placeholder text, or a shape its
/// heading requires.
fn body_problems(raw: &RawSection<'_>) -> Vec<Problem> {
    let content = content_lines(raw);
    if content.is_empty() {
        return vec![Problem::at(
            raw.line,
            format!("## {}: empty (write what it asks for)", raw.heading),
        )];
    }
    let found: Vec<Problem> = content
        .iter()
        .filter(|c| !c.in_code)
        .flat_map(|c| {
            placeholders(&c.text).into_iter().map(move |p| {
                Problem::at(
                    c.line,
                    format!(
                        "## {}: still holds placeholder text {p} (replace it with the real thing)",
                        raw.heading
                    ),
                )
            })
        })
        .collect();
    if !found.is_empty() {
        return found;
    }
    shape_problems(raw, &content)
}

/// The body's non-blank lines outside HTML comments, with line numbers.
/// Lines inside fenced code blocks come back as `in_code`: they count as
/// content but are never scanned for placeholders.
fn content_lines(raw: &RawSection<'_>) -> Vec<Content> {
    let mut out = Vec::new();
    let mut in_comment = false;
    let mut fence: Option<&str> = None;
    for (i, line) in raw.body.iter().enumerate() {
        let line_no = raw.line + 1 + i;
        let trimmed = line.trim_start();
        let opens = trimmed.starts_with("```") || trimmed.starts_with("~~~");
        if fence.is_some() || (opens && !in_comment) {
            match fence {
                Some(open) if trimmed.starts_with(open) => fence = None,
                None => fence = Some(&trimmed[..3]),
                Some(_) => {}
            }
            out.push(Content {
                line: line_no,
                text: (*line).to_owned(),
                in_code: true,
            });
            continue;
        }
        let mut kept = String::new();
        let mut rest: &str = line;
        loop {
            if in_comment {
                match rest.find("-->") {
                    Some(end) => {
                        rest = &rest[end + 3..];
                        in_comment = false;
                    }
                    None => break,
                }
            } else if let Some(start) = rest.find("<!--") {
                kept.push_str(&rest[..start]);
                rest = &rest[start + 4..];
                in_comment = true;
            } else {
                kept.push_str(rest);
                break;
            }
        }
        if !kept.trim().is_empty() {
            out.push(Content {
                line: line_no,
                text: kept,
                in_code: false,
            });
        }
    }
    out
}

/// One line of a section's content.
#[derive(Debug)]
struct Content {
    /// 1-based line number.
    line: usize,
    /// The text, HTML comments removed.
    text: String,
    /// Inside a fenced code block.
    in_code: bool,
}

/// Every `<placeholder>` in `line`: a `<` not glued to a word (so
/// `Vec<String>` is fine), starting with a letter, closed on the same line.
/// Inline code (`` `<id>` ``) and autolinks (`<https://…>`) don't count.
pub(super) fn placeholders(line: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut in_code = false;
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '`' {
            in_code = !in_code;
        } else if c == '<'
            && !in_code
            && (i == 0 || !chars[i - 1].is_alphanumeric())
            && chars.get(i + 1).is_some_and(char::is_ascii_alphabetic)
        {
            if let Some(len) = chars[i + 1..].iter().position(|&c| c == '>' || c == '<') {
                let inner: String = chars[i + 1..i + 1 + len].iter().collect();
                let closed = chars[i + 1 + len] == '>';
                let autolink = ["http://", "https://", "mailto:"]
                    .iter()
                    .any(|p| inner.starts_with(p));
                if closed && !autolink {
                    found.push(format!("<{inner}>"));
                    i += len + 2;
                    continue;
                }
            }
        }
        i += 1;
    }
    found
}

/// What some headings require beyond being filled in.
fn shape_problems(raw: &RawSection<'_>, content: &[Content]) -> Vec<Problem> {
    let problem = |msg: &str| vec![Problem::at(raw.line, format!("## {}: {msg}", raw.heading))];
    match raw.heading {
        "Repo" => {
            let text: String = content
                .iter()
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let has_repo = text
                .split(|c: char| c.is_whitespace() || c == ',' || c == '`')
                .any(is_repo);
            let has_base = text
                .split_whitespace()
                .collect::<Vec<_>>()
                .windows(2)
                .any(|w| w[0].trim_end_matches(':').eq_ignore_ascii_case("base"));
            match (has_repo, has_base) {
                (true, true) => Vec::new(),
                (false, _) => problem("name the repo as owner/name"),
                (true, false) => problem("name the base branch (`base main`)"),
            }
        }
        "Done when" => {
            if content.iter().any(|c| checklist_item(&c.text).is_some()) {
                Vec::new()
            } else {
                problem("needs at least one checklist item (`- [ ] cargo test -p foo`)")
            }
        }
        "PRs" => pr_problems(raw, content),
        "Budget" => {
            let text: Vec<&str> = content
                .iter()
                .filter(|c| !c.in_code)
                .map(|c| c.text.as_str())
                .collect();
            match crate::budget::Limits::parse(&text.join("\n")) {
                Ok(_) => Vec::new(),
                Err(e) => problem(&e),
            }
        }
        _ => Vec::new(),
    }
}

/// `owner/name`: two non-empty parts of letters, digits, `-`, `_`, `.`.
fn is_repo(word: &str) -> bool {
    let ok = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    matches!(word.split_once('/'), Some((owner, name)) if ok(owner) && ok(name))
}

/// The text of a `- [ ]` / `- [x]` item.
fn checklist_item(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix("- [")?;
    let rest = rest
        .strip_prefix(" ]")
        .or_else(|| rest.strip_prefix("x]"))
        .or_else(|| rest.strip_prefix("X]"))?;
    let text = rest.trim();
    (!text.is_empty()).then_some(text)
}

/// Every line is `NN-slug: what it holds`, numbered 01, 02, … in order.
fn pr_problems(raw: &RawSection<'_>, content: &[Content]) -> Vec<Problem> {
    let mut problems = Vec::new();
    for (expected, Content { line, text, .. }) in (1..).zip(content) {
        let item = text
            .trim_start()
            .trim_start_matches(['-', '*'])
            .trim_start();
        let parsed = item.split_once(':').and_then(|(id, what)| {
            let (nn, slug) = id.split_once('-')?;
            let slug_ok = !slug.is_empty()
                && slug
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
            (nn.len() == 2 && slug_ok && !what.trim().is_empty())
                .then(|| nn.parse::<u32>().ok())
                .flatten()
        });
        match parsed {
            None => problems.push(Problem::at(
                *line,
                format!(
                    "## {}: `{}` is not `NN-slug: what it holds` (e.g. `01-extract-client: move the client into its own module`)",
                    raw.heading,
                    text.trim()
                ),
            )),
            Some(nn) if nn != expected => problems.push(Problem::at(
                *line,
                format!("## {}: expected PR {expected:02} here, found {nn:02}", raw.heading),
            )),
            Some(_) => {}
        }
    }
    problems
}
