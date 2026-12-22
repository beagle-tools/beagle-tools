//! A crew session runs `beagle crew` only with the crew.toml crew started
//! it with: another one in `BEAGLE_CREW_CONFIG` (or none, falling back to
//! the default) is refused and audited (`crew/docs/design.md`, "What the
//! deny rules can't catch").

use std::path::Path;

use super::lead::H;
use super::repo_rules_launch::audit_lines;
use crate::cli::Command;
use crate::fakes::FakeHost;
use crate::lead::Actor;

fn worker_run() -> Command {
    crate::cli::parse(["worker", "run", "plan.md"].map(Into::into).to_vec()).unwrap()
}

fn authorize(h: &H, actor: Actor, config: Option<&Path>) -> Result<(), String> {
    let host = FakeHost(&h.world);
    crate::authority::authorize_with(&worker_run(), actor, Some(&h.state()), &host, config)
}

#[test]
fn a_lead_may_not_swap_its_crew_toml() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let rec = h.record("alpha");
    let own = h.fx.path("crew.toml");
    assert_eq!(rec.extra["config"], own.display().to_string());
    let pid = rec.pid.unwrap();
    h.world.borrow_mut().ancestors = vec![4242, pid, 1];
    // Its own crew.toml: on.
    authorize(&h, Actor::Lead, Some(&own)).unwrap();
    // Another file, or none (the default path): refused, audited.
    let evil = h.fx.path("evil.toml");
    std::fs::write(&evil, "").unwrap();
    for config in [Some(evil.as_path()), None] {
        let e = authorize(&h, Actor::Lead, config).unwrap_err();
        assert!(
            e.starts_with("only the user picks another crew.toml (BEAGLE_CREW_CONFIG)"),
            "{e}"
        );
        assert!(e.contains("lead-alpha"), "{e}");
    }
    let refused = audit_lines(&h)
        .into_iter()
        .filter(|l| l["action"] == "limit.refused" && l["detail"]["verb"] == "BEAGLE_CREW_CONFIG")
        .count();
    assert_eq!(refused, 2);
    // The user picks any crew.toml.
    authorize(&h, Actor::User, Some(&evil)).unwrap();
}

#[test]
fn outside_a_crew_session_nothing_is_compared() {
    let h = H::new("");
    h.start("alpha").unwrap();
    // Not under the lead's process: no record to compare with.
    h.world.borrow_mut().ancestors = vec![4242, 1];
    let evil = h.fx.path("evil.toml");
    authorize(&h, Actor::Lead, Some(&evil)).unwrap();
    // A record from before crew recorded its crew.toml: nothing to compare.
    let mut rec = h.record("alpha");
    rec.extra.remove("config");
    h.state().write_lead(&rec).unwrap();
    h.world.borrow_mut().ancestors = vec![4242, rec.pid.unwrap(), 1];
    authorize(&h, Actor::Lead, Some(&evil)).unwrap();
}
