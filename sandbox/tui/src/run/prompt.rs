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
         2. The repo is cloned in `{WORK}` on the plan's base branch. Deliver the work as a stack \
         of draft PRs, one per `## PRs` line of the plan, in order, with `sbx-pr`: \
         `sbx-pr start NN-slug` before working on a line (it branches `sandbox/{id}/NN-slug`, or \
         the branch the plan names for that line, from the previous line's branch, or from the base for the first; on an existing branch it just \
         checks it out), commit as you go, then `sbx-pr open` when the line's change is complete \
         (it pushes, opens the draft PR based on the previous branch and keeps the stack table in \
         every PR body). After changing an earlier branch (a fix, a review note), commit there and \
         run `sbx-pr restack`: it rebases the later branches and pushes them with \
         `--force-with-lease`. `sbx-pr status` shows the stack. Use it rather than raw \
         `git push`/`gh pr create`; never push other branches or open non-draft PRs.\n\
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
         `\"blocked_auth\"` (a credential fails: 401, 403 from the service itself, expired), a \
         `summary` with the exact error, write your checkpoint, and end your turn. Don't retry a \
         dead credential. A refusal by the proxy is not an auth failure: `CONNECT tunnel failed, \
         response 403`, `... from proxy after CONNECT`, a bare `Forbidden` after a URL (`Post \
         \"https://host/...\": Forbidden`), or `sbx-pr` saying the proxy refused a host. Retry it \
         once; if it is still refused, stop with `agent_blocked` naming the host, never \
         `blocked_auth`.\n\
         7. If a command is refused and the message says the run stops, write your checkpoint and \
         end your turn. Never try to get around the proxy, the command policy or these rules.\n\
         8. The plan is also at `{PLAN}`. Keep your scout project up to date as you go (below). \
         If it has a `## Decisions` section, each line answers a question asked before: follow \
         it and don't ask it again.\n\n",
        round = r.round,
    );
    scout_format(&mut p, id);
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

/// How to keep the scout project: there is no `beagle` in the image, so
/// the agent writes the files, and the host mirror
/// ([`super::mirror_check`]) leaves out anything that breaks this format.
fn scout_format(p: &mut String, id: &str) {
    let dir = format!("{SCOUT}/sandbox-{id}");
    let _ = write!(
        p,
        "## Your scout project\n\n\
         `{dir}/` shows a person your progress: the host copies it into their scout store. There \
         is no `beagle` command here, so write the files yourself, exactly in this format; a file \
         that breaks it is left out of the copy.\n\n\
         - `project.md` was made by the runner. Keep its frontmatter as it is.\n\
         - `tasks/NN-slug.md`: one file per plan step, `NN` from `01` in plan order, the slug of \
         lowercase letters, digits and hyphens. The file opens with TOML between `+++` lines and \
         only these keys:\n\n\
         \x20 ```toml\n\
         \x20 title = \"<the step, one line>\"\n\
         \x20 status = \"todo\"  # todo | working | waiting | blocked | done | skipped\n\
         \x20 created = \"2026-12-10T10:00:00Z\"  # RFC 3339, quoted\n\
         \x20 updated = \"2026-12-10T10:30:00Z\"  # optional\n\
         \x20 ```\n\n\
         \x20 Then Markdown: `## Steps` (a `- [ ]` list) and `## Outcome`. Create the files in \
         your first round. Set the step you work on to `working`, and to `done` or `blocked` \
         before you end the round.\n\
         - `log.md`: append one line per thing done, \
         `- **YYYY-MM-DD HH:MM UTC** `NN-slug` <what happened>`.\n\n\
         No other files, no symlinks, each file under 256 KiB.\n\n"
    );
}
