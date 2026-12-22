//! A rule that stops naming an identity takes back what crew set in the
//! clone (`crew/docs/design.md`, "Repo identity"): the keys crew marked in
//! `beagle-crew.identity`, never the user's own.

use super::lead::H;
use super::repo_identity::{git_all, git_config, harness, rule, LOGIN, NOREPLY};
use super::repo_rules_launch::{audit_lines, rules_dir};
use crate::lead::gh_user::CREDENTIAL_KEY;

const MARK: &str = "beagle-crew.identity";

/// Kills `alpha`'s lead, rewrites its rule with `extra` and resumes it.
fn resume_under(h: &H, extra: &str) {
    std::fs::write(rules_dir(h).join("acme.md"), rule(extra)).unwrap();
    let pid = h.record("alpha").pid.unwrap();
    h.world.borrow_mut().kill9(pid);
    h.lead("alpha", false).unwrap();
}

fn cleared(h: &H) -> Vec<serde_json::Value> {
    audit_lines(h)
        .into_iter()
        .filter(|l| l["action"] == "identity.cleared")
        .map(|l| l["detail"]["keys"].clone())
        .collect()
}

#[test]
fn a_rule_that_drops_its_identity_takes_back_the_author_and_helper() {
    let h = harness("gh_user = \"your-login\"", &[LOGIN]);
    h.start("alpha").unwrap();
    let alpha = h.fx.path("alpha");
    assert_eq!(git_config(&alpha, "user.email"), NOREPLY);
    assert_eq!(git_all(&alpha, CREDENTIAL_KEY).len(), 2);
    assert_eq!(git_config(&alpha, MARK), "author credential");
    resume_under(&h, "");
    assert_eq!(git_config(&alpha, "user.name"), "");
    assert_eq!(git_config(&alpha, "user.email"), "");
    assert_eq!(git_all(&alpha, CREDENTIAL_KEY), Vec::<String>::new());
    assert_eq!(git_config(&alpha, MARK), "");
    assert_eq!(
        cleared(&h),
        [serde_json::json!([
            "user.name",
            "user.email",
            CREDENTIAL_KEY
        ])]
    );
    // Nothing left to take back: no second audit line.
    resume_under(&h, "");
    assert_eq!(cleared(&h).len(), 1);
}

#[test]
fn dropping_only_the_login_keeps_the_author_and_drops_the_helper() {
    let h = harness("gh_user = \"your-login\"", &[LOGIN]);
    h.start("alpha").unwrap();
    resume_under(&h, "git_name = \"You\"\ngit_email = \"you@example.com\"");
    let alpha = h.fx.path("alpha");
    assert_eq!(git_config(&alpha, "user.email"), "you@example.com");
    assert_eq!(git_all(&alpha, CREDENTIAL_KEY), Vec::<String>::new());
    assert_eq!(git_config(&alpha, MARK), "author");
    assert_eq!(cleared(&h), [serde_json::json!([CREDENTIAL_KEY])]);
}

#[test]
fn the_users_own_keys_are_never_touched() {
    let h = harness("", &[LOGIN]);
    let alpha = h.fx.path("alpha");
    for (k, v) in [("user.email", "me@example.com"), (CREDENTIAL_KEY, "store")] {
        let ok = std::process::Command::new("git")
            .args(["config", "--local", k, v])
            .current_dir(&alpha)
            .status()
            .unwrap()
            .success();
        assert!(ok);
    }
    h.start("alpha").unwrap();
    assert_eq!(git_config(&alpha, "user.email"), "me@example.com");
    assert_eq!(git_all(&alpha, CREDENTIAL_KEY), ["store"]);
    assert_eq!(cleared(&h), Vec::<serde_json::Value>::new());
}
