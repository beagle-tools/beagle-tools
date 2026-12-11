//! Assuming and refreshing with a fake STS; the CLI command is built but
//! never run.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::cell::RefCell;
use std::ffi::OsStr;
use std::process::Command;
use std::time::Duration;

use time::macros::datetime;
use time::OffsetDateTime;

use super::plan::Access;
use super::store::UserKey;
use super::store_tests::{KEY_ID, SECRET};
use super::sts::{parse_assume_output, role_arn, AssumeCall, AwsCli, Credentials, Session, Sts};

const USER_ARN: &str = "arn:aws:iam::000000000000:user/beagle-sandbox/beagle-sandbox-assumer";
const NOW: OffsetDateTime = datetime!(2026-12-10 12:00 UTC);

struct FakeSts {
    calls: RefCell<Vec<AssumeCall>>,
    fail: Option<String>,
}

impl FakeSts {
    fn new() -> Self {
        Self {
            calls: RefCell::new(Vec::new()),
            fail: None,
        }
    }
}

impl Sts for FakeSts {
    fn caller_arn(&self, _: &UserKey, _: &str) -> Result<String, String> {
        Ok(USER_ARN.to_owned())
    }

    fn assume_role(&self, _: &UserKey, call: &AssumeCall) -> Result<Credentials, String> {
        if let Some(e) = &self.fail {
            return Err(e.clone());
        }
        self.calls.borrow_mut().push(call.clone());
        let n = self.calls.borrow().len();
        let expires = NOW + time::Duration::seconds(i64::try_from(call.duration_secs).unwrap());
        parse_assume_output(&format!(
            r#"{{"Credentials": {{"AccessKeyId": "ASIATEMP{n}", "SecretAccessKey": "temp-secret-{n}", "SessionToken": "temp-token-{n}", "Expiration": "{}"}}}}"#,
            expires
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap()
        ))
    }
}

fn key() -> UserKey {
    UserKey::parse(&format!("{KEY_ID} {SECRET}")).unwrap()
}

fn access(s3_objects: bool) -> Access {
    Access {
        services: vec!["s3".into()],
        regions: vec!["eu-west-2".into()],
        s3_objects,
        profile: None,
    }
}

#[test]
fn role_arn_comes_from_the_users_account() {
    assert_eq!(
        role_arn(USER_ARN).unwrap(),
        "arn:aws:iam::000000000000:role/beagle-sandbox/beagle-sandbox-readonly"
    );
    assert!(role_arn("arn:aws:sts::000000000000:assumed-role/x/y").is_err());
    assert!(role_arn("not an arn").is_err());
}

#[test]
fn start_assumes_with_the_sandbox_session_name_and_at_most_an_hour() {
    let sts = FakeSts::new();
    let s = Session::start(
        &sts,
        &key(),
        "fix-retry",
        &access(false),
        Duration::from_hours(4),
    )
    .unwrap();
    let calls = sts.calls.borrow();
    assert_eq!(calls[0].session_name, "sandbox-fix-retry");
    assert_eq!(calls[0].duration_secs, 3600);
    assert_eq!(calls[0].region, "eu-west-2");
    assert_eq!(calls[0].tags, []);
    assert!(calls[0]
        .role_arn
        .ends_with(":role/beagle-sandbox/beagle-sandbox-readonly"));
    assert_eq!(s.credentials.expiration, NOW + time::Duration::hours(1));
}

#[test]
fn short_runs_get_short_sessions_and_s3_opt_in_gets_the_tag() {
    let sts = FakeSts::new();
    Session::start(&sts, &key(), "a", &access(true), Duration::from_secs(60)).unwrap();
    Session::start(&sts, &key(), "b", &access(true), Duration::from_mins(30)).unwrap();
    let calls = sts.calls.borrow();
    assert_eq!(calls[0].duration_secs, 900, "STS's minimum");
    assert_eq!(calls[1].duration_secs, 1800);
    assert_eq!(
        calls[0].tags,
        [("beagle-s3-objects".to_owned(), "read".to_owned())]
    );
}

#[test]
fn refreshes_only_under_fifteen_minutes_left() {
    let sts = FakeSts::new();
    let hour = Duration::from_hours(1);
    let mut s = Session::start(&sts, &key(), "a", &access(false), 3 * hour).unwrap();
    let at = |mins: i64| NOW + time::Duration::minutes(mins);
    assert!(!s.refresh_if_needed(&sts, &key(), at(44), 2 * hour).unwrap());
    assert!(!s.refresh_if_needed(&sts, &key(), at(45), 2 * hour).unwrap());
    assert!(s.refresh_if_needed(&sts, &key(), at(46), 2 * hour).unwrap());
    assert_eq!(sts.calls.borrow().len(), 2);
    assert_eq!(sts.calls.borrow()[1].session_name, "sandbox-a");

    let mut failing = FakeSts::new();
    failing.fail = Some("AccessDenied".into());
    assert_eq!(
        s.refresh_if_needed(&failing, &key(), at(200), hour),
        Err("AccessDenied".to_owned())
    );
}

#[test]
fn credentials_go_into_podman_exec_by_name_only() {
    let sts = FakeSts::new();
    let s = Session::start(&sts, &key(), "a", &access(false), Duration::from_hours(1)).unwrap();
    let mut exec = Command::new("podman");
    exec.arg("exec");
    s.credentials.inject(&mut exec);
    let args: Vec<&OsStr> = exec.get_args().collect();
    assert_eq!(
        args,
        [
            "exec",
            "--env",
            "AWS_ACCESS_KEY_ID",
            "--env",
            "AWS_SECRET_ACCESS_KEY",
            "--env",
            "AWS_SESSION_TOKEN"
        ]
    );
    let env: Vec<_> = exec.get_envs().collect();
    assert!(env.contains(&(
        OsStr::new("AWS_SESSION_TOKEN"),
        Some(OsStr::new("temp-token-1"))
    )));
    assert!(!format!("{s:?}").contains("temp-secret"));
}

