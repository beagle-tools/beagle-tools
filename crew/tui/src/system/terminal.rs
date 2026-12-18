//! The foreground child [`Host::spawn_foreground`](crate::ports::Host::spawn_foreground)
//! runs on this terminal: Claude Code showing its folder-trust prompt
//! right where the user ran crew. Crew never writes to its input; it ends
//! it with SIGTERM and puts the terminal's modes back.

use std::io::{IsTerminal, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::run;

/// The running child and the terminal modes saved before it started.
struct Foreground {
    child: Child,
    /// `stty -g` before the child ran; `None` when it couldn't say.
    modes: Option<String>,
}

static FOREGROUND: Mutex<Option<Foreground>> = Mutex::new(None);

/// Resets what a full-screen program killed mid-draw can leave on: the
/// cursor hidden, bracketed paste, focus reports, the kitty keyboard
/// protocol. Then a fresh line.
const RESET: &[u8] = b"\x1b[?25h\x1b[?2004l\x1b[?1004l\x1b[<u\r\n";

/// stdin and stdout are both a TTY.
pub(super) fn on_terminal() -> bool {
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

/// `stty <args>` on this terminal (stdin): its stdout.
fn stty(args: &[&str]) -> Option<String> {
    let out = Command::new("stty")
        .args(args)
        .stdin(Stdio::inherit())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

pub(super) fn spawn(argv: &[String], cwd: &Path) -> Result<(), String> {
    let mut slot = FOREGROUND
        .lock()
        .map_err(|_| "the foreground slot is poisoned".to_owned())?;
    if slot.is_some() {
        return Err("a foreground program is already running".to_owned());
    }
    let (program, rest) = argv
        .split_first()
        .ok_or_else(|| "no program to run".to_owned())?;
    let modes = stty(&["-g"]);
    let child = Command::new(program)
        .args(rest)
        .current_dir(cwd)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("{program}: {e}"))?;
    *slot = Some(Foreground { child, modes });
    Ok(())
}

pub(super) fn running() -> bool {
    let Ok(mut slot) = FOREGROUND.lock() else {
        return false;
    };
    slot.as_mut()
        .is_some_and(|f| matches!(f.child.try_wait(), Ok(None)))
}

pub(super) fn end(grace: Duration) {
    let Ok(mut slot) = FOREGROUND.lock() else {
        return;
    };
    let Some(mut f) = slot.take() else {
        return;
    };
    // Not reaped yet, so the pid is still the child's.
    if matches!(f.child.try_wait(), Ok(None)) {
        let _ = run(
            Command::new("kill").args(["-TERM", &f.child.id().to_string()]),
            Duration::from_secs(5),
        );
        let deadline = Instant::now() + grace;
        while matches!(f.child.try_wait(), Ok(None)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        if matches!(f.child.try_wait(), Ok(None)) {
            let _ = f.child.kill();
        }
    }
    let _ = f.child.wait();
    let _ = stty(&[f.modes.as_deref().unwrap_or("sane")]);
    let mut out = std::io::stdout();
    if out.is_terminal() {
        let _ = out.write_all(RESET);
        let _ = out.flush();
    }
}

/// [`Host::spawn_detached`](crate::ports::Host::spawn_detached): `argv` in
/// its own process group (a launchd job's exit doesn't take it along),
/// stdin closed, stdout and stderr appended to `log`. A thread reaps it
/// when it ends, so its pid never lingers as a zombie that `kill -0`
/// would call running.
pub(super) fn spawn_detached(
    argv: &[String],
    env: &[(String, String)],
    log: &Path,
) -> Result<u32, String> {
    // `process_group` needs this on older toolchains (rca's runner too).
    #[allow(unused_imports)]
    use std::os::unix::process::CommandExt as _;
    let (program, rest) = argv.split_first().ok_or("nothing to run")?;
    let stdout = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .map_err(|e| format!("{}: {e}", log.display()))?;
    let stderr = stdout
        .try_clone()
        .map_err(|e| format!("{}: {e}", log.display()))?;
    let mut child = Command::new(program)
        .args(rest)
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .process_group(0)
        .spawn()
        .map_err(|e| format!("{program}: {e}"))?;
    let pid = child.id();
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(pid)
}
