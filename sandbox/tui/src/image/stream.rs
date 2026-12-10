//! The real [`super::Runtime::stream`]: a child whose stdout is read on a
//! thread and handed over line by line, so the caller can stop it while it
//! is quiet (a stop request, the wall clock) without busy-waiting.

use std::fs::OpenOptions;
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use super::Exec;

/// How often a quiet command's caller is asked whether to go on.
const TICK: Duration = Duration::from_secs(1);

/// Runs `program` as `exec` says; see [`super::Runtime::stream`].
pub(super) fn run(
    program: &str,
    exec: &Exec,
    on_line: &mut dyn FnMut(Option<&str>) -> bool,
) -> io::Result<Option<i32>> {
    let mut cmd = Command::new(program);
    cmd.args(&exec.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    for (name, value) in &exec.env {
        cmd.env(name, value);
    }
    cmd.stderr(match &exec.stderr {
        Some(path) => Stdio::from(OpenOptions::new().create(true).append(true).open(path)?),
        None => Stdio::null(),
    });
    let mut child = cmd.spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        // A command that exits without reading its input is not an error.
        let _ = stdin.write_all(exec.stdin.as_bytes());
    }
    let stdout = child.stdout.take();
    let (tx, rx) = mpsc::channel::<String>();
    let reader = std::thread::spawn(move || {
        let Some(stdout) = stdout else { return };
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    loop {
        let go_on = match rx.recv_timeout(TICK) {
            Ok(line) => on_line(Some(&line)),
            Err(RecvTimeoutError::Timeout) => on_line(None),
            Err(RecvTimeoutError::Disconnected) => break,
        };
        if !go_on {
            let _ = child.kill();
            break;
        }
    }
    let status = child.wait()?;
    let _ = reader.join();
    Ok(status.code())
}
