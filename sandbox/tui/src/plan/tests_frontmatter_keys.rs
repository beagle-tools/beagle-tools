//! The frontmatter takes only the keys it knows, and a plan agentd writes
//! (`runner: sandbox`) passes `plan check` and runs as the login it names.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use super::*;
use crate::run::plan_info::Repo;

/// The filled example plan that ships with the tool.
const EXAMPLE: &str = include_str!("../../../examples/plan.md");

/// A plan as agentd renders it; agentd's own test keeps this file equal
/// to what it writes, so a change on either side fails a test.
const AGENTD: &str = include_str!("../../../../agent/daemon/src/tests/fixtures/sandbox-plan.md");

fn messages(text: &str) -> Vec<String> {
    check(text).iter().map(ToString::to_string).collect()
}

fn with(line: &str) -> String {
    EXAMPLE.replacen("+++\n", &format!("+++\n{line}\n"), 1)
}

#[test]
fn unknown_frontmatter_keys_are_refused() {
    let got = messages(&with("toolchain = [\"rust\"]"));
    assert!(
        got.iter()
            .any(|m| m.contains("unknown key `toolchain`") && m.contains("`toolchains`")),
        "{got:?}"
    );
}

#[test]
fn a_frontmatter_login_points_at_the_repo_line() {
    let got = messages(&with("login = \"octocat\""));
    assert!(
        got.iter()
            .any(|m| m.contains("`login`") && m.contains("as <login>")),
        "{got:?}"
    );
}

#[test]
fn a_plan_agentd_writes_passes_check_and_names_its_login() {
    assert_eq!(messages(AGENTD), Vec::<String>::new(), "{AGENTD}");
    // Its title is a plan name, so the sandbox id is made from it.
    assert!(valid_name(&title(AGENTD).unwrap_or_default()), "{AGENTD}");
    let repo = Repo::from_plan(AGENTD).unwrap();
    assert_eq!(repo.full(), "acme/widgets");
    assert_eq!(repo.base, "main");
    assert_eq!(repo.login.as_deref(), Some("octocat"));
    let author = author(AGENTD).unwrap();
    assert_eq!(
        (author.name.as_str(), author.email.as_str()),
        ("Pat Doe", "pat@example.com")
    );
    let stack = beagle_sandbox_policy::stack::Plan::parse(AGENTD).unwrap();
    assert_eq!(
        stack.branches("fix-abc-1-3f9a"),
        vec!["fix/abc-1/01-retry", "docs/abc-1"]
    );
}
