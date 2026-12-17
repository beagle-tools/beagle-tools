//! The manager passes on a lead's permission prompt with its code.

use super::prompts::ctx;
use crate::prompts::{render, Role};

#[test]
fn the_manager_passes_on_permission_prompts_with_their_code() {
    let text = render(Role::Manager, &ctx(false))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for phrase in [
        "`[crew] needs you [<code>]: <project>'s lead asks permission: …`",
        "\"<code> yes\" or \"<code> no\"",
        "only on that same prompt",
        "never answer it yourself",
    ] {
        assert!(text.contains(phrase), "{phrase}");
    }
}
