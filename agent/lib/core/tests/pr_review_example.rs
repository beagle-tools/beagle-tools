//! The `examples/pr-review` project: its manifests load as a gated job with
//! a read-only reviewer, the prompt names the three outcomes, and the gate
//! queues, claims and starts reviewers the right way against a fake
//! `beagle`.

#![allow(clippy::unwrap_used)]

mod common;

use common::{examples, Outcome, Rig};

#[test]
fn pr_review_loads_as_a_gated_job_with_a_read_only_reviewer() {
    let out = agent_core::manifest::load_root(&examples()).unwrap();
    let issues: Vec<_> = out
        .issues
        .iter()
        .filter(|i| i.path.components().any(|c| c.as_os_str() == "pr-review"))
        .collect();
    assert!(issues.is_empty(), "{issues:?}");
    let agent = |name: &str| {
        out.agents
            .iter()
            .find(|a| a.project == "pr-review" && a.name == name)
            .unwrap()
    };

    let gate = agent("pr-review");
    assert!(gate.purpose.is_some(), "pr-review has no job-purpose.md");
    assert_eq!(gate.triggers, ["pr-reviewer"]);
    assert_eq!(gate.params.len(), 1);
    assert_eq!(gate.params[0].name, "pr");
    assert!(!gate.params[0].required);

    let reviewer = agent("pr-reviewer");
    assert_eq!(reviewer.entrypoint, Some(false));
    assert!(!reviewer.allow_github_writes);
    let allowed = reviewer.allowed_tools.as_deref().unwrap();
    assert!(
        allowed.iter().any(|t| t == "Bash(beagle tandem:*)"),
        "{allowed:?}"
    );
    for tool in allowed {
        assert!(
            !tool.contains("gh") && !tool.contains("git") && !tool.starts_with("Write"),
            "the reviewer stays read-only: {tool}"
        );
        if let Some(cmd) = tool.strip_prefix("Bash(") {
            assert!(cmd.starts_with("beagle tandem"), "unexpected Bash: {tool}");
        }
    }
}

#[test]
fn the_prompt_names_the_three_outcomes_and_the_severity_order() {
    let prompt =
        std::fs::read_to_string(examples().join("pr-review/prompts/pr-reviewer.md")).unwrap();
    for want in [
        "LGTM",
        "Mergeable with comments",
        "Unmergeable",
        "`mergeable`",
        "`mergeable-with-suggestions`",
        "`mergeable-with-unknowns`",
        "`not-mergeable`",
        "`info` < `suggestion` < `issue` < `blocker`",
        "beagle tandem ingest",
    ] {
        assert!(prompt.contains(want), "the prompt is missing {want:?}");
    }
}

#[test]
fn nothing_in_the_example_names_a_real_user_path_or_bare_agentctl() {
    let dir = examples().join("pr-review");
    for file in walk(&dir) {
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

/// A rig with only a fake `beagle` on PATH, plus the system tools the gate
/// and the fake use. The queue is `~/queue`, one `owner/repo#n` per line,
/// oldest first; a line `! owner/repo#n` cannot be fetched. `tandem add`
/// appends to it and to `~/add.log`; `tandem claim` pops it the way the
/// real one does; `tandem fail` and `agent run` are recorded in
/// `~/fail.log` and `~/ctl.log` (`agent run` exits `$RUN_EXIT`).
fn rig() -> Rig {
    let mut rig = Rig::new();
    rig.isolate(&["grep", "sed", "tail", "head", "cat", "mkdir", "mv"]);
    rig.fake(
        "beagle",
        r#"#!/bin/sh
q="$HOME/queue"
case "$1 $2" in
    "tandem add") shift 2; echo "$*" >> "$HOME/add.log"; echo "$1" >> "$q" ;;
    "tandem claim")
        out=$4
        while [ -s "$q" ]; do
            pr=$(head -n 1 "$q")
            tail -n +2 "$q" > "$q.new"; mv "$q.new" "$q"
            case "$pr" in
                "! "*) echo "could not fetch ${pr#! }: not found" >&2; continue ;;
            esac
            n=$(( $(cat "$HOME/claims" 2>/dev/null || echo 0) + 1 ))
            echo "$n" > "$HOME/claims"
            mkdir -p "$out"
            echo "run-$n $out/context.md"
            echo "claimed $pr" >&2
            exit 0
        done ;;
    "tandem fail") shift 2; echo "$*" >> "$HOME/fail.log" ;;
    "agent run") shift 2; echo "$*" >> "$HOME/ctl.log"; exit "${RUN_EXIT:-0}" ;;
    *) exit 2 ;;
esac
"#,
    );
    rig
}

fn queue(rig: &Rig, prs: &[&str]) {
    let mut body = prs.join("\n");
    body.push('\n');
    std::fs::write(rig.path().join("queue"), body).unwrap();
}

fn gate(rig: &mut Rig) -> Outcome {
    rig.run_in("pr-review", "pr-review-gate.sh", "pr-review")
}

fn log(rig: &Rig, name: &str) -> Option<String> {
    std::fs::read_to_string(rig.path().join(name)).ok()
}

