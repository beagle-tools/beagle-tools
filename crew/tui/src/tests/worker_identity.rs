//! A sandboxed worker runs as its lead's repo identity: `worker run|resume`
//! write `as <gh_user>` on the plan's `## Repo` and its `author`
//! (`crew/docs/design.md`, "Repo identity").

use super::repo_identity::harness;
use super::workers::{plan, poll};
use crate::lead::Actor;
use crate::sandbox_plan::with_identity;

const AUTHOR: &str = "your-login <4242+your-login@users.noreply.github.com>";

const REPO_PLAN: &str = "+++\ntitle = \"fix-retry\"\nauthor = \"Someone <s@example.com>\"\n+++\n\n\
     ## Goal\n\nRetry.\n\n## Repo\n\nacme/widgets, base main, as someone-else\n\n\
     ## Budget\n\n2h, $10\n";

fn repo_line(text: &str) -> &str {
    let at = text.find("## Repo\n\n").unwrap() + "## Repo\n\n".len();
    text[at..].lines().next().unwrap()
}

#[test]
fn the_plans_repo_line_and_author_are_rewritten() {
    let out = with_identity(REPO_PLAN, Some("your-login"), Some(AUTHOR)).unwrap();
    assert_eq!(repo_line(&out), "acme/widgets, base main, as your-login");
    assert!(out.contains(&format!("author = \"{AUTHOR}\"")), "{out}");
    assert!(
        !out.contains("someone-else") && !out.contains("Someone"),
        "{out}"
    );
    // Already named, in another case, mid-line, or not at all.
    for (line, want) in [
        (
            "acme/widgets, as Other-Login, base main",
            "acme/widgets, base main, as your-login",
        ),
        (
            "acme/widgets, base main",
            "acme/widgets, base main, as your-login",
        ),
        (
            "acme/widgets, base main, as your-login",
            "acme/widgets, base main, as your-login",
        ),
    ] {
        let text = REPO_PLAN.replace("acme/widgets, base main, as someone-else", line);
        let out = with_identity(&text, Some("your-login"), None).unwrap();
        assert_eq!(repo_line(&out), want, "{line}");
    }
    // CRLF plans keep their line endings.
    let crlf = REPO_PLAN.replace('\n', "\r\n");
    let out = with_identity(&crlf, Some("your-login"), None).unwrap();
    assert!(out.contains("## Repo\r\n\r\nacme/widgets, base main, as your-login\r\n"));
    // A git author alone leaves ## Repo as it is.
    let out = with_identity(REPO_PLAN, None, Some(AUTHOR)).unwrap();
    assert_eq!(repo_line(&out), "acme/widgets, base main, as someone-else");
    let none = "+++\ntitle = \"x\"\n+++\n\n## Goal\n\nG.\n";
    assert!(with_identity(none, Some("your-login"), None)
        .unwrap_err()
        .contains("no `## Repo`"));
}

#[test]
fn a_worker_in_a_matched_repo_runs_as_the_leads_login() {
    let h = harness("gh_user = \"your-login\"", &["your-login"]);
    h.start("alpha").unwrap();
    let pid = h.record("alpha").pid.unwrap();
    h.world.borrow_mut().ancestors = vec![pid];
    let p = plan(&h, "fix-retry.md", REPO_PLAN);
    h.run(Actor::Lead, |c| c.worker_run(&p, None)).unwrap();
    let text = h.world.borrow().sandbox_runs[0].0.clone();
    assert_eq!(repo_line(&text), "acme/widgets, base main, as your-login");
    assert!(text.contains(&format!("author = \"{AUTHOR}\"")), "{text}");
    // The plan crew copies, not the lead's own file, carries it.
    assert!(std::fs::read_to_string(&p)
        .unwrap()
        .contains("someone-else"));
    let applied: Vec<_> = super::repo_rules_launch::audit_lines(&h)
        .into_iter()
        .filter(|l| l["action"] == "identity.applied" && l["detail"]["for"] == "worker")
        .collect();
    assert_eq!(applied.len(), 1, "{applied:?}");
    assert_eq!(applied[0]["detail"]["login"], "your-login");
    // A resume with an edited plan is rewritten the same way.
    h.world
        .borrow_mut()
        .sandbox_stops("run-1", "agent_blocked", "which API?");
    poll(&h);
    let edited = plan(&h, "edited.md", REPO_PLAN);
    h.run(Actor::Lead, |c| c.worker_resume("run-1", Some(&edited)))
        .unwrap();
    let w = h.world.borrow();
    let resumed = w.sandbox_resumes[0].1.as_deref().unwrap();
    assert_eq!(repo_line(resumed), "acme/widgets, base main, as your-login");
    assert_eq!(w.gh_id_lookups, ["your-login"], "looked up once");
}

#[test]
fn a_worker_in_an_unmatched_repo_keeps_its_plan() {
    let h = harness("", &[]);
    h.start("alpha").unwrap();
    let pid = h.record("alpha").pid.unwrap();
    h.world.borrow_mut().ancestors = vec![pid];
    let p = plan(&h, "fix-retry.md", REPO_PLAN);
    h.run(Actor::Lead, |c| c.worker_run(&p, None)).unwrap();
    let text = h.world.borrow().sandbox_runs[0].0.clone();
    assert_eq!(repo_line(&text), "acme/widgets, base main, as someone-else");
    assert!(text.contains("author = \"Someone <s@example.com>\""));
}
