//! `beagle crew` argument parsing and `config check`'s output.

use std::ffi::OsString;
use std::process::ExitCode;

use super::Fixture;
use crate::cli::{parse, Command};
use crate::config_check;

fn p(args: &[&str]) -> Result<Command, String> {
    parse(args.iter().map(OsString::from).collect())
}

#[test]
fn parses_help_version_and_config_check() {
    assert_eq!(p(&["help"]), Ok(Command::Help));
    assert_eq!(p(&["--help"]), Ok(Command::Help));
    assert_eq!(p(&["-V"]), Ok(Command::Version));
    assert_eq!(
        p(&["config", "check"]),
        Ok(Command::ConfigCheck { config: None })
    );
    let with = Ok(Command::ConfigCheck {
        config: Some("x.toml".into()),
    });
    assert_eq!(p(&["config", "check", "--config", "x.toml"]), with);
    assert_eq!(p(&["config", "check", "--config=x.toml"]), with);
}

#[test]
fn parses_status_and_manager() {
    let status = |json, config: Option<&str>| {
        Ok(Command::Status {
            json,
            config: config.map(OsString::from),
        })
    };
    assert_eq!(p(&[]), status(false, None));
    assert_eq!(p(&["status"]), status(false, None));
    assert_eq!(p(&["--json"]), status(true, None));
    assert_eq!(p(&["status", "--json"]), status(true, None));
    assert_eq!(
        p(&["--json", "--config", "c.toml"]),
        status(true, Some("c.toml"))
    );
    assert_eq!(p(&["--config=c.toml"]), status(false, Some("c.toml")));
    assert_eq!(
        p(&["manager"]),
        Ok(Command::Manager {
            fresh: false,
            stop: false,
            config: None
        })
    );
    assert_eq!(
        p(&["manager", "--fresh", "--config", "c.toml"]),
        Ok(Command::Manager {
            fresh: true,
            stop: false,
            config: Some("c.toml".into())
        })
    );
    assert_eq!(
        p(&["manager", "--stop"]),
        Ok(Command::Manager {
            fresh: false,
            stop: true,
            config: None
        })
    );
    for bad in [
        &["status", "extra"][..],
        &["--jsn"],
        &["manager", "x"],
        &["manager", "--config"],
        &["manager", "--fresh", "--stop"],
    ] {
        assert!(p(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn usage_errors() {
    for bad in [
        &["start"][..],
        &["config"],
        &["config", "edit"],
        &["config", "check", "--config"],
        &["config", "check", "extra"],
        &["config", "check", "--config", "a", "--config", "b"],
    ] {
        assert!(p(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn unknown_commands_exit_2() {
    assert_eq!(crate::run(vec!["nope".into()]), ExitCode::from(2));
}

fn check(path: &std::path::Path) -> (ExitCode, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = config_check(path, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn a_good_config_prints_resolved() {
    let f = Fixture::new();
    let (code, out, err) = check(&f.write(&f.toml()));
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    assert!(out.contains(": ok (defaults filled in)"), "{out}");
    // Defaults filled in.
    assert!(out.contains("max_leads = 3"), "{out}");
    assert!(out.contains("auto_resume = []"), "{out}");
    assert!(out.contains("max_workers_per_lead = 1"), "{out}");
    assert!(out.contains("max_extra_spend = 0.0"), "{out}");
    assert!(out.contains("[roles.sandbox_worker]"), "{out}");
    // What it prints parses back to the same config.
    let body = out.split_once('\n').unwrap().1;
    let again = crate::config::parse(body).unwrap();
    assert_eq!(again, crate::config::parse(&f.toml()).unwrap().resolved());
}

#[test]
fn a_bad_config_prints_every_problem_prefixed() {
    let f = Fixture::new();
    let text = f
        .toml()
        .replace("effort = \"high\"", "effort = \"huge\"")
        .replace("model = \"haiku\"", "model = \"\"");
    let (code, out, err) = check(&f.write(&text));
    assert_eq!(code, ExitCode::FAILURE);
    assert_eq!(out, "");
    assert!(
        err.contains("beagle crew: ") && err.contains("roles.lead.effort"),
        "{err}"
    );
    assert!(err.contains("roles.worker.model"), "{err}");
    assert!(err.contains("2 problems"), "{err}");
}

#[test]
fn a_missing_file_fails() {
    let f = Fixture::new();
    let (code, _, err) = check(&f.path("nope.toml"));
    assert_eq!(code, ExitCode::FAILURE);
    assert!(err.contains("not found"), "{err}");
}

#[test]
fn stop_all_unstop_and_audit_parse() {
    assert_eq!(
        p(&["stop", "--all"]),
        Ok(Command::StopAll {
            yes: false,
            config: None
        })
    );
    assert_eq!(
        p(&["stop", "--all", "--yes", "--config", "c.toml"]),
        Ok(Command::StopAll {
            yes: true,
            config: Some("c.toml".into())
        })
    );
    assert_eq!(p(&["unstop"]), Ok(Command::Unstop { config: None }));
    assert_eq!(
        p(&["audit", "--since", "2h", "--project=alpha", "--json"]),
        Ok(Command::Audit {
            since: Some(7200),
            project: Some("alpha".to_owned()),
            json: true
        })
    );
    assert_eq!(
        p(&["audit", "--since=1d"]),
        Ok(Command::Audit {
            since: Some(86_400),
            project: None,
            json: false
        })
    );
    for bad in [
        &["stop", "alpha", "--all"][..],
        &["unstop", "x"],
        &["audit", "--since", "soon"],
        &["audit", "--project"],
    ] {
        assert!(p(bad).is_err(), "{bad:?}");
    }
}
