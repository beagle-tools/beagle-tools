//! The sandbox TUI against the standard keymap (`beagle_tui::keymap`,
//! `docs/CODING_STANDARDS.md` "Terminal UIs").

use crossterm::event::KeyEvent;

use super::app::{App, Effect, Tab};
use super::keys::{map_key, Action};
use super::tests::{app, three_runs};

fn press(app: &mut App, key: KeyEvent) -> Effect {
    app.apply(map_key(key))
}

/// Walks `beagle_tui::keymap::STANDARD`: a new job fails to compile here
/// until the sandbox TUI handles it or says why it does not apply.
#[test]
fn sandbox_tui_follows_the_standard_keymap() {
    use beagle_tui::keymap::{self, Job};
    for row in keymap::STANDARD {
        let home = tempfile::tempdir().unwrap();
        three_runs(home.path());
        let mut app = app(home.path());
        app.half_page = 2;
        let keys = keymap::keys(row.job);
        match row.job {
            Job::Move => {
                for (k, want) in keys.iter().zip([1, 0, 0, 3, 2, 0]) {
                    if *k == keys[4] {
                        app.sel = 0;
                    }
                    press(&mut app, *k);
                    assert_eq!(app.sel, want, "{k:?}");
                }
            }
            Job::OpenBack => {
                press(&mut app, keys[0]);
                assert!(app.open.is_some(), "Enter opens the run");
                press(&mut app, keys[1]);
                assert!(app.open.is_none(), "Esc goes back");
                press(&mut app, keys[0]);
                press(&mut app, keys[2]);
                assert!(app.open.is_none(), "b goes back");
            }
            Job::Tabs => {
                press(&mut app, keymap::key("Enter"));
                for (k, want) in keys.iter().zip([Tab::Traffic, Tab::Overview, Tab::Traffic]) {
                    press(&mut app, *k);
                    assert_eq!(app.open.as_ref().unwrap().tab, want, "{k:?}");
                }
            }
            Job::HelpQuit => {
                press(&mut app, keys[0]);
                assert!(app.show_help, "?");
                for k in &keys[1..] {
                    assert_eq!(press(&mut app, *k), Effect::Quit, "{k:?}");
                }
            }
            Job::Reload => assert_eq!(press(&mut app, keys[0]), Effect::Reload),
            // n/a: a handful of runs needs no search, nothing here is a
            // file to edit (a run's plan changes through `resume --plan`),
            // and there is no side pane to resize: `/`, `E`, `w` are unbound.
            Job::Search | Job::Edit | Job::Resize => {
                assert_eq!(map_key(keys[0]), Action::None);
            }
            // The sandbox's "open" is its scout project (`beagle scout show`).
            Job::OpenInBrowser => assert_eq!(
                press(&mut app, keys[0]),
                Effect::Scout("sandbox-fix-retry-3f9a".to_owned(), None)
            ),
            Job::Copy => {
                let copied = |e: Effect| match e {
                    Effect::Copy { text, .. } => text,
                    other => panic!("expected a copy, got {other:?}"),
                };
                assert_eq!(copied(press(&mut app, keys[0])), "fix-retry-3f9a", "y");
                assert_eq!(
                    copied(press(&mut app, keys[1])),
                    "beagle://sandbox/fix-retry-3f9a",
                    "Y"
                );
                assert_eq!(copied(press(&mut app, keys[2])), "fix-retry-3f9a", "i");
            }
        }
    }
}
