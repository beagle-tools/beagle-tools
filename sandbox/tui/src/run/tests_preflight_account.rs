#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

//! [`super::account`]: `as`, the first attempt's login, the
//! mapping, the default.

use std::path::Path;

use beagle_utils::gh::mapping::Mapping;

use crate::auth::SecretStore;
use crate::github::logins::{Pick, Why, USER_LOGINS};
use crate::run::plan_info::Repo;
use crate::run::preflight::account;
use std::cell::RefCell;
use std::collections::BTreeMap;

/// An in-memory store.
#[derive(Default)]
struct Store(RefCell<BTreeMap<String, String>>);

impl Store {
    fn with(items: &[(&str, &str)]) -> Self {
        let s = Store::default();
        for (k, v) in items {
            s.0.borrow_mut().insert((*k).to_owned(), (*v).to_owned());
        }
        s
    }
}

impl SecretStore for Store {
    fn get(&self, account: &str) -> Result<Option<String>, String> {
        Ok(self.0.borrow().get(account).cloned())
    }
    fn set(&self, account: &str, value: &str) -> Result<(), String> {
        self.0
            .borrow_mut()
            .insert(account.to_owned(), value.to_owned());
        Ok(())
    }
    fn delete(&self, account: &str) -> Result<bool, String> {
        Ok(self.0.borrow_mut().remove(account).is_some())
    }
}

fn repo(full: &str, login: Option<&str>) -> Repo {
    let (owner, name) = full.split_once('/').unwrap();
    Repo {
        owner: owner.into(),
        name: name.into(),
        base: "main".into(),
        login: login.map(str::to_owned),
    }
}

fn mapping() -> Mapping {
    Mapping::parse(
        "[orgs]\nacme = \"acme-bot\"\n[repos]\n\"acme/widgets\" = \"octocat\"\n",
        Path::new("github.toml"),
    )
    .unwrap()
}

fn picked(login: &str, why: Why) -> Pick {
    Pick {
        login: login.into(),
        why,
    }
}

#[test]
fn a_plan_without_as_runs_as_its_repos_account() {
    let store = Store::with(&[(USER_LOGINS, "* octocat\nacme-bot\n")]);
    let m = mapping();
    let got = |r: &Repo| account(&store, r, None, Some(&m)).unwrap();
    assert_eq!(
        got(&repo("acme/gadgets", None)),
        Some(picked("acme-bot", Why::Org))
    );
    assert_eq!(
        got(&repo("acme/widgets", None)),
        Some(picked("octocat", Why::Repo))
    );
    assert_eq!(
        got(&repo("acme/widgets", Some("acme-bot"))),
        Some(picked("acme-bot", Why::As))
    );
    assert_eq!(
        got(&repo("octocat/hello", None)),
        Some(picked("octocat", Why::None))
    );
}

#[test]
fn a_mapped_login_that_is_not_stored_blocks() {
    let store = Store::with(&[(USER_LOGINS, "* octocat\n")]);
    let e = account(&store, &repo("acme/gadgets", None), None, Some(&mapping())).unwrap_err();
    assert!(
        e.starts_with("github: `acme-bot` (github.toml [orgs] entry)"),
        "{e}"
    );
    assert!(
        e.ends_with("`beagle sandbox auth set-github-user acme-bot`"),
        "{e}"
    );
}

#[test]
fn a_resume_keeps_the_first_attempts_login_unless_the_plan_names_one() {
    let store = Store::with(&[(USER_LOGINS, "* octocat\nacme-bot\n")]);
    let first = picked("acme-bot", Why::Org);
    // The mapping has since moved acme/widgets to octocat.
    let r = repo("acme/widgets", None);
    assert_eq!(
        account(&store, &r, Some(&first), Some(&mapping())).unwrap(),
        Some(picked("acme-bot", Why::Org))
    );
    let named = repo("acme/widgets", Some("octocat"));
    assert_eq!(
        account(&store, &named, Some(&first), None).unwrap(),
        Some(picked("octocat", Why::As))
    );
    let gone = Store::with(&[(USER_LOGINS, "* octocat\n")]);
    assert!(account(&gone, &r, Some(&first), None).is_err());
}
