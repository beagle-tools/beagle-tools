//! crew.toml: a valid file, the defaults, and each invalid case.

use std::os::unix::fs::PermissionsExt;

use super::{problems, Fixture};
use crate::config::{self, load, parse, RoleName};

#[test]
fn a_valid_config_loads_with_safe_defaults() {
    let f = Fixture::new();
    let c = load(&f.write(&f.toml())).unwrap();
    assert_eq!(c.limits.max_leads, 3);
    assert_eq!(c.workers.sandbox.auto_resume, Vec::<String>::new());
    assert_eq!(c.limits.max_workers_per_lead, 1);
    assert_eq!(c.workers.sandbox.max_auto_resumes, 2);
    assert!(c.workers.sandbox.max_extra_spend.abs() < f64::EPSILON);
    assert!(c.leads.auto_resume);
    assert_eq!(c.leads.max_restarts_per_day, 3);
    assert_eq!(c.retire_timeout_secs(), Some(1200));
    assert_eq!(c.stop_timeout_secs(), Some(300));
    assert_eq!(c.defaults.brains, Vec::<String>::new());
    assert!(!c.merge_on_green("alpha"));
    assert_eq!(c.role(RoleName::Lead).unwrap().runner, "claude");
    // sandbox_worker falls back to worker.
    assert_eq!(
        c.role(RoleName::SandboxWorker).unwrap().model.as_deref(),
        Some("haiku")
    );
    assert_eq!(
        c.runner_for(RoleName::Manager).unwrap().path,
        f.path("claude")
    );
}

#[test]
fn brains_are_writable_only_when_listed() {
    let f = Fixture::new();
    let c = load(&f.write(&f.toml())).unwrap();
    let names: Vec<&str> = c
        .writable_brains("alpha")
        .iter()
        .map(|b| b.name.as_str())
        .collect();
    assert_eq!(names, ["personal"]);
    assert_eq!(c.writable_brains("unlisted").len(), 0);
}

#[test]
fn merge_on_green_is_per_project() {
    let f = Fixture::new();
    let text = f.toml().replace(
        "brains = [\"personal\"]",
        "brains = []\nmerge_on_green = true",
    );
    let c = load(&f.write(&text)).unwrap();
    assert!(c.merge_on_green("alpha"));
    assert!(!c.merge_on_green("beta"));
}

#[test]
fn unknown_keys_are_refused() {
    let f = Fixture::new();
    for extra in [
        "\n[limits]\nmax_lead = 3\n",
        "\n[roles.boss]\nmodel = \"x\"\n",
        "\ntypo = 1\n",
    ] {
        let text = f.toml() + extra;
        let p = problems(&f.write(&text));
        assert_eq!(p.len(), 1, "{extra}: {p:?}");
        assert!(p[0].contains("unknown field"), "{p:?}");
    }
}

#[test]
fn syntax_errors_name_the_line() {
    let p = parse("[limits]\nmax_leads = = 3\n").unwrap_err();
    assert!(p[0].contains("line 2"), "{p:?}");
}

