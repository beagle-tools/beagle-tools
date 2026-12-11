//! The plan's `AWS:` line, and the template agreeing with the code.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use super::plan::{access, is_region, Access};
use super::{ASSUMER_USER, IAM_PATH, ROLE_NAME, S3_OBJECTS_TAG, SESSION_PREFIX, TEMPLATE};

fn plan_with_may(may: &str) -> String {
    format!("+++\ntitle = \"t\"\n+++\n\n## Goal\n\nx\n\n## May\n\n{may}\n\n## Network\n\ndefaults only\n")
}

#[test]
fn a_plan_without_an_aws_line_gets_no_aws() {
    let example = include_str!("../../../examples/plan.md");
    assert_eq!(access(example), Ok(None));
    assert_eq!(
        access(&plan_with_may("- read the docs\n- nothing extra")),
        Ok(None)
    );
    assert_eq!(access("no sections at all"), Ok(None));
}

#[test]
fn reads_services_regions_and_the_s3_opt_in() {
    let got = access(&plan_with_may(
        "- Add `rand`.\n- AWS: s3, ec2 and logs in us-east-1\n- aws: `cloudwatch` (eu-west-2)",
    ))
    .unwrap()
    .unwrap();
    assert_eq!(got.services, ["s3", "ec2", "logs", "cloudwatch"]);
    assert_eq!(got.regions, ["us-east-1", "eu-west-2"]);
    assert!(!got.s3_objects);

    let got = access(&plan_with_may("* AWS: s3-objects in us-west-2"))
        .unwrap()
        .unwrap();
    assert_eq!(got.services, ["s3"]);
    assert!(got.s3_objects);
}

#[test]
fn a_bad_aws_line_is_an_error() {
    for (may, says) in [
        ("- AWS: in us-east-1", "no service"),
        ("- AWS: s3", "no region"),
        ("- AWS: iam in us-east-1", "denied"),
        (
            "- AWS: s3 in us-east-1, S3_Bucket!",
            "not a service or region",
        ),
    ] {
        let e = access(&plan_with_may(may)).unwrap_err();
        assert!(e.contains(says), "{may}: {e}");
    }
}

#[test]
fn via_profile_names_the_sso_profile_and_keeps_its_case() {
    let got = access(&plan_with_may(
        "- AWS: s3, logs in us-east-1 via profile Example-ReadOnly",
    ))
    .unwrap()
    .unwrap();
    assert_eq!(got.services, ["s3", "logs"]);
    assert_eq!(got.regions, ["us-east-1"]);
    assert_eq!(got.profile.as_deref(), Some("Example-ReadOnly"));
    assert_eq!(
        got.hosts()[..2],
        ["sts.us-east-1.amazonaws.com", ".s3.us-east-1.amazonaws.com"],
        "the proxy allows the same endpoints as the role"
    );
    let role = access(&plan_with_may("- AWS: s3 in us-east-1"))
        .unwrap()
        .unwrap();
    assert_eq!(
        role.profile, None,
        "no `via profile`: the role, never a default profile"
    );
}

#[test]
fn a_bad_profile_clause_is_an_error() {
    for (may, says) in [
        ("- AWS: s3 in us-east-1 via", "via profile <name>"),
        ("- AWS: s3 in us-east-1 via profile", "via profile <name>"),
        ("- AWS: s3 in us-east-1 via role x", "via profile <name>"),
        (
            "- AWS: s3 in us-east-1 via profile --debug",
            "via profile <name>",
        ),
        (
            "- AWS: s3 in us-east-1 via profile a$b",
            "via profile <name>",
        ),
        (
            "- AWS: s3 in us-east-1 via profile one\n- AWS: ec2 via profile two",
            "two profiles",
        ),
        (
            "- AWS: s3-objects in us-east-1 via profile one",
            "permission set decides",
        ),
    ] {
        let e = access(&plan_with_may(may)).unwrap_err();
        assert!(e.contains(says), "{may}: {e}");
    }
    let same = "- AWS: s3 in us-east-1 via profile one\n- AWS: ec2 via profile one";
    assert_eq!(
        access(&plan_with_may(same))
            .unwrap()
            .unwrap()
            .profile
            .as_deref(),
        Some("one")
    );
}

