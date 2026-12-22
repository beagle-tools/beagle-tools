//! [`Rex`] through the `rex` CLI (recipes in
//! `crew/docs/research/lead-launch.md`). Every call passes `-s`: block ids
//! alone don't reach another session's blocks.

use std::process::Command;
use std::time::Duration;

use serde_json::Value;

use super::run;
use crate::ports::{Created, Exit, Rex, WindowSpec};

/// A bound on every call but `wait`.
const CALL: Duration = Duration::from_secs(15);

/// The `rex` CLI.
#[derive(Debug, Clone)]
pub struct RexCli {
    bin: String,
}

impl Default for RexCli {
    fn default() -> Self {
        let bin = beagle_utils::process::which("rex")
            .map_or_else(|| "rex".to_owned(), |p| p.display().to_string());
        Self { bin }
    }
}

/// Whether a rex error says the target is gone.
fn not_found(err: &str) -> bool {
    err.contains("not found")
}

fn json(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|e| format!("rex printed unexpected JSON: {e}"))
}

fn string_at(v: &Value, pointer: &str) -> Result<String, String> {
    v.pointer(pointer)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("rex JSON has no {pointer}"))
}

/// The ids of the connected Rex app clients in `rex client ls --json`.
pub fn app_clients(v: &Value) -> Vec<String> {
    v.get("clients")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|c| c.pointer("/info/kind").and_then(Value::as_str) == Some("app"))
        .filter(|c| {
            c.get("connection_state")
                .and_then(Value::as_str)
                .is_none_or(|s| s == "connected")
        })
        .filter_map(|c| c.get("client_id")?.as_str().map(str::to_owned))
        .collect()
}

impl RexCli {
    fn rex(&self, args: &[&str]) -> Result<String, String> {
        run(Command::new(&self.bin).args(args), CALL)
    }
}

impl Rex for RexCli {
    fn find_session(&self, label: &str) -> Result<Option<String>, String> {
        let v = json(&self.rex(&["ls", "--json"])?)?;
        let sessions = v.get("sessions").and_then(Value::as_array);
        Ok(sessions.into_iter().flatten().find_map(|s| {
            (s.get("label").and_then(Value::as_str) == Some(label))
                .then(|| s.get("session_id")?.as_str().map(str::to_owned))
                .flatten()
        }))
    }

