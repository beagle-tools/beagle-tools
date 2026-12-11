//! The `beagle-policy-hook` binary end to end: JSON in on stdin, an exit
//! code, the reason on stderr, `stop.json` and `hook.jsonl` in `out/`.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use beagle_sandbox_policy::json::{self, Value};

static N: AtomicUsize = AtomicUsize::new(0);

/// A fresh, empty `out/` folder.
fn out_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "beagle-policy-hook-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok();
    dir
}

/// Runs the hook on `input`; returns the exit code and stderr.
fn hook(out: &PathBuf, input: &str) -> (Option<i32>, String) {
    let child = Command::new(env!("CARGO_BIN_EXE_beagle-policy-hook"))
        .env("BEAGLE_SANDBOX_OUT", out)
        .env("BEAGLE_SANDBOX_ID", "fix-3f9a")
        .env("BEAGLE_SANDBOX_PLAN", out.join("plan.md"))
        .env("HOME", "/home/agent")
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return (None, "spawn failed".to_owned());
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.as_bytes());
    }
    match child.wait_with_output() {
        Ok(o) => (
            o.status.code(),
            String::from_utf8_lossy(&o.stderr).into_owned(),
        ),
        Err(e) => (None, e.to_string()),
    }
}

fn bash(cmd: &str) -> String {
    format!(
        "{{\"hook_event_name\":\"PreToolUse\",\"cwd\":\"/work\",\"tool_name\":\"Bash\",\"tool_input\":{{\"command\":{}}}}}",
        json::quote(cmd)
    )
}

fn read_json(path: PathBuf) -> Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| json::parse(&t).ok())
        .unwrap_or(Value::Null)
}

#[test]
fn allows_and_logs() {
    let out = out_dir();
    let (code, err) = hook(&out, &bash("cargo test"));
    assert_eq!(code, Some(0), "{err}");
    let log = std::fs::read_to_string(out.join("hook.jsonl")).unwrap_or_default();
    let line = json::parse(log.trim()).unwrap_or(Value::Null);
    assert_eq!(line.get("decision").and_then(Value::as_str), Some("allow"));
    assert_eq!(
        line.get("input").and_then(Value::as_str),
        Some("cargo test")
    );
    assert!(!out.join("stop.json").exists());
}

#[test]
fn a_forbidden_command_writes_stop_json_and_blocks() {
    let out = out_dir();
    let (code, err) = hook(&out, &bash("aws s3 rb s3://x"));
    assert_eq!(code, Some(2));
    assert!(
        err.contains("critical_command") && err.contains("checkpoint"),
        "{err}"
    );
    let stop = read_json(out.join("stop.json"));
    assert_eq!(
        stop.get("reason").and_then(Value::as_str),
        Some("critical_command")
    );
    assert_eq!(
        stop.get("command").and_then(Value::as_str),
        Some("aws s3 rb s3://x")
    );
    assert!(stop
        .get("summary")
        .and_then(Value::as_str)
        .is_some_and(|s| s.contains("aws s3 rb")));

    // A second stop keeps the first stop file.
    let (code, _) = hook(&out, &bash("gh pr merge 1"));
    assert_eq!(code, Some(2));
    let stop = read_json(out.join("stop.json"));
    assert_eq!(
        stop.get("command").and_then(Value::as_str),
        Some("aws s3 rb s3://x")
    );
    let log = std::fs::read_to_string(out.join("hook.jsonl")).unwrap_or_default();
    assert_eq!(log.lines().filter(|l| l.contains("\"stop\"")).count(), 2);
}

#[test]
fn a_refusal_blocks_without_stopping() {
    let out = out_dir();
    let (code, err) = hook(&out, &bash("rm -rf /home/agent"));
    assert_eq!(code, Some(2));
    assert!(
        err.contains("refused") && !err.contains("critical_command"),
        "{err}"
    );
    assert!(!out.join("stop.json").exists());
}

#[test]
fn file_tools_may_not_write_guard_rails_or_credentials() {
    let out = out_dir();
    let edit = |tool: &str, path: &str| {
        format!(
            "{{\"tool_name\":\"{tool}\",\"cwd\":\"/work\",\"tool_input\":{{\"file_path\":{}}}}}",
            json::quote(path)
        )
    };
    assert_eq!(hook(&out, &edit("Edit", "/work/src/lib.rs")).0, Some(0));
    assert_eq!(
        hook(
            &out,
            &edit("Write", "/etc/claude-code/managed-settings.json")
        )
        .0,
        Some(2)
    );
    assert_eq!(
        read_json(out.join("stop.json"))
            .get("tool")
            .and_then(Value::as_str),
        Some("Write")
    );
    assert_eq!(
        hook(&out, &edit("Edit", "/home/agent/.aws/config")).0,
        Some(2)
    );
    assert_eq!(hook(&out, &edit("Read", "/etc/passwd")).0, Some(0));
}

#[test]
fn unreadable_input_fails_closed() {
    let out = out_dir();
    assert_eq!(hook(&out, "not json").0, Some(2));
    assert_eq!(
        hook(&out, "{\"tool_name\":\"Bash\",\"tool_input\":{}}").0,
        Some(2)
    );
    assert!(!out.join("stop.json").exists());
}

#[test]
fn gh_writes_stay_on_the_plans_repo() {
    let out = out_dir();
    let plan = "+++\ntitle = \"x\"\n+++\n\n## Repo\n\n`acme/widgets`, base `main`.\n";
    std::fs::write(out.join("plan.md"), plan).ok();
    let (code, err) = hook(&out, &bash("gh pr comment 3 -R acme/widgets --body ok"));
    assert_eq!(code, Some(0), "{err}");
    let (code, err) = hook(&out, &bash("gh pr comment 3 -R acme/other --body ok"));
    assert_eq!(code, Some(2));
    assert!(err.contains("acme/widgets"), "{err}");
    assert_eq!(
        read_json(out.join("stop.json"))
            .get("reason")
            .and_then(Value::as_str),
        Some("critical_command")
    );
}
