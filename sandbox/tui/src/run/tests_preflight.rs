//! [`super::needs_github`] and [`super::github`] against a fake store and
//! a fake `gh`: when GitHub is checked, and what each identity mode does.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::process::Command;

use super::{github, needs_github, HINT};
use crate::auth::SecretStore;
use crate::github::logins::USER_LOGINS;
use crate::github::user::{Gh, USER_LOGIN};
use crate::github::{Credentials, Secret};
use crate::run::folder::State;

const PLAN: &str = include_str!("../../../examples/plan.md");
const LOGIN: &str = "octo-user";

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

/// gh holding a token for `login` (or none), and `api user` answering as
/// `api_login`. Records every call.
struct FakeGh {
    login: Option<&'static str>,
    api_login: &'static str,
    calls: RefCell<Vec<String>>,
}

impl FakeGh {
    fn new(login: Option<&'static str>) -> Self {
        Self {
            login,
            api_login: LOGIN,
            calls: RefCell::default(),
        }
    }
}

impl Gh for FakeGh {
    fn run(&self, args: &[&str], _: Option<&Secret>) -> Result<String, String> {
        self.calls.borrow_mut().push(args.join(" "));
        match args {
            ["auth", "token", .., "--user", who] if Some(*who) == self.login => {
                Ok("gho_fake\n".to_owned())
            }
            ["auth", "token", ..] => Err("no oauth token found".to_owned()),
            ["api", "user"] => Ok(format!(
                r#"{{"login":"{}","id":7,"name":"Octo"}}"#,
                self.api_login
            )),
            _ => panic!("unexpected gh call {args:?}"),
        }
    }
}

fn no_mint(_: Credentials) -> Result<(), String> {
    panic!("the App must not be minted")
}

fn stopped(reason: &str, detail: &str) -> State {
    State {
        stop_reason: Some(reason.to_owned()),
        detail: Some(detail.to_owned()),
        ..State::default()
    }
}

fn without_prs(plan: &str) -> String {
    let start = plan.find("## PRs").unwrap();
    let end = start + plan[start..].find("## Network").unwrap();
    format!("{}{}", &plan[..start], &plan[end..])
}

#[test]
fn github_is_needed_for_prs_or_after_a_github_block() {
    let plain = without_prs(PLAN);
    assert!(needs_github(PLAN, None));
    assert!(!needs_github(&plain, None));
    let gh_block = stopped("blocked_auth", "github: gh has no token for octo-user");
    assert!(needs_github(&plain, Some(&gh_block)));
    let claude_block = stopped("blocked_auth", "claude: token rejected");
    assert!(!needs_github(&plain, Some(&claude_block)));
    let other = stopped("budget", "github: not an auth stop");
    assert!(!needs_github(&plain, Some(&other)));
}

#[test]
fn nothing_stored_is_refused_with_the_set_github_user_hint() {
    let gh = FakeGh::new(Some(LOGIN));
    let e = github(&Store::default(), &gh, None, &no_mint).unwrap_err();
    assert!(
        e.starts_with("github: no GitHub login or App stored"),
        "{e}"
    );
    assert!(
        e.contains(HINT) && e.contains("auth set-github-user"),
        "{e}"
    );
    assert!(
        gh.calls.borrow().is_empty(),
        "gh is not asked without a login"
    );
}

#[test]
fn a_stored_login_is_checked_through_gh_and_the_app_is_not_used() {
    let gh = FakeGh::new(Some(LOGIN));
    github(&Store::with(&[(USER_LOGIN, LOGIN)]), &gh, None, &no_mint).unwrap();
    assert_eq!(
        *gh.calls.borrow(),
        [
            format!("auth token --hostname github.com --user {LOGIN}"),
            "api user".to_owned()
        ]
    );
}

#[test]
fn a_stored_login_gh_has_no_token_for_is_refused() {
    let gh = FakeGh::new(None);
    let e = github(&Store::with(&[(USER_LOGIN, LOGIN)]), &gh, None, &no_mint).unwrap_err();
    assert!(
        e.starts_with("github: ") && e.contains("gh auth login"),
        "{e}"
    );
    assert!(e.contains(HINT), "{e}");
}

#[test]
fn a_token_for_another_account_is_refused() {
    let gh = FakeGh {
        api_login: "someone-else",
        ..FakeGh::new(Some(LOGIN))
    };
    let e = github(&Store::with(&[(USER_LOGIN, LOGIN)]), &gh, None, &no_mint).unwrap_err();
    assert!(e.contains("belongs to someone-else"), "{e}");
}

fn app_store() -> Store {
    let out = Command::new("openssl")
        .args(["genrsa", "2048"])
        .output()
        .expect("openssl is needed to make a test key");
    assert!(out.status.success(), "openssl genrsa failed");
    let pem = String::from_utf8(out.stdout).unwrap();
    Store::with(&[
        ("app-id", "12"),
        ("installation-id", "34"),
        ("private-key", &pem),
    ])
}

