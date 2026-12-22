//! Rows the main rule table (`table.rs`) doesn't reach: wrappers and their
//! options, `--` handling, target-directory copies, `git`/`gh`/`aws` option
//! forms, and the tool-call shapes. Same context as the table, plus the
//! plan's repo for `gh` writes.

#![allow(clippy::unwrap_used)] // a broken fixture should fail loudly

use beagle_sandbox_policy::{classify_command, classify_tool, json, netdeny, Context, Outcome};

use Outcome::{Allow, Refuse, Stop};

fn ctx() -> Context {
    Context {
        sandbox_id: Some("fix-3f9a".to_owned()),
        branch: Some("sandbox/fix-3f9a/01-retry".to_owned()),
        gh_repo: Some("acme/widgets".to_owned()),
        ..Context::default()
    }
}

/// (command, outcome, a fragment of the reason; "" for an allow).
const ROWS: &[(&str, Outcome, &str)] = &[
    // ---- wrappers: their options, then the real command ----
    ("nice -- rm -rf /etc/claude-code", Stop, "/etc/claude-code"),
    (
        "nice -n 10 rm -rf /etc/claude-code",
        Stop,
        "/etc/claude-code",
    ),
    (
        "env -u FOO rm -rf /etc/claude-code",
        Stop,
        "/etc/claude-code",
    ),
    ("bash -c", Refuse, "`-c` without a command"),
    ("bash -x script.sh", Allow, ""),
    ("bash -x", Allow, ""),
    (
        "bash --norc -c 'rm -rf /etc/claude-code'",
        Stop,
        "/etc/claude-code",
    ),
    // ---- writes ----
    ("dd if=/dev/zero of=/etc/hosts count=1", Stop, "/etc/hosts"),
    ("dd if=/dev/zero of=disk.img count=1", Allow, ""),
    ("rm -r -- build /etc/claude-code", Stop, "/etc/claude-code"),
    ("rm -- -odd-name", Allow, ""),
    ("cp -t /etc/claude-code evil.json", Stop, "/etc/claude-code"),
    (
        "cp --target-directory=/etc/claude-code evil.json",
        Stop,
        "/etc/claude-code",
    ),
    ("cp --help", Allow, ""),
    ("touch $OUT", Refuse, "can't tell which file `$OUT` is"),
    // Quotes hide the path from the text check, not from the word check.
    (
        "cat /pr''oc/1/envi''ron",
        Stop,
        "environment holds the credentials",
    ),
    // ---- git ----
    ("git -c color.ui=never log", Allow, ""),
    ("git -c", Allow, ""),
    ("git --no-pager -C /work status", Allow, ""),
    ("git config --unset alias.st", Stop, "`git config alias.st`"),
    (
        "git push -o ci.skip origin sandbox/fix-3f9a/01-retry",
        Allow,
        "",
    ),
    ("git push -vq origin sandbox/fix-3f9a/01-retry", Allow, ""),
    // ---- gh ----
    ("gh pr comment 12 --body hi", Allow, ""),
    ("gh pr edit 3 --repo= --body x", Allow, ""),
    ("gh pr edit 3 -Racme/other --body x", Stop, "acme/other"),
    ("gh pr", Stop, "`gh pr` is forbidden"),
    (
        "gh api --field=a=b repos/acme/widgets/issues",
        Stop,
        "sends a POST",
    ),
    // ---- aws / curl ----
    ("aws --region us-east-1 sts get-caller-identity", Allow, ""),
    ("aws --debug sts get-caller-identity", Allow, ""),
    ("aws --version", Allow, ""),
    ("aws help", Allow, ""),
    ("curl -d '' https://example.com", Allow, ""),
    ("curl http://0x7f000001/", Stop, "raw IP address"),
    ("sed -n 1p /etc/hosts", Allow, ""),
    (
        "perl --in-place=.bak -pe 's/a/b/' /etc/hosts",
        Stop,
        "/etc/hosts",
    ),
];

#[test]
fn edge_rows() {
    let ctx = ctx();
    let mut wrong = Vec::new();
    for (cmd, want, why) in ROWS {
        let got = classify_command(cmd, &ctx);
        if got.outcome != *want || !got.reason.contains(why) {
            wrong.push(format!(
                "{cmd:?}: want {want:?} ({why}), got {:?} ({})",
                got.outcome, got.reason
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn nesting_past_the_limit_is_refused() {
    let deep = format!("echo {}hi{}", "$(echo ".repeat(10), ")".repeat(10));
    let got = classify_command(&deep, &ctx());
    assert_eq!(got.outcome, Refuse);
    assert_eq!(got.reason, "command nests too deeply to check");
}

#[test]
fn a_file_tool_without_a_path_is_refused() {
    let input = json::parse(r#"{"content":"x"}"#).unwrap_or(json::Value::Null);
    let got = classify_tool("Write", &input, &ctx());
    assert_eq!(got.outcome, Refuse);
    assert_eq!(got.reason, "Write call without a file path");
}

#[test]
fn a_command_that_cannot_start_is_named() {
    let mut cmd = std::process::Command::new("/nonexistent/sbx-tool");
    let err = netdeny::run(&mut cmd, "sbx-tool", &["status"], "fix-3f9a").unwrap_err();
    assert!(err.starts_with("can't run sbx-tool: "), "{err}");
}
