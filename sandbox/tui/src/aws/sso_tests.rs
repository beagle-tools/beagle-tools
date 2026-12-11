//! SSO mode with a fake `aws`: a shell script standing in for the CLI, and
//! a fake [`Export`] for the session and the run's provider. Nothing here
//! calls AWS or reads a real AWS config.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use time::macros::datetime;
use time::OffsetDateTime;

use super::sso::{cli_line, login_hint, parse_process_output, Export, SsoCli, SsoSession};
use super::sts::Credentials;

const PROFILE: &str = "example-readonly";
const NOW: OffsetDateTime = datetime!(2026-12-11 12:00 UTC);

fn process_json(n: u32, expires: &str) -> String {
    format!(
        r#"{{"Version": 1, "AccessKeyId": "ASIASSO{n}", "SecretAccessKey": "sso-secret-{n}", "SessionToken": "sso-token-{n}", "Expiration": "{expires}"}}"#
    )
}

/// Writes an executable fake `aws` into `dir` running `body`.
fn fake_aws(dir: &Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("aws");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn the_cli_exports_the_named_profile_with_other_aws_sources_cleared() {
    let dir = tempfile::tempdir().unwrap();
    let env_file = dir.path().join("env");
    let json = process_json(1, "2099-01-01T00:00:00Z");
    let aws = fake_aws(
        dir.path(),
        &format!(
            "echo \"$@\" > '{args}'\nenv > '{env}'\nprintf '%s' '{json}'",
            args = dir.path().join("args").display(),
            env = env_file.display(),
        ),
    );
    let creds = SsoCli::with_program(aws).export(PROFILE).unwrap();
    assert_eq!(creds.access_key_id, "ASIASSO1");
    assert_eq!(creds.session_token, "sso-token-1");
    let args = std::fs::read_to_string(dir.path().join("args")).unwrap();
    assert_eq!(
        args.trim(),
        "configure export-credentials --profile example-readonly --format process"
    );
    let env = std::fs::read_to_string(env_file).unwrap();
    let mut aws_vars: Vec<&str> = env
        .lines()
        .filter(|l| l.starts_with("AWS_"))
        .filter(|l| !l.starts_with("AWS_CONFIG_FILE="))
        .collect();
    aws_vars.sort_unstable();
    assert_eq!(
        aws_vars,
        [
            "AWS_EC2_METADATA_DISABLED=true",
            "AWS_PAGER=",
            "AWS_SHARED_CREDENTIALS_FILE=/dev/null",
        ],
        "no profile, keys or other AWS settings reach the CLI"
    );
}

#[test]
fn a_missing_or_expired_login_says_how_to_log_in() {
    let dir = tempfile::tempdir().unwrap();
    let aws = fake_aws(
        dir.path(),
        "echo 'Error when retrieving token from sso: Token has expired and refresh failed' >&2\nexit 255",
    );
    let e = SsoCli::with_program(aws).export(PROFILE).unwrap_err();
    assert!(e.contains("Token has expired"), "{e}");
    assert!(
        e.contains("aws sso login --profile example-readonly"),
        "{e}"
    );

    let e = SsoCli::with_program(dir.path().join("no-such-aws"))
        .export(PROFILE)
        .unwrap_err();
    assert!(e.contains("AWS CLI v2"), "{e}");
}

#[test]
fn process_output_must_be_short_term_keys_and_never_echoes_values() {
    let good = parse_process_output(&process_json(2, "2026-12-11T13:00:00Z")).unwrap();
    assert_eq!(good.expiration, datetime!(2026-12-11 13:00 UTC));
    assert!(!format!("{good:?}").contains("sso-secret"));

    let long_term =
        r#"{"Version": 1, "AccessKeyId": "AKIAEXAMPLE", "SecretAccessKey": "long-secret"}"#;
    let e = parse_process_output(long_term).unwrap_err();
    assert!(e.contains("long-term"), "{e}");
    assert!(!e.contains("long-secret"));

    let bad = process_json(3, "soon");
    assert!(parse_process_output(&bad)
        .unwrap_err()
        .contains("Expiration"));
    assert!(parse_process_output("not json").is_err());
}

/// Hands out queued answers and counts calls.
pub(crate) struct FakeExport {
    answers: RefCell<Vec<Result<String, String>>>,
    pub(crate) calls: RefCell<u32>,
}

impl FakeExport {
    /// Answers in order: an expiry for a good export, or an error.
    pub(crate) fn new(answers: Vec<Result<&str, &str>>) -> Self {
        Self {
            answers: RefCell::new(
                answers
                    .into_iter()
                    .rev()
                    .map(|a| a.map(str::to_owned).map_err(str::to_owned))
                    .collect(),
            ),
            calls: RefCell::new(0),
        }
    }
}

impl Export for FakeExport {
    fn export(&self, profile: &str) -> Result<Credentials, String> {
        assert_eq!(profile, PROFILE);
        *self.calls.borrow_mut() += 1;
        let n = *self.calls.borrow();
        match self.answers.borrow_mut().pop().expect("an answer") {
            Ok(expiry) => parse_process_output(&process_json(n, &expiry)),
            Err(e) => Err(format!("profile {profile}: {e}\n  {}", login_hint(profile))),
        }
    }
}

#[test]
fn the_session_exports_again_only_near_expiry_and_stops_when_the_login_lapses() {
    let exp = FakeExport::new(vec![
        Ok("2026-12-11T13:00:00Z"),
        Ok("2026-12-11T14:00:00Z"),
        Err("Token has expired"),
    ]);
    let mut s = SsoSession::start(&exp, PROFILE, NOW).unwrap();
    assert_eq!(s.refresh_if_needed(&exp, NOW), Ok(false), "an hour left");
    let near = NOW + time::Duration::minutes(50);
    assert_eq!(s.refresh_if_needed(&exp, near), Ok(true));
    assert_eq!(s.credentials.access_key_id, "ASIASSO2");
    let later = NOW + time::Duration::minutes(110);
    let e = s.refresh_if_needed(&exp, later).unwrap_err();
    assert!(
        e.contains("aws sso login --profile example-readonly"),
        "{e}"
    );
    assert_eq!(*exp.calls.borrow(), 3);
}

#[test]
fn already_expired_keys_are_refused() {
    let exp = FakeExport::new(vec![Ok("2026-12-11T11:00:00Z")]);
    let e = SsoSession::start(&exp, PROFILE, NOW).unwrap_err();
    assert!(e.contains("expired") && e.contains("aws sso login"), "{e}");
}

#[test]
fn the_run_provider_passes_the_exported_keys_like_the_roles() {
    use crate::run::creds::Credential;
    let exp = FakeExport::new(vec![Ok("2099-01-01T00:00:00Z")]);
    let access = crate::aws::plan::access(
        "## May\n\n- AWS: s3, logs in eu-west-2 via profile example-readonly\n",
    )
    .unwrap()
    .unwrap();
    let mut aws = crate::run::providers::AwsSso::new(&exp, PROFILE, access);
    assert!(!aws.env().iter().any(|(n, _)| n == "AWS_ACCESS_KEY_ID"));
    let hour = std::time::Duration::from_hours(1);
    assert_eq!(aws.refresh(NOW, hour), Ok(true));
    assert_eq!(aws.refresh(NOW, hour), Ok(false));
    let env = aws.env();
    let has = |k: &str, v: &str| env.contains(&(k.to_owned(), v.to_owned()));
    assert!(has("AWS_ACCESS_KEY_ID", "ASIASSO1"));
    assert!(has("AWS_SESSION_TOKEN", "sso-token-1"));
    assert!(has("AWS_REGION", "eu-west-2"));
    assert!(
        has("AWS_CONFIG_FILE", "/dev/null"),
        "no profile inside the sandbox"
    );
    assert_eq!(aws.name(), "aws");
}

#[test]
fn auth_aws_with_a_profile_uses_that_login() {
    use super::check::prepare_profile;
    let exp = FakeExport::new(vec![Ok("2099-01-01T00:00:00Z"), Err("not logged in")]);
    let args = ["s3", "ls"].map(std::ffi::OsString::from);
    let cmd = prepare_profile(&exp, PROFILE, "us-west-2", &args).unwrap();
    let env: Vec<_> = cmd.get_envs().collect();
    let has =
        |k: &str, v: &str| env.contains(&(std::ffi::OsStr::new(k), Some(std::ffi::OsStr::new(v))));
    assert!(has("AWS_ACCESS_KEY_ID", "ASIASSO1"));
    assert!(has("AWS_REGION", "us-west-2"));
    let e = prepare_profile(&exp, PROFILE, "us-west-2", &args).unwrap_err();
    assert!(
        e.contains("aws sso login --profile example-readonly"),
        "{e}"
    );
}

#[test]
fn status_says_whether_the_cli_is_v2() {
    let v2 = "aws-cli/2.17.0 Python/3.12.6 Darwin/25.0.0 source/arm64\n";
    assert_eq!(
        cli_line(Ok(v2.into())),
        (true, "aws cli: aws-cli/2.17.0".into())
    );
    let v1 = "aws-cli/1.29.0 Python/3.11 Darwin/25.0.0 botocore/1.31.0";
    let (ok, text) = cli_line(Ok(v1.into()));
    assert!(!ok && text.contains("not v2"), "{text}");
    let (ok, text) = cli_line(Err("not found".into()));
    assert!(!ok && text.contains("brew install awscli"), "{text}");
}
