//! The assumer key's path from stdin to the store, with an in-memory store.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::process::ExitCode;

use super::store::{load, set_aws, status, UserKey, ACCOUNT};
use crate::auth::SecretStore;

/// Made-up values in the shape of real ones (AWS's documented examples).
pub(super) const KEY_ID: &str = "AKIAIOSFODNN7EXAMPLE";
pub(super) const SECRET: &str = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";

#[derive(Default)]
pub(super) struct Fake {
    items: RefCell<BTreeMap<String, String>>,
    calls: RefCell<Vec<String>>,
}

impl SecretStore for Fake {
    fn get(&self, account: &str) -> Result<Option<String>, String> {
        Ok(self.items.borrow().get(account).cloned())
    }

    fn set(&self, account: &str, value: &str) -> Result<(), String> {
        self.calls.borrow_mut().push(format!("set {account}"));
        self.items
            .borrow_mut()
            .insert(account.to_owned(), value.to_owned());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<bool, String> {
        self.calls.borrow_mut().push(format!("delete {account}"));
        Ok(self.items.borrow_mut().remove(account).is_some())
    }
}

fn run_set(store: &Fake, input: &str) -> (ExitCode, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = set_aws(store, input, &mut out, &mut err);
    let all = String::from_utf8(out).unwrap() + &String::from_utf8(err).unwrap();
    (code, all)
}

fn create_access_key_json(user: &str) -> String {
    format!(
        r#"{{"AccessKey": {{"UserName": "{user}", "AccessKeyId": "{KEY_ID}", "Status": "Active", "SecretAccessKey": "{SECRET}", "CreateDate": "2026-12-10T12:00:00+00:00"}}}}"#
    )
}

#[test]
fn stores_create_access_key_output_and_never_prints_it() {
    let store = Fake::default();
    let (code, printed) = run_set(&store, &create_access_key_json("beagle-sandbox-assumer"));
    assert_eq!(code, ExitCode::SUCCESS, "{printed}");
    assert!(!printed.contains(SECRET) && !printed.contains(KEY_ID));
    assert_eq!(
        *store.calls.borrow(),
        [format!("delete {ACCOUNT}"), format!("set {ACCOUNT}")]
    );
    let key = load(&store).unwrap();
    assert_eq!(key, UserKey::parse(&format!("{KEY_ID} {SECRET}")).unwrap());
    assert!(!format!("{key:?}").contains(SECRET));
    let (ok, line) = status_of(&store);
    assert!(ok && line.contains("stored") && !line.contains(KEY_ID));
}

#[test]
fn accepts_the_two_word_form() {
    let store = Fake::default();
    let (code, printed) = run_set(&store, &format!("{KEY_ID}\n{SECRET}\n"));
    assert_eq!(code, ExitCode::SUCCESS, "{printed}");
}

#[test]
fn refuses_bad_input_without_quoting_it() {
    for (input, says) in [
        (String::new(), "no key"),
        (
            create_access_key_json("someone-else"),
            "only `beagle-sandbox-assumer`",
        ),
        (format!("ASIA{} {SECRET}", &KEY_ID[4..]), "temporary"),
        (format!("{KEY_ID} short"), "40 characters"),
        (format!("AKIAx {SECRET}"), "access key id"),
        ("one-word".to_owned(), "expected"),
        ("{not json".to_owned(), "not valid JSON"),
    ] {
        let store = Fake::default();
        let (code, printed) = run_set(&store, &input);
        assert_eq!(code, ExitCode::FAILURE, "{input}");
        assert!(printed.contains(says), "{input}: {printed}");
        assert!(!printed.contains(SECRET), "{printed}");
        assert!(store.items.borrow().is_empty());
    }
}

#[test]
fn status_says_what_to_do_when_missing() {
    let (ok, line) = status_of(&Fake::default());
    assert!(!ok);
    assert!(line.contains("aws-setup.md"), "{line}");
}

fn status_of(store: &Fake) -> (bool, String) {
    let mut out = Vec::new();
    let code = status(store, &mut out);
    (code == ExitCode::SUCCESS, String::from_utf8(out).unwrap())
}

#[test]
fn a_keychain_approval_error_names_set_aws() {
    struct Locked;
    impl SecretStore for Locked {
        fn get(&self, _: &str) -> Result<Option<String>, String> {
            Err(crate::auth::NEEDS_APPROVAL.to_owned())
        }
        fn set(&self, _: &str, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn delete(&self, _: &str) -> Result<bool, String> {
            Ok(false)
        }
    }
    let e = load(&Locked).unwrap_err();
    assert!(e.contains("auth set-aws"), "{e}");
}
