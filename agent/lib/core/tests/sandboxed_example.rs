//! The `examples/sandboxed` project: a host script step that writes
//! context.md, then a `runner: sandbox` step that reads it as an input.
//! Its manifests load with a valid plan, and the host step fetches the
//! issue and starts the sandboxed step the right way against fakes.

#![allow(clippy::unwrap_used)]

mod common;

use agent_core::types::Runner;
use common::{examples, Rig};

#[test]
fn sandboxed_loads_as_a_host_step_feeding_a_sandbox_step() {
    let out = agent_core::manifest::load_root(&examples()).unwrap();
    let issues: Vec<_> = out
        .issues
        .iter()
        .filter(|i| i.path.components().any(|c| c.as_os_str() == "sandboxed"))
        .collect();
    assert!(issues.is_empty(), "{issues:?}");
    let agent = |name: &str| {
        out.agents
            .iter()
            .find(|a| a.project == "sandboxed" && a.name == name)
            .unwrap()
    };

    let host = agent("issue-fix");
    assert_eq!(host.runner, Runner::Script);
    assert!(host.purpose.is_some(), "issue-fix has no job-purpose.md");
    assert_eq!(host.triggers, ["issue-fix-sandbox"]);

    let step = agent("issue-fix-sandbox");
    assert_eq!(step.runner, Runner::Sandbox);
    assert_eq!(step.entrypoint, Some(false));
    let plan = step.plan.as_ref().unwrap();
    assert_eq!(plan.inputs, ["context.md"]);
    assert_eq!(plan.repo, "{{repo}}");
    plan.validate(&step.params).unwrap();
    // Every param the host step passes on is one the sandbox step declares.
    let names = |a: &agent_core::types::AgentSpec| {
        a.params.iter().map(|p| p.name.clone()).collect::<Vec<_>>()
    };
    assert_eq!(names(host), names(step));
}

#[test]
fn nothing_in_the_example_names_a_real_user_path_or_bare_agentctl() {
    for file in walk(&examples().join("sandboxed")) {
        let text = std::fs::read_to_string(&file).unwrap();
        for bad in ["/Users/", "/home/", "agentctl"] {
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

/// Fake `gh` (prints the issue, or fails with `$GH_FAIL`) and `beagle`
/// (`agent run` logged to `~/ctl.log`).
fn rig() -> Rig {
    let mut rig = Rig::new();
    rig.isolate(&["grep", "cat"]);
    rig.fake(
        "gh",
        r#"#!/bin/sh
[ -z "${GH_FAIL:-}" ] || { echo "$GH_FAIL" >&2; exit 1; }
echo "$*" >> "$HOME/gh.log"
printf '# Retry on 503\n\nhttps://github.com/acme/widgets/issues/12\n\nThe client gives up.\n'
"#,
    );
    rig.fake(
        "beagle",
        "#!/bin/sh\nshift 2\necho \"$*\" >> \"$HOME/ctl.log\"\n",
    );
    rig.set(
        "AGENTD_CTL",
        rig.path().join("bin/beagle agent").display().to_string(),
    );
    rig
}

#[test]
fn the_host_step_writes_context_md_and_starts_the_sandbox_step() {
    let mut rig = rig();
    rig.set("AGENTD_PARAM_REPO", "acme/widgets");
    rig.set("AGENTD_PARAM_ISSUE", "12");
    let out = rig.run_in("sandboxed", "issue-fix.sh", "issue-fix");
    assert!(out.ok, "{}", out.stderr);
    let context = std::fs::read_to_string(out.data.join("context.md")).unwrap();
    assert!(context.starts_with("# Retry on 503\n"), "{context}");
    let gh = std::fs::read_to_string(rig.path().join("gh.log")).unwrap();
    assert!(gh.starts_with("issue view 12 --repo acme/widgets"), "{gh}");
    let ctl = std::fs::read_to_string(rig.path().join("ctl.log")).unwrap();
    assert_eq!(
        ctl.trim(),
        "sandboxed/issue-fix-sandbox --parent issue-fix-1 --param repo=acme/widgets --param issue=12"
    );
}

#[test]
fn bad_params_and_an_unreadable_issue_stop_before_the_sandbox() {
    for (repo, issue, says) in [
        ("acme", "12", "repo must be owner/name"),
        ("acme/widgets", "#12", "issue must be an issue number"),
    ] {
        let mut rig = rig();
        rig.set("AGENTD_PARAM_REPO", repo);
        rig.set("AGENTD_PARAM_ISSUE", issue);
        let out = rig.run_in("sandboxed", "issue-fix.sh", "issue-fix");
        assert!(!out.ok);
        assert!(out.notify.unwrap().contains(says), "{says}");
        assert!(!rig.path().join("ctl.log").exists());
    }
    let mut rig = rig();
    rig.set("AGENTD_PARAM_ISSUE", "12");
    rig.set("GH_FAIL", "HTTP 404: Not Found");
    let out = rig.run_in("sandboxed", "issue-fix.sh", "issue-fix");
    assert!(!out.ok);
    let notify = out.notify.unwrap();
    assert!(
        notify.contains("could not read acme/widgets#12"),
        "{notify}"
    );
    assert!(notify.contains("404"), "{notify}");
    assert!(!rig.path().join("ctl.log").exists());
}
