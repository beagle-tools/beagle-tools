//! The `plan:` block of a `runner: sandbox` agent: what agentd writes into
//! the `beagle sandbox` plan it starts for each run.
//!
//! The manifest holds the plan's parts as data; the daemon renders them as
//! the sandbox's Markdown plan at spawn time (`agentd`'s `sandbox::plan`),
//! after filling in `{{param}}` placeholders from the run's params. This
//! module checks what can be checked when the manifest loads, so a broken
//! plan is reported by `apply` rather than at 3am by a failed run.

use serde::{Deserialize, Serialize};

use crate::params::ParamSpec;

mod fields;
use crate::types::{Isolation, Runner};
use fields::{check_branch, check_input, is_author};
pub use fields::{is_login, is_repo};

/// The toolchains the sandbox's toolchains image offers today. A newer
/// sandbox may add more; `beagle sandbox plan check` has the final word.
const TOOLCHAINS: &[&str] = &["rust", "python", "go", "terraform", "pnpm"];

/// The levels `claude --effort` accepts, as the sandbox's frontmatter does.
const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// Largest input file inlined into the plan, in bytes.
pub const INPUT_MAX_BYTES: u64 = 64 * 1024;

/// A sandboxed step's plan, as the manifest writes it. Every text field may
/// use `{{name}}` for a run param.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SandboxPlan {
    /// The plan's title (the sandbox id's slug). Defaults to the agent name;
    /// agentd writes it as a plan name (lowercase, `-`, at most 40).
    #[serde(default)]
    pub title: Option<String>,
    /// `owner/name` of the one repo the run works in.
    pub repo: String,
    /// The branch PRs are based on.
    #[serde(default = "default_base")]
    pub base: String,
    /// One paragraph: what should exist when the run is done.
    pub goal: String,
    /// Extra `## Context` lines, before the prompt and the inputs.
    #[serde(default)]
    pub context: Vec<String>,
    /// The `## Done when` checklist. An item that is one code span is a
    /// command the sandbox runs itself before it accepts "done".
    pub done_when: Vec<String>,
    /// `## May`: extra things the agent may do.
    #[serde(default)]
    pub may: Vec<String>,
    /// `## May not`: extra limits.
    #[serde(default)]
    pub may_not: Vec<String>,
    /// `## Stop when`: cases where it stops and asks (`agent_blocked`).
    #[serde(default)]
    pub stop_when: Vec<String>,
    /// `## PRs`: the stack, `01-slug: what it holds`, in order; an entry
    /// may name its own branch (`{pr: ..., branch: ...}`).
    pub prs: Vec<PrEntry>,
    /// `## Network`: hosts beyond the sandbox's defaults.
    #[serde(default)]
    pub network: Vec<String>,
    /// `## Budget`, e.g. `2h, 15 iterations, $10`. Default: the sandbox's.
    #[serde(default)]
    pub budget: Option<String>,
    /// Run in the browser image (Playwright + Chromium).
    #[serde(default)]
    pub browser: bool,
    /// Toolchains the run needs (`rust`, `python`, …).
    #[serde(default)]
    pub toolchains: Vec<String>,
    /// Claude Code's `--effort` for every round.
    #[serde(default)]
    pub effort: Option<String>,
    /// Which stored GitHub login the run uses, on a sandbox that keeps
    /// several. `None` = the sandbox's default login (or its GitHub App).
    #[serde(default)]
    pub login: Option<String>,
    /// Stack branches are `<branch_prefix>/NN-slug` instead of the
    /// sandbox's `sandbox/<id>/NN-slug`.
    #[serde(default)]
    pub branch_prefix: Option<String>,
    /// Who the run's commits are by, `Name <email>`. Default: the login's
    /// GitHub profile name and noreply email.
    #[serde(default)]
    pub author: Option<String>,
    /// Files the step before this one wrote to its data dir
    /// (`$AGENTD_PARENT_DATA_DIR`), inlined into `## Context`. This is how
    /// tracker or MCP data fetched on the host reaches the sandbox, which
    /// has no MCP servers and no tokens for them.
    #[serde(default)]
    pub inputs: Vec<String>,
}

