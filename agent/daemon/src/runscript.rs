//! Turning an `AgentSpec` into the shell script a run executes: the
//! runner's argv, the prompt files it is fed, and the run context the
//! daemon writes beside them.
//!
//! Split from `spawner.rs`, which owns the lifecycle — picking up a
//! pending run, making its tmux session, recording state. This owns
//! only the string that session runs.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use agent_core::paths;
#[cfg(test)]
use agent_core::types::Isolation;
use agent_core::types::{AgentSpec, Run, Runner};
use anyhow::{bail, Context, Result};

use crate::runenv::{env_exports, purpose_brief, run_context, write_env_file, JobPurpose};
use beagle_utils::claude_tools::{ToolRules, GH_WRITE_DENY};
use beagle_utils::shell::quote as shell_quote;

/// Prepended to every run: hold the Mac awake until the run's own shell
/// exits. A sleeping Mac freezes a run while its timeout clock keeps
/// going, so a long review is killed at its timeout having done nothing.
/// `caffeinate -i` blocks IDLE sleep only (closing the lid still sleeps, as
/// it should), and `-w $$` ties it to this script, so nothing outlives the
/// run. Guarded, so a machine without caffeinate just runs as before.
const KEEP_AWAKE: &str = "command -v caffeinate >/dev/null 2>&1 && caffeinate -i -w $$ & ";

pub(crate) fn build_run_script(
    spec: &AgentSpec,
    run: &Run,
    log: &Path,
    root: &str,
    purpose: Option<&JobPurpose>,
    resume: Option<&str>,
    gh_token: Option<&str>,
) -> Result<String> {
    let data_dir = paths::data_dir()?.join(&run.id);
    std::fs::create_dir_all(&data_dir)
        .with_context(|| format!("create data dir {}", data_dir.display()))?;

    let body = match spec.runner {
        Runner::Script => {
            let command = spec
                .command
                .as_deref()
                .context("script runner has no command")?;
            script_body(command, log)
        }
        Runner::Claude | Runner::Codex => {
            let prompt = spec.prompt.as_deref().context("agent has no prompt")?;
            let mut sources = prompt_sources(prompt)?;
            // The job's purpose goes FIRST: the big picture before the
            // step's own instructions.
            if let Some(brief) = purpose.and_then(|p| purpose_brief(run, p)) {
                let file = data_dir.join("00-job-purpose.md");
                std::fs::write(&file, brief).context("write job purpose")?;
                sources.insert(0, file);
            }
            // LLM runs get their params INSIDE the prompt as literal values:
            // scoped tool rules (e.g. `Bash(notes:*)`) deny commands that
            // contain `$VAR` expansions, so env-var params are unreadable to
            // a locked-down headless session.
            let context = data_dir.join("90-run-context.md");
            std::fs::write(&context, run_context(run, &data_dir, root))
                .context("write run context")?;
            sources.push(context);
            // `agentctl run --model` wins over the manifest's `model:`.
            let model = run.model.as_deref().or(spec.model.as_deref());
            run_script(spec, model, &sources, log)
        }
        Runner::Sandbox => {
            // The step's prompt, if any, goes into the plan's Context.
            let prompt = match spec.prompt.as_deref() {
                Some(p) => Some(read_prompt(p)?),
                None => None,
            };
            let plan = crate::sandbox::write_plan(spec, run, &data_dir, prompt)?;
            let beagle = crate::sandbox::beagle_command(crate::ctlcmd::get());
            crate::sandbox::body(&beagle, &plan, log, resume)
        }
    };
    // Values (often secrets) go in a 0600 file the run sources and removes,
    // never on the tmux `sh -c` line where `ps` would show them.
    let mut env = env_exports(spec, run, &data_dir, root, purpose)?;
    // The run's GitHub account (ghaccount.rs), in the same private file.
    if let Some(token) = gh_token {
        env.add_github_token(token);
    }
    let env_file = data_dir.join("run.env");
    write_env_file(&env_file, &env.body)?;
    Ok(format!("{KEEP_AWAKE}{}{body}", env.shell(&env_file)))
}

