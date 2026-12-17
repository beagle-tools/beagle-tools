//! A waiting task's pull request, watched for the manager: when the PR a
//! lead waits on merges or goes green, the manager hears it in the next
//! `[crew] status:` line (`reports.rs`), so a waiting lead isn't left
//! waiting on something already done.
//!
//! ```text
//! every live check: each lead project's task in `waiting`
//!   ─▶ log.md: its newest `` `<task>` waiting: <reason> `` ─▶ first `PR #<n>`
//!   ─▶ asked about in the last ASK_EVERY? skip
//!   ─▶ gh pr view <n> --repo <lead's origin> --json state,mergedAt,statusCheckRollup
//!      (as the repo's gh_user, captured; an error is one log line, nothing more)
//!   ─▶ MERGED ─▶ "<p> <task>: PR #<n> is merged"   (never asked about again)
//!      every check SUCCESS|SKIPPED|NEUTRAL (≥ 1) ─▶ "<p> <task>: PR #<n> is green"
//! each (project, PR, merged|green) is told once
//! ```

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::lead::gh_user::with_token;
use crate::lead::Crew;
use crate::ports::ScoutRow;
use crate::repo_rules;
use crate::status::{log, LOG_TAIL};

/// How often one project's PR is asked about, at most.
pub const ASK_EVERY: i64 = 5 * 60;

/// What a PR turned into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum State {
    Green,
    Merged,
}

impl State {
    fn word(self) -> &'static str {
        match self {
            Self::Green => "green",
            Self::Merged => "merged",
        }
    }
}

/// When each PR was last asked about, and what was told.
#[derive(Debug, Default)]
pub struct PrStates {
    asked: BTreeMap<(String, u64), i64>,
    told: BTreeSet<(String, u64, State)>,
}

impl PrStates {
    /// The items to tell the manager, and the watcher's log lines (one
    /// per failed ask), for the waiting tasks of `leads` in `rows`.
    pub fn check(
        &mut self,
        crew: &Crew<'_>,
        rows: &[ScoutRow],
        leads: &BTreeSet<String>,
        now: i64,
    ) -> (Vec<String>, Vec<String>) {
        let (mut items, mut errors) = (Vec::new(), Vec::new());
        let waiting = rows
            .iter()
            .filter(|r| leads.contains(&r.id) && !r.is_closed() && !r.waiting.is_empty());
        for row in waiting {
            let lines = log::tail(&row.dir.join("log.md"), LOG_TAIL);
            for task in &row.waiting {
                let Some(pr) = log::wait_reason(&lines, task).and_then(pr_number) else {
                    continue;
                };
                let project = row.id.clone();
                if self.told.contains(&(project.clone(), pr, State::Merged))
                    || self
                        .asked
                        .get(&(project.clone(), pr))
                        .is_some_and(|at| now - at < ASK_EVERY)
                {
                    continue;
                }
                self.asked.insert((project.clone(), pr), now);
                match ask(crew, &project, pr) {
                    Ok(Some(state)) => {
                        if self.told.insert((project.clone(), pr, state)) {
                            items.push(format!("{project} {task}: PR #{pr} is {}", state.word()));
                        }
                    }
                    Ok(None) => {}
                    Err(e) => errors.push(format!("pr state: {project} PR #{pr}: {e}")),
                }
            }
        }
        (items, errors)
    }
}

/// The number after the first `PR #` followed by digits.
fn pr_number(reason: &str) -> Option<u64> {
    reason.match_indices("PR #").find_map(|(i, m)| {
        let rest = &reason[i + m.len()..];
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        rest[..end].parse().ok()
    })
}

/// PR `pr` in `project`'s lead's repo, asked as that repo's login:
/// merged, green, or neither (`None`).
fn ask(crew: &Crew<'_>, project: &str, pr: u64) -> Result<Option<State>, String> {
    let dir = crew
        .state
        .read_lead(project)?
        .map(|r| r.dir)
        .ok_or("no lead record")?;
    let repo = repo_rules::origin(&dir).ok_or("its folder has no GitHub `origin`")?;
    let token = crew.repo_login(&repo)?;
    let argv = vec![
        crew.gh_program(token.as_ref()),
        "pr".to_owned(),
        "view".to_owned(),
        pr.to_string(),
        "--repo".to_owned(),
        repo,
        "--json".to_owned(),
        "state,mergedAt,statusCheckRollup".to_owned(),
    ];
    let run = crew.host.run_gh(&with_token(argv, token), true)?;
    if run.code != 0 {
        let why = run.stderr.lines().map(str::trim).find(|l| !l.is_empty());
        return Err(crate::names::clean(
            why.unwrap_or(&format!("gh exited {}", run.code)),
            200,
        ));
    }
    let v: Value = serde_json::from_str(&run.stdout).map_err(|e| format!("gh's JSON: {e}"))?;
    Ok(state_of(&v))
}

/// Merged; else green when there is a check and every one passed
/// (a check run's `conclusion`, a status context's `state`).
fn state_of(v: &Value) -> Option<State> {
    if v["state"] == "MERGED" {
        return Some(State::Merged);
    }
    let checks = v["statusCheckRollup"].as_array()?;
    let passed = |c: &Value| {
        let word = c["conclusion"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| c["state"].as_str());
        matches!(word, Some("SUCCESS" | "SKIPPED" | "NEUTRAL"))
    };
    (!checks.is_empty() && checks.iter().all(passed)).then_some(State::Green)
}
