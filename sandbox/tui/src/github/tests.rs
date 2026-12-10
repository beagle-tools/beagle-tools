//! The App's key, `auth set-github` / `status`, the container environment
//! and the CLI, with an in-memory store: no Keychain, no GitHub.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::process::{Command, ExitCode};
use std::sync::OnceLock;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ring::signature::{UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};

use super::{env, status, AppKey, Grant, Identity, InstallationToken, Secret, SecretStore};
use super::{set_github, SetGithub};

/// A throwaway 2048-bit RSA key made by `openssl` once per test run, so no
/// key is committed. PKCS#1 or PKCS#8, whichever this openssl writes.
pub(super) fn test_pem() -> &'static str {
    static PEM: OnceLock<String> = OnceLock::new();
    PEM.get_or_init(|| {
        let out = Command::new("openssl")
            .args(["genrsa", "2048"])
            .output()
            .expect("openssl is needed to make a test key");
        assert!(out.status.success(), "openssl genrsa failed");
        String::from_utf8(out.stdout).unwrap()
    })
}

/// An in-memory store that records every call.
#[derive(Default)]
pub(super) struct Fake {
    pub items: RefCell<BTreeMap<String, String>>,
    pub calls: RefCell<Vec<String>>,
}

impl SecretStore for Fake {
    fn get(&self, account: &str) -> Result<Option<String>, String> {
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

/// A store holding a working App (ids 1001 and 2002, made up).
pub(super) fn stored_app() -> Fake {
    let store = Fake::default();
    for (k, v) in [
        ("app-id", "1001"),
        ("installation-id", "2002"),
        ("private-key", test_pem()),
    ] {
        store.items.borrow_mut().insert(k.into(), v.into());
    }
    store
}

#[test]
fn the_jwt_is_rs256_signed_by_the_key_with_a_short_life() {
    let key = AppKey::from_pem(test_pem()).unwrap();
    let jwt = key.jwt(1001, 1_800_000_000).unwrap();
    let parts: Vec<&str> = jwt.split('.').collect();
    assert_eq!(parts.len(), 3);
    let json = |s: &str| -> serde_json::Value {
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(s).unwrap()).unwrap()
    };
    assert_eq!(
        json(parts[0]),
        serde_json::json!({"alg": "RS256", "typ": "JWT"})
    );
    assert_eq!(
        json(parts[1]),
        serde_json::json!({"iat": 1_799_999_940, "exp": 1_800_000_540, "iss": 1001})
    );
    let signature = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
    UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, key.public_der())
        .verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &signature)
        .expect("the signature checks out with the key's public half");
    assert_eq!(format!("{key:?}"), "AppKey(<hidden>)");
}

#[test]
fn bad_keys_are_refused_without_quoting_them() {
    for (pem, says) in [
        ("hello", "not a PEM file"),
        (
            "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n",
            "found a PEM `CERTIFICATE` block",
        ),
        (
            "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nAAAA\n-----END RSA PRIVATE KEY-----\n",
            "encrypted",
        ),
        (
            "-----BEGIN RSA PRIVATE KEY-----\n!!!!\n-----END RSA PRIVATE KEY-----\n",
            "not valid base64",
        ),
        (
            "-----BEGIN RSA PRIVATE KEY-----\nAAAA\n-----END RSA PRIVATE KEY-----\n",
            "not a usable RSA private key",
        ),
        ("-----BEGIN RSA PRIVATE KEY-----\nAAAA\n", "no `-----END"),
    ] {
        let e = AppKey::from_pem(pem).unwrap_err();
        assert!(e.contains(says), "{pem:?}: {e}");
        assert!(!e.contains("AAAA") && !e.contains("!!!!"), "{e}");
    }
}

