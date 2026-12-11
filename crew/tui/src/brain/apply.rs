//! Re-applying a write to a fresh tree: pure text in, text out. Every
//! function is idempotent, so applying a request on top of a tree that
//! already has it changes nothing ("already upstream").

use super::{Change, Kind};

/// What a change found when it met the newest upstream note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied {
    /// The new note text to write.
    Write(String),
    /// Nothing to do: upstream already has it.
    Same,
    /// The lead must re-read the note and send its change again.
    Conflict(String),
}

/// SHA-256 of `text`, hex.
pub fn sha256_hex(text: &str) -> String {
    crate::prompts::sha256_hex(text)
}

/// The note's file name without `.md`: what `[[...]]` links to.
pub fn stem(path: &str) -> &str {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.strip_suffix(".md").unwrap_or(file)
}

/// `(frontmatter, body)` when `text` starts with a `---` block.
pub fn frontmatter(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix("---\n")?;
    if let Some(body) = rest.strip_prefix("---\n") {
        return Some(("", body));
    }
    let end = rest
        .find("\n---\n")
        .map(|i| (i, i + 5))
        .or_else(|| rest.strip_suffix("\n---").map(|fm| (fm.len(), rest.len())))?;
    Some((&rest[..end.0], &rest[end.1..]))
}

/// Lines a merge left behind.
pub fn has_conflict_markers(text: &str) -> bool {
    text.lines().any(|l| {
        l.starts_with("<<<<<<< ") || l.starts_with(">>>>>>> ") || l == "<<<<<<<" || l == ">>>>>>>"
    })
}

/// The `updated:` date in the frontmatter (`YYYY-MM-DD`), when it is one.
pub fn updated(text: &str) -> Option<String> {
    let (fm, _) = frontmatter(text)?;
    fm.lines()
        .find_map(|l| l.strip_prefix("updated:"))
        .map(|v| v.trim().trim_matches(['"', '\'']).to_owned())
        .filter(|v| is_date(v))
}

fn is_date(v: &str) -> bool {
    let b = v.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
}

/// Sets `updated:` to the latest of its own date and `dates` (dates in
/// `YYYY-MM-DD` compare as text). A note without frontmatter or without
/// an `updated:` key is left alone; there is only ever one key.
pub fn bump_updated(text: &str, dates: &[&str]) -> String {
    let Some((fm, body)) = frontmatter(text) else {
        return text.to_owned();
    };
    if !fm.lines().any(|l| l.starts_with("updated:")) {
        return text.to_owned();
    }
    let own = updated(text);
    let latest = dates
        .iter()
        .copied()
        .filter(|d| is_date(d))
        .chain(own.as_deref())
        .max()
        .map(str::to_owned);
    let Some(latest) = latest else {
        return text.to_owned();
    };
    let lines: Vec<String> = fm
        .lines()
        .map(|l| {
            if l.starts_with("updated:") {
                format!("updated: {latest}")
            } else {
                l.to_owned()
            }
        })
        .collect();
    format!("---\n{}\n---\n{body}", lines.join("\n"))
}

