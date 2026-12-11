//! The `examples/recap` project: its manifests load, the writer may only
//! write the recap store, and the gate checks its input and tools before it
//! starts the writer.

#![allow(clippy::unwrap_used)]

mod common;

use common::{examples, Outcome, Rig};

#[test]
fn recap_loads_as_a_gated_job_with_a_purpose() {
    let out = agent_core::manifest::load_root(&examples()).unwrap();
    let issues: Vec<_> = out
        .issues
        .iter()
        .filter(|i| i.path.components().any(|c| c.as_os_str() == "recap"))
        .collect();
    assert!(issues.is_empty(), "{issues:?}");
    let agent = |name: &str| {
        out.agents
            .iter()
            .find(|a| a.project == "recap" && a.name == name)
            .unwrap()
    };

    let gate = agent("recap");
    assert!(gate.purpose.is_some(), "recap has no job-purpose.md");
    assert_eq!(gate.triggers, ["recap-write"]);
    assert_eq!(gate.params.len(), 1);
    assert_eq!(gate.params[0].name, "pr");
    assert!(!gate.params[0].required);

    let writer = agent("recap-write");
    assert_eq!(writer.entrypoint, Some(false));
    assert!(!writer.allow_github_writes);
    let allowed = writer.allowed_tools.as_deref().unwrap();
    // Claude Code matches file writes against Edit(path) rules only.
    assert!(
        allowed.iter().any(|t| t == "Edit(~/recaps/**)"),
        "{allowed:?}"
    );
    assert!(
        !allowed.iter().any(|t| t.starts_with("Write")),
        "{allowed:?}"
    );
    for tool in allowed {
        assert!(
            !tool.contains("gh api") && !tool.contains("git push") && !tool.contains("comment"),
            "the writer may not write to GitHub: {tool}"
        );
    }
}

#[test]
fn nothing_in_the_recap_example_names_a_real_user_path() {
    for file in walk(&examples().join("recap")) {
        let text = std::fs::read_to_string(&file).unwrap();
        for bad in ["/Users/", "/home/"] {
            assert!(!text.contains(bad), "{} names {bad}", file.display());
        }
    }
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(walk(&path));
        } else {
            files.push(path);
        }
    }
    files
}

/// A rig with only fake `beagle` and `gh` on PATH, plus the few system tools
/// the gate uses. `beagle recap path` prints `$RECAP_STORE` (default
/// `~/recaps`); `beagle agent run` is recorded in `~/ctl.log`. `gh auth
/// status` exits `$GH_AUTH`; `gh search prs` prints `$GH_OPEN` or, with
/// `--merged`, `$GH_MERGED`.
fn rig() -> Rig {
    let mut rig = Rig::new();
    rig.isolate(&["grep", "dirname", "mkdir", "date"]);
    rig.fake(
        "beagle",
        r#"#!/bin/sh
case "$1 $2" in
    "recap path") echo "${RECAP_STORE:-$HOME/recaps}" ;;
    "agent run") shift 2; echo "$*" >> "$HOME/ctl.log" ;;
    *) exit 2 ;;
esac
"#,
    );
    rig.fake(
        "gh",
        r#"#!/bin/sh
case "$1 $2" in
    "auth status") exit "${GH_AUTH:-0}" ;;
    "search prs") case "$*" in *--merged*) echo "${GH_MERGED:-0}" ;; *) echo "${GH_OPEN:-0}" ;; esac ;;
    *) exit 2 ;;
esac
"#,
    );
    rig
}

fn gate(rig: &mut Rig) -> Outcome {
    rig.run_in("recap", "recap-gate.sh", "recap")
}

fn started(rig: &Rig) -> Option<String> {
    std::fs::read_to_string(rig.path().join("ctl.log")).ok()
}

#[test]
fn one_pr_starts_the_writer_with_it() {
    let mut rig = rig();
    rig.set("AGENTD_PARAM_PR", "acme/widgets#42");
    let out = gate(&mut rig);
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    assert_eq!(
        started(&rig).as_deref(),
        Some("recap/recap-write --parent recap-1 --param pr=acme/widgets#42\n")
    );
    let sources = std::fs::read_to_string(out.data.join("sources.md")).unwrap();
    let store = rig.path().join("recaps");
    assert!(
        sources.contains(&format!("recap store: {}", store.display())),
        "{sources}"
    );
    assert!(store.is_dir(), "the gate creates the store");
}

#[test]
fn a_sweep_with_prs_starts_the_writer_without_a_pr() {
    let mut rig = rig();
    rig.set("GH_MERGED", "2");
    let out = gate(&mut rig);
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    assert_eq!(
        started(&rig).as_deref(),
        Some("recap/recap-write --parent recap-1\n")
    );
}

#[test]
fn a_sweep_with_no_prs_stops_quietly() {
    let mut rig = rig();
    let out = gate(&mut rig);
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    assert!(out.stdout.contains("nothing to recap"), "{}", out.stdout);
    assert_eq!(started(&rig), None);
    assert_eq!(out.notify, None);
}

/// Runs the gate and expects it to stop before the writer, saying `why`.
fn stops(rig: &mut Rig, why: &str) {
    let out = gate(rig);
    assert_eq!(out.code, Some(1), "{}{}", out.stdout, out.stderr);
    let notify = out.notify.unwrap_or_default();
    assert!(notify.contains(why), "notify.txt: {notify}");
    assert!(out.stderr.contains(why), "{}", out.stderr);
    assert_eq!(started(rig), None, "the writer started anyway");
}

#[test]
fn a_malformed_pr_is_refused() {
    for bad in [
        "42",
        "acme/widgets",
        "https://example.com/acme/widgets/pull/42",
        "a/b#1; rm -rf ~",
    ] {
        let mut rig = rig();
        rig.set("AGENTD_PARAM_PR", bad);
        stops(&mut rig, "pr must be a PR URL or owner/repo#n");
    }
}

#[test]
fn missing_beagle_stops_the_gate() {
    let mut rig = rig();
    std::fs::remove_file(rig.path().join("bin/beagle")).unwrap();
    stops(&mut rig, "beagle is not on PATH");
}

#[test]
fn missing_gh_stops_the_gate() {
    let mut rig = rig();
    std::fs::remove_file(rig.path().join("bin/gh")).unwrap();
    stops(&mut rig, "gh is not installed");
}

#[test]
fn gh_logged_out_stops_the_gate() {
    let mut rig = rig();
    rig.set("GH_AUTH", "1");
    stops(&mut rig, "gh is not logged in");
}

#[test]
fn a_store_the_writer_may_not_edit_stops_the_gate() {
    let mut rig = rig();
    let elsewhere = rig.path().join("elsewhere");
    rig.set("HOME", rig.path().join("home").display().to_string());
    rig.set(
        "RECAP_STORE",
        elsewhere.join("recaps").display().to_string(),
    );
    let rule = format!("Edit(/{}/recaps/**)", elsewhere.display());
    stops(&mut rig, &format!("add '- {rule}'"));
}
