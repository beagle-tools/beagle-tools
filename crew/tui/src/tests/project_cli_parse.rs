//! `beagle crew project …` on the command line, who may pass `--config`,
//! and what the manager is told about it.

use std::ffi::OsString;

use super::prompts::ctx;
use crate::cli::{parse, Command};
use crate::lead::Actor;
use crate::project_cli::{Args, Change, Op};
use crate::prompts::{render, Role};

fn p(args: &[&str]) -> Result<Command, String> {
    parse(args.iter().map(OsString::from).collect())
}

fn op(args: &[&str]) -> Op {
    match p(args) {
        Ok(Command::Project(Args { op, .. })) => op,
        other => panic!("{args:?}: {other:?}"),
    }
}

#[test]
fn parses_add_set_unset_and_show() {
    assert_eq!(
        op(&[
            "project",
            "add",
            "beta",
            "--repo",
            "acme/widgets",
            "--brains=a, b"
        ]),
        Op::Change(Change::Add {
            slug: "beta".into(),
            repo: Some("acme/widgets".into()),
            dir: None,
            brains: vec!["a".into(), "b".into()],
        })
    );
    assert_eq!(
        op(&["project", "set", "beta", "brains", ""]),
        Op::Change(Change::Set {
            slug: "beta".into(),
            key: "brains".into(),
            value: String::new(),
        })
    );
    assert_eq!(
        op(&["project", "unset", "beta", "dir"]),
        Op::Change(Change::Unset {
            slug: "beta".into(),
            key: "dir".into(),
        })
    );
    assert_eq!(op(&["project", "show"]), Op::Show(None));
    assert_eq!(
        op(&["project", "show", "beta"]),
        Op::Show(Some("beta".into()))
    );
    assert_eq!(op(&["project", "--help"]), Op::Help);
    let with = p(&["project", "show", "--config", "x.toml"]).unwrap();
    assert_eq!(
        with,
        Command::Project(Args {
            op: Op::Show(None),
            config: Some("x.toml".into()),
        })
    );
}

#[test]
fn refuses_malformed_project_commands() {
    for (args, says) in [
        (&["project"][..], "expected add, set, unset or show"),
        (&["project", "rename", "a"], "unknown command `rename`"),
        (&["project", "add"], "give one slug"),
        (
            &["project", "set", "a", "repo"],
            "<slug> <repo|dir|brains> <value>",
        ),
        (&["project", "unset", "a"], "<slug> <repo|dir|brains>"),
        (
            &["project", "set", "a", "dir", "/x", "--repo", "r"],
            "go with `project add`",
        ),
        (
            &["project", "add", "a", "--repo", "r", "--repo", "s"],
            "given twice",
        ),
        (&["project", "add", "a", "--merge-on-green"], "unknown flag"),
        (&["project", "add", "a", "--dir"], "needs a value"),
    ] {
        let e = p(args).unwrap_err();
        assert!(e.contains(says), "{args:?}: {e}");
    }
}

#[test]
fn only_the_user_picks_another_crew_toml() {
    let tmp = tempfile::tempdir().unwrap();
    let state = crate::state::StateDir::new(tmp.path());
    let with = p(&["project", "show", "--config", "x.toml"]).unwrap();
    let without = p(&["project", "show"]).unwrap();
    assert!(crate::authority::authorize(&with, Actor::User, None).is_ok());
    for actor in [Actor::Manager, Actor::Lead] {
        let e = crate::authority::authorize(&with, actor, Some(&state)).unwrap_err();
        assert!(e.contains("--config"), "{e}");
        assert!(crate::authority::authorize(&without, actor, Some(&state)).is_ok());
    }
}

#[test]
fn the_manager_changes_projects_through_crew_not_the_user() {
    let text = render(Role::Manager, &ctx(false));
    for phrase in [
        "crew project add|set|unset",
        "crew project add <slug>\n  --repo <owner>/<name>",
        "never ask\n  the user to edit crew.toml for these",
        "Merge rights (`merge_on_green`),\n  roles, tool rules and limits stay the user's",
    ] {
        assert!(text.contains(phrase), "{phrase}");
    }
    assert!(!text.contains("tell the user\n  the lines to add"));
    let skill = crate::skill::FILES[0].1;
    assert!(skill.contains("beagle crew project add <slug>"));
    assert!(!skill.contains("give the user the lines to add"));
}
