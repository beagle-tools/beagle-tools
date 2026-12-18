//! The watcher after an upgrade (task 21): it notes a new crew version
//! once, and the manager hears once that crew refreshes every session.

use super::lead::H;
use crate::lead::Actor;
use crate::watch::run::{tell_if_upgraded, tell_upgrade};

#[test]
fn a_new_version_is_noted_once_and_the_manager_told_once() {
    let h = H::new("");
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    let state = h.state();
    let mut logged = Vec::new();
    // First run ever: remembered, nothing to tell.
    tell_if_upgraded(&state, &mut |l| logged.push(l.to_owned()));
    assert_eq!(logged, Vec::<String>::new());
    assert!(!state.root().join("upgraded-from").exists());
    assert_eq!(h.run(Actor::Watcher, tell_upgrade), Vec::<String>::new());
    // An older version ran before.
    std::fs::write(state.root().join("watch-version"), "0.0.1-old").unwrap();
    tell_if_upgraded(&state, &mut |l| logged.push(l.to_owned()));
    assert_eq!(
        logged,
        [format!(
            "crew upgraded: 0.0.1-old -> {}",
            env!("CARGO_PKG_VERSION")
        )]
    );
    let told = h.run(Actor::Watcher, tell_upgrade);
    assert!(
        told.contains(&"upgrade: told the manager".to_owned()),
        "{told:?}"
    );
    let typed = h.typed();
    let line = typed
        .iter()
        .find(|t| t.contains("crew was upgraded"))
        .unwrap();
    assert!(line.contains("from 0.0.1-old to"), "{line}");
    assert!(line.contains("Crew is moving every lead"), "{line}");
    assert!(!line.contains("--fresh"), "no steps for the user: {line}");
    // Told once.
    assert_eq!(h.run(Actor::Watcher, tell_upgrade), Vec::<String>::new());
    assert_eq!(
        h.typed()
            .iter()
            .filter(|t| t.contains("crew was upgraded"))
            .count(),
        1
    );
}

#[test]
fn a_busy_manager_keeps_the_note_for_later() {
    let h = H::new("");
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    std::fs::write(h.state().root().join("upgraded-from"), "0.0.1-old").unwrap();
    h.world.borrow_mut().input = Some("typing".to_owned());
    let held = h.run(Actor::Watcher, tell_upgrade);
    assert!(!held.iter().any(|l| l.contains("told")), "{held:?}");
    assert!(h.state().root().join("upgraded-from").exists());
    h.world.borrow_mut().input = None;
    let told = h.run(Actor::Watcher, tell_upgrade);
    assert!(
        told.iter().any(|l| l == "upgrade: told the manager"),
        "{told:?}"
    );
    assert!(!h.state().root().join("upgraded-from").exists());
}