/// The runner CLI invocation, with the model flag quoted when present. The
/// prompt is fed via stdin redirection (codex needs the explicit `-` arg).
/// `model` is already resolved (run override, else the manifest's).
fn runner_command(spec: &AgentSpec, model: Option<&str>) -> String {
    // Script never reaches here (build_run_script branches first); the
    // match stays total via the Codex arm.
    // The workdir is the manifest's deliberate choice, so codex's "trusted
    // (git) directory" refusal is skipped — without it any non-repo workdir
    // (e.g. ~) fails instantly.
    let mut cmd = match spec.runner {
        Runner::Claude => "claude -p --output-format stream-json --verbose".to_owned(),
        Runner::Codex | Runner::Script | Runner::Sandbox => {
            "codex exec --json --skip-git-repo-check".to_owned()
        }
    };
    if let Some(model) = model {
        let flag = match spec.runner {
            Runner::Claude => "--model",
            Runner::Codex | Runner::Script | Runner::Sandbox => "-m",
        };
        let _ = write!(cmd, " {flag} {}", shell_quote(model));
    }
    if spec.runner == Runner::Claude {
        // Deny rules take precedence over --allowedTools, which is the only
        // way to allow a command family minus its dangerous members.
        // The GitHub write guard's deny rules come first, unless the
        // manifest opts out. The flags are written by the shared builder
        // (beagle_utils::claude_tools), which `beagle crew` uses too.
        let mut rules = ToolRules {
            allow: spec.allowed_tools.clone().unwrap_or_default(),
            deny: Vec::new(),
        };
        if !spec.allow_github_writes {
            rules
                .deny
                .extend(GH_WRITE_DENY.iter().map(|s| (*s).to_owned()));
        }
        rules
            .deny
            .extend(spec.disallowed_tools.iter().flatten().cloned());
        cmd.push_str(&rules.shell_args());
        if let Some(file) = &spec.append_system_prompt {
            // The file is read at run time by the shell, so edits apply to
            // the next run — same live semantics as directory prompts.
            let _ = write!(
                cmd,
                " --append-system-prompt \"$(cat {})\"",
                shell_quote(&file.to_string_lossy())
            );
        }
        for dir in &spec.add_dirs {
            let _ = write!(cmd, " --add-dir {}", shell_quote(&dir.to_string_lossy()));
        }
        // Pin the MCP surface: --strict-mcp-config makes this file the ONLY
        // source of servers, so the ambient claude.ai account connectors are
        // not even connected to. Without it a locked-down agent still reaches
        // for every connector on the account.
        if let Some(file) = &spec.mcp_config {
            let _ = write!(
                cmd,
                " --mcp-config {} --strict-mcp-config",
                shell_quote(&file.to_string_lossy())
            );
        }
    }
    if spec.runner == Runner::Codex {
        if let Some(mode) = spec.sandbox.flag() {
            // The data dir is where a run hands output to the next stage, so
            // it stays writable inside the sandbox.
            let _ = write!(cmd, " --sandbox {mode} --add-dir \"$AGENTD_DATA_DIR\"");
        }
        cmd.push_str(" -");
    }
    cmd
}

/// The script-runner body: the manifest's command, logged like any run. A
/// subshell (not a brace group) contains the command, so an explicit `exit`
/// inside it still reaches the exit-marker line with the right code.
fn script_body(command: &str, log: &Path) -> String {
    let log = shell_quote(&log.to_string_lossy());
    format!("( {command} ) >> {log} 2>&1; printf \"__AGENTD_EXIT__:%s\\n\" \"$?\" >> {log}")
}

/// The prompt files fed to the runner: the file itself, or — when the
/// manifest points at a directory — every `.md` inside it, sorted by name so
/// numbered prefixes (`00-persona.md`, `10-task.md`) control the order.
/// Resolved at spawn time, so edits apply to the next run without a reapply.
fn prompt_sources(prompt: &Path) -> Result<Vec<PathBuf>> {
    if !prompt.is_dir() {
        return Ok(vec![prompt.to_path_buf()]);
    }
    let entries = std::fs::read_dir(prompt)
        .with_context(|| format!("read prompt directory {}", prompt.display()))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "md"))
        .collect();
    files.sort();
    if files.is_empty() {
        bail!("prompt directory {} has no .md files", prompt.display());
    }
    Ok(files)
}

/// Every prompt source joined, for a step that inlines its prompt.
fn read_prompt(prompt: &Path) -> Result<String> {
    let mut text = String::new();
    for file in prompt_sources(prompt)? {
        let part = std::fs::read_to_string(&file)
            .with_context(|| format!("read prompt {}", file.display()))?;
        text.push_str(&part);
        text.push('\n');
    }
    Ok(text)
}

/// The full shell script run inside the tmux session: runner reading the
/// prompt (one file redirected, several concatenated), appending
/// stdout+stderr to the log, then an exit-code marker line.
fn run_script(spec: &AgentSpec, model: Option<&str>, prompts: &[PathBuf], log: &Path) -> String {
    let log = shell_quote(&log.to_string_lossy());
    let quoted: Vec<String> = prompts
        .iter()
        .map(|p| shell_quote(&p.to_string_lossy()))
        .collect();
    let feed = if quoted.len() == 1 {
        format!("{} < {}", runner_command(spec, model), quoted[0])
    } else {
        format!("cat {} | {}", quoted.join(" "), runner_command(spec, model))
    };
    format!("{feed} >> {log} 2>&1; printf \"__AGENTD_EXIT__:%s\\n\" \"$?\" >> {log}")
}

#[cfg(test)]
// Tests should fail loudly on a broken fixture; unwrapping is the clearest way.
#[allow(clippy::unwrap_used)]
#[path = "tests/runscript.rs"]
mod tests;