/// One `plan.prs` entry: a line `01-slug: what it holds`, or that line
/// with the branch its PR goes on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PrEntry {
    /// `01-slug: what it holds`, on the default branch.
    Line(String),
    /// `{pr: "01-slug: what it holds", branch: "fix/retry"}`.
    Named(NamedPr),
}

/// A `plan.prs` entry that names its own branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamedPr {
    /// `01-slug: what it holds`.
    pub pr: String,
    /// The branch the PR goes on, instead of the prefix or the default.
    pub branch: String,
}

impl PrEntry {
    /// The `01-slug: what it holds` line.
    pub fn line(&self) -> &str {
        match self {
            Self::Line(l) => l,
            Self::Named(n) => &n.pr,
        }
    }

    /// The branch it names, if any.
    pub fn branch(&self) -> Option<&str> {
        match self {
            Self::Line(_) => None,
            Self::Named(n) => Some(&n.branch),
        }
    }
}

impl From<&str> for PrEntry {
    fn from(line: &str) -> Self {
        Self::Line(line.to_owned())
    }
}

/// `timeout_minutes` when the manifest gives none: 30 for most runners,
/// 5 hours for a sandbox, whose default budget is 4 hours of wall clock
/// plus its checkpoint, WIP push and teardown.
pub fn default_timeout(runner: Runner) -> u64 {
    match runner {
        Runner::Sandbox => 300,
        Runner::Claude | Runner::Codex | Runner::Script => 30,
    }
}

/// The runner/plan pairing a manifest must keep: `runner: sandbox` needs a
/// valid `plan:` and runs in no worktree (the sandbox clones the repo
/// itself); every other runner takes no `plan:`.
pub(crate) fn check_agent(
    runner: Runner,
    plan: Option<&SandboxPlan>,
    isolation: Isolation,
    params: &[ParamSpec],
) -> Result<(), String> {
    match (runner, plan) {
        (Runner::Sandbox, None) => Err("runner: sandbox requires a plan: block".to_owned()),
        (Runner::Sandbox, Some(_)) if isolation != Isolation::None => {
            Err("runner: sandbox takes no isolation (the sandbox clones the repo)".to_owned())
        }
        (Runner::Sandbox, Some(plan)) => plan.validate(params),
        (_, Some(_)) => Err("plan: is only for runner: sandbox".to_owned()),
        (_, None) => Ok(()),
    }
}

fn default_base() -> String {
    "main".to_owned()
}

impl SandboxPlan {
    /// Every text field, for placeholder checks and substitution.
    fn texts(&self) -> Vec<&str> {
        let mut all: Vec<&str> = vec![&self.repo, &self.base, &self.goal];
        all.extend(self.title.as_deref());
        all.extend(self.budget.as_deref());
        all.extend(self.login.as_deref());
        all.extend(self.branch_prefix.as_deref());
        all.extend(self.author.as_deref());
        for pr in &self.prs {
            all.push(pr.line());
            all.extend(pr.branch());
        }
        for list in [
            &self.context,
            &self.done_when,
            &self.may,
            &self.may_not,
            &self.stop_when,
            &self.network,
            &self.inputs,
        ] {
            all.extend(list.iter().map(String::as_str));
        }
        all
    }

