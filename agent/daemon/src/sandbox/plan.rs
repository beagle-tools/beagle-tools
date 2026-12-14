//! Rendering a `runner: sandbox` agent's `plan:` as the Markdown plan
//! `beagle sandbox run` reads: TOML frontmatter, then the ten sections.
//! The login is not frontmatter: it ends the Repo line (`…, as <login>`).
//!
//! Pure apart from reading the prompt and input files, so every shape is
//! tested without podman. The text the plan inlines (the step's prompt and
//! the files the step before it wrote) goes in `~~~` fences: a heading or a
//! `<placeholder>` inside them must not change the plan's sections or fail
//! `beagle sandbox plan check`.

use std::fmt::Write as _;
use std::path::Path;

use agent_core::sandbox_plan::{substitute, SandboxPlan, INPUT_MAX_BYTES};
use agent_core::types::{AgentSpec, Run};
use beagle_utils::text::slugify;

use crate::runenv::declared_pairs;

/// Fills `{{param}}`s in a list of plan lines.
type FillAll<'a> = dyn Fn(&[String]) -> Result<Vec<String>, String> + 'a;

/// Longest plan name `beagle sandbox` takes as a title.
const TITLE_MAX: usize = 40;

/// Most bytes of input files inlined into one plan.
const INPUTS_MAX_TOTAL: u64 = 256 * 1024;

/// What a plan is rendered from, besides the manifest.
pub(crate) struct Sources<'a> {
    /// The run's model (`agentctl run --model`, else the manifest's).
    pub model: Option<&'a str>,
    /// The step's prompt text, when the manifest has a `prompt:`.
    pub prompt: Option<String>,
    /// The parent run's data dir, where `plan.inputs` are read from.
    pub parent_dir: Option<&'a Path>,
    /// The `created` stamp, RFC 3339.
    pub now: String,
}

/// The plan for one run of `spec`, with the run's params filled in.
pub(crate) fn render(spec: &AgentSpec, run: &Run, src: &Sources<'_>) -> Result<String, String> {
    let plan = spec
        .plan
        .as_ref()
        .ok_or("runner: sandbox has no plan: block")?;
    let params = declared_pairs(run.params.as_deref());
    let lookup = |name: &str| {
        params
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
            .or_else(|| {
                spec.params
                    .iter()
                    .find(|p| p.name == name)
                    .and_then(|p| p.default.clone())
            })
    };
    let fill = |text: &str| substitute(text, &lookup);
    let fill_all = |list: &[String]| list.iter().map(|t| fill(t)).collect::<Result<Vec<_>, _>>();

    let mut out = frontmatter(spec, plan, src, &fill)?;
    section(&mut out, "Goal", &fill(&plan.goal)?);
    // The login goes on the Repo line (`…, as <login>`): that is where
    // `beagle sandbox` reads it, and its frontmatter takes no `login`.
    let mut repo = format!("{}, base {}", fill(&plan.repo)?, fill(&plan.base)?);
    if let Some(login) = &plan.login {
        let _ = write!(repo, ", as {}", fill(login)?);
    }
    section(&mut out, "Repo", &repo);
    section(
        &mut out,
        "Context",
        &context(spec, run, plan, src, &params, &fill_all)?,
    );
    let done: Vec<String> = fill_all(&plan.done_when)?
        .iter()
        .map(|d| format!("- [ ] {d}"))
        .collect();
    section(&mut out, "Done when", &done.join("\n"));
    section(&mut out, "May", &bullets(&fill_all(&plan.may)?));
    section(&mut out, "May not", &bullets(&fill_all(&plan.may_not)?));
    section(&mut out, "Stop when", &bullets(&fill_all(&plan.stop_when)?));
    let mut prs = Vec::new();
    for entry in &plan.prs {
        let mut line = format!("- {}", fill(entry.line())?);
        if let Some(branch) = entry.branch() {
            let _ = write!(line, " -> branch {}", fill(branch)?);
        }
        prs.push(line);
    }
    section(&mut out, "PRs", &prs.join("\n"));
    let network = fill_all(&plan.network)?;
    let network = if network.is_empty() {
        "defaults only".to_owned()
    } else {
        network.join(", ")
    };
    section(&mut out, "Network", &network);
    let budget = match &plan.budget {
        Some(b) => fill(b)?,
        None => "the defaults".to_owned(),
    };
    section(&mut out, "Budget", &budget);
    Ok(out)
}

