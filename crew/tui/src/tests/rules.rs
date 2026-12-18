//! Each session's tool rules: built-ins, `merge_on_green`, and config.

use std::path::Path;

use beagle_utils::claude_tools::GH_MERGE_DENY;

use super::Fixture;
use crate::config::{load, Config};
use crate::rules::{tool_rules, Session, BASE_DENY};

fn config(f: &Fixture, text: &str) -> Config {
    load(&f.write(text)).unwrap()
}

const PATH: &str = "/cfg/crew.toml";

#[test]
fn a_lead_gets_the_built_in_denies_and_its_config() {
    let f = Fixture::new();
    let r = tool_rules(
        &config(&f, &f.toml()),
        Session::Lead("alpha"),
        Path::new(PATH),
        Some(Path::new("/st/crew")),
    );
    for rule in BASE_DENY.iter().chain([
        &GH_MERGE_DENY,
        &"Bash(beagle crew start:*)",
        &"Bash(beagle crew project:*)",
    ]) {
        assert!(r.deny.iter().any(|d| d == rule), "{rule}");
    }
    // Config denies come after the built-ins; the loaded file is denied too.
    assert_eq!(r.deny.last().unwrap(), "Bash(terraform apply:*)");
    assert!(r.deny.contains(&"Edit(//cfg/crew.toml)".to_owned()));
    // Crew's state (STOP, records, audit, the push guard) is not the lead's.
    assert!(r.deny.contains(&"Edit(//st/crew/**)".to_owned()));
    // `Write(<path>)` never matches in Claude Code; `Edit(<path>)` covers it.
    assert!(!r.deny.iter().any(|d| d.starts_with("Write(")));
    assert!(r.allow.contains(&"Bash(beagle scout:*)".to_owned()));
    assert!(r.allow.contains(&"Bash(beagle crew ready:*)".to_owned()));
    assert!(!r.deny.contains(&"Edit".to_owned()));
    let args = r.args();
    assert_eq!(args[0], "--allowedTools");
    assert_eq!(args[2], "--disallowedTools");
}

#[test]
fn merge_on_green_drops_only_the_merge_deny() {
    let f = Fixture::new();
    let text = f
        .toml()
        .replace("brains = [\"personal\"]", "merge_on_green = true");
    let c = config(&f, &text);
    let on = tool_rules(&c, Session::Lead("alpha"), Path::new(PATH), None);
    assert!(!on.deny.iter().any(|d| d == GH_MERGE_DENY));
    assert!(on
        .deny
        .iter()
        .any(|d| d == "Bash(gh pr review --approve:*)"));
    // Another project, and the manager, still may not merge.
    let other = tool_rules(&c, Session::Lead("beta"), Path::new(PATH), None);
    assert!(other.deny.iter().any(|d| d == GH_MERGE_DENY));
    let manager = tool_rules(&c, Session::Manager, Path::new(PATH), None);
    assert!(manager.deny.iter().any(|d| d == GH_MERGE_DENY));
}

#[test]
fn config_cannot_remove_a_built_in_deny() {
    let f = Fixture::new();
    // Allowing a denied command changes nothing: deny wins, and it stays.
    let text = f.toml().replace(
        "deny = [\"Bash(terraform apply:*)\"]",
        "allow = [\"Bash(gh pr merge:*)\", \"Bash(make test:*)\"]\ndeny = [\"Bash(git push -f:*)\"]",
    );
    let r = tool_rules(
        &config(&f, &text),
        Session::Lead("alpha"),
        Path::new(PATH),
        None,
    );
    assert!(r.allow.contains(&"Bash(make test:*)".to_owned()));
    assert!(r.deny.iter().any(|d| d == GH_MERGE_DENY));
    // A repeated deny is listed once, at its built-in place.
    assert_eq!(
        r.deny
            .iter()
            .filter(|d| *d == "Bash(git push -f:*)")
            .count(),
        1
    );
}

#[test]
fn the_manager_edits_nothing_but_may_start_leads() {
    let f = Fixture::new();
    let r = tool_rules(
        &config(&f, &f.toml()),
        Session::Manager,
        Path::new(PATH),
        None,
    );
    for rule in [
        "Edit",
        "Write",
        "NotebookEdit",
        "Bash(beagle crew stop --all:*)",
    ] {
        assert!(r.deny.iter().any(|d| d == rule), "{rule}");
    }
    assert!(!r.deny.iter().any(|d| d == "Bash(beagle crew start:*)"));
    // The manager adds and changes projects through crew; a lead may not.
    assert!(!r.deny.iter().any(|d| d == "Bash(beagle crew project:*)"));
    assert!(r.allow.contains(&"Bash(beagle crew:*)".to_owned()));
    // The lead's config deny is not the manager's.
    assert!(!r.deny.iter().any(|d| d.contains("terraform")));
}

#[test]
fn no_session_types_into_panes_and_leads_ask_only_through_blocks() {
    let f = Fixture::new();
    let c = config(&f, &f.toml());
    let lead = tool_rules(&c, Session::Lead("alpha"), Path::new(PATH), None);
    let manager = tool_rules(&c, Session::Manager, Path::new(PATH), None);
    for r in [&lead, &manager] {
        for rule in [
            "Bash(rex send:*)",
            "Bash(rex send-key:*)",
            "Bash(rex do:*)",
            "Bash(rex api:*)",
            "Bash(rex * send *)",
        ] {
            assert!(r.deny.iter().any(|d| d == rule), "{rule}");
        }
    }
    for tool in ["AskUserQuestion", "EnterPlanMode", "ExitPlanMode"] {
        assert!(lead.deny.iter().any(|d| d == tool), "{tool}");
        assert!(
            !manager.deny.iter().any(|d| d == tool),
            "the manager asks the user"
        );
    }
    assert!(lead
        .allow
        .contains(&"Bash(beagle crew relay check:*)".to_owned()));
    // GitHub API calls and reads go through crew's allowlists; raw `gh
    // api` stays denied to everyone (the manager runs any `beagle crew`
    // command).
    assert!(lead.allow.contains(&"Bash(beagle crew gh:*)".to_owned()));
    assert!(manager.allow.contains(&"Bash(beagle crew:*)".to_owned()));
    // A rule file's body goes through `rules apply` (the user's relayed
    // approval); editing the rules folder stays denied to every session.
    assert!(lead
        .allow
        .contains(&"Bash(beagle crew rules apply:*)".to_owned()));
    for r in [&lead, &manager] {
        assert!(r
            .deny
            .contains(&"Edit(~/.config/beagle/crew/repos/**)".to_owned()));
    }
    for r in [&lead, &manager] {
        assert!(r.deny.contains(&"Bash(gh api:*)".to_owned()));
    }
}
