//! Which login a plan runs as once the account mapping is in play:
//! `as` wins, then the repo entry, the org entry, the mapping's default,
//! then the stored default; a mapped login must be stored.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::path::Path;

use beagle_utils::gh::mapping::{Error, Mapping, Source};

use super::{account_line, mapping_lines};
use crate::github::logins::{Logins, Pick, Why};

const MAP: &str = r#"
[orgs]
acme = "acme-bot"

[repos]
"acme/widgets" = "octocat"
"#;

fn mapping(text: &str) -> Mapping {
    Mapping::parse(text, Path::new("github.toml")).unwrap()
}

fn logins(list: &[&str], default: Option<&str>) -> Logins {
    Logins {
        list: list.iter().map(|l| (*l).to_owned()).collect(),
        default: default.map(str::to_owned),
    }
}

fn pick(login: &str, why: Why) -> Pick {
    Pick {
        login: login.to_owned(),
        why,
    }
}

#[test]
fn a_mapped_account_must_be_stored() {
    let l = logins(&["octocat", "acme-bot"], Some("octocat"));
    assert_eq!(
        l.pick(None, Some(("ACME-bot", Source::Org))).unwrap(),
        Some(pick("acme-bot", Why::Org))
    );
    let e = l
        .pick(None, Some(("globex-bot", Source::Default)))
        .unwrap_err();
    assert!(
        e.starts_with("`globex-bot` (github.toml default) has no stored credentials"),
        "{e}"
    );
    assert!(
        e.ends_with("run `beagle sandbox auth set-github-user globex-bot`"),
        "{e}"
    );
}

#[test]
fn as_wins_over_the_mapping_and_unmapped_uses_the_default() {
    let l = logins(&["octocat", "acme-bot"], Some("octocat"));
    assert_eq!(
        l.pick(Some("octocat"), Some(("acme-bot", Source::Repo)))
            .unwrap(),
        Some(pick("octocat", Why::As))
    );
    assert_eq!(
        l.pick(None, None).unwrap(),
        Some(pick("octocat", Why::None))
    );
    let e = l.pick(Some("nobody"), None).unwrap_err();
    assert!(e.starts_with("`nobody` has no stored credentials"), "{e}");
    assert_eq!(logins(&[], None).pick(None, None).unwrap(), None);
}

#[test]
fn plan_check_names_the_account_and_why() {
    let l = logins(&["octocat", "acme-bot"], Some("octocat"));
    let m = mapping(MAP);
    let line = |repo, named| account_line(repo, named, &l, Some(&m));
    assert_eq!(
        line("acme/gadgets", None).unwrap(),
        "github: runs as acme-bot (github.toml [orgs] entry for acme/gadgets)"
    );
    assert_eq!(
        line("acme/widgets", None).unwrap(),
        "github: runs as octocat (github.toml [repos] entry for acme/widgets)"
    );
    assert_eq!(
        line("acme/widgets", Some("acme-bot")).unwrap(),
        "github: runs as acme-bot (named by the plan for acme/widgets)"
    );
    assert_eq!(
        line("octocat/hello", None).unwrap(),
        "github: runs as octocat (the stored default for octocat/hello)"
    );
    assert_eq!(
        account_line("acme/x", None, &l, None).unwrap(),
        "github: runs as octocat (the stored default for acme/x)"
    );
    let only_octocat = logins(&["octocat"], Some("octocat"));
    let e = account_line("acme/gadgets", None, &only_octocat, Some(&m)).unwrap_err();
    assert!(e.contains("set-github-user acme-bot"), "{e}");
}

#[test]
fn status_lists_the_mapping_and_flags_unstored_accounts() {
    let l = logins(&["octocat"], Some("octocat"));
    let lines = mapping_lines(
        &l,
        Ok(Some(mapping(MAP))),
        Some(Path::new("/cfg/github.toml")),
    );
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].0);
    assert!(lines[0].2.contains("/cfg/github.toml"), "{lines:?}");
    assert!(lines[0].2.contains("(acme-bot, octocat)"), "{lines:?}");
    assert_eq!((lines[1].0, lines[1].1), (false, false));
    assert!(lines[1].2.contains("set-github-user acme-bot"), "{lines:?}");

    let none = mapping_lines(&l, Ok(None), None);
    assert_eq!(none.len(), 1);
    assert!(
        none[0].0 && none[0].2.contains("no account mapping"),
        "{none:?}"
    );

    let bad = Error {
        path: "/cfg/github.toml".into(),
        line: Some(3),
        message: "expected `=`".into(),
    };
    let lines = mapping_lines(&l, Err(bad), None);
    assert_eq!((lines[0].0, lines[0].1), (false, true));
    assert_eq!(
        lines[0].2,
        "github: account mapping /cfg/github.toml:3: expected `=`"
    );
}

#[test]
fn why_round_trips_through_run_toml() {
    for w in [Why::As, Why::Repo, Why::Org, Why::Default, Why::None] {
        assert_eq!(Why::parse(w.as_str()), Some(w));
    }
    assert_eq!(Why::parse("other"), None);
}
