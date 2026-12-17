//! The lead and manager never hand the user a command to run (task 15).

use super::prompts::ctx;
use crate::prompts::{render, Role};

#[test]
fn neither_the_lead_nor_the_manager_hands_the_user_a_command() {
    let c = ctx(false);
    for role in [Role::Lead, Role::Manager] {
        let text = render(role, &c);
        assert!(
            text.contains("**Never hand the user a command to run.**"),
            "{role:?}"
        );
        assert!(
            text.contains("one\n  plain sentence, not a script to paste")
                || text.contains("one plain sentence, not a script to paste"),
            "{role:?}"
        );
    }
    assert!(render(Role::Lead, &c).contains("you run the step yourself"));
}
