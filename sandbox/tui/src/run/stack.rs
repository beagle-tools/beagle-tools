//! The stack of draft PRs at a stop: what `sbx-pr` (in the image, built
//! from `sandbox/lib/policy`) recorded in `out/stack.json`, checked, for
//! `state.json`, the checkpoint's `prs`/`stack` and the `done` push.
//!
//! ```text
//! sbx-pr open ─▶ out/stack.json ─▶ read (this repo's PR URLs only, stack order)
//!   ─▶ state.json `stack`  ─▶ checkpoint `prs = [101, 102]`, `stack = ["https://…/101", …]`
//! ```
//!
//! `out/` is the agent's to write, so nothing here is trusted beyond its
//! shape: a URL must be this repo's pull request and the branch the one
//! the plan gives that PR (`sandbox/<id>/NN-slug` unless the plan names
//! its own, `beagle_sandbox_policy::branches`).

use std::fs;
use std::path::Path;

use beagle_sandbox_policy::stack::Plan;
use serde::{Deserialize, Serialize};

/// The file `sbx-pr` writes in `out/`.
pub(crate) const FILE: &str = "stack.json";
/// Bigger than any real stack; anything larger is ignored.
const MAX_BYTES: u64 = 256 * 1024;
const MAX_PRS: usize = 99;

/// One opened draft PR of the stack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StackPr {
    /// The plan's `NN-slug`.
    pub name: String,
    /// `sandbox/<id>/NN-slug`, or the branch the plan names for it.
    pub branch: String,
    pub number: u64,
    pub url: String,
}

/// The opened PRs in `out/stack.json`, in stack order; empty when there
/// is no file or nothing in it passes. The plan is the run folder's
/// `plan.md`, next to `out/`.
pub(crate) fn read(out: &Path, id: &str, repo: &str) -> Vec<StackPr> {
    let path = out.join(FILE);
    let small =
        fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file() && m.len() <= MAX_BYTES);
    if !small {
        return Vec::new();
    }
    let Ok(text) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let plan = out
        .parent()
        .and_then(|root| fs::read_to_string(root.join("plan.md")).ok())
        .and_then(|t| Plan::parse(&t).ok());
    parse_for(&text, id, repo, plan.as_ref())
}

/// The checked PRs of a `stack.json` text, for a plan with the default
/// branches.
#[cfg(test)]
pub(crate) fn parse(text: &str, id: &str, repo: &str) -> Vec<StackPr> {
    parse_for(text, id, repo, None)
}

/// The branch PR `name` must be on: the one the plan names for it, else
/// the sandbox's own `sandbox/<id>/<name>`.
fn expected_branch(plan: Option<&Plan>, id: &str, name: &str) -> String {
    plan.and_then(|p| p.branch_of(id, name))
        .unwrap_or_else(|| format!("sandbox/{id}/{name}"))
}

/// The checked PRs of a `stack.json` text, against `plan`'s branches.
pub(crate) fn parse_for(text: &str, id: &str, repo: &str, plan: Option<&Plan>) -> Vec<StackPr> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    if v.get("sandbox").and_then(|s| s.as_str()) != Some(id) {
        return Vec::new();
    }
    let prefix = format!("https://github.com/{repo}/pull/");
    let mut prs: Vec<StackPr> = Vec::new();
    for p in v
        .get("prs")
        .and_then(|p| p.as_array())
        .into_iter()
        .flatten()
    {
        let s = |k: &str| p.get(k).and_then(|x| x.as_str()).unwrap_or_default();
        let (name, url) = (s("name"), s("url"));
        let Some(number) = p.get("number").and_then(serde_json::Value::as_u64) else {
            continue;
        };
        let expected = expected_branch(plan, id, name);
        let named = valid_name(name) && s("branch") == expected;
        let linked = url.strip_prefix(&prefix) == Some(number.to_string().as_str());
        if named && linked && number > 0 && !prs.iter().any(|q| q.name == name) {
            prs.push(StackPr {
                name: name.to_owned(),
                branch: expected,
                number,
                url: url.to_owned(),
            });
        }
        if prs.len() == MAX_PRS {
            break;
        }
    }
    prs.sort_by(|a, b| a.name.cmp(&b.name));
    prs
}

/// `NN-slug`.
fn valid_name(name: &str) -> bool {
    name.split_once('-').is_some_and(|(nn, slug)| {
        nn.len() == 2
            && nn.chars().all(|c| c.is_ascii_digit())
            && !slug.is_empty()
            && slug
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    })
}

