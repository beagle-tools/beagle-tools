//! The crew TUI against the standard keymap (`beagle_tui::keymap`,
//! `docs/CODING_STANDARDS.md` "Terminal UIs").

use crossterm::event::KeyEvent;

use super::status::fixture;
use super::tui_data::view;
use crate::tui::app::{App, Effect};
use crate::tui::keys::{map_key, Action};
use crate::tui::open::Tab;

fn press(app: &mut App, key: KeyEvent) -> Effect {
    app.apply(map_key(key))
}

/// Walks `beagle_tui::keymap::STANDARD`: a new job fails to compile here
/// until the crew TUI handles it or says why it does not apply.
#[test]
fn crew_tui_follows_the_standard_keymap() {
    use beagle_tui::keymap::{self, Job};
    let h = fixture();
    for row in keymap::STANDARD {
        let mut app = App {
            half_page: 2,
            ..App::default()
        };
        app.update(Ok(view(&h)));
        // 2 waiting, 5 leads, the manager.
        assert_eq!(app.items().len(), 8);
        let keys = keymap::keys(row.job);
        match row.job {
            Job::Move => {
                for (k, want) in keys.iter().zip([1, 0, 0, 7, 2, 0]) {
                    if *k == keys[4] {
                        app.sel = 0;
                    }
                    press(&mut app, *k);
                    assert_eq!(app.sel, want, "{k:?}");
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
            Job::OpenBack => {
                press(&mut app, keys[0]);
                assert!(app.open.is_some(), "Enter opens the lead");
                press(&mut app, keys[1]);
                assert!(app.open.is_none(), "Esc goes back");
                press(&mut app, keys[0]);
                press(&mut app, keys[2]);
                assert!(app.open.is_none(), "b goes back");
            }
            Job::Tabs => {
                press(&mut app, keymap::key("Enter"));
                for (k, want) in keys.iter().zip([Tab::Log, Tab::Session, Tab::Log]) {
                    press(&mut app, *k);
                    assert_eq!(app.open.as_ref().unwrap().tab, want, "{k:?}");
                }
            }
            // Crew's "open" is the project in scout, as in `beagle sandbox`.
            Job::OpenInBrowser => assert_eq!(
                press(&mut app, keys[0]),
                Effect::Pager(vec!["scout".into(), "show".into(), "alpha".into()])
            ),
            Job::Copy => {
                let y = press(&mut app, keys[0]);
                assert_eq!(y, Effect::Copy("alpha 04-pick-runtime".into()), "y");
                // A row has no URL: Y says where one is.
                assert_eq!(press(&mut app, keys[1]), Effect::None, "Y");
                assert!(app.status.is_some(), "Y explains");
                assert_eq!(press(&mut app, keys[2]), Effect::Copy("alpha".into()), "i");
            }
            // `/` filters the Audit tab, from either tab.
            Job::Search => {
                press(&mut app, keys[0]);
                assert!(app.on_audit && app.audit.typing, "/");
            }
            // `E` stays unbound (tasks are edited in scout, not here) and
            // `w` too (no side pane): `crew/docs/tui.md`, "Keys".
            Job::Edit | Job::Resize => {
                for k in &keys {
                    assert_eq!(map_key(*k), Action::None, "{:?}: {k:?}", row.job);
                }
            }
        }
    }
}
