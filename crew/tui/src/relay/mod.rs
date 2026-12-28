//! Answering leads from the manager chat (`crew/docs/design.md`, "Relay"):
//! every open block has a short code, and a prompt the user types in the
//! manager chat that answers one is noted by crew's own prompt hook before
//! the manager's model sees it.
//!
//! ```text
//! scout list: (project, task, block time) ──▶ code  k3f7
//! the user types "k3f7 yes" (or "yes to 17") in the manager chat
//!   ──▶ Claude Code runs `beagle crew hook prompt` (UserPromptSubmit)
//!       ──▶ hook::note: the manager's session? a [crew] line? route: which blocks?
//!           ──▶ <state>/relay/ledger.jsonl
//! ```
//!
//! The code may stand anywhere in the message, and an answer in plain
//! words ("yes", "yes to 17", "no to the merge") needs none: `route`
//! decides which blocks a prompt answers, by rules, never a model.
//!
//! A code is a hash of its block, so it needs no storage, dies when the
//! block ends, and a new block on the same task gets a new one. A lead's
//! permission prompt gets a code too (`dialogs`), answered `<code> yes|no`
//! and pressed only on that same prompt (`press`). A lead stuck on a
//! login, limit or overload screen is told, never pressed (`stuck`).

pub mod cli;
pub mod context;
pub mod dialog;
pub mod dialogs;
pub mod hook;
pub mod ledger;
pub mod press;
pub mod route;
pub mod send;
pub mod stuck;
pub mod stuck_watch;
pub mod transcript;
pub mod typed;

use sha2::{Digest, Sha256};

use crate::ports::ScoutRow;

/// The letters a code uses (no `i`, `l`, `o`: they read as digits).
const LETTERS: &[u8] = b"abcdefghjkmnpqrstuvwxyz";

/// The digits a code uses (no `0`, `1`: they read as letters).
const DIGITS: &[u8] = b"23456789";

/// One task blocked on the user, with its code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenBlock {
    /// `k3f7`.
    pub code: String,
    /// The scout project.
    pub project: String,
    /// The task id.
    pub task: String,
    /// When it was blocked (RFC 3339, scout's `changed`).
    pub at: String,
}

/// The code of the block on `task` of `project` made at `at`: letter,
/// digit, letter, digit, from its SHA-256. Words people type never look
/// like one, so a prompt that starts with a word is never a code.
pub fn code_for(project: &str, task: &str, at: &str) -> String {
    let hash = Sha256::digest(format!("{project}\0{task}\0{at}").as_bytes());
    hash.iter()
        .take(4)
        .enumerate()
        .map(|(i, b)| {
            let set = if i % 2 == 0 { LETTERS } else { DIGITS };
            char::from(set[usize::from(*b) % set.len()])
        })
        .collect()
}

/// Every open block in `rows`, with its code. A blocked task scout gives
/// no time for has no code.
pub fn open_blocks(rows: &[ScoutRow]) -> Vec<OpenBlock> {
    rows.iter()
        .filter(|r| !r.is_closed())
        .flat_map(|r| {
            r.blocked.iter().filter_map(|task| {
                let at = r.changed.get(task)?;
                Some(OpenBlock {
                    code: code_for(&r.id, task, at),
                    project: r.id.clone(),
                    task: task.clone(),
                    at: at.clone(),
                })
            })
        })
        .collect()
}

/// The code `prompt` starts with, lowercased: its first word, less a
/// trailing `:` or `,`, when it has a code's shape.
pub fn leading_code(prompt: &str) -> Option<String> {
    let word = prompt.split_whitespace().next()?;
    let word = word.trim_end_matches([':', ',']).to_ascii_lowercase();
    code_shaped(&word).then_some(word)
}

/// Whether lowercase `word` has a code's shape: letter, digit, letter,
/// digit, from the code alphabets.
pub fn code_shaped(word: &str) -> bool {
    word.len() == 4
        && word.bytes().enumerate().all(|(i, b)| {
            if i % 2 == 0 {
                LETTERS.contains(&b)
            } else {
                DIGITS.contains(&b)
            }
        })
}

/// The words after the code in `prompt` (the answer itself), trimmed.
pub fn answer(prompt: &str) -> &str {
    let text = prompt.trim_start();
    text.find(char::is_whitespace)
        .map_or("", |i| text[i..].trim())
}

/// Whether `text` is crew's own `[crew …]` line, as the manager's pane
/// receives it. Claude Code wraps a long line typed while the manager is
/// busy in `<pasted_content id="…">` tags (one per chunk), so leading
/// opening tags are looked through: the line is still crew's, never the
/// user's answer.
pub fn crews_own(text: &str) -> bool {
    let mut rest = text.trim_start();
    while let Some(tag) = rest.strip_prefix("<pasted_content") {
        let Some(end) = tag.find('>') else {
            return false;
        };
        rest = tag[end + 1..].trim_start();
    }
    rest.starts_with("[crew")
}