#[test]
fn regions_are_recognised() {
    for r in [
        "us-east-1",
        "eu-central-2",
        "us-gov-west-1",
        "ap-southeast-4",
    ] {
        assert!(is_region(r), "{r}");
    }
    for r in ["s3", "us-east", "useast-1", "us-east-x", "cloud-front-1x"] {
        assert!(!is_region(r), "{r}");
    }
}

#[test]
fn hosts_cover_sts_and_each_service_endpoint() {
    let a = Access {
        services: vec![
            "s3".into(),
            "cloudwatch".into(),
            "ec2".into(),
            "route53".into(),
        ],
        regions: vec!["us-east-1".into(), "eu-west-1".into()],
        s3_objects: false,
        profile: None,
    };
    assert_eq!(
        a.hosts(),
        [
            "sts.us-east-1.amazonaws.com",
            "sts.eu-west-1.amazonaws.com",
            ".s3.us-east-1.amazonaws.com",
            ".s3.eu-west-1.amazonaws.com",
            "monitoring.us-east-1.amazonaws.com",
            "monitoring.eu-west-1.amazonaws.com",
            "ec2.us-east-1.amazonaws.com",
            "ec2.eu-west-1.amazonaws.com",
            "route53.amazonaws.com",
        ]
    );
    for h in a.hosts() {
        assert!(crate::net::valid_host(&h), "{h}");
    }
    let env = a.env();
    assert!(env.contains(&("AWS_REGION", "us-east-1".to_owned())));
    assert!(env.contains(&("AWS_CONFIG_FILE", "/dev/null".to_owned())));
}

#[test]
fn the_template_matches_the_code_and_holds_no_account_ids() {
    for name in [
        ROLE_NAME,
        ASSUMER_USER,
        IAM_PATH,
        S3_OBJECTS_TAG.0,
        S3_OBJECTS_TAG.1,
    ] {
        assert!(TEMPLATE.contains(name), "{name}");
    }
    assert!(TEMPLATE.contains(&format!("sts:RoleSessionName: {SESSION_PREFIX}*")));
    assert!(TEMPLATE.contains("MaxSessionDuration: 3600"));
    assert!(TEMPLATE.contains("policy/ReadOnlyAccess"));
    for deny in [
        "\"*:Create*\"",
        "\"*:Delete*\"",
        "\"*:Put*\"",
        "\"*:Update*\"",
        "\"*:Modify*\"",
        "\"*:Attach*\"",
        "\"*:Detach*\"",
        "\"*:Terminate*\"",
        "\"*:Run*\"",
        "\"*:Start*\"",
        "\"*:Stop*\"",
        "iam:*",
        "organizations:*",
        "sts:AssumeRole\n",
        "secretsmanager:GetSecretValue",
        "ssm:GetParameter\n",
        "ssm:GetParametersByPath",
        "kms:Decrypt",
        "s3:GetObject\n",
    ] {
        assert!(TEMPLATE.contains(deny), "template lacks {deny:?}");
    }
    // No 12-digit run anywhere: account IDs come from ${AWS::AccountId}.
    let digits = TEMPLATE
        .split(|c: char| !c.is_ascii_digit())
        .map(str::len)
        .max()
        .unwrap_or(0);
    assert!(digits < 12, "the template has a {digits}-digit number");
}

#[test]
fn auth_commands_parse_and_plan_check_reports_a_bad_aws_line() {
    use crate::cli::{parse, Command};
    let p = |w: &[&str]| parse(w.iter().map(std::ffi::OsString::from).collect());
    assert_eq!(p(&["auth", "set-aws"]), Ok(Command::AuthSetAws));
    assert_eq!(p(&["auth", "status"]), Ok(Command::AuthStatus));
    assert!(p(&["auth", "set-aws", "AKIA"])
        .unwrap_err()
        .contains("set-aws"));

    let example = include_str!("../../../examples/plan.md");
    let bad = example.replace("- Read the crate docs on docs.rs.", "- AWS: s3");
    assert_ne!(bad, example);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("p.md");
    std::fs::write(&file, bad).unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = crate::plan_check(&file, &mut out, &mut err);
    assert_eq!(code, std::process::ExitCode::FAILURE);
    assert!(String::from_utf8(err).unwrap().contains("names no region"));
}
