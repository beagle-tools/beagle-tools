//! `run`'s arguments, and the scout flags `run` and `resume` share.

use std::ffi::OsString;

use super::{target, Cmd};

/// How `run` starts, past the plan file.
#[derive(Debug, Clone, Default)]
pub(crate) struct Start {
    pub detach: bool,
    pub max_rounds: Option<u32>,
    /// `--scout-project P --scout-task T`, not yet checked against the store.
    pub scout: Option<(String, String)>,
}

/// `--scout-project`/`--scout-task` as they are parsed.
#[derive(Debug, Default)]
pub(crate) struct Scout {
    project: Option<String>,
    task: Option<String>,
}

impl Scout {
    /// Takes the flag at `rest[*i]` (and its value) when it is a scout
    /// flag; `Ok(false)` for any other word.
    pub(crate) fn take(&mut self, cmd: &str, rest: &[&str], i: &mut usize) -> Result<bool, String> {
        let flag = rest[*i];
        let slot = match flag {
            "--scout-project" => &mut self.project,
            "--scout-task" => &mut self.task,
            _ => return Ok(false),
        };
        *i += 1;
        let value = rest
            .get(*i)
            .filter(|v| !v.starts_with('-'))
            .ok_or_else(|| format!("{cmd}: {flag} takes a value"))?;
        *slot = Some((*value).to_owned());
        Ok(true)
    }

    /// Both or neither, each well-formed.
    pub(crate) fn finish(self, cmd: &str) -> Result<Option<(String, String)>, String> {
        target::flags(self.project, self.task).map_err(|e| format!("{cmd}: {e}"))
    }
}

/// Parses `run …` (`rest` is the words after `run`; `args[0]` is `run`).
pub(crate) fn parse_run(args: &[OsString], rest: &[&str]) -> Result<Cmd, String> {
    let (mut plan, mut detach, mut max_rounds) = (None, false, None);
    let mut scout = Scout::default();
    let mut i = 0;
    while i < rest.len() {
        match rest[i] {
            "--detach" | "-d" => detach = true,
            "--max-rounds" => {
                i += 1;
                let n: u32 = rest
                    .get(i)
                    .and_then(|n| n.parse().ok())
                    .filter(|n| *n > 0)
                    .ok_or("run: --max-rounds takes a number of rounds, at least 1")?;
                max_rounds = Some(n);
            }
            _ if scout.take("run", rest, &mut i)? => {}
            flag if flag.starts_with('-') => return Err(format!("run: unknown flag `{flag}`")),
            _ if plan.is_none() => plan = args.get(i + 1).cloned(),
            other => return Err(format!("run: one plan only; `{other}` is extra")),
        }
        i += 1;
    }
    let plan = plan.ok_or("run: give the plan file, e.g. `run fix-retry.md`")?;
    Ok(Cmd::Run {
        plan,
        detach,
        max_rounds,
        scout: scout.finish("run")?,
    })
}
