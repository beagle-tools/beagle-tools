//! Reading Claude Code's permission prompt from a pane (`relay/dialog.rs`).

use crate::relay::dialog::{find, MAX_SUMMARY};

/// A lead's pane with a permission prompt up (Claude Code 2.1: a top
/// rule, no side borders).
pub(super) const PROMPT: &str = "\
⏺ I'll push the branch now.

⏺ Bash(git push origin main)
  ⎿  Running…

────────────────────────────────────────────────────────────────────────────────
 Bash command

   git push origin main
   Push the branch to origin

 Do you want to proceed?
 ❯ 1. Yes
   2. Yes, and don't ask again for git push commands in /work/widgets
   3. No, and tell Claude what to do differently (esc)

 Esc to cancel · Tab to amend
";

/// [`PROMPT`] with the cursor moved to option 2.
pub(super) fn on_option_two() -> String {
    PROMPT
        .replace(" ❯ 1. Yes\n", "   1. Yes\n")
        .replace("   2. Yes, and", " ❯ 2. Yes, and")
}

/// [`PROMPT`] for another command.
pub(super) fn other_command() -> String {
    PROMPT.replace(
        "git push origin main\n   Push",
        "git push --force origin main\n   Push",
    )
}

/// Claude Code's folder-trust dialog.
pub(super) const TRUST: &str = "\
────────────────────────────────────────────────────────────────────────────────
 Do you trust the files in this folder?

 /work/widgets

 Claude Code may read, write, or execute files contained in this directory.

 ❯ 1. Yes, proceed
   2. No, exit

 Enter to confirm · Esc to exit
";

/// A lead at rest: its last answer and an empty input box.
pub(super) const IDLE: &str = "\
⏺ Pushed. The PR is open.

────────────────────────────────────────────────────────────────────────────────
❯
────────────────────────────────────────────────────────────────────────────────
  ⏵⏵ accept edits on (shift+tab to cycle)
";

#[test]
fn a_permission_prompt_is_read_with_its_summary_options_and_cursor() {
    let p = find(PROMPT).expect("a prompt");
    assert_eq!(
        p.summary,
        "Bash command · git push origin main · Push the branch to origin"
    );
    assert_eq!(
        p.options,
        [
            "Yes",
            "Yes, and don't ask again for git push commands in /work/widgets",
            "No, and tell Claude what to do differently (esc)",
        ]
    );
    assert_eq!(p.cursor, 0);
    assert!(p.cursor_on_yes());
    assert_eq!(p.fingerprint.len(), 64);
}

#[test]
fn the_fingerprint_ignores_the_cursor_but_not_the_command() {
    let one = find(PROMPT).unwrap();
    let two = find(&on_option_two()).unwrap();
    assert_eq!(two.cursor, 1);
    assert!(!two.cursor_on_yes());
    assert_eq!(one.fingerprint, two.fingerprint);
    let other = find(&other_command()).unwrap();
    assert_ne!(one.fingerprint, other.fingerprint);
    assert!(other.summary.contains("--force"));
}

#[test]
fn a_boxed_prompt_and_a_wrapped_option_are_read_too() {
    let screen = "\
╭──────────────────────────────────────────────╮
│ Bash command                                 │
│                                              │
│   rm -rf build                               │
│   Remove the build folder                    │
│                                              │
│ Do you want to proceed?                      │
│ ❯ 1. Yes                                     │
│   2. Yes, and don't ask again for rm         │
│   commands in /work/widgets                  │
│   3. No, and tell Claude what to do          │
│   differently (esc)                          │
╰──────────────────────────────────────────────╯
";
    let p = find(screen).expect("a prompt");
    assert_eq!(
        p.summary,
        "Bash command · rm -rf build · Remove the build folder"
    );
    assert_eq!(
        p.options[1],
        "Yes, and don't ask again for rm commands in /work/widgets"
    );
    assert_eq!(
        p.options[2],
        "No, and tell Claude what to do differently (esc)"
    );
    assert!(p.cursor_on_yes());
}

#[test]
fn no_prompt_the_trust_dialog_and_an_empty_input_box_are_not_prompts() {
    assert_eq!(find(""), None);
    assert_eq!(find("❯ "), None);
    assert_eq!(find(IDLE), None);
    assert_eq!(find(TRUST), None);
    // The question in old output, with the input box below it.
    let old = format!("{PROMPT}\n⏺ Done.\n\n❯ \n");
    assert_eq!(find(&old), None);
    // The question with no options, or options with no cursor.
    assert_eq!(find(" Do you want to proceed?\n\n❯ \n"), None);
    let no_cursor = PROMPT.replace(" ❯ 1. Yes", "   1. Yes");
    assert_eq!(find(&no_cursor), None);
}

#[test]
fn option_one_must_be_plain_yes_for_crew_to_accept_it() {
    let screen = PROMPT.replace(
        "❯ 1. Yes\n",
        "❯ 1. Yes, allow all edits during this session\n",
    );
    assert!(!find(&screen).unwrap().cursor_on_yes());
}

#[test]
fn the_summary_is_one_clean_line_of_at_most_300_characters() {
    let long = "x".repeat(500);
    let screen = PROMPT.replace("git push origin main\n", &format!("{long}\n"));
    let p = find(&screen).unwrap();
    assert!(p.summary.chars().count() <= MAX_SUMMARY, "{}", p.summary);
    let escaped = PROMPT.replace("Push the branch", "Push \u{1b}[31mthe\u{1b}[0m branch");
    assert_eq!(
        find(&escaped).unwrap().summary,
        find(PROMPT).unwrap().summary
    );
}