/// The `agent run` line the gate writes for claim `n` of run `gate_run`.
fn started(out: &Outcome, gate_run: &str, n: usize) -> String {
    format!(
        "pr-review/pr-reviewer --parent {gate_run} --param run=run-{n} --param context={}/review-{n}/context.md\n",
        out.data.display()
    )
}

#[test]
fn a_named_pr_is_queued_without_a_kick_claimed_and_reviewed() {
    let mut rig = rig();
    rig.set("AGENTD_PARAM_PR", "https://github.com/acme/widgets/pull/12");
    let out = gate(&mut rig);
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    assert_eq!(
        log(&rig, "add.log").as_deref(),
        Some("acme/widgets#12 --by pr-review --no-kick\n")
    );
    assert_eq!(log(&rig, "ctl.log"), Some(started(&out, "pr-review-1", 1)));
    assert!(out.stdout.contains("reviewer started for acme/widgets#12"));
    assert_eq!(out.notify, None);
}

#[test]
fn older_queued_prs_are_claimed_first_and_each_gets_a_reviewer() {
    let mut rig = rig();
    queue(&rig, &["acme/gears#3"]);
    rig.set("AGENTD_PARAM_PR", "acme/widgets#12");
    let out = gate(&mut rig);
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    let want = started(&out, "pr-review-1", 1) + &started(&out, "pr-review-1", 2);
    assert_eq!(log(&rig, "ctl.log"), Some(want));
}

#[test]
fn an_empty_queue_exits_cleanly_without_a_reviewer() {
    let mut rig = rig();
    let out = gate(&mut rig);
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    assert!(
        out.stdout.contains("started 0 reviewer(s)"),
        "{}",
        out.stdout
    );
    assert_eq!(log(&rig, "add.log"), None, "no pr, nothing to add");
    assert_eq!(log(&rig, "ctl.log"), None);
    assert_eq!(out.notify, None);
}

#[test]
fn without_a_pr_the_queue_is_drained() {
    let mut rig = rig();
    queue(&rig, &["acme/gears#3", "acme/widgets#12"]);
    let out = gate(&mut rig);
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    let want = started(&out, "pr-review-1", 1) + &started(&out, "pr-review-1", 2);
    assert_eq!(log(&rig, "ctl.log"), Some(want));
}

#[test]
fn a_pr_taken_by_another_reviewer_exits_cleanly() {
    let mut rig = rig();
    // Simulates a concurrent reviewer: the add lands, but the queue is
    // empty by the time this gate claims.
    rig.fake(
        "beagle",
        "#!/bin/sh\ncase \"$1 $2\" in \"tandem add\") ;; \"tandem claim\") ;; *) exit 2 ;; esac\n",
    );
    rig.set("AGENTD_PARAM_PR", "acme/widgets#12");
    let out = gate(&mut rig);
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    assert!(out.stdout.contains("claimed by another reviewer"));
}

/// Runs the gate and expects it to stop saying `why`.
fn stops(rig: &mut Rig, why: &str) -> Outcome {
    let out = gate(rig);
    assert_eq!(out.code, Some(1), "{}{}", out.stdout, out.stderr);
    let notify = out.notify.clone().unwrap_or_default();
    assert!(notify.contains(why), "notify.txt: {notify}");
    assert!(out.stderr.contains(why), "{}", out.stderr);
    out
}

#[test]
fn a_named_pr_that_cannot_be_fetched_stops_the_gate() {
    let mut rig = rig();
    queue(&rig, &["! acme/widgets#12"]);
    rig.fake(
        "beagle",
        &std::fs::read_to_string(rig.path().join("bin/beagle"))
            .unwrap()
            .replace("echo \"$1\" >> \"$q\"", ":"),
    );
    rig.set("AGENTD_PARAM_PR", "acme/widgets#12");
    stops(&mut rig, "could not fetch acme/widgets#12");
    assert_eq!(log(&rig, "ctl.log"), None);
}

#[test]
fn a_reviewer_that_will_not_start_fails_the_run() {
    let mut rig = rig();
    rig.set("AGENTD_PARAM_PR", "acme/widgets#12");
    rig.set("RUN_EXIT", "1");
    stops(&mut rig, "could not start the reviewer for acme/widgets#12");
    assert_eq!(
        log(&rig, "fail.log").as_deref(),
        Some("--run run-1 --error could not start the reviewer\n")
    );
}

#[test]
fn a_malformed_pr_is_refused_before_anything_is_queued() {
    for bad in [
        "42",
        "acme/widgets",
        "https://example.com/acme/widgets/pull/12",
        "a/b#1; rm -rf ~",
    ] {
        let mut rig = rig();
        rig.set("AGENTD_PARAM_PR", bad);
        stops(&mut rig, "pr must be a PR URL or owner/repo#n");
        assert_eq!(log(&rig, "add.log"), None, "{bad} was queued");
    }
}

#[test]
fn missing_beagle_stops_the_gate() {
    let mut rig = rig();
    std::fs::remove_file(rig.path().join("bin/beagle")).unwrap();
    stops(&mut rig, "beagle is not on PATH");
}
