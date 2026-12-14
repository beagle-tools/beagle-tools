//! `beagle crew` (status) on a fixture scout store: projects with a live,
//! dead, stopped, retired and no lead; the table, the JSON, and the
//! waiting-on-you list with its block reasons.

use std::path::Path;

use super::lead::H;
use crate::lead::Actor;
use crate::ports::ScoutRow;
use crate::state::LeadState;
use crate::status::{parse_line, render, Status};

/// 2026-12-11 15:00 UTC.
pub(super) const T0: i64 = 1_797_001_200;

pub(super) fn task_file(dir: &Path, id: &str, title: &str) {
    std::fs::create_dir_all(dir.join("tasks")).unwrap();
    std::fs::write(
        dir.join("tasks").join(format!("{id}.md")),
        format!("+++\ntitle = \"{title}\"\nstatus = \"todo\"\n+++\n\n## Context\n"),
    )
    .unwrap();
}

fn row(h: &H, id: &str, status: &str, lists: [&[&str]; 3], log: &str) -> ScoutRow {
    let dir = h.fx.path(&format!("store/{id}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("log.md"), log).unwrap();
    let ids = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    ScoutRow {
        id: id.to_owned(),
        title: format!("{id} title"),
        status: status.to_owned(),
        tasks_closed: 2,
        tasks_total: 5,
        working: ids(lists[0]),
        blocked: ids(lists[1]),
        waiting: ids(lists[2]),
        changed: std::collections::BTreeMap::default(),
        dir,
    }
}

/// alpha: live lead, working 03 and blocked 04 (with a reason);
/// beta: dead lead, blocked 02 with no reason logged;
/// gamma: no lead, idle; delta: done (not listed);
/// epsilon: stopped lead; zeta: retired lead.
pub(super) fn fixture() -> H {
    let h = H::new("");
    let alpha_log = "# log\n\
        - **2026-12-11 14:00 UTC** `04-pick-runtime` working → blocked\n\
        - **2026-12-11 14:00 UTC** `04-pick-runtime` blocked: Which container runtime: podman or docker?\n\
        - **2026-12-11 14:50 UTC** `03-add-retry` tests pass, opening the PR\n";
    let rows = vec![
        row(
            &h,
            "alpha",
            "active",
            [&["03-add-retry"], &["04-pick-runtime"], &[]],
            alpha_log,
        ),
        row(
            &h,
            "beta",
            "active",
            [&[], &["02-ask"], &[]],
            "- **2026-12-11 12:00 UTC** `02-ask` working → blocked\n",
        ),
        row(&h, "gamma", "planning", [&[], &[], &[]], ""),
        row(&h, "delta", "done", [&[], &[], &[]], ""),
        row(
            &h,
            "epsilon",
            "paused",
            [&[], &[], &["05-ci"]],
            "- **2026-12-09 15:00 UTC** parked\n",
        ),
        row(&h, "zeta", "active", [&[], &[], &[]], ""),
    ];
    task_file(&rows[0].dir, "03-add-retry", "Add retry to the fetcher");
    task_file(&rows[0].dir, "04-pick-runtime", "Pick a container runtime");
    {
        let mut w = h.world.borrow_mut();
        w.clock = T0;
        for r in &rows {
            w.projects
                .entry(r.id.clone())
                .or_insert(crate::ports::ScoutProject {
                    status: "active".to_owned(),
                    current_task: None,
                });
        }
        w.rows = rows;
    }
    let start = |p: &str| {
        h.run(Actor::User, |c| c.start(p, Some(&h.fx.path("alpha"))))
            .unwrap();
    };
    start("alpha");
    start("beta");
    let beta = h.record("beta");
    h.world.borrow_mut().kill9(beta.pid.unwrap());
    for p in ["epsilon", "zeta"] {
        start(p);
        h.run(Actor::User, |c| c.stop(p, true)).unwrap();
    }
    let mut zeta = h.record("zeta");
    zeta.state = LeadState::Retired;
    h.state().write_lead(&zeta).unwrap();
    h.world.borrow_mut().clock = T0;
    h
}

fn status(h: &H) -> Status {
    #[allow(clippy::redundant_closure_for_method_calls)]
    // a method path is not general over Crew's lifetime
    let s = h.run(Actor::User, |c| c.status());
    s.unwrap()
}

#[test]
fn open_projects_with_every_lead_state() {
    let h = fixture();
    let s = status(&h);
    let leads: Vec<(&str, &str)> = s
        .projects
        .iter()
        .map(|p| (p.project.as_str(), p.lead.state))
        .collect();
    assert_eq!(
        leads,
        [
            ("alpha", "alive"),
            ("beta", "dead"),
            ("gamma", "none"),
            ("epsilon", "stopped"),
            ("zeta", "retired"),
        ]
    );
    let alpha = &s.projects[0];
    let task = alpha.task.as_ref().unwrap();
    assert_eq!(
        (task.id.as_str(), task.number.as_str(), task.status),
        ("03-add-retry", "03", "working")
    );
    assert_eq!(task.title.as_deref(), Some("Add retry to the fetcher"));
    let log = alpha.last_log.as_ref().unwrap();
    assert_eq!(log.text, "tests pass, opening the PR");
    assert_eq!(log.task.as_deref(), Some("03-add-retry"));
    assert_eq!(log.age_secs, 600);
    assert_eq!(
        alpha.lead.window.as_deref(),
        Some("crew-test · alpha · 03 add-retry")
    );
    assert!(s.projects[2].task.is_none() && s.projects[2].last_log.is_none());
    assert_eq!(s.manager.state, "none");
}

#[test]
fn waiting_on_you_lists_every_blocked_task_with_its_question() {
    let h = fixture();
    let s = status(&h);
    assert_eq!(s.waiting_on_you.len(), 2);
    let a = &s.waiting_on_you[0];
    assert_eq!(
        (a.project.as_str(), a.task.id.as_str()),
        ("alpha", "04-pick-runtime")
    );
    assert_eq!(
        a.question.as_deref(),
        Some("Which container runtime: podman or docker?")
    );
    assert_eq!(a.asked.as_ref().unwrap().age_secs, 3600);
    assert_eq!(a.go_to, "crew-test · alpha · 03 add-retry");
    let b = &s.waiting_on_you[1];
    assert_eq!(b.project, "beta");
    assert_eq!(b.question, None);
    assert!(b.go_to.contains("beagle crew lead beta"), "{}", b.go_to);
}

#[test]
fn the_table_is_compact_and_says_what_waits() {
    let h = fixture();
    let text = render::table(&status(&h));
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "manager: none (`beagle crew manager` starts it)");
    assert!(lines[2].starts_with("PROJECT  LEAD     TASK"), "{text}");
    let alpha = lines.iter().find(|l| l.starts_with("alpha ")).unwrap();
    for part in [
        "alive",
        "03 Add retry to the fetcher",
        "working",
        "10m",
        "03 tests pass",
    ] {
        assert!(alpha.contains(part), "{alpha}");
    }
    let gamma = lines.iter().find(|l| l.starts_with("gamma ")).unwrap();
    assert!(gamma.contains("none"), "{gamma}");
    assert!(!text.contains("delta"), "closed projects are left out");
    assert!(text.contains("Waiting on you (2)"), "{text}");
    assert!(
        text.contains("  alpha 04 Pick a container runtime (1h ago)"),
        "{text}"
    );
    assert!(text.contains("    Which container runtime: podman or docker?"));
    assert!(text.contains("    go to: crew-test · alpha · 03 add-retry"));
    assert!(text.contains("(no reason given; see the task's log)"));
    assert!(lines.iter().all(|l| l.chars().count() <= 160), "{text}");
}

#[test]
fn the_json_carries_the_same_report() {
    let h = fixture();
    let v: serde_json::Value = serde_json::from_str(&render::json(&status(&h))).unwrap();
    assert_eq!(v["projects"][0]["project"], "alpha");
    assert_eq!(v["projects"][0]["lead"]["state"], "alive");
    assert_eq!(v["projects"][0]["task"]["status"], "working");
    assert_eq!(v["projects"][2]["lead"]["state"], "none");
    assert_eq!(v["waiting_on_you"][0]["task"]["id"], "04-pick-runtime");
    assert_eq!(
        v["waiting_on_you"][0]["question"],
        "Which container runtime: podman or docker?"
    );
    assert_eq!(v["manager"]["state"], "none");
}

#[test]
fn the_manager_line_follows_its_record() {
    let h = fixture();
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    let s = status(&h);
    assert_eq!(s.manager.state, "alive");
    assert!(render::table(&s).starts_with("manager: alive · crew-test · manager\n"));
    let pid = h.state().read_manager().unwrap().unwrap().pid.unwrap();
    h.world.borrow_mut().kill9(pid);
    assert_eq!(status(&h).manager.state, "dead");
}

#[test]
fn a_lead_closed_with_exit_shows_stopped_before_the_watcher_sees_it() {
    let h = fixture();
    h.world.borrow_mut().rex_loses_exit = true;
    let pid = h.record("alpha").pid.unwrap();
    h.world.borrow_mut().clock += 5;
    h.world.borrow_mut().type_exit(pid);
    let s = status(&h);
    assert_eq!(s.projects[0].lead.state, "stopped");
    assert_eq!(s.projects[1].lead.state, "dead", "beta was kill -9ed");
}

#[test]
fn no_open_projects() {
    let h = H::new("");
    let text = render::table(&status(&h));
    assert!(text.contains("No open scout projects."), "{text}");
    assert!(text.contains("Waiting on you: nothing"), "{text}");
}

#[test]
fn log_lines_parse() {
    let l = parse_line("- **2026-12-11 15:31 UTC** `04-design` blocked: Approve it").unwrap();
    assert_eq!(l.at, T0 + 31 * 60);
    assert_eq!(l.task.as_deref(), Some("04-design"));
    assert_eq!(l.text, "blocked: Approve it");
    let l = parse_line("- **2026-12-11 15:00 UTC** just a note").unwrap();
    assert_eq!((l.task, l.text.as_str()), (None, "just a note"));
    for bad in ["# log", "", "- **yesterday** x", "plain text"] {
        assert!(parse_line(bad).is_none(), "{bad}");
    }
}

#[test]
fn ages_are_short() {
    let cases = [
        (5, "5s"),
        (125, "2m"),
        (7200, "2h"),
        (200_000, "2d"),
        (-3, "0s"),
    ];
    for (secs, want) in cases {
        assert_eq!(render::age(secs), want);
    }
}

#[test]
fn the_task_column_shows_the_task_the_lead_touched_last() {
    // Seen live: 01 waiting on a merge, then the lead blocked 02 on an
    // approval; the column still said 01.
    let h = fixture();
    {
        let mut w = h.world.borrow_mut();
        let gamma = w.rows.iter_mut().find(|r| r.id == "gamma").unwrap();
        gamma.waiting = vec!["01-wait-merge".to_owned()];
        gamma.blocked = vec!["02-ask-approval".to_owned()];
        gamma.changed = [
            ("01-wait-merge", "2026-12-14T20:01:00Z"),
            ("02-ask-approval", "2026-12-14T20:05:00Z"),
        ]
        .into_iter()
        .map(|(id, at)| (id.to_owned(), at.to_owned()))
        .collect();
    }
    let s = status(&h);
    let gamma = s.projects.iter().find(|p| p.project == "gamma").unwrap();
    let task = gamma.task.as_ref().unwrap();
    assert_eq!(
        (task.id.as_str(), task.status),
        ("02-ask-approval", "blocked")
    );
}
