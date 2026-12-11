//! `beagle crew worker run|resume` on the command line. No `--config`: a
//! lead uses the crew.toml crew gave it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::cli::Command;

/// `beagle crew worker …`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Worker {
    /// `worker run <plan> [--task NN]`: a lead starts a sandboxed worker.
    Run {
        /// The plan file.
        plan: String,
        /// The scout task, else the lead's current one.
        task: Option<String>,
    },
    /// `worker resume <id> [--plan P]`: a lead resumes its own worker.
    Resume {
        /// The sandbox id (`sbx-` optional).
        id: String,
        /// An edited plan.
        plan: Option<String>,
    },
}

/// `worker run <plan> [--task NN]` and `worker resume <id> [--plan P]`.
pub(crate) fn parse(rest: &[OsString]) -> Result<Command, String> {
    let words: Vec<String> = rest
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let (verb, args) = words.split_first().ok_or(
        "worker: expected `worker run <plan> [--task NN]` or `worker resume <id> [--plan P]`",
    )?;
    let flag = match verb.as_str() {
        "run" => "--task",
        "resume" => "--plan",
        other => {
            return Err(format!(
                "worker: unknown command `{other}`; try `worker run` or `worker resume`"
            ))
        }
    };
    let (mut first, mut value) = (None, None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let v = if arg == flag {
            Some(it.next().cloned().ok_or(format!("{flag}: needs a value"))?)
        } else {
            arg.strip_prefix(&format!("{flag}=")).map(str::to_owned)
        };
        match v {
            Some(v) if value.is_none() => value = Some(v),
            Some(_) => return Err(format!("worker {verb}: give {flag} once")),
            None if !arg.starts_with('-') && first.is_none() => first = Some(arg.clone()),
            None => return Err(format!("worker {verb}: unexpected `{arg}`")),
        }
    }
    if verb == "run" {
        Ok(Command::Worker(Worker::Run {
            plan: first.ok_or("worker run: give the plan file")?,
            task: value,
        }))
    } else {
        Ok(Command::Worker(Worker::Resume {
            id: first.ok_or("worker resume: give the sandbox id")?,
            plan: value,
        }))
    }
}

/// A plan path as an absolute path (the sandbox runs from elsewhere).
fn absolute(path: &str) -> PathBuf {
    let p = Path::new(path);
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

/// Runs a parsed worker command on the real ports.
pub(crate) fn run(
    command: &Worker,
    out: &mut dyn std::io::Write,
    err: &mut dyn std::io::Write,
) -> std::process::ExitCode {
    crate::lifecycle(None, out, err, |crew| match command {
        Worker::Run { plan, task } => crew.worker_run(&absolute(plan), task.as_deref()),
        Worker::Resume { id, plan } => {
            let id = id.strip_prefix("sbx-").unwrap_or(id);
            crew.worker_resume(id, plan.as_deref().map(absolute).as_deref())
        }
    })
}
