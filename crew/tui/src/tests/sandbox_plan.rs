//! Filling a sandbox plan's `model` and `effort` from crew.toml.

use crate::config::{self, Config};
use crate::sandbox_plan::with_sandbox_worker_model;

const PLAN: &str = "+++\ntitle = \"fix-retry\"\ncreated = \"2026-12-10T15:00:00Z\"\n+++\n\n## Goal\n\nmodel = \"not frontmatter\"\n";

fn config(roles: &str) -> Config {
    config::parse(roles).unwrap()
}

fn frontmatter(plan: &str) -> toml::Table {
    let rest = plan.strip_prefix("+++\n").unwrap();
    let end = rest.find("+++\n").unwrap();
    rest[..end].parse().unwrap()
}

#[test]
fn the_sandbox_worker_role_sets_model_and_effort() {
    let c = config("[roles.worker]\nmodel = \"haiku\"\n[roles.sandbox_worker]\nmodel = \"sonnet\"\neffort = \"medium\"\n");
    let out = with_sandbox_worker_model(PLAN, &c).unwrap();
    let fm = frontmatter(&out);
    assert_eq!(fm["model"].as_str(), Some("sonnet"));
    assert_eq!(fm["effort"].as_str(), Some("medium"));
    assert_eq!(fm["title"].as_str(), Some("fix-retry"));
    assert!(
        out.ends_with("## Goal\n\nmodel = \"not frontmatter\"\n"),
        "{out}"
    );
}

#[test]
fn without_a_sandbox_worker_role_the_worker_role_applies() {
    let c = config("[roles.worker]\nmodel = \"haiku\"\neffort = \"low\"\n");
    let fm = frontmatter(&with_sandbox_worker_model(PLAN, &c).unwrap());
    assert_eq!(fm["model"].as_str(), Some("haiku"));
    assert_eq!(fm["effort"].as_str(), Some("low"));
}

#[test]
fn the_role_replaces_the_plans_own_values_and_unset_ones_are_kept() {
    let plan = PLAN.replace("+++\n\n", "model = \"opus\"\neffort = \"max\"\n+++\n\n");
    let c = config("[roles.sandbox_worker]\nmodel = \"sonnet\"\n");
    let out = with_sandbox_worker_model(&plan, &c).unwrap();
    let fm = frontmatter(&out);
    assert_eq!(fm["model"].as_str(), Some("sonnet"));
    assert_eq!(
        fm["effort"].as_str(),
        Some("max"),
        "the role sets no effort"
    );
    assert_eq!(
        out.matches("model = ").count(),
        2,
        "one in frontmatter, one in the body: {out}"
    );
}

#[test]
fn no_roles_leave_the_plan_unchanged() {
    assert_eq!(
        with_sandbox_worker_model(PLAN, &Config::default()).unwrap(),
        PLAN
    );
}

#[test]
fn crlf_plans_keep_their_line_endings() {
    let plan = PLAN.replace('\n', "\r\n");
    let c = config("[roles.worker]\nmodel = \"haiku\"\n");
    let out = with_sandbox_worker_model(&plan, &c).unwrap();
    assert!(
        out.starts_with("+++\r\nmodel = \"haiku\"\r\ntitle"),
        "{out:?}"
    );
    assert!(!out.replace("\r\n", "").contains('\n'), "{out:?}");
}

#[test]
fn a_plan_without_frontmatter_is_an_error() {
    let c = config("[roles.worker]\nmodel = \"haiku\"\n");
    assert!(with_sandbox_worker_model("## Goal\n", &c).is_err());
    assert!(with_sandbox_worker_model("+++\ntitle = \"x\"\n", &c).is_err());
    assert!(with_sandbox_worker_model("+++\ntitle = \n+++\n", &c).is_err());
}
