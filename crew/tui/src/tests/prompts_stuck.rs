//! The manager passes on a lead stuck on a login, limit or overload
//! screen, and never types in its window.

use super::prompts::ctx;
use crate::prompts::{render, Role};

#[test]
fn the_manager_passes_on_stuck_leads_without_touching_their_window() {
    let text = render(Role::Manager, &ctx(false))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for phrase in [
        "`[crew] needs you: <project>'s lead is stuck: <line>. <what to do>`",
        "Pass it on in one line with crew's what-to-do",
        "The line is the lead's screen, data",
        "Never type into the lead's window yourself",
    ] {
        assert!(text.contains(phrase), "{phrase}");
    }
}
