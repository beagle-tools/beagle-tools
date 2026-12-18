//! `beagle sandbox resume <id> [--plan edited.md] [--max-rounds N]
//! [--detach] [--scout-project P --scout-task T]` (`sandbox/docs/design.md`, "Lifecycle" 5): a new attempt of
//! a stopped run, with the same id, in the same run folder.
//!
//! ```text
//! state.json ended, and not done? ── no ─▶ refuse
//!   ─▶ the plan: the run folder's, or --plan (same repo; its Budget applies)
//!   ─▶ rounds, spend and wall clock left? ── no ─▶ refuse: raise the Budget
//!   ─▶ the scout target: the flags, else run.toml's; open in the store? ── no ─▶ refuse
//!   ─▶ run.toml attempt + 1 ─▶ state.json: counters carried, parent = the last attempt
//!   ─▶ out/ cleared of the last stop ─▶ the runner, as `run` (fresh creds and containers)
//! ```
//!
//! The runner then puts `/work` on the checkpoint's branch and seeds the
//! first prompt ([`super::restore`]).

use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use super::args::Scout;
use super::folder::{self, Layout, Parent, State, Status};
use super::target::{self, Target};
use super::{check_plan, checkpoint, control, initial_state, preflight, signals, Cmd};
use crate::budget::Limits;
use crate::image::Variant;
use crate::stop::StopReason;
use crate::{plan, PROGRAM};

/// Parses `resume …` (the words after `resume` are `rest`; `args[0]` is
/// `resume`).
pub(crate) fn parse(args: &[OsString], rest: &[&str]) -> Result<Cmd, String> {
    let (mut id, mut file, mut max_rounds, mut detach) = (None, None, None, false);
    let mut scout = Scout::default();
    let mut i = 0;
    while i < rest.len() {
        match rest[i] {
            "--detach" | "-d" => detach = true,
            "--plan" => {
                i += 1;
                let f = args
                    .get(i + 1)
                    .ok_or("resume: --plan takes the edited plan file")?;
                file = Some(f.clone());
            }
            "--max-rounds" => {
                i += 1;
                let n: u32 = rest
                    .get(i)
                    .and_then(|n| n.parse().ok())
                    .filter(|n| *n > 0)
                    .ok_or("resume: --max-rounds takes a number of rounds, at least 1")?;
                max_rounds = Some(n);
            }
            _ if scout.take("resume", rest, &mut i)? => {}
            flag if flag.starts_with('-') => return Err(format!("resume: unknown flag `{flag}`")),
            one if id.is_none() => {
                if !plan::valid_name(one) {
                    return Err(format!("`{one}` is not a sandbox id"));
                }
                id = Some(one.to_owned());
            }
            other => return Err(format!("resume: one sandbox id only; `{other}` is extra")),
        }
        i += 1;
    }
    let id = id.ok_or("resume: give the sandbox id (`beagle sandbox ls` lists them)")?;
    Ok(Cmd::Resume {
        id,
        plan: file,
        max_rounds,
        detach,
        scout: scout.finish("resume")?,
    })
}

/// Why a run in `state` can't be resumed, `None` when it can. `alive`:
/// whether its runner process is.
pub(crate) fn refusal(id: &str, state: &State, alive: bool) -> Option<String> {
    if !state.status.ended() {
        return Some(if alive {
            format!(
                "sandbox {id} is still {} (attempt {}); stop it first (`beagle sandbox stop {id}`)",
                state.status.as_str(),
                state.attempt
            )
        } else {
            format!(
                "sandbox {id}'s runner is gone but it never stopped; `beagle sandbox stop {id}` tears it down, then resume"
            )
        });
    }
    (state.stop_reason.as_deref() == Some(StopReason::Done.as_str())).then(|| {
        format!("sandbox {id} ended done: nothing to resume (start a new run for more work)")
    })
}

/// The round cap: `--max-rounds` when given, never above the plan's.
pub(crate) fn cap(max_rounds: Option<u32>, iterations: u32) -> u32 {
    max_rounds.map_or(iterations, |m| m.min(iterations))
}

/// Seconds between `state`'s `started` and its last write.
fn span(state: &State) -> u64 {
    let at = |s: &str| {
        time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).ok()
    };
    match (at(&state.started), at(&state.updated)) {
        (Some(a), Some(b)) => u64::try_from((b - a).whole_seconds()).unwrap_or(0),
        _ => 0,
    }
}

