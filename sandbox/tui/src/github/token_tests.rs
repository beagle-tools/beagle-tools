//! Minting, scoping, refreshing and `auth check-github` against a fake
//! GitHub (no network), and parsing the `auth` commands.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::cell::RefCell;
use std::ffi::OsString;
use std::process::ExitCode;

use serde_json::{json, Value};
use time::macros::datetime;
use time::OffsetDateTime;

use super::check::{check_github, CheckGithub};
use super::tests::stored_app;
use super::token::{mint, REFRESH_BEFORE};
use super::{load, Http, Minter, Repo, Secret, SetGithub};
use crate::cli::{parse, Command as Cli};

const NOW: OffsetDateTime = datetime!(2027-01-01 00:00 UTC);

/// One recorded call: method, path, bearer, body.
type Call = (String, String, String, Option<Value>);

/// A fake GitHub: answers by method and path, records every call.
struct FakeGithub {
    calls: RefCell<Vec<Call>>,
    token_reply: Value,
    token_status: u16,
    minted: RefCell<u32>,
}

impl FakeGithub {
    fn new() -> Self {
        Self {
            calls: RefCell::new(Vec::new()),
            token_reply: json!({
                "expires_at": "2027-01-01T01:00:00Z",
                "permissions": {"contents": "write", "pull_requests": "write", "metadata": "read"},
                "repositories": [{"full_name": "acme/widgets"}],
            }),
            token_status: 201,
            minted: RefCell::new(0),
        }
    }

    fn paths(&self) -> Vec<String> {
        self.calls
            .borrow()
            .iter()
            .map(|(m, p, _, _)| format!("{m} {p}"))
            .collect()
    }
}

impl Http for FakeGithub {
    fn send(
        &self,
        method: &str,
        path: &str,
        bearer: &Secret,
        body: Option<&Value>,
    ) -> Result<(u16, Value), String> {
        self.calls
            .borrow_mut()
            .push((method.into(), path.into(), bearer.0.clone(), body.cloned()));
        Ok(match (method, path) {
            ("POST", "/app/installations/2002/access_tokens") => {
                *self.minted.borrow_mut() += 1;
                let mut reply = self.token_reply.clone();
                reply["token"] = json!(format!("ghs_fake{}", self.minted.borrow()));
                (self.token_status, reply)
            }
            ("GET", "/app") => (200, json!({"slug": "beagle-sandbox-test"})),
            ("GET", "/users/beagle-sandbox-test%5Bbot%5D") => (200, json!({"id": 4242})),
            ("DELETE", "/installation/token") => (204, Value::Null),
            _ => (404, json!({"message": "Not Found"})),
        })
    }
}

fn widgets() -> Repo {
    Repo::parse("acme/widgets").unwrap()
}

#[test]
fn mints_for_the_one_repo_with_the_three_permissions() {
    let github = FakeGithub::new();
    let creds = load(&stored_app()).unwrap();
    let token = mint(&github, &creds, &widgets(), NOW).unwrap();
    assert_eq!(token.secret, Secret("ghs_fake1".into()));
    assert_eq!(token.expires_at, datetime!(2027-01-01 01:00 UTC));
    let calls = github.calls.borrow();
    let (method, path, bearer, body) = &calls[0];
    assert_eq!(
        (method.as_str(), path.as_str()),
        ("POST", "/app/installations/2002/access_tokens")
    );
    assert_eq!(bearer.split('.').count(), 3, "a JWT");
    assert_eq!(
        body.as_ref().unwrap(),
        &json!({
            "repositories": ["widgets"],
            "permissions": {"contents": "write", "pull_requests": "write", "metadata": "read"},
        })
    );
    assert!(!format!("{token:?}").contains("ghs_"));
}

#[test]
fn a_wider_token_is_revoked_and_refused() {
    for (field, value, says) in [
        (
            "repositories",
            json!([{"full_name": "acme/widgets"}, {"full_name": "acme/other"}]),
            "repositories",
        ),
        (
            "repositories",
            json!([{"full_name": "evil/widgets"}]),
            "repositories",
        ),
        (
            "permissions",
            json!({"contents": "write", "administration": "write"}),
            "administration",
        ),
        ("permissions", json!({"metadata": "write"}), "metadata"),
    ] {
        let mut github = FakeGithub::new();
        github.token_reply[field] = value;
        let creds = load(&stored_app()).unwrap();
        let e = mint(&github, &creds, &widgets(), NOW).unwrap_err();
        assert!(e.contains("revoked") && e.contains(says), "{e}");
        let calls = github.calls.borrow();
        let last = calls.last().unwrap();
        assert_eq!(
            (last.0.as_str(), last.1.as_str(), last.2.as_str()),
            ("DELETE", "/installation/token", "ghs_fake1")
        );
    }
}

#[test]
fn github_refusals_say_what_to_check() {
    for (status, says) in [
        (401, "App ID and private key"),
        (404, "installation ID"),
        (422, "installed on this repo"),
    ] {
        let mut github = FakeGithub::new();
        github.token_status = status;
        github.token_reply = json!({"message": "nope"});
        let creds = load(&stored_app()).unwrap();
        let e = mint(&github, &creds, &widgets(), NOW).unwrap_err();
        assert!(
            e.contains(&format!("{status} nope")) && e.contains(says),
            "{e}"
        );
    }
}