fn frontmatter(
    spec: &AgentSpec,
    plan: &SandboxPlan,
    src: &Sources<'_>,
    fill: &dyn Fn(&str) -> Result<String, String>,
) -> Result<String, String> {
    // The title is the sandbox id's slug, so it goes as a plan name: a
    // filled-in title that is not one (too long, capitals, spaces) is made
    // into one here instead of the sandbox falling back to `plan-<hex>`.
    let title = match &plan.title {
        Some(t) => slugify(&fill(t)?, TITLE_MAX),
        None => String::new(),
    };
    let title = if title.is_empty() {
        slugify(&spec.name, TITLE_MAX)
    } else {
        title
    };
    let mut out = String::from("+++\n");
    let _ = writeln!(out, "title = {}", toml_str(&title));
    let _ = writeln!(out, "created = {}", toml_str(&src.now));
    if let Some(model) = src.model {
        let _ = writeln!(out, "model = {}", toml_str(model));
    }
    if let Some(effort) = &plan.effort {
        let _ = writeln!(out, "effort = {}", toml_str(effort));
    }
    if plan.browser {
        out.push_str("browser = true\n");
    }
    if !plan.toolchains.is_empty() {
        let list: Vec<String> = plan.toolchains.iter().map(|t| toml_str(t)).collect();
        let _ = writeln!(out, "toolchains = [{}]", list.join(", "));
    }
    if let Some(prefix) = &plan.branch_prefix {
        let _ = writeln!(out, "branch_prefix = {}", toml_str(&fill(prefix)?));
    }
    if let Some(author) = &plan.author {
        let _ = writeln!(out, "author = {}", toml_str(&fill(author)?));
    }
    out.push_str("+++\n");
    Ok(out)
}

/// `## Context`: where the run came from, its params, the manifest's own
/// lines, then the step's prompt and its input files, fenced.
fn context(
    spec: &AgentSpec,
    run: &Run,
    plan: &SandboxPlan,
    src: &Sources<'_>,
    params: &[(String, String)],
    fill_all: &FillAll<'_>,
) -> Result<String, String> {
    let mut out = format!(
        "- Started by agentd: step `{}`, run `{}`.\n",
        spec.qualified_name(),
        run.id
    );
    for (key, value) in params {
        let _ = writeln!(out, "- Param `{key}`: `{}`", value.replace('`', "'"));
    }
    for line in fill_all(&plan.context)? {
        let _ = writeln!(out, "- {line}");
    }
    if let Some(prompt) = &src.prompt {
        out.push_str("\n### The step's instructions\n\n");
        out.push_str(&fence(prompt));
    }
    let mut total = 0;
    for name in &plan.inputs {
        let dir = src.parent_dir.ok_or_else(|| {
            format!("plan.inputs names {name}, but this run has no parent step to read it from")
        })?;
        let path = dir.join(name);
        let size = std::fs::metadata(&path)
            .map_err(|e| {
                format!(
                    "input {name} from the step before: {e} ({})",
                    path.display()
                )
            })?
            .len();
        if size > INPUT_MAX_BYTES {
            return Err(format!(
                "input {name} is {size} bytes; at most {INPUT_MAX_BYTES} go into a plan"
            ));
        }
        total += size;
        if total > INPUTS_MAX_TOTAL {
            return Err(format!(
                "plan.inputs come to over {INPUTS_MAX_TOTAL} bytes; trim them on the host"
            ));
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("input {name}: {e} ({})", path.display()))?;
        let _ = write!(out, "\n### Input `{name}` (from the step before)\n\n");
        out.push_str(&fence(&text));
    }
    Ok(out)
}

fn section(out: &mut String, heading: &str, body: &str) {
    let _ = write!(out, "\n## {heading}\n\n{}\n", body.trim_end());
}

fn bullets(lines: &[String]) -> String {
    if lines.is_empty() {
        return "- nothing extra".to_owned();
    }
    lines
        .iter()
        .map(|l| format!("- {l}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `text` in a `~~~` fence. A line inside that would close the fence (one
/// starting with `~~~`) gets a leading `\`.
pub(crate) fn fence(text: &str) -> String {
    let mut out = String::from("~~~text\n");
    for line in text.lines() {
        if line.trim_start().starts_with("~~~") {
            out.push('\\');
        }
        out.push_str(line);
        out.push('\n');
    }
    out.push_str("~~~\n");
    out
}

/// A TOML basic string.
pub(crate) fn toml_str(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
