//! What `brain ls` and `brain show` print from a [`Snapshot`]: relative
//! paths, titles, hub marks and short excerpts, or one note's text, with
//! control and bidi characters stripped and every list capped.

use super::apply::{frontmatter, sha256_hex, stem};
use super::read::{Note, Role, Snapshot, EXCERPT, MAX_LISTED, MAX_MATCHES, MAX_NOTE, MAX_SHOW};
use crate::names::clean;

pub(super) fn order(role: Role) -> u8 {
    match role {
        Role::Home => 0,
        Role::Hub => 1,
        Role::Note => 2,
    }
}

/// `brain show`'s and `ls`'s first line.
fn header(snap: &Snapshot) -> String {
    let hubs = snap.notes.iter().filter(|n| n.role == Role::Hub).count();
    let mut line = format!(
        "brain {}: {} note{}, {hubs} hub{} (crew's copy at {}",
        snap.brain,
        snap.notes.len(),
        if snap.notes.len() == 1 { "" } else { "s" },
        if hubs == 1 { "" } else { "s" },
        if snap.commit.is_empty() {
            "?"
        } else {
            &snap.commit
        },
    );
    line.push_str(if snap.fresh {
        ", just fetched)"
    } else {
        "; the fetch failed, so it may be behind)"
    });
    line
}

fn mark(role: Role) -> &'static str {
    match role {
        Role::Home => " [home]",
        Role::Hub => " [hub]",
        Role::Note => "",
    }
}

/// One listing line: `- <path> [hub] · <title> — <excerpt>`.
fn line(note: &Note, excerpt: &str) -> String {
    let path = clean(&note.path, 240);
    let title = if note.title == stem(&note.path) {
        String::new()
    } else {
        format!(" · {}", note.title)
    };
    let excerpt = if excerpt.is_empty() {
        String::new()
    } else {
        format!(" — {excerpt}")
    };
    format!("- {path}{}{title}{excerpt}", mark(note.role))
}

/// The note's body (after its frontmatter).
fn body(text: &str) -> &str {
    frontmatter(text).map_or(text, |(_, b)| b)
}

/// Its first line of prose: not a heading, a rule or a list of links.
fn summary(text: &str) -> String {
    body(text)
        .lines()
        .map(str::trim)
        .find(|l| {
            !l.is_empty() && !l.starts_with('#') && !l.starts_with("---") && !l.starts_with("```")
        })
        .map(|l| clean(l, EXCERPT))
        .unwrap_or_default()
}

/// The first body line holding a term, cut around it.
fn matching_line(text: &str, terms: &[String]) -> String {
    for l in body(text).lines() {
        let lower = l.to_lowercase();
        let Some(at) = terms.iter().filter_map(|t| lower.find(t.as_str())).min() else {
            continue;
        };
        let l = clean(l, 4000);
        let chars: Vec<char> = l.chars().collect();
        // `at` is a byte offset in the lowercase line; count characters.
        let at_char = lower[..at].chars().count().min(chars.len());
        let start = at_char.saturating_sub(40);
        let cut: String = chars[start..].iter().collect();
        let mut out = clean(&cut, EXCERPT);
        if start > 0 {
            out.insert(0, '…');
        }
        return out;
    }
    String::new()
}

/// The query's words, lowercased (at most 8, each at most 60 characters).
fn terms(query: &str) -> Vec<String> {
    clean(query, 400)
        .split_whitespace()
        .take(8)
        .map(|t| t.chars().take(60).collect::<String>().to_lowercase())
        .collect()
}