#[test]
fn the_cli_gets_the_key_by_environment_and_no_profiles() {
    let call = AssumeCall {
        role_arn: "arn:aws:iam::000000000000:role/beagle-sandbox/beagle-sandbox-readonly".into(),
        session_name: "sandbox-a".into(),
        duration_secs: 3600,
        tags: vec![("beagle-s3-objects".into(), "read".into())],
        region: "us-east-1".into(),
    };
    let cmd = AwsCli::command(&key(), &call.region, &AwsCli::assume_args(&call));
    let args: Vec<String> = cmd
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(args.join(" ").starts_with(
        "sts assume-role --role-arn arn:aws:iam::000000000000:role/beagle-sandbox/beagle-sandbox-readonly --role-session-name sandbox-a --duration-seconds 3600 --tags Key=beagle-s3-objects,Value=read"
    ));
    assert!(!args
        .iter()
        .any(|a| a.contains(SECRET) || a.contains(KEY_ID)));
    assert!(!args.iter().any(|a| a == "--profile"));
    let env: Vec<(String, Option<String>)> = cmd
        .get_envs()
        .map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.map(|v| v.to_string_lossy().into_owned()),
            )
        })
        .collect();
    let get = |k: &str| {
        env.iter()
            .find(|(n, _)| n == k)
            .and_then(|(_, v)| v.clone())
    };
    assert_eq!(get("AWS_CONFIG_FILE").as_deref(), Some("/dev/null"));
    assert_eq!(
        get("AWS_SHARED_CREDENTIALS_FILE").as_deref(),
        Some("/dev/null")
    );
    assert_eq!(get("AWS_SECRET_ACCESS_KEY").as_deref(), Some(SECRET));
    assert_eq!(get("AWS_PROFILE"), None, "env is cleared, no profile");
}

#[test]
fn parses_assume_role_output() {
    assert!(parse_assume_output("{}")
        .unwrap_err()
        .contains("Credentials"));
    let bad = r#"{"Credentials": {"AccessKeyId": "a", "SecretAccessKey": "b", "SessionToken": "c", "Expiration": "soon"}}"#;
    assert!(parse_assume_output(bad).unwrap_err().contains("Expiration"));
}

#[test]
fn auth_aws_runs_the_command_with_only_the_roles_temporary_keys() {
    use super::check::prepare;
    use super::store_tests::Fake;
    let sts = FakeSts::new();
    let args = ["s3", "ls"].map(std::ffi::OsString::from);
    let missing = prepare(&Fake::default(), &sts, "us-east-1", &args).unwrap_err();
    assert!(missing.contains("aws-setup.md"), "{missing}");

    let store = Fake::default();
    super::store::store(&store, &key()).unwrap();
    let cmd = prepare(&store, &sts, "eu-west-2", &args).unwrap();
    assert_eq!(sts.calls.borrow()[0].session_name, "sandbox-auth-check");
    assert_eq!(sts.calls.borrow()[0].duration_secs, 900);
    let args: Vec<&OsStr> = cmd.get_args().collect();
    assert_eq!(args, ["s3", "ls"]);
    let env: Vec<_> = cmd.get_envs().collect();
    let has = |k: &str, v: &str| env.contains(&(OsStr::new(k), Some(OsStr::new(v))));
    assert!(has("AWS_ACCESS_KEY_ID", "ASIATEMP1"));
    assert!(has("AWS_SESSION_TOKEN", "temp-token-1"));
    assert!(has("AWS_REGION", "eu-west-2"));
    assert!(has("AWS_CONFIG_FILE", "/dev/null"));
    assert!(
        !env.iter().any(|(_, v)| *v == Some(OsStr::new(SECRET))),
        "never the user's key"
    );
}

#[test]
fn auth_aws_parses() {
    use crate::cli::{parse, Command};
    let p = |w: &[&str]| parse(w.iter().map(std::ffi::OsString::from).collect());
    assert_eq!(
        p(&["auth", "aws", "s3", "ls"]),
        Ok(Command::AuthAws {
            region: "us-east-1".into(),
            profile: None,
            args: vec!["s3".into(), "ls".into()]
        })
    );
    assert_eq!(
        p(&["auth", "aws", "--region", "eu-west-2", "s3", "mb", "s3://x"]),
        Ok(Command::AuthAws {
            region: "eu-west-2".into(),
            profile: None,
            args: vec!["s3".into(), "mb".into(), "s3://x".into()]
        })
    );
    assert_eq!(
        p(&[
            "auth",
            "aws",
            "--profile",
            "example-readonly",
            "--region",
            "eu-west-2",
            "s3",
            "ls"
        ]),
        Ok(Command::AuthAws {
            region: "eu-west-2".into(),
            profile: Some("example-readonly".into()),
            args: vec!["s3".into(), "ls".into()]
        })
    );
    assert!(p(&["auth", "aws", "--profile", "example-readonly"]).is_err());
    assert!(p(&["auth", "aws", "--profile", "--region", "s3"]).is_err());
    assert!(p(&[
        "auth",
        "aws",
        "--region",
        "us-east-1",
        "--region",
        "us-east-2",
        "s3"
    ])
    .is_err());
    assert!(p(&["auth", "aws"]).is_err());
    assert!(p(&["auth", "aws", "--region", "nowhere", "s3"]).is_err());
}
