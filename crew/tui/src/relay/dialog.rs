//! Claude Code's permission prompt (a tool asking to run something), read
//! from a captured pane. Pure: text in, [`Prompt`] out.
//!
//! ```text
//! ────────────────────────────────────────── top rule (or a ╭─╮ box)
//!  Bash command                              ┐
//!    git push origin main                    │ summary: the non-empty lines
//!    Push the branch to origin               ┘ above the question (≤ 6)
//!  Do you want to proceed?                   ── the question
//!  ❯ 1. Yes                                  ┐ options, numbered from 1;
//!    2. Yes, and don't ask again for …       │ ❯ marks the cursor
//!    3. No, and tell Claude what to do differently (esc)
//!                                            ┘ a blank or rule line ends them
//!  Esc to cancel · Tab to amend
//! ```
//!
//! The prompt replaces Claude's input box, so a `❯` input line below the
//! options means the text is old output, not a prompt on screen. Its
//! fingerprint is the SHA-256 of the summary, question and option texts
//! (never the cursor), so the same prompt keeps one fingerprint while the
//! user moves through it.

/// The question Claude Code asks above a permission prompt's options.
pub const QUESTION: &str = "Do you want to proceed?";

/// The longest summary kept, in characters.
pub const MAX_SUMMARY: usize = 300;

/// How many non-empty lines above the question make the summary, at most.
const SUMMARY_LINES: usize = 6;

/// Lines between the question and its first option that are skipped (a
/// dim note), at most.
const GAP: usize = 3;

/// A permission prompt on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    /// What it asks, one clean line (the tool's title, the command, its
    /// description).
    pub summary: String,
    /// The option texts in order, without number or cursor (`Yes`).
    pub options: Vec<String>,
    /// The option the cursor is on (0 is option 1).
    pub cursor: usize,
    /// Lowercase hex SHA-256 of summary, question and options.
    pub fingerprint: String,
}

impl Prompt {
    /// Whether the cursor is on option 1 and it is plain `Yes` (allow this
    /// once): the only option crew ever accepts.
    pub fn cursor_on_yes(&self) -> bool {
        self.cursor == 0 && self.options.first().is_some_and(|o| o == "Yes")
    }
}

/// The permission prompt at the bottom of `screen`, if one is up.
pub fn find(screen: &str) -> Option<Prompt> {
    let lines: Vec<&str> = screen.lines().map(strip).collect();
    let q = lines.iter().rposition(|l| *l == QUESTION)?;
    let (options, cursor, end) = options(&lines, q + 1)?;
    if lines[end..].iter().any(|l| l.starts_with('❯')) {
        return None;
    }
    let summary = summary(&lines[..q]);
    let mut text = format!("{summary}\n{QUESTION}");
    for o in &options {
        text.push('\n');
        text.push_str(o);
    }
    Some(Prompt {
        fingerprint: crate::prompts::sha256_hex(&text),
        summary,
        options,
        cursor,
    })
}

/// The non-empty lines just above the question, up to a rule line, joined
/// with ` · ` and cleaned.
fn summary(above: &[&str]) -> String {
    let mut picked: Vec<&str> = Vec::new();
    for line in above.iter().rev() {
        if is_rule(line) || picked.len() == SUMMARY_LINES {
            break;
        }
        if !line.is_empty() {
            picked.push(line);
        }
    }
    picked.reverse();
    crate::names::clean(&picked.join(" · "), MAX_SUMMARY)
}

/// The options from line `from` on: their texts, the cursor's index, and
/// the line after the last. `None` unless there are at least two,
/// numbered 1, 2, … with exactly one cursor.
fn options(lines: &[&str], from: usize) -> Option<(Vec<String>, usize, usize)> {
    let mut texts: Vec<String> = Vec::new();
    let mut cursors = Vec::new();
    let mut i = from;
    while let Some(line) = lines.get(i) {
        match option(line) {
            Some((n, marked, text)) if n == texts.len() + 1 => {
                if marked {
                    cursors.push(texts.len());
                }
                texts.push(text.to_owned());
            }
            Some(_) => break,
            None if texts.is_empty() && i - from < GAP => {}
            None if texts.is_empty()
                || line.is_empty()
                || is_rule(line)
                || line.starts_with('❯') =>
            {
                break
            }
            // A long option wraps onto the next line.
            None => {
                let last = texts.last_mut()?;
                last.push(' ');
                last.push_str(line);
            }
        }
        i += 1;
    }
    match cursors.as_slice() {
        [cursor] if texts.len() >= 2 => Some((texts, *cursor, i)),
        _ => None,
    }
}

/// `❯ 1. Yes` → (1, true, "Yes"); `2. No` → (2, false, "No").
fn option(line: &str) -> Option<(usize, bool, &str)> {
    let (marked, rest) = match line.strip_prefix('❯') {
        Some(rest) => (true, rest.trim_start()),
        None => (false, line),
    };
    let dot = rest.find(". ")?;
    let n = rest[..dot].parse().ok()?;
    let text = rest[dot + 2..].trim();
    (!text.is_empty()).then_some((n, marked, text))
}

/// A line less its box sides (`│ … │`) and surrounding blanks.
fn strip(line: &str) -> &str {
    line.trim()
        .trim_start_matches(['│', '┃'])
        .trim_end_matches(['│', '┃'])
        .trim()
}

/// A line drawn of box characters only: the prompt's top or bottom edge.
fn is_rule(line: &str) -> bool {
    !line.is_empty()
        && line.chars().all(|c| {
            matches!(
                c,
                '─' | '━' | '═' | '╭' | '╮' | '╰' | '╯' | '┌' | '┐' | '└' | '┘'
            )
        })
}