fn run_set(store: &Fake, args: &SetGithub) -> (ExitCode, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = set_github(store, args, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn key_file() -> tempfile::NamedTempFile {
    let file = tempfile::Builder::new().suffix(".pem").tempfile().unwrap();
    std::fs::write(file.path(), test_pem()).unwrap();
    file
}

#[test]
fn set_github_stores_all_three_and_says_to_delete_the_pem() {
    let file = key_file();
    let store = Fake::default();
    let args = SetGithub {
        app_id: "1001".into(),
        installation_id: "2002".into(),
        key: file.path().to_path_buf(),
    };
    let (code, out, err) = run_set(&store, &args);
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    let items = store.items.borrow();
    assert_eq!(items["app-id"], "1001");
    assert_eq!(items["installation-id"], "2002");
    assert_eq!(items["private-key"], test_pem());
    // Each deleted first, so the running build owns the new item.
    assert_eq!(
        *store.calls.borrow(),
        [
            "delete app-id",
            "set app-id",
            "delete installation-id",
            "set installation-id",
            "delete private-key",
            "set private-key"
        ]
    );
    assert!(
        out.contains(&format!("rm {}", file.path().display())),
        "{out}"
    );
    assert!(!out.contains("PRIVATE KEY") && !err.contains("PRIVATE KEY"));
}

#[test]
fn set_github_refuses_bad_input_and_stores_nothing() {
    let file = key_file();
    let not_a_key = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(not_a_key.path(), "hello").unwrap();
    let ok = SetGithub {
        app_id: "1001".into(),
        installation_id: "2002".into(),
        key: file.path().to_path_buf(),
    };
    for (args, says) in [
        (
            SetGithub {
                app_id: "abc".into(),
                ..ok.clone()
            },
            "--app-id must be a number",
        ),
        (
            SetGithub {
                installation_id: String::new(),
                ..ok.clone()
            },
            "--installation-id must be a number",
        ),
        (
            SetGithub {
                key: "/nonexistent/app.pem".into(),
                ..ok.clone()
            },
            "/nonexistent/app.pem",
        ),
        (
            SetGithub {
                key: not_a_key.path().to_path_buf(),
                ..ok.clone()
            },
            "not a PEM file",
        ),
    ] {
        let store = Fake::default();
        let (code, _, err) = run_set(&store, &args);
        assert_eq!(code, ExitCode::FAILURE, "{args:?}");
        assert!(err.contains(says), "{err}");
        assert!(store.calls.borrow().is_empty());
    }
}

#[test]
fn status_names_the_app_or_says_how_to_set_it() {
    let mut out = Vec::new();
    assert_eq!(status(&stored_app(), &mut out), ExitCode::SUCCESS);
    let out = String::from_utf8(out).unwrap();
    assert!(
        out.starts_with("github: App 1001 (installation 2002)"),
        "{out}"
    );
    assert!(!out.contains("PRIVATE KEY"));

    let mut out = Vec::new();
    assert_eq!(status(&Fake::default(), &mut out), ExitCode::FAILURE);
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("sandbox/docs/github-setup.md"), "{out}");
}

pub(super) fn grant(token: &str) -> Grant {
    Grant {
        token: InstallationToken {
            secret: Secret(token.into()),
            expires_at: time::macros::datetime!(2027-01-01 01:00 UTC),
        },
        identity: Identity {
            slug: "beagle-sandbox-test".into(),
            user_id: 4242,
        },
    }
}

#[test]
fn the_environment_carries_the_token_only_in_gh_token() {
    let vars = env::vars(&grant("ghs_faketoken"));
    let with_token: Vec<_> = vars
        .iter()
        .filter(|(_, v)| v.contains("ghs_faketoken"))
        .map(|(k, _)| *k)
        .collect();
    assert_eq!(with_token, ["GH_TOKEN"]);
    let get = |k: &str| vars.iter().find(|(n, _)| *n == k).unwrap().1.clone();
    assert_eq!(get("GIT_AUTHOR_NAME"), "beagle-sandbox-test[bot]");
    assert_eq!(
        get("GIT_COMMITTER_EMAIL"),
        "4242+beagle-sandbox-test[bot]@users.noreply.github.com"
    );

    let mut exec = Command::new("podman");
    exec.arg("exec");
    env::apply(&mut exec, &vars);
    let args: Vec<_> = exec.get_args().map(|a| a.to_string_lossy()).collect();
    assert!(!args.iter().any(|a| a.contains("ghs_") || a.contains('=')));
    assert!(args
        .windows(2)
        .any(|w| w[0] == "--env" && w[1] == "GH_TOKEN"));
    let envs: Vec<_> = exec.get_envs().collect();
    assert!(envs
        .iter()
        .any(|(k, v)| *k == "GH_TOKEN" && v.is_some_and(|v| v == "ghs_faketoken")));
}

/// The real `git`, with only our environment: the helper answers with the
/// token, and nothing lands on disk.
#[test]
fn git_gets_the_token_from_the_environment_and_writes_no_file() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    let git = |args: &[&str], input: &str| {
        use std::io::Write as _;
        let mut cmd = Command::new("git");
        cmd.args(args)
            .current_dir(home.path())
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", home.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .envs(
                env::vars(&grant("ghs_faketoken"))
                    .iter()
                    .map(|(k, v)| (*k, v)),
            )
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped());
        let mut child = cmd.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    git(&["init", "-q", repo.to_str().unwrap()], "");
    let filled = git(
        &["credential", "fill"],
        "protocol=https\nhost=github.com\npath=acme/widgets.git\n\n",
    );
    assert!(filled.contains("username=x-access-token\n"), "{filled}");
    assert!(filled.contains("password=ghs_faketoken\n"), "{filled}");
    git(&["credential", "approve"], &filled);
    for entry in walk(home.path()) {
        let bytes = std::fs::read(&entry).unwrap_or_default();
        assert!(
            !String::from_utf8_lossy(&bytes).contains("ghs_faketoken"),
            "the token was written to {}",
            entry.display()
        );
    }
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files.extend(walk(&path));
        } else {
            files.push(path);
        }
    }
    files
}

#[test]
fn doctor_needs_claude_and_the_app_and_marks_aws_optional() {
    let empty = || Fake::default();
    let lines = crate::auth::doctor_lines(&empty(), &empty(), &empty());
    let shape: Vec<(bool, bool)> = lines.iter().map(|(g, r, _)| (*g, *r)).collect();
    assert_eq!(shape, [(false, true), (false, true), (false, false)]);
    assert!(
        lines[1].2.starts_with("github: no GitHub App stored"),
        "{lines:?}"
    );
    assert!(lines[2].2.starts_with("aws (optional"), "{lines:?}");

    let claude = empty();
    claude.items.borrow_mut().insert(
        crate::auth::ACCOUNT.into(),
        "test-oauth-token-0123456789abcdef".into(),
    );
    let aws = empty();
    aws.items.borrow_mut().insert(
        crate::aws::store::ACCOUNT.into(),
        r#"{"AccessKeyId":"AKIAIOSFODNN7EXAMPLE","SecretAccessKey":"wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY"}"#.into(),
    );
    let lines = crate::auth::doctor_lines(&claude, &stored_app(), &aws);
    assert!(lines.iter().all(|(good, _, _)| *good), "{lines:?}");
    let text: String = lines.iter().map(|(_, _, t)| t.as_str()).collect();
    for secret in ["test-oauth-token", "BEGIN", "1001", "2002", "AKIA", "wJalr"] {
        assert!(!text.contains(secret), "printed {secret}: {text}");
    }
}