/// The text with its `updated:` line taken out, to compare two versions
/// of a note that differ only in when they were touched.
fn without_updated(text: &str) -> String {
    text.lines()
        .filter(|l| !l.starts_with("updated:"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Applies `change` to `upstream` (the note as `origin/main` has it, if
/// it exists) on `today` (`YYYY-MM-DD`).
pub fn apply_change(change: &Change, upstream: Option<&str>, today: &str) -> Applied {
    let up_date = upstream.and_then(updated);
    let dates: Vec<&str> = [Some(today), up_date.as_deref()]
        .into_iter()
        .flatten()
        .collect();
    let path = &change.path;
    match (change.kind, upstream) {
        (Kind::Add, None) => {
            let text = ensure_newline(change.content.as_deref().unwrap_or_default());
            Applied::Write(bump_updated(&text, &dates))
        }
        (Kind::Add, Some(up)) => {
            let text = ensure_newline(change.content.as_deref().unwrap_or_default());
            if without_updated(&text) == without_updated(up) {
                Applied::Same
            } else {
                Applied::Conflict(format!(
                    "{path} already exists with different text; read it and send an `update`"
                ))
            }
        }
        (Kind::Update, None) => {
            Applied::Conflict(format!("{path} does not exist upstream; send it as `add`"))
        }
        (Kind::Update, Some(up)) => update(change, up, &dates),
    }
}

fn update(change: &Change, up: &str, dates: &[&str]) -> Applied {
    let path = &change.path;
    let next = if let Some(content) = &change.content {
        let text = ensure_newline(content);
        if without_updated(&text) == without_updated(up) {
            return Applied::Same;
        }
        if change
            .base_sha256
            .as_deref()
            .is_some_and(|b| b != sha256_hex(up))
        {
            return Applied::Conflict(format!(
                "{path} changed since you read it; read it again and resend your update"
            ));
        }
        text
    } else if let Some(patch) = &change.patch {
        let current = section(up, &patch.heading);
        let wanted = section_text(&patch.text);
        if current.as_deref() == Some(wanted.as_str()) {
            return Applied::Same;
        }
        match (&change.base_sha256, &current) {
            (Some(base), Some(cur)) if *base != sha256_hex(cur) => {
                return Applied::Conflict(format!(
                    "{path}: section `{}` changed since you read it; read it again and resend",
                    patch.heading
                ))
            }
            (Some(_), None) => {
                return Applied::Conflict(format!(
                    "{path}: section `{}` is gone upstream; read the note again",
                    patch.heading
                ))
            }
            _ => {}
        }
        replace_section(up, &patch.heading, &wanted)
    } else {
        return Applied::Same;
    };
    Applied::Write(bump_updated(&next, dates))
}

fn ensure_newline(text: &str) -> String {
    if text.ends_with('\n') {
        text.to_owned()
    } else {
        format!("{text}\n")
    }
}

/// A section's text as stored: no blank lines around it, one newline.
fn section_text(text: &str) -> String {
    let t = text.trim_matches('\n');
    if t.is_empty() {
        String::new()
    } else {
        format!("{t}\n")
    }
}

fn level(line: &str) -> Option<usize> {
    let n = line.chars().take_while(|c| *c == '#').count();
    ((1..=6).contains(&n) && line[n..].starts_with(' ')).then_some(n)
}

/// `(start, end)` line indexes of the section body under `heading`
/// (fenced code is skipped when looking for the next heading).
fn section_span(lines: &[&str], heading: &str) -> Option<(usize, usize)> {
    let want = heading.trim();
    let lvl = level(want)?;
    let mut fence = false;
    let mut start = None;
    for (i, l) in lines.iter().enumerate() {
        if l.trim_start().starts_with("```") {
            fence = !fence;
            continue;
        }
        if fence {
            continue;
        }
        match start {
            None if l.trim_end() == want => start = Some(i + 1),
            Some(s) if level(l).is_some_and(|n| n <= lvl) => return Some((s, i)),
            _ => {}
        }
    }
    start.map(|s| (s, lines.len()))
}

/// The text under `heading` (blank lines around it trimmed), if present.
pub fn section(text: &str, heading: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let (s, e) = section_span(&lines, heading)?;
    Some(section_text(&lines[s..e].join("\n")))
}

/// `text` with the section under `heading` set to `body`, or the section
/// appended when the note has no such heading.
pub fn replace_section(text: &str, heading: &str, body: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let Some((s, e)) = section_span(&lines, heading) else {
        let base = text.trim_end_matches('\n');
        return format!("{base}\n\n{}\n\n{body}", heading.trim());
    };
    let mut out: Vec<String> = lines[..s].iter().map(|l| (*l).to_owned()).collect();
    out.push(String::new());
    out.extend(body.lines().map(str::to_owned));
    if e < lines.len() {
        out.push(String::new());
        out.extend(lines[e..].iter().map(|l| (*l).to_owned()));
    }
    let mut joined = out.join("\n");
    joined.push('\n');
    joined
}

/// Whether `hub` already links `note` (`[[note]]`, `[[note|…]]`,
/// `[[note#…]]`).
pub fn links_to(hub: &str, note: &str) -> bool {
    ["]]", "|", "#"]
        .iter()
        .any(|end| hub.contains(&format!("[[{note}{end}")))
}

/// `hub` with `- [[note]] — summary` appended, unless it links `note`
/// already. `None`: nothing to do.
pub fn add_hub_link(hub: &str, note: &str, summary: &str, today: &str) -> Option<String> {
    if links_to(hub, note) {
        return None;
    }
    let base = hub.trim_end_matches('\n');
    let text = format!("{base}\n- [[{note}]] — {}\n", summary.trim());
    Some(bump_updated(&text, &[today]))
}
