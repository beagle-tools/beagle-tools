//! `audit.jsonl`: a line for every crew action, the fields the design
//! names, nothing secret, and the reader behind `beagle crew audit`.

use super::lead::H;
use crate::audit::{self, Filter, Line};
use crate::lead::{Actor, SweepOptions};
use crate::state::StateDir;

fn lines(h: &H) -> Vec<Line> {
    audit::read(&h.state())
}

fn find<'a>(all: &'a [Line], action: &str) -> &'a Line {
    all.iter()
        .find(|l| l.action == action)
        .unwrap_or_else(|| panic!("no {action} in {all:#?}"))
}

#[test]
fn every_lifecycle_action_writes_one_line() {
    let h = H::new("");
    h.start("alpha").unwrap();
    h.run(Actor::Manager, |c| c.lead("alpha", true)).unwrap();
    h.run(Actor::User, |c| c.stop("alpha", false)).unwrap();
    h.lead("alpha", false).unwrap();
    h.world.borrow_mut().kill9(h.record("alpha").pid.unwrap());
    h.run(Actor::Watcher, |c| c.recover("alpha")).unwrap();
    h.world
        .borrow_mut()
        .projects
        .get_mut("alpha")
        .unwrap()
        .current_task = Some("04-x".into());
    h.run(Actor::Watcher, |c| c.refresh_label("alpha")).unwrap();
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    h.world
        .borrow_mut()
        .projects
        .get_mut("alpha")
        .unwrap()
        .status = "done".into();
    h.run(Actor::Sweep, |c| {
        c.sweep(SweepOptions {
            dry_run: false,
            wait: true,
        })
    });
    let all = lines(&h);
    for action in [
        "lead.start",
        "lead.fresh",
        "lead.stop",
        "lead.resume",
        "lead.retire",
        "window.rename",
        "nudge.sent",
        "manager.start",
    ] {
        let l = find(&all, action);
        assert_eq!(l.v, 1);
        assert!(l.time.ends_with('Z'), "{l:?}");
        assert!(l.config.as_deref().unwrap().ends_with("crew.toml"));
    }
    let start = find(&all, "lead.start");
    assert_eq!(
        (start.project.as_str(), start.result.as_str()),
        ("alpha", "ok")
    );
    assert_eq!(start.actor.kind, "user");
    assert_eq!(start.detail["model"], "opus");
    assert!(start.session.is_some());
    assert_eq!(find(&all, "lead.fresh").actor.kind, "manager");
    // The watcher's resume says who and how the old one ended.
    let auto = all
        .iter()
        .find(|l| l.action == "lead.resume" && l.actor.kind == "watcher")
        .unwrap();
    assert_eq!(auto.detail["exit_code"], 137);
    let rename = find(&all, "window.rename");
    assert_eq!(rename.detail["to"], "alpha · 04 x");
    let kinds: Vec<_> = all
        .iter()
        .filter(|l| l.action == "nudge.sent")
        .map(|l| l.detail["kind"].as_str().unwrap().to_owned())
        .collect();
    for k in ["brief", "stop", "restart", "retire"] {
        assert!(kinds.contains(&k.to_owned()), "{kinds:?}");
    }
    assert_eq!(find(&all, "lead.retire").actor.kind, "sweep");
}

#[test]
fn no_line_holds_message_or_prompt_text() {
    let h = H::new("");
    h.start("alpha").unwrap();
    h.run(Actor::User, |c| c.stop("alpha", false)).unwrap();
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    h.run(Actor::User, |c| c.stop_all()).unwrap();
    let text = std::fs::read_to_string(audit::path(&h.state())).unwrap();
    assert!(text.lines().count() > 5, "{text}");
    for typed in h.typed() {
        if typed.len() > 8 {
            assert!(!text.contains(&typed), "{typed}");
        }
    }
    let prompt = std::fs::read_to_string(h.record("alpha").role_prompt_file).unwrap();
    for line in prompt.lines().filter(|l| l.len() > 40) {
        assert!(!text.contains(line), "{line}");
    }
    for line in text.lines() {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        assert!(
            v.get("action").is_some() && v.get("actor").is_some(),
            "{line}"
        );
    }
}

#[test]
fn concurrent_writers_never_interleave_and_the_reader_filters() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let threads: Vec<_> = (0..8)
        .map(|t| {
            let root = root.clone();
            std::thread::spawn(move || {
                let state = StateDir::new(root);
                for i in 0..50 {
                    let mut l = Line::new(
                        1_797_000_000 + i,
                        "lead.start",
                        "ok",
                        audit::ActorView::of(Actor::User),
                    );
                    l.project = format!("p{t}");
                    l.detail = serde_json::json!({ "pad": "x".repeat(2000) });
                    audit::append(&state, &l).unwrap();
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    let state = StateDir::new(&root);
    let text = std::fs::read_to_string(audit::path(&state)).unwrap();
    assert_eq!(text.lines().count(), 400);
    assert_eq!(audit::read(&state).len(), 400, "every line parses");
    let only = audit::query(
        &state,
        &Filter {
            since: Some(1_797_000_040),
            project: Some("p3".to_owned()),
        },
    );
    assert_eq!(only.len(), 10);
    assert!(audit::render(&only).lines().all(|l| l.contains("p3")));
    let mode = std::os::unix::fs::PermissionsExt::mode(
        &std::fs::metadata(audit::path(&state))
            .unwrap()
            .permissions(),
    );
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn the_actor_label_names_a_lead_by_project() {
    let mut v = audit::ActorView::of(Actor::User);
    assert_eq!(v.label(), "user");
    v.kind = "lead".to_owned();
    v.project = Some("alpha".to_owned());
    assert_eq!(v.label(), "lead:alpha");
}