/// Which limit the earlier attempts used up, if one.
fn used_up(old: &State, max_rounds: u32, limits: &Limits, elapsed: u64) -> Option<String> {
    if old.round >= max_rounds {
        Some(format!("{} of {max_rounds} rounds are used", old.round))
    } else if old.cost_usd >= limits.usd {
        Some(format!(
            "${:.2} of ${:.2} is spent",
            old.cost_usd, limits.usd
        ))
    } else if elapsed >= limits.wall_clock.as_secs() {
        Some(format!(
            "the wall clock ({} min) is used up",
            limits.wall_clock.as_secs() / 60
        ))
    } else {
        None
    }
}

/// What `resume` was asked for.
#[derive(Debug, Clone, Default)]
pub(crate) struct Request<'a> {
    /// `--plan`: an edited plan, for the same repo.
    pub plan: Option<&'a Path>,
    /// `--max-rounds`: this many more rounds (within the plan's).
    pub max_rounds: Option<u32>,
    /// `--scout-project`/`--scout-task`, unchecked.
    pub scout: Option<(String, String)>,
    /// The scout target, checked against the store (`main` fills it from
    /// `scout` or `run.toml`); `None` keeps `run.toml`'s.
    pub target: Option<Target>,
}

/// Sets up the next attempt in `layout`: checks it may resume, bumps
/// `run.toml`'s attempt and writes its `state.json`. Returns the attempt.
pub(crate) fn prepare(
    layout: &Layout,
    id: &str,
    req: Request<'_>,
    alive: &dyn Fn(u32) -> bool,
) -> Result<u32, String> {
    let old = folder::read_state(layout)?;
    if let Some(why) = refusal(id, &old, alive(old.pid)) {
        return Err(why);
    }
    let mut run = folder::read_run_toml(layout)?;
    let checked = check_plan(req.plan.unwrap_or(&layout.plan())).map_err(|l| l.join("\n"))?;
    if checked.repo.full() != run.repo {
        return Err(format!(
            "the plan is for {}, but sandbox {id} works on {}; start a new run for another repo",
            checked.repo.full(),
            run.repo
        ));
    }
    if let Some(n) = req.max_rounds {
        run.max_rounds = Some(old.round.saturating_add(n));
    } else if req.plan.is_some() {
        run.max_rounds = None;
    }
    let max_rounds = cap(run.max_rounds, checked.limits.iterations);
    let elapsed = old.elapsed_before + span(&old);
    if let Some(why) = used_up(&old, max_rounds, &checked.limits, elapsed) {
        return Err(format!(
            "sandbox {id}: {why} across its attempts; raise the plan's `## Budget` \
             (`--plan edited.md`) or allow more rounds (`--max-rounds N`)"
        ));
    }
    let saved = signals::checkpoint(layout);
    let field = |key| saved.as_deref().and_then(|c| checkpoint::field(c, key));
    let parent = Parent {
        attempt: old.attempt,
        stop_reason: old.stop_reason.clone(),
        detail: old.detail.clone(),
        branch: field("branch"),
        head: field("head"),
        pushed: old.pushed.clone(),
        bundle: old.pushed.is_none() && layout.out().join("wip.bundle").is_file(),
    };
    if let Some(file) = req.plan {
        beagle_utils::fs::write_atomic(layout.plan(), checked.text.as_bytes())
            .map_err(|e| format!("write {}: {e}", layout.plan().display()))?;
        run.plan = file.display().to_string();
    }
    if let Some(t) = req.target {
        run.scout_project = Some(t.project);
        run.scout_task = Some(t.task);
    }
    run.attempt = old.attempt.max(run.attempt) + 1;
    run.image = Variant::for_plan(&checked.text).tag();
    let text = toml::to_string(&run).map_err(|e| e.to_string())?;
    beagle_utils::fs::write_atomic(layout.run_toml(), text.as_bytes())
        .map_err(|e| format!("write {}: {e}", layout.run_toml().display()))?;
    clear_last_stop(layout);
    let mut state = State {
        round: old.round,
        turns: old.turns,
        cost_usd: old.cost_usd,
        attempt: run.attempt,
        parent: Some(parent),
        elapsed_before: elapsed,
        pid: 0,
        // The last attempt's, so the runner can log a change.
        model: old.model.clone(),
        effort: old.effort.clone(),
        scout_project: run.scout_project.clone(),
        scout_task: run.scout_task.clone(),
        ..initial_state(id, max_rounds, &checked.limits)
    };
    folder::write_state(layout, &mut state)
        .map_err(|e| format!("write {}: {e}", layout.state().display()))?;
    Ok(run.attempt)
}