#[test]
fn without_a_login_the_stored_app_is_minted() {
    let store = app_store();
    let gh = FakeGh::new(None);
    let minted = Cell::new(false);
    let ok = |app: Credentials| {
        assert_eq!((app.app_id, app.installation_id), (12, 34));
        minted.set(true);
        Ok(())
    };
    github(&store, &gh, None, &ok).unwrap();
    assert!(minted.get());
    let refused = |_: Credentials| Err("HTTP 401: the App's installation is gone".to_owned());
    let e = github(&store, &gh, None, &refused).unwrap_err();
    assert!(e.starts_with("github: HTTP 401") && e.contains(HINT), "{e}");
    assert!(gh.calls.borrow().is_empty());
}

/// A made-up second login, never a real account.
const OTHER: &str = "other-user";

/// The list: `octo-user` the default, `other-user` too.
fn two_logins() -> Store {
    Store::with(&[(USER_LOGINS, "* octo-user\nother-user\n")])
}

#[test]
fn the_plans_login_is_used_when_it_is_on_the_list() {
    let gh = FakeGh {
        api_login: OTHER,
        ..FakeGh::new(Some(OTHER))
    };
    github(&two_logins(), &gh, Some(OTHER), &no_mint).unwrap();
    assert_eq!(
        gh.calls.borrow()[0],
        format!("auth token --hostname github.com --user {OTHER}")
    );
    // GitHub logins ignore case.
    github(&two_logins(), &gh, Some("Other-User"), &no_mint).unwrap();
}

#[test]
fn a_plan_naming_no_login_runs_as_the_default() {
    let gh = FakeGh::new(Some(LOGIN));
    github(&two_logins(), &gh, None, &no_mint).unwrap();
    assert!(gh.calls.borrow()[0].ends_with(&format!("--user {LOGIN}")));
}

#[test]
fn a_login_not_on_the_list_is_refused_before_gh_is_asked() {
    let gh = FakeGh::new(Some("stranger"));
    let e = github(&two_logins(), &gh, Some("stranger"), &no_mint).unwrap_err();
    assert_eq!(
        e,
        "github: `stranger` has no stored credentials in the sandbox (octo-user (default), \
         other-user): run `beagle sandbox auth set-github-user stranger`"
    );
    assert!(!e.contains('\n'), "one line");
    assert!(gh.calls.borrow().is_empty());
    let e = github(&Store::default(), &gh, Some("stranger"), &no_mint).unwrap_err();
    assert!(e.contains("(none stored): run `beagle sandbox"), "{e}");
}

#[test]
fn a_named_login_must_be_stored_even_without_prs() {
    use super::stored;
    assert_eq!(stored(&two_logins(), OTHER), Ok(()));
    assert_eq!(stored(&two_logins(), "OTHER-user"), Ok(()));
    let e = stored(&Store::default(), "your-login").unwrap_err();
    assert_eq!(
        e,
        "github: `your-login` has no stored credentials in the sandbox (none stored): run \
         `beagle sandbox auth set-github-user your-login`"
    );
}

#[test]
fn no_default_and_no_named_login_is_refused() {
    let store = Store::with(&[(USER_LOGINS, "octo-user\nother-user\n")]);
    let gh = FakeGh::new(Some(LOGIN));
    let e = github(&store, &gh, None, &no_mint).unwrap_err();
    assert!(e.contains("none is the default"), "{e}");
    assert!(gh.calls.borrow().is_empty());
}

#[test]
fn a_broken_app_is_refused_with_its_reason() {
    let store = Store::with(&[("app-id", "x"), ("installation-id", "34")]);
    let e = github(&store, &FakeGh::new(None), None, &no_mint).unwrap_err();
    assert!(e.contains("app-id is not a number"), "{e}");
}

/// The example plan with an `AWS:` line in `## May`.
fn with_aws(line: &str) -> String {
    PLAN.replacen("## May\n", &format!("## May\n\n{line}\n"), 1)
}

#[test]
fn a_plan_without_aws_never_touches_aws() {
    use crate::aws::sso_tests::FakeExport;
    let exp = FakeExport::new(vec![]);
    assert_eq!(super::aws(PLAN, &Store::default(), &exp, now()), Ok(()));
    assert_eq!(*exp.calls.borrow(), 0);
}

#[test]
fn a_profile_plan_is_refused_with_the_login_hint_until_logged_in() {
    use crate::aws::sso_tests::FakeExport;
    let plan = with_aws("- AWS: s3 in us-east-1 via profile example-readonly");
    let exp = FakeExport::new(vec![Err("Token has expired"), Ok("2099-01-01T00:00:00Z")]);
    let e = super::aws(&plan, &Store::default(), &exp, now()).unwrap_err();
    assert!(e.starts_with("aws: profile example-readonly"), "{e}");
    assert!(
        e.contains("aws sso login --profile example-readonly"),
        "{e}"
    );
    assert_eq!(
        super::aws(&plan, &Store::default(), &exp, now()),
        Ok(()),
        "no assumer key needed in SSO mode"
    );
}

#[test]
fn a_role_plan_needs_the_stored_assumer_key() {
    use crate::aws::sso_tests::FakeExport;
    let plan = with_aws("- AWS: s3 in us-east-1");
    let exp = FakeExport::new(vec![]);
    let e = super::aws(&plan, &Store::default(), &exp, now()).unwrap_err();
    assert!(e.starts_with("aws: ") && e.contains("set-aws"), "{e}");
    assert_eq!(*exp.calls.borrow(), 0, "the role never uses a profile");
}

fn now() -> time::OffsetDateTime {
    time::macros::datetime!(2026-12-11 12:00 UTC)
}
