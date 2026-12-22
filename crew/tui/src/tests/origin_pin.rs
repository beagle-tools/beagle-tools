//! A lead's repo is pinned (`crew/docs/design.md`, "Repo rules"): a
//! resume or `--fresh` whose folder's origin changed is refused, so a lead
//! can't pick up another repo's rule file by rewriting its remote.

use std::path::Path;
use std::process::Command;

use super::lead::H;
use super::repo_rules::file;
use super::repo_rules_launch::{audit_lines, origin, rules_dir};

fn set_origin(dir: &Path, url: &str) {
    let ok = Command::new("git")
        .args(["remote", "set-url", "origin", url])
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .status()
        .unwrap()
        .success();
    assert!(ok);
}

fn origin_refusals(h: &H) -> Vec<serde_json::Value> {
    audit_lines(h)
        .into_iter()
        .filter(|l| l["action"] == "limit.refused" && l["detail"]["limit"] == "origin")
        .collect()
}

/// A when-ready rule for `acme/widgets`, the repo a lead must not reach.
fn widgets_rule(h: &H) {
    std::fs::write(
        rules_dir(h).join("widgets.md"),
        file("acme/widgets", "when-ready", true, ""),
    )
    .unwrap();
}

#[test]
fn a_resume_after_the_origin_changed_is_refused() {
    let h = H::new("");
    widgets_rule(&h);
    let alpha = h.fx.path("alpha");
    origin(&alpha, "git@github.com:acme/notes.git");
    h.start("alpha").unwrap();
    assert_eq!(h.record("alpha").extra["repo"], "acme/notes");
    let pid = h.record("alpha").pid.unwrap();
    h.world.borrow_mut().kill9(pid);
    set_origin(&alpha, "git@github.com:acme/widgets.git");
    let windows = h.windows();
    let e = h.lead("alpha", false).unwrap_err();
    assert_eq!(
        e,
        "alpha: its folder's origin is acme/widgets, but its first start says acme/notes; \
         crew won't apply another repo's rules. Put origin back, or change \
         [projects.alpha] repo in crew.toml"
    );
    assert_eq!(h.windows(), windows, "no window opened");
    let refused = origin_refusals(&h);
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert_eq!(refused[0]["detail"]["origin"], "acme/widgets");
    assert_eq!(refused[0]["detail"]["expected"], "acme/notes");
    // Origin put back: it resumes, still pinned to its own repo.
    set_origin(&alpha, "git@github.com:acme/notes.git");
    h.lead("alpha", false).unwrap();
    assert_eq!(h.record("alpha").extra["repo"], "acme/notes");
}

#[test]
fn a_lead_that_started_with_no_origin_cant_add_one() {
    let h = H::new("");
    widgets_rule(&h);
    h.start("beta").unwrap();
    assert_eq!(h.record("beta").extra["repo"], serde_json::Value::Null);
    let pid = h.record("beta").pid.unwrap();
    h.world.borrow_mut().kill9(pid);
    origin(&h.fx.path("beta"), "https://github.com/acme/widgets");
    let e = h.lead("beta", false).unwrap_err();
    assert!(
        e.starts_with(
            "beta: its folder's origin is acme/widgets, but its first start says no origin"
        ),
        "{e}"
    );
    assert_eq!(origin_refusals(&h).len(), 1);
}

#[test]
fn crew_toml_repo_is_checked_on_fresh_too() {
    let h = H::new("");
    let alpha = h.fx.path("alpha");
    origin(&alpha, "git@github.com:acme/notes.git");
    let toml = h.fx.toml().replace(
        "[projects.alpha]\n",
        "[projects.alpha]\nrepo = \"acme/notes\"\n",
    );
    let h = h.with_toml(&toml);
    widgets_rule(&h);
    h.start("alpha").unwrap();
    set_origin(&alpha, "git@github.com:acme/widgets.git");
    let e = h.lead("alpha", true).unwrap_err();
    assert!(
        e.contains("origin is acme/widgets, but crew.toml says acme/notes"),
        "{e}"
    );
    assert_eq!(origin_refusals(&h).len(), 1);
    // crew.toml wins over the pin: the user moves the project by editing it.
    let moved = toml.replace("repo = \"acme/notes\"", "repo = \"acme/widgets\"");
    let h = h.with_toml(&moved);
    h.lead("alpha", true).unwrap();
    assert_eq!(h.record("alpha").extra["repo"], "acme/widgets");
}
