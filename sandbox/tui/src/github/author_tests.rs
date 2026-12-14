//! Who sandbox commits are by: the login's public email when its profile
//! shows one, else its noreply address; a plan's `author` replaces both.
//! A fake `gh`; no GitHub.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::collections::BTreeMap;

use super::user::{grant, Gh};
use super::{env, Secret};
use crate::run::creds::Credential;
use crate::run::providers::GithubUser;

/// A made-up login; never a real account.
const LOGIN: &str = "octo-user";

/// A gh that holds one token and answers `api user` with `user`.
struct OneUser {
    user: String,
}

impl OneUser {
    fn new(email: Option<&str>) -> Self {
        let email = email.map_or("null".to_owned(), |e| format!("\"{e}\""));
        OneUser {
            user: format!(r#"{{"login":"{LOGIN}","id":9001,"name":"Octo User","email":{email}}}"#),
        }
    }
}

impl Gh for OneUser {
    fn run(&self, args: &[&str], _: Option<&Secret>) -> Result<String, String> {
        match args {
            ["auth", "token", ..] => Ok("gho_fake\n".to_owned()),
            ["api", "user"] => Ok(self.user.clone()),
            other => Err(format!("unexpected gh {other:?}")),
        }
    }
}

#[test]
fn the_public_email_wins_over_noreply() {
    let g = grant(&OneUser::new(Some("octo@example.com")), LOGIN).unwrap();
    assert_eq!(g.email(), "octo@example.com");
    let vars: BTreeMap<_, _> = env::user_vars(&g).into_iter().collect();
    assert_eq!(vars["GIT_AUTHOR_EMAIL"], "octo@example.com");
    assert_eq!(vars["GIT_COMMITTER_NAME"], "Octo User");
}

#[test]
fn no_or_odd_public_email_falls_back_to_noreply() {
    for email in [
        None,
        Some(""),
        Some("not an email"),
        Some("a@b@c"),
        Some("x <y@z>"),
    ] {
        let g = grant(&OneUser::new(email), LOGIN).unwrap();
        assert_eq!(
            g.email(),
            "9001+octo-user@users.noreply.github.com",
            "{email:?}"
        );
    }
}

#[test]
fn with_author_replaces_author_and_committer_only() {
    let g = grant(&OneUser::new(None), LOGIN).unwrap();
    let vars: BTreeMap<_, _> = env::with_author(env::user_vars(&g), "Pat Doe", "pat@example.com")
        .into_iter()
        .collect();
    assert_eq!(vars["GIT_AUTHOR_NAME"], "Pat Doe");
    assert_eq!(vars["GIT_COMMITTER_NAME"], "Pat Doe");
    assert_eq!(vars["GIT_AUTHOR_EMAIL"], "pat@example.com");
    assert_eq!(vars["GIT_COMMITTER_EMAIL"], "pat@example.com");
    assert_eq!(vars["GH_TOKEN"], "gho_fake");
}

#[test]
fn the_run_provider_commits_as_the_plans_author() {
    let gh = OneUser::new(Some("octo@example.com"));
    let plan = "+++\ntitle = \"x\"\nauthor = \"Pat Doe <pat@example.com>\"\n+++\n";
    let author = crate::plan::author(plan);
    let mut p = GithubUser::new(&gh, LOGIN, &|_| Ok(()), author);
    p.refresh(
        time::OffsetDateTime::UNIX_EPOCH,
        std::time::Duration::from_secs(60),
    )
    .unwrap();
    let env: BTreeMap<_, _> = p.env().into_iter().collect();
    assert_eq!(env["GIT_AUTHOR_NAME"], "Pat Doe");
    assert_eq!(env["GIT_COMMITTER_EMAIL"], "pat@example.com");
}

#[test]
fn plan_author_must_be_name_and_email() {
    let front = |v: &str| format!("+++\ntitle = \"x\"\nauthor = {v}\n+++\n");
    let a = crate::plan::author(&front("\" Pat Doe  <pat@example.com> \"")).unwrap();
    assert_eq!(
        (a.name.as_str(), a.email.as_str()),
        ("Pat Doe", "pat@example.com")
    );
    for bad in [
        "\"Pat Doe\"",
        "\"<pat@example.com>\"",
        "\"Pat <pat>\"",
        "\"Pat <pat@ex ample.com>\"",
        "\"Pat <a@b@c.com>\"",
        "42",
    ] {
        assert_eq!(crate::plan::author(&front(bad)), None, "{bad}");
    }
}
