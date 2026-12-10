//! The prompt for one round: the rules, the budget left, the plan, the
//! latest checkpoint and any note from the runner (a done claim whose
//! checks failed). It goes to `claude -p` on stdin.

use std::fmt::Write as _;
use std::time::Duration;

use super::engine::{OUT, PLAN, SCOUT, WORK};

/// What one round's prompt is made of.
#[derive(Debug, Clone)]
pub(crate) struct Inputs<'a> {
    pub id: &'a str,
    /// This round, from 1.
    pub round: u32,
    pub max_rounds: u32,
    pub usd_left: f64,
    pub time_left: Duration,
    pub plan: &'a str,
    /// The latest checkpoint, `None` before the first one.
    pub checkpoint: Option<&'a str>,
    /// What the runner wants the agent to know first.
    pub note: Option<&'a str>,
}

/// The prompt text.
pub(crate) fn build(r: &Inputs<'_>) -> String {
    let id = r.id;
    let mut p = format!(
        "You are the agent in sandbox `{id}`: a locked container working through one plan, one \
         step per round. This is round {round} of at most {max}. Left: about {mins} minutes and \
         ${usd:.2} of estimated spend.\n\n",
        round = r.round,
        max = r.max_rounds,
        mins = r.time_left.as_secs() / 60,
        usd = r.usd_left,
    );
    let _ = write!(
        p,
        "## Rules\n\n\
         1. Do one step of the plan this round: the first item under `## Next` in your checkpoint, \
         or the plan's first step if there is no checkpoint. Then end your turn; the runner starts \
         the next round.\n\
         2. The repo is cloned in `{WORK}` on the plan's base branch. Work on branches \
         `sandbox/{id}/NN-<slug>` named after the plan's `## PRs` lines, commit as you go, push only \
         those branches and open pull requests only as drafts (`gh pr create --draft`).\n\
         3. Before ending the round, write `{OUT}/checkpoint.md` with TOML frontmatter (`sandbox`, \
         `iteration`, `branch`, `head`) and the headings `## Done`, `## In progress`, \
         `## Blocked by`, `## Next`, `## Learned`. The next round starts from it and nothing else.\n\
         4. Append one JSON line per finished step to `{OUT}/progress.jsonl`: \
         `{{\"time\": \"<RFC 3339>\", \"round\": {round}, \"summary\": \"<one line>\"}}`.\n\
         5. When every `## Done when` item holds, write `{OUT}/stop.json` as \
         `{{\"reason\": \"done\", \"summary\": \"<what holds, with evidence>\"}}` and end your turn. \
         The runner then runs each Done-when command (an item that is one `code span`) in `{WORK}`; \
         if one fails, you get its output next round.\n\
         6. When you can't go on, write `{OUT}/stop.json` with `\"reason\": \"agent_blocked\"` (a \
         decision you need, a `## Stop when` condition, something out of reach) or \
         `\"blocked_auth\"` (a credential fails: 401, 403, expired), a `summary` with the exact \
         error, write your checkpoint, and end your turn. Don't retry a dead credential.\n\
         7. If a command is refused and the message says the run stops, write your checkpoint and \
         end your turn. Never try to get around the proxy, the command policy or these rules.\n\
         8. The plan is also at `{PLAN}`. `{SCOUT}` is this sandbox's own scout store.\n\n",
        round = r.round,
    );
    if let Some(note) = r.note {
        let _ = write!(p, "## Note from the runner\n\n{}\n\n", note.trim_end());
    }
    let _ = write!(p, "## The plan\n\n{}\n\n", r.plan.trim_end());
    match r.checkpoint {
        Some(c) => {
            let _ = write!(p, "## Your latest checkpoint\n\n{}\n", c.trim_end());
        }
        None => p.push_str("## Your latest checkpoint\n\nNone yet: this is the first round.\n"),
    }
    p
}
