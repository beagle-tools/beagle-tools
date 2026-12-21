//! What the manager is told about a prompt the hook noted (Claude Code
//! adds it to the prompt as hook context): what crew relays where, and
//! why anything was not relayed. The manager never relays anything
//! itself; it tells the user.

use super::hook::Noted;
use super::ledger::{Outcome, MAX_ANSWER};

/// The context for `noted`, if anything is worth saying (`None` for
/// chat). `watching`: whether crew's watcher, which does the relaying, is
/// running.
pub fn context(noted: &Noted, watching: bool) -> Option<String> {
    let mut relays = Vec::new();
    let mut not = Vec::new();
    for e in &noted.entries {
        let code = e.code.as_deref().unwrap_or_default();
        let project = e.project.as_deref().unwrap_or_default();
        let task = e.task.as_deref().unwrap_or_default();
        let answer = e.answer.as_deref().unwrap_or_default();
        match (e.outcome, e.dialog) {
            (Outcome::Pending, false) => {
                relays.push(format!(
                    "crew relays \"{answer}\" to {project} {task} ({code})"
                ));
            }
            (Outcome::Pending, true) => relays.push(format!(
                "crew answers \"{answer}\" on {project}'s lead's permission prompt ({code}), \
                 only on that same prompt while it is still on screen (yes allows that one \
                 request once)"
            )),
            (Outcome::UnknownCode, _) => not.push(format!(
                "{code} is not the code of any open block or permission prompt (it ended, or a \
                 typo), so nothing was relayed with it"
            )),
            (Outcome::Ambiguous, _) => not.push(format!(
                "two open blocks share code {code}, so nothing was relayed with it: the user \
                 answers in the lead's window this time"
            )),
            (Outcome::TooLong, _) => not.push(format!(
                "the answer for {code} is longer than {MAX_ANSWER} characters, so nothing was \
                 relayed with it: ask the user for a shorter answer"
            )),
            (Outcome::Refused, true) => not.push(format!(
                "{code} is the permission prompt in {project}'s lead, which takes only yes or \
                 no, so nothing was pressed: ask the user to answer \"{code} yes\" or \"{code} no\""
            )),
            _ => {}
        }
    }
    if let Some(p) = &noted.problem {
        not.push(format!("crew can't tell where this answer goes: {p}"));
    }
    if relays.is_empty() && not.is_empty() {
        return None;
    }
    let mut text = String::from("crew: ");
    if !relays.is_empty() {
        text.push_str(&relays.join("; "));
        text.push_str(if watching {
            ". Crew does this itself within seconds, once it has checked the user typed this \
             here and each block is still open, and tells you when it has. Don't pass them on \
             yourself; tell the user in one line what crew is relaying where (`beagle crew \
             relay check <code>` shows where each stands)."
        } else {
            ", but crew's watcher (which relays it) is not running, so nothing will be \
             relayed. Tell the user; `beagle crew watch install` starts it."
        });
    }
    if !not.is_empty() {
        if !relays.is_empty() {
            text.push(' ');
        }
        text.push_str(&not.join(". "));
        text.push_str(
            ". Tell the user in one line (the open codes are in `beagle crew --json`); never pass \
             their words on yourself.",
        );
    }
    Some(text)
}
