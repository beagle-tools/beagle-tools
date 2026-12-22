//! The manager offers plain answers and shows every block's code; a lead
//! reads only its own part of a message that answered several blocks.

use super::prompts::ctx;
use crate::prompts::{render, Role};

/// `role`'s prompt with every run of whitespace one space.
fn flat(role: Role) -> String {
    render(role, &ctx(false))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn the_manager_shows_codes_and_offers_plain_answers() {
    let text = flat(Role::Manager);
    for phrase in [
        "**Ask once, in one message**: one plain line per block",
        "then the codes at the end",
        "\"yes\", \"yes to all of it\", \"yes to 17\", \"no to the merge\"",
        "or with the code anywhere in the message",
        "Tell them so when you show blocks.",
        "a plain answer reaches only the blocks your last reply showed",
        "`crew relays \"<answer>\" to <project> <task> (<code>)`",
        "report exactly that in one line",
        "when crew says it relayed nothing",
    ] {
        assert!(text.contains(phrase), "{phrase}");
    }
}

#[test]
fn a_lead_acts_on_its_own_words_and_reads_the_whole_message_as_context() {
    let text = flat(Role::Lead);
    for phrase in [
        "(their whole message: \"<message>\")",
        "**`<words>` is the answer to your block.**",
        "The whole message is context only",
        "never yours",
    ] {
        assert!(text.contains(phrase), "{phrase}");
    }
}
