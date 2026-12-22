//! A fresh manager handles routine work itself and asks the user once:
//! status lines are its own work list, idle leads get work without the
//! user, blocks go out in one batched message with the codes at the end,
//! and nothing reaches a lead while the user's answer to it is pending.
//! Leads send no progress notes.

use super::prompts::ctx;
use crate::prompts::{render, Role};

fn has(role: Role, phrases: &[&str]) {
    let text = render(role, &ctx(false));
    for p in phrases {
        assert!(text.contains(p), "{role:?}: missing {p:?}");
    }
}

#[test]
fn status_lines_are_the_managers_own_work() {
    has(
        Role::Manager,
        &[
            "## Status lines are your own work",
            "**Never forward routine progress to the user**",
            "**A lead idle with work left**: give it its next task with a `[crew\n    req]`",
            "**Keep the leads busy, on your own.**",
            "every time the user writes, run `beagle crew --json`",
        ],
    );
}

#[test]
fn only_finished_projects_and_blocks_reach_the_user_in_one_message() {
    has(
        Role::Manager,
        &[
            "## Bring the user only what needs them",
            "**a finished project** and **a real\ndecision**",
            "It lists every open\n  block, the new ones marked",
            "**Ask once, in one message**",
            "Answer with: d3v3 yes, v8t7 <host>",
            "Never ask about each block separately",
            "send the whole list\n  again",
            "Never ask the user to confirm a routine merge",
        ],
    );
}

#[test]
fn the_manager_leaves_a_lead_alone_while_an_answer_is_pending() {
    has(
        Role::Manager,
        &[
            "**Never message a lead while the user's answer to it is pending.**",
            "`beagle crew relay check <code>` shows\n  `pending`",
            "**Never put block codes in messages to leads.**",
        ],
    );
}

#[test]
fn leads_send_no_progress_notes() {
    has(
        Role::Lead,
        &[
            "**No progress notes.**",
            "crew reports\n  that itself",
            "only when you\n  block a task on the user",
        ],
    );
    let lead = render(Role::Lead, &ctx(false));
    assert!(
        !lead.contains("<done | waiting on PR #N>"),
        "no task-end notes"
    );
}