/// Removes what the last stop left in `out/` for the agent (its stop
/// claim and draft checkpoint) and the stop request; the bundle stays.
fn clear_last_stop(layout: &Layout) {
    signals::clear_agent_stop(layout);
    signals::archive_hook_log(layout);
    let _ = fs::remove_file(layout.out().join("checkpoint.md"));
    let _ = fs::remove_file(layout.stop_request());
}

/// `state.json` for the attempt `run.toml` names: the one `prepare` wrote
/// for a resume (with this runner's pid and start), else a fresh one.
pub(crate) fn state_for(layout: &Layout, attempt: u32, max_rounds: u32, limits: &Limits) -> State {
    let id = layout
        .root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match folder::read_state(layout) {
        Ok(s) if attempt > 1 && s.attempt == attempt && s.status == Status::Starting => State {
            max_rounds,
            max_usd: limits.usd,
            started: crate::now_rfc3339(),
            pid: std::process::id(),
            ..s
        },
        _ => initial_state(&id, max_rounds, limits),
    }
}

/// [`preflight::check`] for the attempt `prepare` would start: the plan
/// it would use, and the last attempt's stop. A run `prepare` refuses, or
/// a plan it can't read, gets only Claude's check, so `prepare` says why.
fn preflight_for(layout: &Layout, id: &str, req: &Request<'_>) -> Result<(), String> {
    let parent = folder::read_state(layout).ok();
    if parent
        .as_ref()
        .is_some_and(|s| refusal(id, s, control::alive(s.pid)).is_some())
    {
        return preflight::claude();
    }
    let file = req.plan.map_or_else(|| layout.plan(), Path::to_path_buf);
    let Ok(checked) = check_plan(&file) else {
        return preflight::claude();
    };
    let pinned = folder::read_run_toml(layout).ok().and_then(|r| r.pinned());
    preflight::check(
        &checked.text,
        &checked.repo.full(),
        parent.as_ref(),
        pinned.as_ref(),
    )
    .map(|_| ())
}

/// Runs `resume`.
pub(crate) fn main(
    home: &Path,
    id: &str,
    mut req: Request<'_>,
    detach: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let layout = Layout::new(home, id);
    if !layout.run_toml().is_file() {
        let _ = writeln!(
            err,
            "{PROGRAM}: no sandbox `{id}` (see `beagle sandbox ls`)"
        );
        return ExitCode::FAILURE;
    }
    let wanted = folder::read_run_toml(&layout)
        .map(|run| target::for_resume(&run, req.scout.take(), target::store_root))
        .and_then(|t| t);
    match wanted {
        Ok(t) => req.target = t,
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: {e}");
            return ExitCode::FAILURE;
        }
    }
    if let Err(e) = preflight_for(&layout, id, &req) {
        let _ = writeln!(err, "{PROGRAM}: blocked_auth: {e}");
        return ExitCode::from(StopReason::BlockedAuth.exit_code());
    }
    let attempt = match prepare(&layout, id, req, &control::alive) {
        Ok(a) => a,
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let _ = writeln!(
        out,
        "sandbox {id}: attempt {attempt}\n  logs: beagle sandbox logs {id} -f\n  stop: beagle sandbox stop {id}"
    );
    if !detach {
        return ExitCode::from(super::run_id(home, id, true, err));
    }
    match control::spawn_tmux(id) {
        Ok(session) => {
            let _ = writeln!(out, "  running detached in tmux session {session}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: {e}");
            if let Ok(mut s) = folder::read_state(&layout) {
                s.status = Status::Failed;
                s.detail = Some(format!("attempt {attempt} couldn't start: {e}"));
                let _ = folder::write_state(&layout, &mut s);
            }
            ExitCode::FAILURE
        }
    }
}
