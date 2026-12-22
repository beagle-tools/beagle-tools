//! Runs Apple's `/usr/bin/security` tool for [`super::Keychain`], with a
//! deadline, so a Keychain that asks for a click (a locked Keychain shows
//! an unlock dialog) fails after [`TIMEOUT`] instead of hanging a detached
//! run.
//!
//! Secrets go in on stdin (`security -i` reads commands from it), never on
//! the command line, and nothing the tool writes to stderr is kept: on a
//! bad command line it echoes the line back, secret and all.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long one `security` call may take. A read takes ~20 ms; only a
/// dialog waits this long.
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// What a call that ran out of time says.
pub const TIMED_OUT: &str =
    "the Keychain did not answer within 10 s (is it locked? unlock it with \
     `security unlock-keychain`, then try again)";

/// What `security` did: its exit code and stdout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    /// The exit code; `None` when a signal ended it.
    pub code: Option<i32>,
    /// What it printed.
    pub stdout: String,
}

/// Runs `security` (the real tool, or a fake in tests).
pub trait Tool {
    /// Runs `security <args>`, with `stdin` fed in when given.
    ///
    /// # Errors
    /// It could not run, or took longer than [`TIMEOUT`].
    fn run(&self, args: &[&str], stdin: Option<&str>) -> Result<Ran, String>;
}

/// `/usr/bin/security` itself.
#[derive(Debug, Clone, Copy, Default)]
pub struct Cli;

impl Tool for Cli {
    fn run(&self, args: &[&str], stdin: Option<&str>) -> Result<Ran, String> {
        run_program("/usr/bin/security", TIMEOUT, args, stdin)
    }
}

/// Runs `program` as [`Cli`] runs `security`, given up on after `timeout`
/// (tests run a fixture script in its place).
pub(crate) fn run_program(
    program: &str,
    timeout: Duration,
    args: &[&str],
    stdin: Option<&str>,
) -> Result<Ran, String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Keychain: could not run {program}: {e}"))?;
    if let (Some(input), Some(mut pipe)) = (stdin, child.stdin.take()) {
        pipe.write_all(input.as_bytes())
            .map_err(|e| format!("Keychain: writing to security: {e}"))?;
    }
    let mut pipe = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut out = String::new();
        if let Some(p) = pipe.as_mut() {
            let _ = p.read_to_string(&mut out);
        }
        out
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        let waited = child.try_wait();
        match waited.map_err(|e| format!("Keychain: waiting for security: {e}"))? {
            Some(status) => break status,
            None if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            None => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(TIMED_OUT.to_owned());
            }
        }
    };
    let stdout = reader.join().unwrap_or_default();
    Ok(Ran {
        code: status.code(),
        stdout,
    })
}
