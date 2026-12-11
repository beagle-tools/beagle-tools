//! The commands around a run: `ls`, `logs`, `stop`, `doctor`, and the
//! tmux session `run --detach` starts the runner in (as agentd does: a
//! detached tmux session survives the terminal closing, needs no launchd
//! plist, and `tmux attach` shows the runner live).

use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use super::engine::{self, PODMAN};
use super::folder::{self, Layout, Status};
use crate::image::{Runtime, Variant};
use crate::net::podman::proxy_tag;
use crate::net::Names;
use crate::{auth, PROGRAM};

/// How long `stop` waits for the runner to finish: the checkpoint turn
/// (3 minutes), the push (2) and the teardown.
const STOP_WAIT: Duration = Duration::from_mins(6);

/// The tmux session for sandbox `id`.
pub(crate) fn session(id: &str) -> String {
    format!("beagle-sandbox-{id}")
}

/// Starts `beagle sandbox runner <id>` in a detached tmux session, with
/// this process's PATH (so it finds podman however tmux was started).
pub(crate) fn spawn_tmux(id: &str) -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("find the beagle binary: {e}"))?;
    let name = session(id);
    let mut cmd = Command::new("tmux");
    cmd.args(["new-session", "-d", "-s", &name]);
    if let Some(path) = std::env::var_os("PATH") {
        let mut env = std::ffi::OsString::from("PATH=");
        env.push(path);
        cmd.arg("-e").arg(env);
    }
    cmd.arg(exe).args(["sandbox", "runner", id]);
    let o = cmd.output().map_err(|e| {
        format!("run tmux: {e}; install it (`brew install tmux`) or run without --detach")
    })?;
    if o.status.success() {
        Ok(name)
    } else {
        Err(format!(
            "tmux new-session failed: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        ))
    }
}

/// Whether process `pid` is alive.
pub(crate) fn alive(pid: u32) -> bool {
    pid != 0
        && Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
}

/// `ls`: every run and its attempt (a resume adds one, same id).
pub(crate) fn ls(home: &Path, out: &mut dyn Write) -> ExitCode {
    let ids = folder::ids(home);
    if ids.is_empty() {
        let _ = writeln!(
            out,
            "no sandboxes yet; start one with `beagle sandbox run <plan>`"
        );
        return ExitCode::SUCCESS;
    }
    let _ = writeln!(
        out,
        "{:<42} {:<10} {:>7} {:>7} {:>8}  {:<20} STOP REASON",
        "ID", "STATUS", "ATTEMPT", "ROUND", "SPEND", "MODEL"
    );
    for id in ids {
        let layout = Layout::new(home, &id);
        match folder::read_state(&layout) {
            Ok(s) => {
                let status = if !s.status.ended() && !alive(s.pid) {
                    "orphaned"
                } else {
                    s.status.as_str()
                };
                let _ = writeln!(
                    out,
                    "{id:<42} {status:<10} {:>7} {:>7} {:>8}  {:<20} {}",
                    s.attempt.max(1),
                    format!("{}/{}", s.round, s.max_rounds),
                    format!("${:.2}", s.cost_usd),
                    s.model.as_deref().unwrap_or("default"),
                    s.stop_reason.as_deref().unwrap_or("-"),
                );
            }
            Err(e) => {
                let _ = writeln!(out, "{id:<42} unreadable: {e}");
            }
        }
    }
    ExitCode::SUCCESS
}

/// Checks `id` names a run folder.
fn layout_of(home: &Path, id: &str, err: &mut dyn Write) -> Option<Layout> {
    let layout = Layout::new(home, id);
    if layout.run_toml().is_file() {
        Some(layout)
    } else {
        let _ = writeln!(
            err,
            "{PROGRAM}: no sandbox `{id}` (see `beagle sandbox ls`)"
        );
        None
    }
}

/// `logs <id> [-f]`: the runner's log; with `-f`, until the run ends.
pub(crate) fn logs(
    home: &Path,
    id: &str,
    follow: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let Some(layout) = layout_of(home, id, err) else {
        return ExitCode::FAILURE;
    };
    let path = layout.runner_log();
    let mut offset = 0u64;
    loop {
        if let Ok(mut f) = fs::File::open(&path) {
            let _ = f.seek(SeekFrom::Start(offset));
            let mut buf = Vec::new();
            if f.read_to_end(&mut buf).is_ok() {
                offset += buf.len() as u64;
                let _ = out.write_all(&buf);
                let _ = out.flush();
            }
        }
        let ended = folder::read_state(&layout).map_or(true, |s| s.status.ended() || !alive(s.pid));
        if !follow || ended {
            return ExitCode::SUCCESS;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// `stop <id>`: asks the runner to stop (it ends the round and tears
/// down); when the runner is gone, tears down itself.
pub(crate) fn stop(
    rt: &mut dyn Runtime,
    home: &Path,
    id: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let Some(layout) = layout_of(home, id, err) else {
        return ExitCode::FAILURE;
    };
    let state = folder::read_state(&layout).unwrap_or_default();
    if state.status.ended() {
        let _ = writeln!(
            out,
            "sandbox {id} already {} ({})",
            state.status.as_str(),
            state.stop_reason.as_deref().unwrap_or("no stop reason")
        );
        return ExitCode::SUCCESS;
    }
    if let Err(e) = fs::write(layout.stop_request(), crate::now_rfc3339()) {
        let _ = writeln!(
            err,
            "{PROGRAM}: write {}: {e}",
            layout.stop_request().display()
        );
        return ExitCode::FAILURE;
    }
    if alive(state.pid) {
        let _ = writeln!(
            out,
            "asked sandbox {id} to stop; waiting for its checkpoint, push and teardown"
        );
        let started = Instant::now();
        while started.elapsed() < STOP_WAIT {
            if let Ok(s) = folder::read_state(&layout) {
                if s.status.ended() {
                    let _ = writeln!(
                        out,
                        "sandbox {id} {}: {}",
                        s.status.as_str(),
                        s.stop_reason.as_deref().unwrap_or("-")
                    );
                    return ExitCode::SUCCESS;
                }
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        let _ = writeln!(
            out,
            "sandbox {id} is still stopping; `beagle sandbox ls` shows when it is done"
        );
        return ExitCode::SUCCESS;
    }
    // The runner is gone (killed, the Mac restarted): clean up for it.
    let failures = engine::down(rt, &Names::new(id));
    for f in &failures {
        let _ = writeln!(err, "{PROGRAM}: teardown: {f}");
    }
    let mut s = state;
    s.status = Status::Stopped;
    s.stop_reason = Some(crate::stop::StopReason::Killed.as_str().to_owned());
    s.exit_code = Some(crate::stop::StopReason::Killed.exit_code());
    s.detail = Some("the runner was gone; `stop` tore the sandbox down".to_owned());
    let _ = folder::write_state(&layout, &mut s);
    let _ = writeln!(
        out,
        "sandbox {id}: its runner was gone; tore it down. {}",
        engine::stop_machine_if_idle(rt)
    );
    if failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// `doctor`'s lines and whether everything required is there.
struct Report<'a> {
    out: &'a mut dyn Write,
    ok: bool,
}

impl Report<'_> {
    fn line(&mut self, good: bool, required: bool, text: &str) {
        self.ok &= good || !required;
        let mark = match (good, required) {
            (true, _) => "ok  ",
            (false, true) => "FAIL",
            (false, false) => "warn",
        };
        let _ = writeln!(self.out, "{mark} {text}");
    }
}

/// `doctor`: what a run needs, one line each; exit 1 when something
/// required is missing.
pub(crate) fn doctor(rt: &mut dyn Runtime, home: &Path, out: &mut dyn Write) -> ExitCode {
    let mut r = Report { out, ok: true };
    let running = doctor_podman(rt, &mut r);
    if running {
        doctor_images(rt, &mut r);
    }
    for (good, required, text) in
        crate::host::doctor_lines(crate::host::active(), rt, home, running)
    {
        r.line(good, required, &text);
    }
    let tmux = Command::new("tmux")
        .arg("-V")
        .output()
        .is_ok_and(|o| o.status.success());
    if tmux {
        r.line(true, false, "tmux (for run --detach)");
    } else {
        r.line(
            false,
            false,
            "tmux: not found; `run --detach` needs it (`brew install tmux`)",
        );
    }
    let stores = (
        auth::keychain(),
        crate::github::keychain(),
        crate::aws::store::keychain(),
    );
    for (good, required, text) in auth::doctor_lines(&stores.0, &stores.1, &stores.2) {
        r.line(good, required, &text);
    }
    let (good, text) = crate::aws::sso::cli_line(crate::aws::sso::cli_version());
    r.line(good, false, &text);
    let folders = format!("run folders: {}", folder::sandboxes(home).display());
    r.line(true, false, &folders);
    if r.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// podman and its machine; `true` when the machine is running.
fn doctor_podman(rt: &mut dyn Runtime, r: &mut Report<'_>) -> bool {
    match rt.output(PODMAN, &["--version".into()]) {
        Ok((Some(0), v)) => r.line(true, true, v.trim()),
        // In host-user mode this is sudo's or the mode's own complaint.
        Ok((_, why)) if !why.trim().is_empty() => {
            r.line(false, true, &format!("podman: {}", why.trim()));
            return false;
        }
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            r.line(false, true, &format!("podman: {e}"));
            return false;
        }
        _ => {
            let hint = "podman: not found (`brew install podman`, then `podman machine init`)";
            r.line(false, true, hint);
            return false;
        }
    }
    match engine::machine_state(rt) {
        Some(s) if s == "running" => {
            r.line(true, true, "podman machine: running");
            return true;
        }
        Some(s) => r.line(
            true,
            true,
            &format!("podman machine: {s} (`run` starts it)"),
        ),
        None => r.line(false, true, "podman machine: none (`podman machine init`)"),
    }
    r.line(false, false, "images: start the machine to check them");
    false
}

/// The images a run uses, and the sandboxes on the machine.
fn doctor_images(rt: &mut dyn Runtime, r: &mut Report<'_>) {
    for (tag, required, hint) in [
        (Variant::Base.tag(), true, "beagle sandbox image build"),
        (
            Variant::Browser.tag(),
            false,
            "beagle sandbox image build --browser; only plans with browser = true",
        ),
        (
            Variant::Toolchains.tag(),
            false,
            "beagle sandbox image build --toolchains; only plans with toolchains = [...]",
        ),
        (
            Variant::BrowserToolchains.tag(),
            false,
            "image build --browser --toolchains; only plans with both",
        ),
        (proxy_tag(), false, "built on the first run"),
    ] {
        let args = ["image".into(), "exists".into(), tag.clone().into()];
        if matches!(rt.run(PODMAN, &args), Ok(Some(0))) {
            r.line(true, required, &format!("image {tag}"));
        } else {
            r.line(false, required, &format!("image {tag}: not built ({hint})"));
        }
    }
    if let Ok(pods) = engine::live_pods(rt) {
        r.line(
            true,
            false,
            &format!("sandboxes running on the machine: {}", pods.len()),
        );
    }
}