    fn new_session_with(
        &self,
        label: &str,
        spec: &WindowSpec,
    ) -> Result<(String, Created), String> {
        let cwd = spec.cwd.display().to_string();
        let mut args: Vec<String> = ["new", label, "--window", &spec.label, "-c", &cwd, "--json"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        for (k, v) in &spec.env {
            args.extend(["--env".to_owned(), format!("{k}={v}")]);
        }
        args.push("--".to_owned());
        args.extend(spec.argv.iter().cloned());
        let v = json(&run(Command::new(&self.bin).args(&args), CALL)?)?;
        let created = Created {
            window_id: string_at(&v, "/initial_windows/0/window_id")?,
            block_id: string_at(&v, "/initial_windows/0/block_ids/0")?,
        };
        Ok((string_at(&v, "/session_id")?, created))
    }

    fn new_window(&self, spec: &WindowSpec) -> Result<Created, String> {
        let cwd = spec.cwd.display().to_string();
        let mut args: Vec<String> = [
            "window",
            "new",
            "-s",
            &spec.session,
            &spec.label,
            "-c",
            &cwd,
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        args.extend(["--focus=false".to_owned(), "--json".to_owned()]);
        for (k, v) in &spec.env {
            args.extend(["--env".to_owned(), format!("{k}={v}")]);
        }
        args.push("--".to_owned());
        args.extend(spec.argv.iter().cloned());
        let v = json(&run(Command::new(&self.bin).args(&args), CALL)?)?;
        Ok(Created {
            window_id: string_at(&v, "/window_id")?,
            block_id: string_at(&v, "/block_ids/0")?,
        })
    }

    fn block_pid(&self, session: &str, block: &str) -> Result<Option<u32>, String> {
        match self.rex(&["block", "call", "-s", session, "-b", block, "process"]) {
            Ok(text) => {
                let v = json(&text)?;
                Ok(v.pointer("/child/pid")
                    .and_then(Value::as_u64)
                    .and_then(|p| u32::try_from(p).ok()))
            }
            Err(e) if not_found(&e) => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn send_text(&self, session: &str, block: &str, text: &str) -> Result<(), String> {
        self.rex(&["send", "-s", session, "-b", block, "--", text])
            .map(drop)
    }

    fn send_key(&self, session: &str, block: &str, key: &str) -> Result<(), String> {
        self.rex(&["send-key", "-s", session, "-b", block, key])
            .map(drop)
    }

    fn wait_exit(&self, session: &str, block: &str, timeout: Duration) -> Result<Exit, String> {
        let secs = format!("{}s", timeout.as_secs().max(1));
        let mut cmd = Command::new(&self.bin);
        cmd.args(["wait", "-s", session, block, "--for", &secs, "--json"]);
        match run(&mut cmd, timeout + CALL) {
            Ok(text) => {
                let code = json(&text)
                    .ok()
                    .and_then(|v| v.get("exit_code")?.as_i64())
                    .and_then(|c| i32::try_from(c).ok());
                Ok(Exit::Exited(code))
            }
            Err(e) if not_found(&e) => Ok(Exit::Exited(None)),
            Err(e) if e.contains("timed out") => Ok(Exit::Running),
            Err(e) => Err(e),
        }
    }

    fn capture(&self, session: &str, block: &str) -> Result<String, String> {
        self.rex(&["capture", "-s", session, "-b", block, "--trim"])
    }

    fn capture_vt(&self, session: &str, block: &str) -> Result<String, String> {
        self.rex(&[
            "capture",
            "-s",
            session,
            "-b",
            block,
            "--format=vt",
            "--trim",
        ])
    }

    fn focus_window(&self, session: &str, window: &str) -> Result<(), String> {
        self.rex(&["window", "focus", "-s", session, window])
            .map(drop)
    }

    fn show_window(&self, session: &str, window: &str) -> Result<(), String> {
        let apps = app_clients(&json(&self.rex(&["client", "ls", "--json"])?)?);
        if apps.is_empty() {
            return Err("no Rex app is connected".to_owned());
        }
        let mut last = String::new();
        for app in apps {
            let sid = format!("session_id={session}");
            let wid = format!("window_id={window}");
            match self.rex(&["do", "-C", &app, "session.select", &sid, &wid]) {
                Ok(_) => return Ok(()),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn rename_window(&self, session: &str, window: &str, label: &str) -> Result<(), String> {
        self.rex(&["window", "rename", "-s", session, window, label])
            .map(drop)
    }

    fn close_window(&self, session: &str, window: &str) -> Result<(), String> {
        match self.rex(&["window", "close", "-s", session, window]) {
            Err(e) if !not_found(&e) => Err(e),
            _ => Ok(()),
        }
    }

    fn list_windows(&self, session: &str) -> Result<Vec<(String, String)>, String> {
        let text = match self.rex(&["window", "ls", "-s", session, "--json"]) {
            Ok(text) => text,
            Err(e) if not_found(&e) => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let v = json(&text)?;
        Ok(v.get("windows")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|w| {
                let id = w.get("window_id")?.as_str()?.to_owned();
                let label = w.get("label").and_then(Value::as_str).unwrap_or_default();
                Some((id, label.to_owned()))
            })
            .collect())
    }

    fn kill_session(&self, session: &str) -> Result<(), String> {
        // The id comes from a record, which is a file: never let it be
        // read as a flag.
        if session.is_empty() || session.starts_with('-') {
            return Err(format!("not a Rex session id: {session:?}"));
        }
        match self.rex(&["kill", session]) {
            Err(e) if !not_found(&e) => Err(e),
            _ => Ok(()),
        }
    }
}