/// `brain ls`: every note (Home and hubs first), or with `query` only the
/// notes holding every word of it, titles and paths matched first.
pub fn list(snap: &Snapshot, query: Option<&str>) -> Vec<String> {
    let mut out = vec![header(snap)];
    let terms = query.map(terms).filter(|t| !t.is_empty());
    let Some(terms) = terms else {
        for n in snap.notes.iter().take(MAX_LISTED) {
            out.push(line(n, &n.text.as_deref().map(summary).unwrap_or_default()));
        }
        more(
            &mut out,
            snap.notes.len().saturating_sub(MAX_LISTED) + snap.skipped,
            "narrow it with --query",
        );
        return out;
    };
    let mut hits: Vec<(bool, &Note)> = snap
        .notes
        .iter()
        .filter_map(|n| {
            let head = format!("{}\n{}", n.path, n.title).to_lowercase();
            let all = format!("{head}\n{}", n.text.as_deref().unwrap_or("")).to_lowercase();
            terms
                .iter()
                .all(|t| all.contains(t.as_str()))
                .then(|| (terms.iter().all(|t| head.contains(t.as_str())), n))
        })
        .collect();
    hits.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| order(a.1.role).cmp(&order(b.1.role)))
            .then_with(|| a.1.path.cmp(&b.1.path))
    });
    if hits.is_empty() {
        out.push(format!(
            "no note holds every word of \"{}\"; try fewer or other words",
            terms.join(" ")
        ));
        return out;
    }
    out.push(format!(
        "{} match{}:",
        hits.len(),
        if hits.len() == 1 { "" } else { "es" }
    ));
    for (_, n) in hits.iter().take(MAX_MATCHES) {
        let text = n.text.as_deref().unwrap_or("");
        let mut excerpt = matching_line(text, &terms);
        if excerpt.is_empty() {
            excerpt = summary(text);
        }
        out.push(line(n, &excerpt));
    }
    more(
        &mut out,
        hits.len().saturating_sub(MAX_MATCHES),
        "add words to --query",
    );
    out
}

fn more(out: &mut Vec<String>, left: usize, hint: &str) {
    if left > 0 {
        out.push(format!("… and {left} more; {hint}"));
    }
}

/// The note `want` names: its path (with or without `.md`, any case), or
/// its title or file name. Several: an error listing them.
pub fn find<'a>(notes: &'a [Note], want: &str) -> Result<&'a Note, String> {
    let want = want.trim();
    if want.is_empty() || want.chars().count() > 240 || want.chars().any(char::is_control) {
        return Err("give one note: its path in the brain (`Topic.md`) or its title".to_owned());
    }
    let bare = want.trim_end_matches(".md").to_lowercase();
    if let Some(n) = notes.iter().find(|n| n.path == want) {
        return Ok(n);
    }
    let by_path: Vec<&Note> = notes
        .iter()
        .filter(|n| n.path.trim_end_matches(".md").to_lowercase() == bare)
        .collect();
    let candidates = if by_path.is_empty() {
        notes
            .iter()
            .filter(|n| n.title.to_lowercase() == bare || stem(&n.path).to_lowercase() == bare)
            .collect()
    } else {
        by_path
    };
    match candidates.as_slice() {
        [one] => Ok(one),
        [] => Err(format!(
            "no note `{}`; `brain ls --query <words>` searches the brain",
            clean(want, 120)
        )),
        many => Err(format!(
            "`{}` names {} notes: {}; give the path",
            clean(want, 120),
            many.len(),
            many.iter()
                .take(10)
                .map(|n| clean(&n.path, 120))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// `brain show <note>`: the header, the note's path, role and sha256, then
/// its text (control and bidi characters stripped, at most [`MAX_SHOW`]).
pub fn show(snap: &Snapshot, want: &str) -> Result<Vec<String>, String> {
    let note = find(&snap.notes, want)?;
    let Some(text) = note.text.as_deref() else {
        return Err(format!(
            "{} is larger than crew shows ({} KiB)",
            clean(&note.path, 240),
            MAX_NOTE / 1024
        ));
    };
    let mut out = vec![
        header(snap),
        format!(
            "note: {}{} · sha256 {}",
            clean(&note.path, 240),
            mark(note.role),
            sha256_hex(text)
        ),
        String::new(),
    ];
    let shown = sanitize(text);
    if shown.len() > MAX_SHOW {
        let mut cut = MAX_SHOW;
        while !shown.is_char_boundary(cut) {
            cut -= 1;
        }
        out.push(shown[..cut].trim_end().to_owned());
        out.push(format!(
            "… (cut at {} KiB of {} KiB)",
            MAX_SHOW / 1024,
            shown.len() / 1024
        ));
    } else {
        out.push(shown.trim_end().to_owned());
    }
    Ok(out)
}

/// Note text for a terminal: escape sequences, control characters (but
/// newlines) and bidi overrides removed.
pub fn sanitize(text: &str) -> String {
    beagle_utils::events::strip_terminal(text)
        .chars()
        .filter(|c| !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .collect()
}
