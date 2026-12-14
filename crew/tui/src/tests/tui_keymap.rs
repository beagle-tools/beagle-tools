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

/// Every key that does something is on the `?` sheet, and no key `make
/// standards` reserves for GitHub writes is bound.
#[test]
fn every_bound_key_is_on_the_help_sheet() {
    use crate::tui::keys::HELP;
    use crossterm::event::{KeyCode, KeyModifiers};
    // A row's key cell, split into its keys (`y / Y / i`, `tab ] [ 1-4`).
    let cells: Vec<Vec<&str>> = HELP
        .iter()
        .map(|(keys, _)| {
            keys.split(' ')
                .flat_map(|k| {
                    if k == "/" {
                        vec![k]
                    } else {
                        k.split('/').collect()
                    }
                })
                .filter(|k| !k.is_empty())
                .collect()
        })
        .collect();
    let described = |text: &str| HELP.iter().any(|(_, d)| d.contains(text));
    let on_sheet = |name: &str| cells.iter().any(|c| c.contains(&name));
    let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);
    let mut chars: Vec<char> = (' '..='~').collect();
    chars.retain(|c| map_key(plain(KeyCode::Char(*c))) != Action::None);
    for c in chars {
        let name = c.to_string();
        let ok = match c {
            // Named in the move row's text, and the tab rows' ranges.
            'g' | 'G' => described("g/G"),
            '1' | '2' => on_sheet("1-4") && on_sheet("2"),
            '3' | '4' => on_sheet("1-4"),
            _ => on_sheet(&name),
        };
        assert!(ok, "{name:?} does something but isn't on the help sheet");
    }
    for (code, name) in [
        (KeyCode::Enter, "enter"),
        (KeyCode::Esc, "esc"),
        (KeyCode::Tab, "tab"),
        (KeyCode::Up, "↑"),
        (KeyCode::Down, "↓"),
    ] {
        assert_ne!(map_key(plain(code)), Action::None, "{name}");
        assert!(on_sheet(name), "{name} isn't on the help sheet");
    }
    let ctrl = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
    for (c, text) in [('c', "ctrl-c"), ('d', "ctrl-d"), ('u', "ctrl-u")] {
        assert_ne!(map_key(ctrl(c)), Action::None, "{text}");
        assert!(described(text), "{text} isn't on the help sheet");
    }
    // And the other way: every one-character key on the sheet does
    // something.
    for key in cells.iter().flatten().filter(|k| k.len() == 1) {
        let c = key.chars().next().unwrap_or(' ');
        assert_ne!(
            map_key(plain(KeyCode::Char(c))),
            Action::None,
            "{c:?} is on the sheet but unbound"
        );
    }
    for c in ['A', 'M', 'P', 'D', 'X'] {
        assert_eq!(
            map_key(plain(KeyCode::Char(c))),
            Action::None,
            "{c} is a GitHub write"
        );
    }
}

/// The shell's job ends: a notice, then the result, reach the footer, and
/// the view is asked to refresh once the job ends.
#[test]
fn a_jobs_notices_and_result_reach_the_footer() {
    use beagle_tui::chrome::Tone;
    let jobs = crate::tui::Jobs::new(std::path::PathBuf::new());
    let mut app = App {
        busy: Some("stopping alpha".to_owned()),
        ..App::default()
    };
    assert!(!jobs.poll(&mut app), "nothing yet");
    jobs.notes
        .0
        .send("click Yes in the lead's window".to_owned())
        .unwrap();
    assert!(!jobs.poll(&mut app));
    assert_eq!(
        app.status,
        Some(("click Yes in the lead's window".to_owned(), Tone::Info))
    );
    jobs.done
        .0
        .send(Ok(vec![
            "alpha: handoff written".into(),
            "alpha: stopped".into(),
        ]))
        .unwrap();
    assert!(jobs.poll(&mut app), "ended: refresh now");
    assert_eq!(app.busy, None);
    assert_eq!(
        app.status,
        Some((
            "alpha: handoff written · alpha: stopped".to_owned(),
            Tone::Ok
        ))
    );
    app.busy = Some("starting beta".to_owned());
    jobs.done
        .0
        .send(Err("STOP is set\nrun unstop".into()))
        .unwrap();
    assert!(jobs.poll(&mut app));
    let (text, tone) = app.status.clone().unwrap();
    assert_eq!(
        (text.as_str(), tone),
        ("starting beta: STOP is set run unstop", Tone::Error)
    );
}
