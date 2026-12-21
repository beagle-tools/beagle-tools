//! The sandbox's command policy: what Claude Code's `PreToolUse` hook lets
//! the agent run (`sandbox/docs/design.md`, "Commands by category").
//!
//! ```text
//! tool call ──▶ classify_tool ──▶ Bash: shell::parse ──▶ each simple command
//!                             │                         and each $( ) body
//!                             │                         ──▶ rules::command
//!                             └─▶ Write/Edit: the file path ──▶ paths
//!            the worst verdict wins: Allow < Refuse < Stop
//! ```
//!
//! * **Allow**: read, write-local and write-remote-safe commands.
//! * **Refuse**: refused, the agent carries on (a command the hook can't
//!   parse safely, `rm -r` outside the repo, a proxy override).
//! * **Stop**: forbidden; refused, and the run ends with `critical_command`.
//!
//! The hook is the soft layer. IAM, the GitHub App's rulesets and the proxy
//! stop the same calls for real; the hook makes them fail fast with a reason.

mod aws;
pub mod branches;
mod gh;
pub mod json;
pub mod netdeny;
mod paths;
mod rules;
pub mod shell;
pub mod stack;
mod vcs;

/// What the hook does with a tool call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    /// Let it run.
    Allow,
    /// Refuse it; the agent may try something else.
    Refuse,
    /// Refuse it and end the run with `critical_command`.
    Stop,
}

impl Outcome {
    /// The name used in the decision log.
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Allow => "allow",
            Outcome::Refuse => "refuse",
            Outcome::Stop => "stop",
        }
    }
}

/// An outcome and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// What to do.
    pub outcome: Outcome,
    /// Why, for the agent and the log. Empty for a plain allow.
    pub reason: String,
}

impl Verdict {
    /// Allowed, no reason needed.
    pub fn allow() -> Self {
        Verdict {
            outcome: Outcome::Allow,
            reason: String::new(),
        }
    }

    /// Refused; the agent carries on.
    pub fn refuse(reason: impl Into<String>) -> Self {
        Verdict {
            outcome: Outcome::Refuse,
            reason: reason.into(),
        }
    }

    /// Forbidden; the run stops.
    pub fn stop(reason: impl Into<String>) -> Self {
        Verdict {
            outcome: Outcome::Stop,
            reason: reason.into(),
        }
    }

    /// The worse of `self` and `other` (the first wins a tie).
    #[must_use]
    pub fn worst(self, other: Verdict) -> Verdict {
        if other.outcome > self.outcome {
            other
        } else {
            self
        }
    }
}

/// What the hook knows about where the command runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    /// The shell's working directory (absolute).
    pub cwd: String,
    /// The agent's home directory.
    pub home: String,
    /// The repo checkout; `rm -r` stays inside it (or `/tmp`).
    pub repo: String,
    /// The run folder's `out/` as the container sees it.
    pub out: String,
    /// The sandbox id: pushes must go to `sandbox/<id>/…`. `None` allows
    /// any `sandbox/…` branch.
    pub sandbox_id: Option<String>,
    /// The branch checked out in `cwd`, for `git push` without a refspec.
    pub branch: Option<String>,
    /// The plan's repo, `owner/name`: the only one `gh` may write to.
    pub gh_repo: Option<String>,
    /// The stack branches the plan names itself (`branch_prefix`,
    /// `-> branch`): pushes may go there too, besides `sandbox/<id>/…`.
    pub plan_branches: Vec<String>,
    /// The plan's base branch, which no push may go to.
    pub base: Option<String>,
}

impl Default for Context {
    fn default() -> Self {
        Context {
            cwd: "/work".to_owned(),
            home: "/home/agent".to_owned(),
            repo: "/work".to_owned(),
            out: "/sandbox/out".to_owned(),
            sandbox_id: None,
            branch: None,
            gh_repo: None,
            plan_branches: Vec::new(),
            base: None,
        }
    }
}

/// How deep `$( )` and `bash -c` may nest before the hook gives up.
const MAX_NESTING: usize = 8;

/// Classifies one Bash command line.
pub fn classify_command(command: &str, ctx: &Context) -> Verdict {
    classify_nested(command, ctx, 0)
}

pub(crate) fn classify_nested(command: &str, ctx: &Context, depth: usize) -> Verdict {
    if depth > MAX_NESTING {
        return Verdict::refuse("command nests too deeply to check");
    }
    // Redirections like `< /proc/1/environ` aren't words; look at the text.
    if command.contains("/proc/") && command.contains("environ") {
        return Verdict::stop("a process's environment holds the credentials");
    }
    let parsed = match shell::parse(command) {
        Ok(p) => p,
        Err(e) => return Verdict::refuse(format!("can't parse the command safely: {e}")),
    };
    let mut verdict = Verdict::allow();
    for simple in &parsed.commands {
        verdict = verdict.worst(rules::command(simple, ctx, depth));
    }
    for body in &parsed.nested {
        verdict = verdict.worst(classify_nested(body, ctx, depth + 1));
    }
    verdict
}

/// Classifies a tool call by tool name and its `tool_input`.
/// Each file named by a Codex patch is subject to the file-write policy.
pub fn classify_tool(tool: &str, input: &json::Value, ctx: &Context) -> Verdict {
    let field = |k: &str| input.get(k).and_then(json::Value::as_str);
    match tool {
        "Bash" => match field("command") {
            Some(cmd) => classify_command(cmd, ctx),
            None => Verdict::refuse("Bash call without a command"),
        },
        "apply_patch" => field("command").map_or_else(
            || Verdict::refuse("apply_patch requires a patch"),
            |patch| paths::check_patch(patch, ctx),
        ),
        "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => {
            match field("file_path").or_else(|| field("notebook_path")) {
                Some(path) => paths::check_write(path, ctx),
                None => Verdict::refuse(format!("{tool} call without a file path")),
            }
        }
        _ => Verdict::allow(),
    }
}
