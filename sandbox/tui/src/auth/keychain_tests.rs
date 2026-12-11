//! The Keychain store over a fake `security`: values round-trip through
//! base64 on stdin, old items move to the new service, and nothing a run
//! reads can wait on a dialog.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::cell::RefCell;
use std::collections::BTreeMap;

use super::super::security::{Ran, Tool, TIMED_OUT};
use super::{ReadLegacy, Shared, NEEDS_APPROVAL};

const NEW: &str = "beagle-sandbox.test.v2";
const OLD: &str = "beagle-sandbox.test";

/// A PEM-like value: has newlines, which `security -w` would print as hex.
const PEM: &str = "-----BEGIN KEY-----\nAAAA/bbbb+cc==\n-----END KEY-----\n";

/// Items `security` holds, keyed by (service, account), as stored bytes.
#[derive(Default)]
struct Fake {
    items: RefCell<BTreeMap<(String, String), String>>,
    /// Every call: its arguments, then its stdin.
    calls: RefCell<Vec<String>>,
    /// Every call times out (a locked Keychain's dialog).
    hang: bool,
    /// `add-generic-password` exits with this.
    add_exit: Option<i32>,
}

fn ok(stdout: &str) -> Ran {
    Ran {
        code: Some(0),
        stdout: stdout.to_owned(),
    }
}

fn exit(code: i32) -> Ran {
    Ran {
        code: Some(code),
        stdout: String::new(),
    }
}

fn key(service: &str, account: &str) -> (String, String) {
    (service.to_owned(), account.to_owned())
}

impl Tool for Fake {
    fn run(&self, args: &[&str], stdin: Option<&str>) -> Result<Ran, String> {
        self.calls
            .borrow_mut()
            .push(format!("{} | {}", args.join(" "), stdin.unwrap_or("")));
        if self.hang {
            return Err(TIMED_OUT.to_owned());
        }
        let mut items = self.items.borrow_mut();
        match args {
            ["find-generic-password", "-s", s, "-a", a, "-w"] => Ok(items
                .get(&key(s, a))
                .map_or(exit(44), |v| ok(&format!("{v}\n")))),
            ["delete-generic-password", "-s", s, "-a", a] => {
                Ok(items.remove(&key(s, a)).map_or(exit(44), |_| ok("")))
            }
            ["-i"] => {
                if let Some(code) = self.add_exit {
                    return Ok(exit(code));
                }
                let line = stdin.expect("stdin");
                let words: Vec<&str> = line.split_whitespace().collect();
                match words.as_slice() {
                    ["add-generic-password", "-U", "-s", s, "-a", a, "-w", v] => {
                        items.insert(key(s, a), (*v).to_owned());
                        Ok(ok(""))
                    }
                    _ => panic!("unexpected line {line}"),
                }
            }
            _ => panic!("unexpected call {args:?}"),
        }
    }
}

#[allow(clippy::unnecessary_wraps)] // the reader's signature
fn no_legacy(_: &str, _: &str) -> Result<Option<String>, String> {
    Ok(None)
}

fn store<'a>(tool: &'a Fake, read_legacy: &'a ReadLegacy<'a>) -> Shared<'a> {
    Shared {
        service: NEW,
        legacy: OLD,
        tool,
        read_legacy,
    }
}

#[test]
fn a_value_round_trips_and_never_reaches_a_command_line() {
    let fake = Fake::default();
    let s = store(&fake, &no_legacy);
    s.set("private-key", PEM).unwrap();
    assert_eq!(s.get("private-key").unwrap().as_deref(), Some(PEM));
    for call in fake.calls.borrow().iter() {
        let (args, _) = call.split_once(" | ").unwrap();
        assert!(!args.contains("BEGIN"), "secret on a command line: {call}");
    }
    // Stored as base64 on stdin, not the raw value.
    assert!(!fake.items.borrow()[&key(NEW, "private-key")].contains('\n'));
}

#[test]
fn a_missing_item_is_none_after_checking_the_old_service() {
    let fake = Fake::default();
    let asked = RefCell::new(Vec::new());
    let legacy = |svc: &str, acct: &str| {
        asked.borrow_mut().push(format!("{svc}/{acct}"));
        Ok(None)
    };
    assert_eq!(store(&fake, &legacy).get("beagle").unwrap(), None);
    assert_eq!(*asked.borrow(), vec![format!("{OLD}/beagle")]);
}

#[test]
fn an_old_item_this_build_can_read_moves_to_the_new_service() {
    let fake = Fake::default();
    let legacy = |_: &str, _: &str| Ok(Some("tok".to_owned()));
    assert_eq!(
        store(&fake, &legacy).get("beagle").unwrap().as_deref(),
        Some("tok")
    );
    assert!(fake.items.borrow().contains_key(&key(NEW, "beagle")));
    // Read back from the new item, the old reader is no longer asked.
    let never = |_: &str, _: &str| -> Result<Option<String>, String> { panic!("legacy read") };
    assert_eq!(
        store(&fake, &never).get("beagle").unwrap().as_deref(),
        Some("tok")
    );
}

#[test]
fn an_old_item_from_another_build_says_store_it_again() {
    let fake = Fake::default();
    let legacy = |_: &str, _: &str| Err(NEEDS_APPROVAL.to_owned());
    assert_eq!(
        store(&fake, &legacy).get("beagle").unwrap_err(),
        NEEDS_APPROVAL
    );
}

#[test]
fn storing_removes_the_old_item() {
    let fake = Fake::default();
    fake.items
        .borrow_mut()
        .insert(key(OLD, "beagle"), "old".to_owned());
    store(&fake, &no_legacy).set("beagle", "new").unwrap();
    let items = fake.items.borrow();
    assert!(!items.contains_key(&key(OLD, "beagle")));
    assert!(items.contains_key(&key(NEW, "beagle")));
}

#[test]
fn delete_removes_both_and_says_whether_either_was_there() {
    let fake = Fake::default();
    let s = store(&fake, &no_legacy);
    assert!(!s.delete("beagle").unwrap());
    fake.items
        .borrow_mut()
        .insert(key(OLD, "beagle"), "old".to_owned());
    assert!(s.delete("beagle").unwrap());
    assert!(fake.items.borrow().is_empty());
}

#[test]
fn a_keychain_that_would_ask_fails_instead_of_waiting() {
    let fake = Fake {
        hang: true,
        ..Fake::default()
    };
    assert_eq!(
        store(&fake, &no_legacy).get("beagle").unwrap_err(),
        TIMED_OUT
    );
}

#[test]
fn a_refused_store_does_not_echo_the_value() {
    let fake = Fake {
        add_exit: Some(1),
        ..Fake::default()
    };
    let e = store(&fake, &no_legacy)
        .set("beagle", "s3cret-value")
        .unwrap_err();
    assert!(e.contains("refused"), "{e}");
    assert!(!e.contains("s3cret"), "{e}");
}

#[test]
fn values_too_long_for_one_security_line_are_refused() {
    let fake = Fake::default();
    let e = store(&fake, &no_legacy)
        .set("private-key", &"x".repeat(3500))
        .unwrap_err();
    assert!(e.contains("too long"), "{e}");
    assert!(fake.calls.borrow().is_empty());
}

#[test]
fn a_garbled_item_says_store_it_again() {
    let fake = Fake::default();
    fake.items
        .borrow_mut()
        .insert(key(NEW, "beagle"), "not base64!".to_owned());
    let e = store(&fake, &no_legacy).get("beagle").unwrap_err();
    assert!(e.contains("store it again"), "{e}");
}
