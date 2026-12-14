//! Tests for `beagle setup`: argument parsing, step picking, and the
//! runner against a temp HOME (never the real one). The tool commands are
//! recorded by a fake runner, not executed, except where a test installs
//! for real into the temp HOME.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::ffi::OsString;

use super::*;

fn args(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

#[test]
fn parses_yes_skip_and_only() {
    let opts = Options::parse(&args(&["--yes", "--skip", "scout-hooks"])).unwrap();
    assert!(opts.yes);
    assert_eq!(opts.skip, vec!["scout-hooks"]);
    let opts = Options::parse(&args(&["--only", "rca-skills,scout-skills"])).unwrap();
    assert_eq!(
        opts.only,
        Some(vec!["rca-skills".to_owned(), "scout-skills".to_owned()])
    );
}

#[test]
fn rejects_unknown_steps_and_flags() {
    assert!(Options::parse(&args(&["--skip", "nope"]))
        .unwrap_err()
        .contains("unknown step `nope`"));
    assert!(Options::parse(&args(&["--skip"])).is_err());
    assert!(Options::parse(&args(&["--force"]))
        .unwrap_err()
        .contains("unknown argument"));
}

#[test]
fn step_ids_are_unique() {
    let mut ids: Vec<&str> = STEPS.iter().map(|s| s.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), STEPS.len());
}

#[test]
fn yes_runs_every_step_a_fresh_home_needs() {
    let home = tempfile::tempdir().expect("tempdir");
    let opts = Options {
        yes: true,
        ..Options::default()
    };
    let mut ran = Vec::new();
    let outcomes = run_steps(
        &opts,
        home.path(),
        &Switches::default(),
        |tool, args| {
            ran.push(format!("{tool} {}", args.join(" ")));
            true
        },
        |_| panic!("--yes never asks"),
    );
    assert_eq!(ran[0], "rca skill install");
    assert_eq!(ran[1], "scout skill install");
    assert_eq!(ran[2], "crew skill install");
    assert_eq!(ran[3], "scout hook install");
    // The store step depends on $SCOUT_ROOT / scout's config on this
    // machine; when it runs, it inits ~/.scout under the temp HOME.
    if let Some(store) = ran.get(4) {
        assert_eq!(
            *store,
            format!("scout init {}", home.path().join(".scout").display())
        );
    }
    assert!(outcomes
        .iter()
        .all(|(_, o)| matches!(o, Outcome::Ran | Outcome::AlreadyDone)));
}

#[test]
fn skip_only_and_a_declined_prompt_leave_steps_out() {
    let home = tempfile::tempdir().expect("tempdir");
    let opts = Options {
        only: Some(vec!["rca-skills".to_owned(), "scout-skills".to_owned()]),
        skip: vec!["scout-skills".to_owned()],
        ..Options::default()
    };
    let mut ran = Vec::new();
    let mut asked = 0;
    let outcomes = run_steps(
        &opts,
        home.path(),
        &Switches::default(),
        |tool, _| {
            ran.push(tool.to_owned());
            true
        },
        |_| {
            asked += 1;
            false // decline
        },
    );
    assert!(ran.is_empty(), "declined: {ran:?}");
    assert_eq!(asked, 1, "only rca-skills is asked about");
    assert!(outcomes.iter().all(|(_, o)| *o == Outcome::Skipped));
}

#[test]
fn a_failing_step_is_reported_and_the_rest_still_run() {
    let home = tempfile::tempdir().expect("tempdir");
    let opts = Options {
        yes: true,
        only: Some(vec!["rca-skills".to_owned(), "scout-hooks".to_owned()]),
        ..Options::default()
    };
    let outcomes = run_steps(
        &opts,
        home.path(),
        &Switches::default(),
        |tool, _| tool != "rca",
        |_| true,
    );
    assert_eq!(outcomes[0], ("rca-skills", Outcome::Failed));
    assert_eq!(outcomes[3], ("scout-hooks", Outcome::Ran));
}

#[test]
fn installed_skills_count_as_done() {
    let home = tempfile::tempdir().expect("tempdir");
    assert!(!rca_skills_current(home.path()));
    assert!(!scout_skills_current(home.path()));
    assert!(!crew_skills_current(home.path()));
    for agent in rca_skill::Agent::ALL {
        for skill in rca_skill::Skill::ALL {
            rca_skill::install(skill, agent, home.path()).unwrap();
        }
    }
    for agent in scout_skill::Agent::ALL {
        for skill in scout_skill::Skill::ALL {
            agent.install(skill, home.path()).unwrap();
        }
    }
    assert!(rca_skills_current(home.path()));
    assert!(scout_skills_current(home.path()));
    crew::skill::install(home.path()).unwrap();
    assert!(crew_skills_current(home.path()));
    assert!(!scout_hooks_installed(home.path()));
}

#[test]
fn crew_skills_runs_crew_skill_install_and_replaces_a_symlink() {
    let home = tempfile::tempdir().expect("tempdir");
    let checkout = home.path().join("checkout/skills/crew");
    std::fs::create_dir_all(&checkout).unwrap();
    std::fs::write(checkout.join("SKILL.md"), "the checkout's copy").unwrap();
    let link = home.path().join(".claude/skills/crew");
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&checkout, &link).unwrap();
    assert!(
        !crew_skills_current(home.path()),
        "a symlink is not current"
    );

    let opts = Options::parse(&args(&["--yes", "--only", "crew-skills"])).unwrap();
    let outcomes = run_steps(
        &opts,
        home.path(),
        &Switches::default(),
        |tool, args| {
            assert_eq!(format!("{tool} {}", args.join(" ")), "crew skill install");
            crew::skill::install(home.path()).is_ok()
        },
        |_| panic!("--yes never asks"),
    );
    assert!(outcomes.contains(&("crew-skills", Outcome::Ran)));
    assert!(!std::fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(crew_skills_current(home.path()));
    assert_eq!(
        std::fs::read_to_string(checkout.join("SKILL.md")).unwrap(),
        "the checkout's copy",
        "never written through the link"
    );

    // Current now: the step is skipped without running anything.
    let outcomes = run_steps(
        &opts,
        home.path(),
        &Switches::default(),
        |_, _| panic!("already current"),
        |_| panic!("--yes never asks"),
    );
    assert!(outcomes.contains(&("crew-skills", Outcome::AlreadyDone)));
}

#[test]
fn an_off_tools_steps_are_skipped_so_update_never_puts_them_back() {
    let home = tempfile::tempdir().expect("tempdir");
    let opts = Options {
        yes: true,
        only: Some(vec![
            "rca-skills".to_owned(),
            "scout-skills".to_owned(),
            "crew-skills".to_owned(),
        ]),
        ..Options::default()
    };
    let switches = Switches::parse("[features]\nrca = false\ncrew = false\n");
    let mut ran = Vec::new();
    let outcomes = run_steps(
        &opts,
        home.path(),
        &switches,
        |tool, _| {
            ran.push(tool.to_owned());
            true
        },
        |_| panic!("--yes never asks"),
    );
    assert_eq!(ran, ["scout"]);
    assert_eq!(outcomes[0], ("rca-skills", Outcome::Skipped));
    assert_eq!(outcomes[1], ("scout-skills", Outcome::Ran));
    assert_eq!(outcomes[2], ("crew-skills", Outcome::Skipped));
}
