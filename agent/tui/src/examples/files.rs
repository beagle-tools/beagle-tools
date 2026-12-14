//! Every file under `agent/examples/`, compiled in so a brew install (no
//! checkout) can still install an example. `tests::embeds_every_file` fails
//! when a file on disk is missing here, so add new example files to this list.

/// `(path relative to agent/examples, contents)` pairs.
macro_rules! embed {
    ($($path:literal),* $(,)?) => {
        &[$(($path, include_str!(concat!("../../../examples/", $path)))),*]
    };
}

pub(super) const FILES: &[(&str, &str)] = embed![
    "baseline/agentd-watchdog.yaml",
    "baseline/branch-sweep.yaml",
    "baseline/daemon-version-check.yaml",
    "baseline/doctor-nightly.yaml",
    "baseline/jobs/agentd-watchdog/job-purpose.md",
    "baseline/jobs/branch-sweep/job-purpose.md",
    "baseline/jobs/daemon-version-check/job-purpose.md",
    "baseline/jobs/doctor-nightly/job-purpose.md",
    "baseline/jobs/worktree-vacuum/job-purpose.md",
    "baseline/project.yaml",
    "baseline/scripts/agentd-watchdog.sh",
    "baseline/scripts/branch-sweep.sh",
    "baseline/scripts/daemon-version-check.sh",
    "baseline/scripts/doctor-nightly.sh",
    "baseline/scripts/lib/repos.sh",
    "baseline/scripts/worktree-vacuum.sh",
    "baseline/worktree-vacuum.yaml",
    "demo/fanout.yaml",
    "demo/jobs/fanout/job-purpose.md",
    "demo/jobs/review-queue/job-purpose.md",
    "demo/jobs/writeup-stage/job-purpose.md",
    "demo/jobs/writeup/job-purpose.md",
    "demo/project.yaml",
    "demo/prompts/report.md",
    "demo/prompts/review-pr.md",
    "demo/report-claude.yaml",
    "demo/report-codex.yaml",
    "demo/review-pr.yaml",
    "demo/review-queue.yaml",
    "demo/scripts/fanout.sh",
    "demo/scripts/review-queue.sh",
    "demo/scripts/writeup-stage.sh",
    "demo/scripts/writeup.sh",
    "demo/writeup-stage.yaml",
    "demo/writeup.yaml",
    "pr-review/jobs/pr-review/job-purpose.md",
    "pr-review/pr-review.yaml",
    "pr-review/pr-reviewer.yaml",
    "pr-review/project.yaml",
    "pr-review/prompts/pr-reviewer.md",
    "pr-review/scripts/pr-review-gate.sh",
    "recap/jobs/recap/job-purpose.md",
    "recap/project.yaml",
    "recap/prompts/recap-write/00-recap.md",
    "recap/recap-write.yaml",
    "recap/recap.yaml",
    "recap/scripts/recap-gate.sh",
    "sandboxed/issue-fix-sandbox.yaml",
    "sandboxed/issue-fix.yaml",
    "sandboxed/jobs/issue-fix/job-purpose.md",
    "sandboxed/project.yaml",
    "sandboxed/prompts/issue-fix.md",
    "sandboxed/scripts/issue-fix.sh",
];
