//! The real [`super::Runtime::stream`]: a child whose stdout is read on a
//! thread and handed over line by line, so the caller can stop it while it
//! is quiet (a stop request, the wall clock) without busy-waiting.

use std::fs::OpenOptions;
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use super::Exec;

/// How often a quiet command's caller is asked whether to go on.
const TICK: Duration = Duration::from_secs(1);

/// Runs `program` as `exec` says; see [`super::Runtime::stream`].
/// `term_first`: stop it with SIGTERM before SIGKILL, for a podman behind
/// sudo, which forwards SIGTERM but can't forward SIGKILL.
pub(super) fn run(
    program: &str,
    exec: &Exec,
    term_first: bool,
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
            if term_first {
                terminate(&mut child);
            }
            let _ = child.kill();
            break;
        }
    }
    let status = child.wait()?;
    let _ = reader.join();
    Ok(status.code())
}

/// How long a SIGTERM gets before SIGKILL.
const GRACE: Duration = Duration::from_secs(5);

/// Sends SIGTERM and waits up to [`GRACE`] for `child` to exit.
fn terminate(child: &mut Child) {
    let sent = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .is_ok_and(|s| s.success());
    let until = std::time::Instant::now() + GRACE;
    while sent && std::time::Instant::now() < until {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // panicking is the correct failure mode in tests
mod tests {
    use super::{run, Exec};

    /// A child that exits 7 on SIGTERM after printing one line.
    fn trapper() -> Exec {
        Exec {
            args: [
                "-c",
                "trap 'exit 7' TERM; echo up; while :; do sleep 0.1; done",
            ]
            .map(std::ffi::OsString::from)
            .to_vec(),
            ..Exec::default()
        }
    }

    #[test]
    fn term_first_lets_the_child_exit_on_sigterm() {
        let code = run("sh", &trapper(), true, &mut |line| line.is_none()).unwrap();
        assert_eq!(code, Some(7));
    }

    #[test]
    fn without_term_first_the_child_is_killed() {
        let code = run("sh", &trapper(), false, &mut |line| line.is_none()).unwrap();
        assert_eq!(code, None);
    }
}
