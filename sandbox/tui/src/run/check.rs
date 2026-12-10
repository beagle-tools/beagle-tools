//! The runner's own Done-when check: after the agent claims `done`, every
//! Done-when item that is a command runs in `/work` and must exit 0. The
//! statements are the agent's to verify.

use std::fs;
use std::io::Write;
use std::time::{Duration, Instant};

use super::creds::env_args;
use super::engine::{exec_args, PODMAN};
use super::folder::Layout;
use super::plan_info::DoneItem;
use crate::image::{Exec, Runtime};
use crate::net::Names;

/// How long one Done-when command may take.
pub(crate) const CHECK_TIMEOUT: Duration = Duration::from_mins(15);

/// Output kept from a failed check, for the agent's next prompt.
const TAIL: usize = 2000;

/// Runs the command items. `Ok(n)` when all `n` passed; `Err` holds the
/// first failure, its exit and the end of its output.
pub(crate) fn run(
    rt: &mut dyn Runtime,
    n: &Names,
    layout: &Layout,
    env: &[(String, String)],
    items: &[DoneItem],
    timeout: Duration,
) -> Result<usize, String> {
    let mut passed = 0;
    for item in items {
        let DoneItem::Command(cmd) = item else {
            continue;
        };
        let exec = Exec {
            args: exec_args(n, &env_args(env), &["sh", "-c", cmd]),
            env: env.to_vec(),
            stdin: String::new(),
            stderr: Some(layout.exec_stderr()),
        };
        let started = Instant::now();
        let mut output = String::new();
        let mut timed_out = false;
        let code = rt.stream(PODMAN, &exec, &mut |line| {
            if let Some(line) = line {
                output.push_str(line);
                output.push('\n');
                if output.len() > 4 * TAIL {
                    output.drain(..output.len() - TAIL);
                }
            }
            timed_out = started.elapsed() >= timeout;
            !timed_out
        });
        let _ = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(layout.logs().join("done-checks.log"))
            .and_then(|mut f| writeln!(f, "$ {cmd}\n{output}"));
        let why = match code {
            Ok(Some(0)) if !timed_out => {
                passed += 1;
                continue;
            }
            _ if timed_out => format!("timed out after {} minutes", timeout.as_secs() / 60),
            Ok(Some(c)) => format!("exited {c}"),
            Ok(None) => "was killed".to_owned(),
            Err(e) => format!("couldn't run: {e}"),
        };
        let start = output.len().saturating_sub(TAIL);
        let start = (start..output.len())
            .find(|i| output.is_char_boundary(*i))
            .unwrap_or(output.len());
        return Err(format!(
            "`{cmd}` {why}. The end of its output:\n\n```\n{}```",
            &output[start..]
        ));
    }
    Ok(passed)
}