    /// What is wrong with the plan, checked when the manifest loads.
    /// `params` are the agent's declared params: once it declares any, a
    /// `{{name}}` must be one of them.
    pub fn validate(&self, params: &[ParamSpec]) -> Result<(), String> {
        let non_empty = [
            ("repo", self.repo.trim()),
            ("base", self.base.trim()),
            ("goal", self.goal.trim()),
        ];
        for (field, value) in non_empty {
            if value.is_empty() {
                return Err(format!("plan.{field} must not be empty"));
            }
        }
        if !self.repo.contains("{{") && !is_repo(&self.repo) {
            return Err(format!(
                "plan.repo must be owner/name (or use a {{{{param}}}}), got {:?}",
                self.repo
            ));
        }
        if self.done_when.iter().all(|d| d.trim().is_empty()) {
            return Err("plan.done_when needs at least one item".to_owned());
        }
        self.validate_prs()?;
        for name in &self.toolchains {
            if !TOOLCHAINS.contains(&name.as_str()) {
                return Err(format!(
                    "plan.toolchains: unknown {name:?}; one of {}",
                    TOOLCHAINS.join(", ")
                ));
            }
        }
        if let Some(effort) = &self.effort {
            if !EFFORTS.contains(&effort.as_str()) {
                return Err(format!(
                    "plan.effort: unknown {effort:?}; one of {}",
                    EFFORTS.join(", ")
                ));
            }
        }
        if let Some(login) = &self.login {
            if !login.contains("{{") && !is_login(login) {
                return Err(format!("plan.login is not a GitHub login: {login:?}"));
            }
        }
        if let Some(author) = &self.author {
            if !author.contains("{{") && !is_author(author) {
                return Err(format!(
                    "plan.author must be \"Name <email>\", got {author:?}"
                ));
            }
        }
        if let Some(prefix) = &self.branch_prefix {
            check_branch("plan.branch_prefix", prefix, &self.base)?;
        }
        for input in &self.inputs {
            check_input(input)?;
        }
        self.check_placeholders(params)
    }

    fn validate_prs(&self) -> Result<(), String> {
        if self.prs.is_empty() {
            return Err("plan.prs needs at least one `01-slug: what it holds`".to_owned());
        }
        let mut named: Vec<&str> = Vec::new();
        for (i, entry) in self.prs.iter().enumerate() {
            let line = entry.line();
            let want = format!("{:02}-", i + 1);
            let ok = line.starts_with(&want)
                && line
                    .split_once(':')
                    .is_some_and(|(slug, what)| !what.trim().is_empty() && slug.len() > want.len());
            if !ok {
                return Err(format!(
                    "plan.prs[{i}] must read `{want}slug: what it holds`, got {line:?}"
                ));
            }
            if let Some(branch) = entry.branch() {
                check_branch(&format!("plan.prs[{i}].branch"), branch, &self.base)?;
                if named.contains(&branch) {
                    return Err(format!(
                        "plan.prs[{i}].branch: two PRs on branch {branch:?}; give each its own"
                    ));
                }
                named.push(branch);
            }
        }
        Ok(())
    }

    fn check_placeholders(&self, params: &[ParamSpec]) -> Result<(), String> {
        for text in self.texts() {
            for name in placeholders(text)? {
                if !params.is_empty() && !params.iter().any(|p| p.name == name) {
                    return Err(format!(
                        "plan uses {{{{{name}}}}}, but params declares no `{name}`"
                    ));
                }
            }
        }
        Ok(())
    }
}

/// The names of the `{{name}}` placeholders in `text`, in order. `Err` on
/// an unclosed `{{` or an empty or malformed name.
pub fn placeholders(text: &str) -> Result<Vec<&str>, String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let end = after
            .find("}}")
            .ok_or_else(|| format!("unclosed `{{{{` in {text:?}"))?;
        let name = after[..end].trim();
        let ok = !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !ok {
            return Err(format!("bad placeholder `{{{{{name}}}}}` in {text:?}"));
        }
        out.push(name);
        rest = &after[end + 2..];
    }
    Ok(out)
}

/// `text` with every `{{name}}` replaced by `lookup(name)`. `Err` names the
/// first placeholder with no value.
pub fn substitute(text: &str, lookup: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let end = after
            .find("}}")
            .ok_or_else(|| format!("unclosed `{{{{` in {text:?}"))?;
        let name = after[..end].trim();
        let value = lookup(name).ok_or_else(|| format!("no value for param `{name}`"))?;
        out.push_str(&value);
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "tests/sandbox_plan.rs"]
mod tests;