#[test]
fn the_minter_refreshes_only_when_little_time_is_left() {
    let github = FakeGithub::new();
    let mut minter = Minter::new(&github, load(&stored_app()).unwrap(), widgets());
    let first = minter.current(NOW).unwrap();
    assert_eq!(first.identity.name(), "beagle-sandbox-test[bot]");
    assert_eq!(first.token.secret, Secret("ghs_fake1".into()));

    // 30 minutes in: 30 left, more than REFRESH_BEFORE, so the same token.
    let later = NOW + time::Duration::minutes(30);
    assert_eq!(
        minter.current(later).unwrap().token.secret,
        Secret("ghs_fake1".into())
    );
    // Within REFRESH_BEFORE of expiry: a new one.
    let late = datetime!(2027-01-01 01:00 UTC) - REFRESH_BEFORE + time::Duration::seconds(1);
    assert_eq!(
        minter.current(late).unwrap().token.secret,
        Secret("ghs_fake2".into())
    );
    // The identity was read once.
    assert_eq!(
        github.paths(),
        [
            "POST /app/installations/2002/access_tokens",
            "GET /app",
            "GET /users/beagle-sandbox-test%5Bbot%5D",
            "POST /app/installations/2002/access_tokens",
        ]
    );
}

#[test]
fn repos_must_be_owner_slash_name() {
    assert_eq!(widgets().to_string(), "acme/widgets");
    for bad in [
        "widgets",
        "acme/",
        "/widgets",
        "acme/wid gets",
        "acme/../x",
        "a/b/c",
    ] {
        assert!(Repo::parse(bad).is_err(), "{bad}");
    }
}

fn run_check(
    github: &FakeGithub,
    args: &CheckGithub,
    seen: &mut Vec<(String, Vec<(String, String)>)>,
) -> (ExitCode, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut run = |c: &mut std::process::Command| {
        let envs = c
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.unwrap_or_default().to_string_lossy().into_owned(),
                )
            })
            .collect();
        seen.push((c.get_program().to_string_lossy().into_owned(), envs));
        Ok(Some(1))
    };
    let code = check_github(
        &stored_app(),
        github,
        args,
        NOW,
        &|| Ok("https://github.com/acme/widgets.git".to_owned()),
        &mut run,
        &mut out,
        &mut err,
    );
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn check_github_reports_and_runs_the_command_with_the_token() {
    let github = FakeGithub::new();
    let mut seen = Vec::new();
    let args = CheckGithub {
        repo: "acme/widgets".into(),
        login: None,
        command: vec![OsString::from("git"), OsString::from("push")],
    };
    let (code, out, err) = run_check(&github, &args, &mut seen);
    // The command's exit code is ours: a rejected push is a failure.
    assert_eq!(code, ExitCode::from(1), "{err}");
    assert!(out.contains("token for acme/widgets only"), "{out}");
    assert!(out.contains("expires in 60 min"), "{out}");
    assert!(out.contains("beagle-sandbox-test[bot] <4242+"), "{out}");
    assert!(!out.contains("ghs_") && !err.contains("ghs_"));
    let (program, envs) = &seen[0];
    assert_eq!(program, "git");
    assert!(envs.contains(&("GH_TOKEN".into(), "ghs_fake1".into())));

    // Without a command: report only, success.
    let mut seen = Vec::new();
    let args = CheckGithub {
        repo: "acme/widgets".into(),
        login: None,
        command: Vec::new(),
    };
    assert_eq!(run_check(&github, &args, &mut seen).0, ExitCode::SUCCESS);
    assert_eq!(seen.len(), 0);

    let (code, _, err) = run_check(
        &github,
        &CheckGithub {
            repo: "nope".into(),
            login: None,
            command: Vec::new(),
        },
        &mut Vec::new(),
    );
    assert_eq!(code, ExitCode::FAILURE);
    assert!(err.contains("owner/name"), "{err}");
}

fn p(args: &[&str]) -> Result<Cli, String> {
    parse(args.iter().map(OsString::from).collect())
}

#[test]
fn parses_the_auth_commands() {
    assert_eq!(p(&["auth", "status"]), Ok(Cli::AuthStatus));
    let want = SetGithub {
        app_id: "1".into(),
        installation_id: "2".into(),
        key: "k.pem".into(),
    };
    assert_eq!(
        p(&[
            "auth",
            "set-github",
            "--key",
            "k.pem",
            "--app-id",
            "1",
            "--installation-id",
            "2"
        ]),
        Ok(Cli::AuthSetGithub(want))
    );
    for bad in [
        &["auth", "set-github", "--app-id", "1"][..],
        &[
            "auth",
            "set-github",
            "--app-id",
            "1",
            "--app-id",
            "1",
            "--key",
            "k",
            "--installation-id",
            "2",
        ],
        &["auth", "set-github", "--token", "x"],
        &["auth", "check-github", "acme/widgets", "git"],
        &["auth", "nope"],
    ] {
        assert!(p(bad).is_err(), "{bad:?}");
    }
    let Ok(Cli::AuthCheckGithub(check)) =
        p(&["auth", "check-github", "acme/widgets", "--", "git", "push"])
    else {
        panic!("check-github with a command");
    };
    assert_eq!(check.repo, "acme/widgets");
    assert_eq!(
        check.command,
        [OsString::from("git"), OsString::from("push")]
    );
}