/// Each case: a replacement in the valid file, and the key its one
/// problem must name.
#[test]
#[allow(clippy::too_many_lines)] // one table of cases, one per line
fn each_invalid_case_is_reported() {
    let f = Fixture::new();
    let claude = f.path("claude").display().to_string();
    let cases: Vec<(String, String, &str)> = vec![
        (
            "[runners.claude]".into(),
            "[runners.codex]\npath = \"/x\"\n[runners.claude]".into(),
            "runners.codex: unknown runner",
        ),
        (
            format!("path = \"{claude}\""),
            "path = \"claude\"".into(),
            "runners.claude.path: `claude` is not absolute",
        ),
        (
            format!("path = \"{claude}\""),
            format!("path = \"{claude}-missing\""),
            "is not an executable file",
        ),
        (
            "min_version = \"2.1.300\"".into(),
            "min_version = \"2.1\"".into(),
            "runners.claude.min_version",
        ),
        (
            "min_version = \"2.1.300\"".into(),
            "min_version = \"9.0.0\"".into(),
            "older than min_version 9.0.0",
        ),
        (
            "[roles.worker]\nmodel = \"haiku\"".into(),
            String::new(),
            "roles.worker: missing",
        ),
        (
            "model = \"opus\"".into(),
            "runner = \"codex\"\nmodel = \"opus\"".into(),
            "roles.lead.runner: unknown runner `codex`",
        ),
        (
            "model = \"opus\"".into(),
            "model = \"opus 4\"".into(),
            "roles.lead.model",
        ),
        (
            "model = \"opus\"\n".into(),
            String::new(),
            "roles.lead.model: missing",
        ),
        (
            "effort = \"high\"".into(),
            "effort = \"extreme\"".into(),
            "roles.lead.effort",
        ),
        (
            "model = \"haiku\"".into(),
            "model = \"haiku\"\nallow = [\"Read\"]".into(),
            "roles.worker.allow: tool rules apply only",
        ),
        (
            "deny = [\"Bash(terraform apply:*)\"]".into(),
            "deny = [\"Bash(\"]".into(),
            "roles.lead.deny: `Bash(`",
        ),
        (
            "deny = [\"Bash(terraform apply:*)\"]".into(),
            "dir = \"/tmp\"".into(),
            "roles.lead.dir",
        ),
        (
            "name = \"personal\"".into(),
            "name = \"Personal\"".into(),
            "brains[0].name",
        ),
        (
            f.path("brain").display().to_string(),
            f.path("nobrain").display().to_string(),
            "brains[0].path",
        ),
        (
            "remote = \"git@example.com:me/brains.git\"".into(),
            "remote = \" \"".into(),
            "brains[0].remote",
        ),
        (
            "[projects.alpha]".into(),
            "[projects.Alpha_1]".into(),
            "projects.Alpha_1: `Alpha_1` is not a valid project slug",
        ),
        (
            format!("dir = \"{}\"", f.path("alpha").display()),
            format!("dir = \"{}\"", f.path("beta").display()),
            "projects.alpha.dir",
        ),
        (
            "brains = [\"personal\"]".into(),
            "brains = [\"work\"]".into(),
            "projects.alpha.brains: `work`",
        ),
    ];
    for (from, to, want) in cases {
        let text = f.toml();
        assert!(text.contains(&from), "fixture lacks {from}");
        let p = problems(&f.write(&text.replacen(&from, &to, 1)));
        // Renaming the brain also orphans the project's reference to it.
        let expected = if want == "brains[0].name" { 2 } else { 1 };
        assert!(p.len() == expected && p[0].contains(want), "{want}: {p:?}");
    }
}

#[test]
fn table_limits_are_checked() {
    let f = Fixture::new();
    for (extra, want) in [
        ("[limits]\nmax_leads = 0", "limits.max_leads"),
        (
            "[workers.sandbox]\nmax_extra_spend = -1.0",
            "workers.sandbox.max_extra_spend",
        ),
        ("[leads]\nretire_timeout = \"soon\"", "leads.retire_timeout"),
        ("[leads]\nstop_timeout = \"0s\"", "leads.stop_timeout"),
        ("[defaults]\nbrains = [\"nope\"]", "defaults.brains: `nope`"),
        (
            "[brain_scan]\nemail_allowlist = [\"nobody\"]",
            "brain_scan.email_allowlist",
        ),
        (
            "[[brains]]\nname = \"personal\"\npath = \"/\"\nremote = \"r\"",
            "brains[1].name: `personal` is listed twice",
        ),
    ] {
        let p = problems(&f.write(&format!("{}\n{extra}\n", f.toml())));
        assert!(p.len() == 1 && p[0].contains(want), "{want}: {p:?}");
    }
}

#[test]
fn every_problem_is_reported_at_once() {
    let f = Fixture::new();
    let text =
        f.toml().replace("effort = \"high\"", "effort = \"x\"") + "\n[limits]\nmax_leads = 0\n";
    assert_eq!(problems(&f.write(&text)).len(), 2);
}

#[test]
fn a_runner_that_prints_no_version_fails() {
    let f = Fixture::new();
    let fake = f.path("claude");
    std::fs::write(&fake, "#!/bin/sh\necho hello\n").unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let e = config::check_claude_version(&fake, "1.0.0").unwrap_err();
    assert!(e.contains("printed no version"), "{e}");
}

#[test]
fn durations() {
    assert_eq!(config::parse_duration("90s"), Some(90));
    assert_eq!(config::parse_duration("1h"), Some(3600));
    for bad in ["", "m", "0m", "5d", "-1m", "+1m"] {
        assert_eq!(config::parse_duration(bad), None, "{bad}");
    }
}

#[test]
fn resolved_expands_tilde_and_fills_sandbox_worker() {
    let mut c = parse("[roles.worker]\nmodel = \"haiku\"\n[projects.a]\ndir = \"~/a\"\n").unwrap();
    c = c.resolved();
    assert!(!c.projects["a"].dir.as_ref().unwrap().starts_with("~"));
    assert_eq!(c.roles.sandbox_worker, c.roles.worker);
}
