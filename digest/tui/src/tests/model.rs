#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use super::*;

#[test]
fn days_parse_strictly_and_print_back() {
    let d = Day::parse("2026-12-22").unwrap();
    assert_eq!(d.to_string(), "2026-12-22");
    assert_eq!(d.weekday(), "Tuesday");
    assert_eq!(d.short(), "Tue 12-22");
    for bad in ["2026-02-30", "22-12-2026", "today", ""] {
        assert!(Day::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn names_are_filesystem_safe() {
    for ok in ["acme", "01-globex", "initech_2", "a.b"] {
        assert_eq!(Name::collection(ok).unwrap().as_str(), ok);
    }
    for bad in ["", "Acme", ".git", "a/b", "a b", "..", &"x".repeat(65)] {
        assert!(Name::section(bad).is_err(), "{bad}");
    }
}
