//! The token's path from stdin to the Keychain to `podman exec`, with an
//! in-memory store: no Keychain, no podman.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::process::{Command, ExitCode};

use super::{load, read_input, set_claude, status, SecretStore, Token, ACCOUNT, TOKEN_ENV};

/// A made-up token, the shape of a real one but not one.
const TOKEN: &str = "test-oauth-token-0123456789abcdef";

/// An in-memory store that records every call.
#[derive(Default)]
struct Fake {
    items: RefCell<BTreeMap<String, String>>,
    calls: RefCell<Vec<String>>,
    fail_get: Option<String>,
}

impl SecretStore for Fake {
    fn get(&self, account: &str) -> Result<Option<String>, String> {
        if let Some(e) = &self.fail_get {
            return Err(e.clone());
        }
        Ok(self.items.borrow().get(account).cloned())
    }

    fn set(&self, account: &str, value: &str) -> Result<(), String> {
        self.calls.borrow_mut().push(format!("set {account}"));
        self.items
            .borrow_mut()
            .insert(account.to_owned(), value.to_owned());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<bool, String> {
        self.calls.borrow_mut().push(format!("delete {account}"));
        Ok(self.items.borrow_mut().remove(account).is_some())
    }
}

fn run_set(store: &Fake, input: &str) -> (ExitCode, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = set_claude(store, input, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn set_claude_stores_the_token_and_never_prints_it() {
    let store = Fake::default();
    let (code, out, err) = run_set(&store, &format!("  {TOKEN}\n"));
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    assert_eq!(
        store.items.borrow().get(ACCOUNT).map(String::as_str),
        Some(TOKEN)
    );
    // Deleted first, so the running build owns the new item.
    assert_eq!(*store.calls.borrow(), ["delete beagle", "set beagle"]);
    assert!(!out.contains(TOKEN) && !err.contains(TOKEN));
}

#[test]
fn set_claude_refuses_bad_input_without_quoting_it() {
    for (input, says) in [
        ("", "no token"),
        ("first\nsecond\n", "several lines"),
        ("two words-0123456789abcdef", "spaces"),
        ("sk-ant-api-not-a-real-key-0000", "API key"),
        ("xyz12", "too short"),
    ] {
        let store = Fake::default();
        let (code, out, err) = run_set(&store, input);
        assert_eq!(code, ExitCode::FAILURE, "{input:?}");
        assert!(err.contains(says), "{input:?}: {err}");
        assert_eq!(out, "");
        assert!(store.items.borrow().is_empty());
        for word in input.split_whitespace() {
            assert!(!err.contains(word), "{input:?} quoted in {err}");
        }
    }
}

#[test]
fn read_input_takes_one_line_from_a_person() {
    let mut piped = "a\nb\n".as_bytes();
    assert_eq!(read_input(&mut piped, false).unwrap(), "a\nb\n");
    let mut typed = "a\nb\n".as_bytes();
    assert_eq!(read_input(&mut typed, true).unwrap(), "a\n");
}

#[test]
fn status_says_whether_the_token_is_there_and_never_shows_it() {
    let store = Fake::default();
    let mut out = Vec::new();
    assert_eq!(status(&store, &mut out), ExitCode::FAILURE);
    assert!(String::from_utf8(out)
        .unwrap()
        .contains("claude setup-token"));

    store.set(ACCOUNT, TOKEN).unwrap();
    let mut out = Vec::new();
    assert_eq!(status(&store, &mut out), ExitCode::SUCCESS);
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("token stored"), "{out}");
    assert!(!out.contains(TOKEN));
}

#[test]
fn load_explains_a_keychain_that_wants_approval() {
    let store = Fake {
        fail_get: Some(super::NEEDS_APPROVAL.to_owned()),
        ..Fake::default()
    };
    assert_eq!(load(&store).unwrap_err(), super::NEEDS_APPROVAL);
}

#[test]
fn debug_hides_the_token() {
    let token = Token::parse(TOKEN).unwrap();
    assert_eq!(format!("{token:?}"), "Token(<redacted>)");
}

#[test]
fn inject_puts_only_the_name_on_the_command_line() {
    let token = Token::parse(TOKEN).unwrap();
    let mut cmd = Command::new("podman");
    cmd.args(["exec", "-u", "agent"]);
    token.inject(&mut cmd);
    cmd.args(["sbx-demo-0000-agent", "claude", "-p"]);

    let args: Vec<&OsStr> = cmd.get_args().collect();
    assert_eq!(
        args,
        [
            "exec",
            "-u",
            "agent",
            "--env",
            TOKEN_ENV,
            "sbx-demo-0000-agent",
            "claude",
            "-p"
        ]
    );
    assert!(!args.iter().any(|a| a.to_string_lossy().contains(TOKEN)));
    // The value is only in that one child's environment.
    let envs: Vec<(&OsStr, Option<&OsStr>)> = cmd.get_envs().collect();
    assert_eq!(envs, [(OsStr::new(TOKEN_ENV), Some(OsStr::new(TOKEN)))]);
    assert!(std::env::var_os(TOKEN_ENV).is_none_or(|v| v != TOKEN));
}

#[test]
fn parses_the_auth_commands() {
    use crate::cli::{parse, Command};
    let p = |args: &[&str]| parse(args.iter().map(std::ffi::OsString::from).collect());
    assert_eq!(p(&["auth", "set-claude"]), Ok(Command::AuthSetClaude));
    assert_eq!(p(&["auth", "status"]), Ok(Command::AuthStatus));
    let e = p(&["auth", "set-claude", "the-token"]).unwrap_err();
    assert!(
        e.contains("expected `set-claude`,") && e.contains("`status`"),
        "{e}"
    );
    // The token is never an argument: it would show in `ps`.
    assert!(p(&["auth", "set", TOKEN]).is_err());
}
