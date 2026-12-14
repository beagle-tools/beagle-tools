//! User mode with a fake `gh` and an in-memory store: no real gh, no
//! GitHub, no Keychain.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::process::ExitCode;

use super::check::{check_github_user, CheckGithub};
use super::logins;
use super::tests::Fake;
use super::user::{self, grant, set_user, valid_login, Gh, UserChange, UserMinter, USER_LOGIN};
use super::{env, status, Secret, SecretStore};

/// A made-up login and id; never a real account.
const LOGIN: &str = "octo-user";
const ID: u64 = 9_001;

/// A fake gh: `auth token --user <login>` answers from `tokens`, and
/// `api user` answers from `users` by token. Records every call.
#[derive(Default)]
struct FakeGh {
    tokens: RefCell<BTreeMap<String, String>>,
    users: BTreeMap<String, String>,
    calls: RefCell<Vec<String>>,
}

impl FakeGh {
    fn with(login: &str, token: &str, api_login: &str) -> Self {
        let gh = FakeGh::default();
        gh.tokens
            .borrow_mut()
            .insert(login.to_owned(), token.to_owned());
        let mut users = BTreeMap::new();
        users.insert(
            token.to_owned(),
            format!(r#"{{"login":"{api_login}","id":{ID},"name":"Octo User"}}"#),
        );
        FakeGh { users, ..gh }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }
}

impl Gh for FakeGh {
    fn run(&self, args: &[&str], token: Option<&Secret>) -> Result<String, String> {
        let with = token.map_or("", |_| "GH_TOKEN ");
        self.calls
            .borrow_mut()
            .push(format!("{with}gh {}", args.join(" ")));
        match args {
            ["auth", "token", "--hostname", "github.com", "--user", login] => {
                assert!(token.is_none(), "auth token must not get a token");
                self.tokens
                    .borrow()
                    .get(*login)
                    .map(|t| format!("{t}\n"))
                    .ok_or_else(|| format!("no oauth token found for {login}"))
            }
            ["api", "user"] => {
                let t = token.expect("api user needs the token");
                self.users
                    .get(&t.0)
                    .cloned()
                    .ok_or_else(|| "HTTP 401: Bad credentials".to_owned())
            }
            _ => panic!("unexpected gh call {args:?}"),
        }
    }
}

#[test]
fn logins_are_checked() {
    for ok in ["octo-user", "a", "A1-b2", &"x".repeat(39)] {
        assert!(valid_login(ok), "{ok}");
    }
    for bad in ["", "-a", "a-", "a--b", "a b", "a/b", "a_b", &"x".repeat(40)] {
        assert!(!valid_login(bad), "{bad}");
    }
}

#[test]
fn grant_takes_the_named_logins_token_and_checks_it() {
    let gh = FakeGh::with(LOGIN, "gho_fake1", LOGIN);
    let g = grant(&gh, LOGIN).unwrap();
    assert_eq!(g.login, LOGIN);
    assert_eq!(g.name, "Octo User");
    assert_eq!(g.email(), format!("{ID}+{LOGIN}@users.noreply.github.com"));
    assert_eq!(
        gh.calls(),
        [
            format!("gh auth token --hostname github.com --user {LOGIN}"),
            "GH_TOKEN gh api user".to_owned(),
        ]
    );
}

#[test]
fn a_token_for_another_account_is_refused() {
    let gh = FakeGh::with(LOGIN, "gho_fake1", "someone-else");
    let e = grant(&gh, LOGIN).unwrap_err();
    assert!(
        e.contains("belongs to someone-else") && e.contains("refusing"),
        "{e}"
    );
}

#[test]
fn no_token_for_the_login_says_how_to_add_it() {
    let gh = FakeGh::with("other", "gho_fake1", "other");
    let e = grant(&gh, LOGIN).unwrap_err();
    assert!(e.contains("gh auth login"), "{e}");
    assert!(!e.contains("gho_"), "{e}");
}

#[test]
fn an_invalid_login_never_reaches_gh() {
    let gh = FakeGh::default();
    assert!(grant(&gh, "--user").is_err());
    assert_eq!(gh.calls(), Vec::<String>::new());
}

#[test]
fn the_minter_rechecks_only_when_the_token_changes() {
    let mut gh = FakeGh::with(LOGIN, "gho_fake1", LOGIN);
    gh.users.insert(
        "gho_fake2".to_owned(),
        format!(r#"{{"login":"{LOGIN}","id":{ID},"name":null}}"#),
    );
    let mut m = UserMinter::new(&gh, LOGIN);
    m.current().unwrap();
    m.current().unwrap();
    let api = |gh: &FakeGh| gh.calls().iter().filter(|c| c.contains("api")).count();
    assert_eq!(api(&gh), 1);
    gh.tokens
        .borrow_mut()
        .insert(LOGIN.to_owned(), "gho_fake2".to_owned());
    let g = m.current().unwrap();
    // No profile name: the login is the commit name.
    assert_eq!(g.name, LOGIN);
    assert_eq!(api(&gh), 2);
}

/// The stored default login.
fn stored_login(store: &dyn SecretStore) -> Result<Option<String>, String> {
    logins::load(store).map(|l| l.default)
}

fn add(login: &str) -> UserChange {
    UserChange::Add {
        login: login.to_owned(),
        default: false,
    }
}

#[test]
fn set_user_stores_only_a_checked_login_and_clear_removes_it() {
    let store = Fake::default();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let bad = FakeGh::with(LOGIN, "gho_fake1", "someone-else");
    let code = set_user(&store, &bad, &add(LOGIN), &mut out, &mut err);
    assert_eq!(code, ExitCode::FAILURE);
    assert_eq!(stored_login(&store).unwrap(), None);

    let gh = FakeGh::with(LOGIN, "gho_fake1", LOGIN);
    let code = set_user(&store, &gh, &add(LOGIN), &mut out, &mut err);
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(stored_login(&store).unwrap().as_deref(), Some(LOGIN));
    let text = String::from_utf8(out.clone()).unwrap();
    assert!(
        text.contains(&format!("{ID}+{LOGIN}@users.noreply")),
        "{text}"
    );
    assert!(!text.contains("gho_"));

    let mut status_out = Vec::new();
    assert_eq!(status(&store, &mut status_out), ExitCode::SUCCESS);
    let s = String::from_utf8(status_out).unwrap();
    assert!(s.contains(&format!("as user {LOGIN}")), "{s}");

    let code = set_user(&store, &gh, &UserChange::Clear, &mut out, &mut err);
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(stored_login(&store).unwrap(), None);
}

#[test]
fn a_broken_stored_login_is_an_error() {
    let store = Fake::default();
    store.set(USER_LOGIN, "a b").unwrap();
    assert!(stored_login(&store).is_err());
    let store = Fake::default();
    store.set(logins::USER_LOGINS, "* a\n* b\n").unwrap();
    assert!(stored_login(&store).is_err());
    // --clear still works on a broken list.
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = set_user(
        &store,
        &FakeGh::default(),
        &UserChange::Clear,
        &mut out,
        &mut err,
    );
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(stored_login(&store).unwrap(), None);
}

/// A store whose every read wants Keychain approval.
struct WantsApproval;

impl SecretStore for WantsApproval {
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

#[test]
fn a_login_the_keychain_wants_approved_names_set_github_user() {
    let e = stored_login(&WantsApproval).unwrap_err();
    assert_eq!(e, user::NEEDS_APPROVAL);
    assert!(e.contains("auth set-github-user <login>"), "{e}");
    let mut out = Vec::new();
    assert_eq!(status(&WantsApproval, &mut out), ExitCode::FAILURE);
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("set-github-user"), "{out}");
    assert!(!out.contains("set-claude"), "{out}");
}

#[test]
fn user_vars_carry_the_token_and_the_noreply_identity() {
    let gh = FakeGh::with(LOGIN, "gho_fake1", LOGIN);
    let g = grant(&gh, LOGIN).unwrap();
    let vars: BTreeMap<_, _> = env::user_vars(&g).into_iter().collect();
    assert_eq!(vars["GH_TOKEN"], "gho_fake1");
    assert_eq!(vars["GIT_AUTHOR_NAME"], "Octo User");
    let email = format!("{ID}+{LOGIN}@users.noreply.github.com");
    assert_eq!(vars["GIT_AUTHOR_EMAIL"], email);
    assert_eq!(vars["GIT_COMMITTER_EMAIL"], email);
    assert_eq!(vars["GIT_CONFIG_VALUE_1"], env::CREDENTIAL_HELPER);
}

#[test]
fn the_real_gh_command_drops_every_other_token() {
    let token = Secret("gho_fake1".to_owned());
    let envs = |cmd: &std::process::Command| -> BTreeMap<String, Option<String>> {
        cmd.get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect()
    };
    let plain = envs(&user::command(&["auth", "token"], None));
    for var in ["GH_TOKEN", "GITHUB_TOKEN", "GH_ENTERPRISE_TOKEN", "GH_HOST"] {
        assert_eq!(plain.get(var), Some(&None), "{var} must be removed");
    }
    let with = envs(&user::command(&["api", "user"], Some(&token)));
    assert_eq!(with.get("GH_TOKEN"), Some(&Some("gho_fake1".to_owned())));
    assert_eq!(with.get("GITHUB_TOKEN"), Some(&None));
}

#[test]
fn check_github_user_runs_the_command_as_the_user() {
    let gh = FakeGh::with(LOGIN, "gho_fake1", LOGIN);
    let args = CheckGithub {
        repo: "acme/widgets".into(),
        login: None,
        command: vec![OsString::from("git"), OsString::from("push")],
    };
    let mut seen = Vec::new();
    let mut run = |c: &mut std::process::Command| {
        let token = c
            .get_envs()
            .find(|(k, _)| *k == "GH_TOKEN")
            .and_then(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()));
        seen.push(token);
        Ok(Some(1))
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = check_github_user(
        &gh,
        LOGIN,
        &args,
        &|| Ok("https://github.com/acme/widgets".to_owned()),
        &mut run,
        &mut out,
        &mut err,
    );
    assert_eq!(code, ExitCode::from(1));
    assert_eq!(seen, [Some("gho_fake1".to_owned())]);
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains(&format!("as user {LOGIN}")), "{out}");
    assert!(!out.contains("gho_"));
}

#[test]
fn the_cli_parses_set_github_user() {
    use crate::cli::{parse, Command};
    let p = |a: &[&str]| parse(a.iter().map(OsString::from).collect::<Vec<_>>());
    let cmd = |c: UserChange| Command::AuthSetGithubUser(c);
    assert_eq!(
        p(&["auth", "set-github-user", LOGIN]).unwrap(),
        cmd(add(LOGIN))
    );
    assert_eq!(
        p(&["auth", "set-github-user", LOGIN, "--default"]).unwrap(),
        cmd(UserChange::Add {
            login: LOGIN.to_owned(),
            default: true
        })
    );
    assert_eq!(
        p(&["auth", "set-github-user", "--remove", LOGIN]).unwrap(),
        cmd(UserChange::Remove(LOGIN.to_owned()))
    );
    assert_eq!(
        p(&["auth", "set-github-user", "--clear"]).unwrap(),
        cmd(UserChange::Clear)
    );
    assert!(p(&["auth", "set-github-user", LOGIN, "--nope"]).is_err());
    assert!(p(&["auth", "set-github-user", "--remove"]).is_err());
    assert!(p(&["auth", "set-github-user", "a b"]).is_err());
    let check = |a: &[&str]| match p(a) {
        Ok(Command::AuthCheckGithub(c)) => (c.login, c.command.len()),
        other => panic!("{other:?}"),
    };
    assert_eq!(check(&["auth", "check-github", "acme/widgets"]), (None, 0));
    assert_eq!(
        check(&[
            "auth",
            "check-github",
            "acme/widgets",
            "--as",
            LOGIN,
            "--",
            "git",
            "push"
        ]),
        (Some(LOGIN.to_owned()), 2)
    );
    assert_eq!(
        check(&["auth", "check-github", "acme/widgets", "--", "git"]),
        (None, 1)
    );
    assert!(p(&["auth", "check-github", "acme/widgets", "--as"]).is_err());
    assert!(p(&["auth", "set-github-user"]).is_err());
    assert!(p(&["auth", "set-github-user", "--nope"]).is_err());
}

#[test]
fn the_run_provider_hands_over_the_users_env_and_fails_closed() {
    use crate::run::creds::Credential;
    use crate::run::providers::GithubUser;
    let now = time::OffsetDateTime::UNIX_EPOCH;
    let left = std::time::Duration::from_secs(3600);
    let gh = FakeGh::with(LOGIN, "gho_fake1", LOGIN);
    let mut p = GithubUser::new(&gh, LOGIN, &|_| Ok(()), None);
    assert!(p.refresh(now, left).unwrap());
    assert!(!p.refresh(now, left).unwrap());
    let env: BTreeMap<_, _> = p.env().into_iter().collect();
    assert_eq!(env["GH_TOKEN"], "gho_fake1");
    let wrong = FakeGh::with(LOGIN, "gho_fake1", "someone-else");
    let mut p = GithubUser::new(&wrong, LOGIN, &|_| Ok(()), None);
    assert!(p.refresh(now, left).is_err());
    assert_eq!(p.env(), Vec::<(String, String)>::new());
}

#[test]
fn the_run_provider_stops_once_the_login_is_off_the_list() {
    use crate::run::creds::Credential;
    use crate::run::providers::GithubUser;
    let now = time::OffsetDateTime::UNIX_EPOCH;
    let left = std::time::Duration::from_secs(3600);
    let gh = FakeGh::with(LOGIN, "gho_fake1", LOGIN);
    let store = Fake::default();
    logins::save(
        &store,
        &logins::Logins {
            list: vec![LOGIN.to_owned()],
            default: Some(LOGIN.to_owned()),
        },
    )
    .unwrap();
    let listed = |l: &str| logins::still_listed(&store, l);
    let mut p = GithubUser::new(&gh, LOGIN, &listed, None);
    assert!(p.refresh(now, left).unwrap());
    logins::save(&store, &logins::Logins::default()).unwrap();
    let e = p.refresh(now, left).unwrap_err();
    assert!(e.contains("no longer a stored login"), "{e}");
}
