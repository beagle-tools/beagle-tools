//! The login allow-list against an in-memory store: its format, the
//! default, the plan's pick, and the move from the single stored login.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use super::logins::{for_plan, load, save, still_listed, Logins, USER_LOGINS};
use super::tests::Fake;
use super::user::USER_LOGIN;
use super::SecretStore;

/// Made-up logins; never real accounts.
const A: &str = "octo-user";
const B: &str = "other-user";

fn list(items: &[&str], default: Option<&str>) -> Logins {
    Logins {
        list: items.iter().map(|s| (*s).to_owned()).collect(),
        default: default.map(str::to_owned),
    }
}

#[test]
fn the_text_round_trips_with_the_default_marked() {
    let l = list(&[A, B], Some(B));
    assert_eq!(l.to_text(), format!("{A}\n* {B}\n"));
    assert_eq!(Logins::parse(&l.to_text()).unwrap(), l);
    assert_eq!(Logins::parse("").unwrap(), Logins::default());
}

#[test]
fn bad_text_is_refused() {
    for bad in ["a b", "* a\n* b", "a\nA", "-x", "* "] {
        assert!(Logins::parse(bad).is_err(), "{bad:?}");
    }
    let many = (0..33)
        .map(|i| format!("u{i}"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(Logins::parse(&many).is_err());
}

#[test]
fn the_first_login_added_is_the_default_and_default_moves_it() {
    let mut l = Logins::default();
    l.add(A, false).unwrap();
    l.add(B, false).unwrap();
    assert_eq!(l.default.as_deref(), Some(A));
    l.add(B, true).unwrap();
    assert_eq!(l.default.as_deref(), Some(B));
    // Re-adding keeps one entry, in GitHub's spelling, and the default.
    l.add("Other-User", false).unwrap();
    assert_eq!(l.list, [A, "Other-User"]);
    assert_eq!(l.default.as_deref(), Some("Other-User"));
    assert_eq!(l.summary(), format!("{A}, Other-User (default)"));
}

#[test]
fn removing_the_default_leaves_the_one_left_as_default_or_none() {
    let mut l = list(&[A, B], Some(A));
    l.remove(A).unwrap();
    assert_eq!(l, list(&[B], Some(B)));
    let mut l = list(&[A, B, "third"], Some(A));
    l.remove(A).unwrap();
    assert_eq!(l.default, None);
    assert!(l.remove("nobody").is_err());
}

#[test]
fn a_plan_gets_its_named_login_or_the_default() {
    let l = list(&[A, B], Some(A));
    assert_eq!(l.for_plan(Some(B)).unwrap().as_deref(), Some(B));
    assert_eq!(l.for_plan(Some("OCTO-USER")).unwrap().as_deref(), Some(A));
    assert_eq!(l.for_plan(None).unwrap().as_deref(), Some(A));
    let e = l.for_plan(Some("stranger")).unwrap_err();
    assert!(e.contains("set-github-user stranger"), "{e}");
    let e = list(&[A, B], None).for_plan(None).unwrap_err();
    assert!(e.contains("as <login>") && e.contains("--default"), "{e}");
    assert_eq!(Logins::default().for_plan(None).unwrap(), None);
}

#[test]
fn the_single_stored_login_reads_as_the_default_and_moves_on_save() {
    let store = Fake::default();
    store.set(USER_LOGIN, A).unwrap();
    let mut l = load(&store).unwrap();
    assert_eq!(l, list(&[A], Some(A)));
    assert_eq!(for_plan(&store, None).unwrap().as_deref(), Some(A));
    l.add(B, false).unwrap();
    save(&store, &l).unwrap();
    assert_eq!(store.get(USER_LOGIN).unwrap(), None, "the old item is gone");
    assert_eq!(
        store.get(USER_LOGINS).unwrap().as_deref(),
        Some(format!("* {A}\n{B}\n").as_str())
    );
    assert_eq!(load(&store).unwrap(), list(&[A, B], Some(A)));
}

#[test]
fn the_list_wins_over_a_leftover_single_login() {
    let store = Fake::default();
    store.set(USER_LOGIN, "old-login").unwrap();
    store.set(USER_LOGINS, &format!("* {B}\n")).unwrap();
    assert_eq!(load(&store).unwrap(), list(&[B], Some(B)));
}

#[test]
fn saving_an_empty_list_deletes_both_items() {
    let store = Fake::default();
    store.set(USER_LOGIN, A).unwrap();
    store.set(USER_LOGINS, &format!("* {A}\n")).unwrap();
    save(&store, &Logins::default()).unwrap();
    assert_eq!(store.get(USER_LOGIN).unwrap(), None);
    assert_eq!(store.get(USER_LOGINS).unwrap(), None);
    assert_eq!(load(&store).unwrap(), Logins::default());
}

#[test]
fn still_listed_follows_the_store() {
    let store = Fake::default();
    save(&store, &list(&[A], Some(A))).unwrap();
    still_listed(&store, A).unwrap();
    still_listed(&store, "Octo-User").unwrap();
    assert!(still_listed(&store, B).is_err());
}