/// A line for the log and the checkpoint's `## In progress`.
pub(crate) fn summary(prs: &[StackPr]) -> String {
    match prs {
        [] => "No draft PRs opened yet.".to_owned(),
        [one] => format!("1 draft PR: {}", one.url),
        many => format!(
            "{} stacked draft PRs: {}",
            many.len(),
            many.iter()
                .map(|p| p.url.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

    use super::*;

    const GOOD: &str = r#"{
  "sandbox": "x-1a2b",
  "base": "main",
  "prs": [
    {"name": "02-b", "branch": "sandbox/x-1a2b/02-b", "base": "sandbox/x-1a2b/01-a", "base_sha": null, "number": 102, "url": "https://github.com/acme/widgets/pull/102"},
    {"name": "01-a", "branch": "sandbox/x-1a2b/01-a", "base": "main", "base_sha": "abc", "number": 101, "url": "https://github.com/acme/widgets/pull/101"},
    {"name": "03-c", "branch": "sandbox/x-1a2b/03-c", "base": "sandbox/x-1a2b/02-b", "base_sha": null, "number": null, "url": null}
  ]
}"#;

    #[test]
    fn reads_the_opened_prs_in_stack_order() {
        let prs = parse(GOOD, "x-1a2b", "acme/widgets");
        let urls: Vec<&str> = prs.iter().map(|p| p.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://github.com/acme/widgets/pull/101",
                "https://github.com/acme/widgets/pull/102"
            ]
        );
        assert_eq!(prs[0].branch, "sandbox/x-1a2b/01-a");
        assert!(summary(&prs).starts_with("2 stacked draft PRs: https://"));
    }

    #[test]
    fn drops_what_isnt_this_sandboxs_or_this_repos() {
        assert_eq!(parse(GOOD, "other-0000", "acme/widgets").len(), 0);
        assert_eq!(parse(GOOD, "x-1a2b", "acme/gadgets").len(), 0);
        let wrong_number = GOOD.replace("pull/101", "pull/999");
        assert_eq!(parse(&wrong_number, "x-1a2b", "acme/widgets").len(), 1);
        let other_branch = GOOD.replace(
            "sandbox/x-1a2b/01-a\", \"base\": \"main\"",
            "main\", \"base\": \"main\"",
        );
        assert_eq!(parse(&other_branch, "x-1a2b", "acme/widgets").len(), 1);
        let evil = GOOD.replace(
            "https://github.com/acme/widgets/pull/101",
            "https://evil.example/acme/widgets/pull/101",
        );
        assert_eq!(parse(&evil, "x-1a2b", "acme/widgets").len(), 1);
        assert_eq!(parse("not json", "x-1a2b", "acme/widgets").len(), 0);
        assert_eq!(summary(&[]), "No draft PRs opened yet.");
    }

    #[test]
    fn takes_the_branches_the_plan_names() {
        let plan = Plan::parse(
            &include_str!("../../../examples/plan.md")
                .replace("unit-tested\n", "unit-tested -> branch fix/retry-policy\n"),
        )
        .unwrap();
        let text = GOOD.replace("01-a", "01-retry-policy").replace(
            "sandbox/x-1a2b/01-retry-policy\", \"base\": \"main\"",
            "fix/retry-policy\", \"base\": \"main\"",
        );
        let prs = parse_for(&text, "x-1a2b", "acme/widgets", Some(&plan));
        assert_eq!(prs.len(), 2, "{prs:?}");
        assert_eq!(prs[0].branch, "fix/retry-policy");
        let elsewhere = text.replace("\"fix/retry-policy\"", "\"fix/other\"");
        assert_eq!(
            parse_for(&elsewhere, "x-1a2b", "acme/widgets", Some(&plan)).len(),
            1
        );
        let default = parse(&text, "x-1a2b", "acme/widgets");
        assert_eq!(
            default.len(),
            1,
            "without the plan only sandbox/ branches pass"
        );
        assert_eq!(default[0].name, "02-b");
    }

    #[test]
    fn reads_the_file_only_when_it_is_a_small_regular_file() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path(), "x-1a2b", "acme/widgets").len(), 0);
        fs::write(dir.path().join(FILE), GOOD).unwrap();
        assert_eq!(read(dir.path(), "x-1a2b", "acme/widgets").len(), 2);
        fs::write(dir.path().join(FILE), " ".repeat(300 * 1024)).unwrap();
        assert_eq!(read(dir.path(), "x-1a2b", "acme/widgets").len(), 0);
    }
}
