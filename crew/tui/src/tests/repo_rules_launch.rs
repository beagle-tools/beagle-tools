//! A lead launched under a repo rule file, `config check` and `beagle crew
//! rules` (`crew/docs/design.md`, "Repo rules"). Rules folders are temp.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use beagle_utils::claude_tools::GH_MERGE_DENY;

use super::lead::H;
use super::repo_rules::file;
use super::Fixture;
use crate::fakes::flag;
use crate::repo_rules::cli::Args;

/// Makes `dir` a git repo whose origin is `url`.
pub(super) fn origin(dir: &Path, url: &str) {
    for args in [vec!["init", "-q"], vec!["remote", "add", "origin", url]] {
        let ok = Command::new("git")
            .args(&args)
            .current_dir(dir)
            .env_remove("GIT_DIR")
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    }
}

pub(super) fn rules_dir(h: &H) -> PathBuf {
    let dir = h.fx.path("crew").join("repos");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(super) fn audit_lines(h: &H) -> Vec<serde_json::Value> {
    std::fs::read_to_string(h.fx.path("state").join("audit.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn a_lead_starts_under_its_repos_rules() {
    let h = H::new("");
    origin(&h.fx.path("alpha"), "git@github.com:acme/widgets.git");
    let dir = rules_dir(&h);
    std::fs::write(dir.join("acme.md"), file("acme/*", "never", false, "org")).unwrap();
    std::fs::write(
        dir.join("widgets.md"),
        file("acme/widgets", "when-ready", false, "- Squash merge."),
    )
    .unwrap();
    h.start("alpha").unwrap();
    let rec = h.record("alpha");
    let w = h.world.borrow();
    let argv = &w.open_windows()[0].spec.argv;
    let deny = flag(argv, "--disallowedTools").unwrap();
    assert!(!deny.split(',').any(|d| d == GH_MERGE_DENY), "{deny}");
    assert!(deny.contains("Bash(gh pr merge --admin:*)"));
    let prompt = std::fs::read_to_string(&rec.role_prompt_file).unwrap();
    assert!(
        prompt.contains("## Merge rules for acme/widgets (from the user's rule file widgets.md)")
    );
    assert!(prompt.contains("- Squash merge."));
    let applied: Vec<_> = audit_lines(&h)
        .into_iter()
        .filter(|l| l["action"] == "rules.applied")
        .collect();
    assert_eq!(applied.len(), 1, "{applied:?}");
    let d = &applied[0]["detail"];
    assert_eq!(applied[0]["project"], "alpha");
    assert_eq!(d["repo"], "acme/widgets");
    assert_eq!(d["file"], "widgets.md");
    assert_eq!(d["mode"], "when-ready");
    assert_eq!(d["admin"], false);
    // The body never reaches the audit log.
    assert!(!applied[0].to_string().contains("Squash"));
    // The shared push guard: no main.
    let env = &w.open_windows()[0].spec.env;
    let hooks = env.iter().find(|(k, _)| k == "GIT_CONFIG_VALUE_0").unwrap();
    assert_eq!(PathBuf::from(&hooks.1), h.fx.path("state").join("githooks"));
    // gh's "this repo" is the matched one, not a fork's upstream.
    assert_eq!(env_var(env, "GH_REPO"), Some("acme/widgets"));
}

pub(super) fn env_var<'a>(env: &'a [(String, String)], key: &str) -> Option<&'a str> {
    env.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

#[test]
fn a_push_main_lead_gets_its_own_push_guard() {
    let h = H::new("");
    origin(&h.fx.path("alpha"), "https://github.com/you/dotfiles.git");
    std::fs::write(
        rules_dir(&h).join("dotfiles.md"),
        file(
            "you/dotfiles",
            "push-main",
            false,
            "Commit straight to main.",
        ),
    )
    .unwrap();
    h.start("alpha").unwrap();
    let w = h.world.borrow();
    let spec = &w.open_windows()[0].spec;
    let hooks = &spec
        .env
        .iter()
        .find(|(k, _)| k == "GIT_CONFIG_VALUE_0")
        .unwrap()
        .1;
    let want =
        h.fx.path("state")
            .join("githooks-main/github.com/you/dotfiles");
    assert_eq!(PathBuf::from(hooks), want);
    let body = std::fs::read_to_string(want.join("pre-push")).unwrap();
    assert!(body.contains("ALLOW_MAIN='github.com/you/dotfiles'"));
    let shared = std::fs::read_to_string(h.fx.path("state").join("githooks/pre-push"));
    assert!(shared.map_or(true, |b| b.contains("ALLOW_MAIN=''")));
    let deny = flag(&spec.argv, "--disallowedTools").unwrap();
    assert!(!deny.contains("Bash(git push origin main:*)"));
    assert!(deny.contains("Bash(git push --force:*)"));
    assert!(deny.split(',').any(|d| d == GH_MERGE_DENY));
}

#[test]
fn an_unmatched_repo_and_a_folder_without_origin_get_the_default() {
    let h = H::new("");
    origin(&h.fx.path("alpha"), "git@github.com:other/thing.git");
    std::fs::write(
        rules_dir(&h).join("acme.md"),
        file("acme/*", "when-ready", true, ""),
    )
    .unwrap();
    h.start("alpha").unwrap();
    h.start("beta").unwrap();
    let w = h.world.borrow();
    for win in w.open_windows() {
        let deny = flag(&win.spec.argv, "--disallowedTools").unwrap();
        assert!(deny.split(',').any(|d| d == GH_MERGE_DENY), "{}", win.label);
        assert_eq!(env_var(&win.spec.env, "GH_REPO"), None, "{}", win.label);
    }
    let modes: Vec<_> = audit_lines(&h)
        .into_iter()
        .filter(|l| l["action"] == "rules.applied")
        .map(|l| (l["detail"]["repo"].clone(), l["detail"]["mode"].clone()))
        .collect();
    assert_eq!(
        modes,
        [
            (serde_json::json!("other/thing"), serde_json::json!("never")),
            (serde_json::Value::Null, serde_json::json!("never")),
        ]
    );
}

#[test]
fn a_broken_rules_folder_refuses_the_lead() {
    let h = H::new("");
    std::fs::write(rules_dir(&h).join("bad.md"), "no header").unwrap();
    let e = h.start("alpha").unwrap_err();
    assert!(e.contains("repo rules in") && e.contains("bad.md"), "{e}");
    assert_eq!(h.windows(), 0);
}

#[test]
fn resume_reapplies_the_current_rules() {
    let h = H::new("");
    origin(&h.fx.path("alpha"), "git@github.com:acme/widgets.git");
    h.start("alpha").unwrap();
    std::fs::write(
        rules_dir(&h).join("widgets.md"),
        file("acme/widgets", "when-ready", true, ""),
    )
    .unwrap();
    // The lead dies; `lead` resumes it under the file written since.
    let pid = h.record("alpha").pid.unwrap();
    h.world.borrow_mut().kill9(pid);
    let report = h.lead("alpha", false).unwrap();
    assert!(report.iter().any(|l| l.contains("resumed")), "{report:?}");
    assert!(
        report.iter().any(|l| l.contains("role prompt changed")),
        "{report:?}"
    );
    let w = h.world.borrow();
    let open = w.open_windows();
    let win = open.last().unwrap();
    let deny = flag(&win.spec.argv, "--disallowedTools").unwrap();
    assert!(!deny.split(',').any(|d| d == GH_MERGE_DENY), "{deny}");
    assert!(!deny.contains("--admin"), "{deny}");
}

pub(super) fn check(path: &Path) -> (ExitCode, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = crate::config_check(path, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn config_check_shows_each_projects_rules() {
    let f = Fixture::new();
    origin(&f.path("alpha"), "git@github.com:acme/widgets.git");
    let dir = f.path("crew").join("repos");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("acme.md"), file("acme/*", "when-ready", false, "")).unwrap();
    let path = f.write(&f.toml());
    let (code, out, err) = check(&path);
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    assert!(
        out.contains(&format!("# repo rules: {}", dir.display())),
        "{out}"
    );
    assert!(
        out.contains("# alpha: acme/widgets: rule file acme.md → when-ready (admin = false)"),
        "{out}"
    );
    std::fs::write(dir.join("again.md"), file("acme/*", "never", false, "")).unwrap();
    let (code, _, err) = check(&path);
    assert_eq!(code, ExitCode::FAILURE);
    assert!(
        err.contains("again.md") && err.contains("repo rule problem"),
        "{err}"
    );
}

#[test]
fn rules_parses_and_only_the_user_picks_a_config() {
    use crate::cli::{parse as cli, Command as C};
    use crate::repo_rules::cli::Args;
    let p = |a: &[&str]| cli(a.iter().map(std::ffi::OsString::from).collect());
    assert_eq!(
        p(&["rules"]),
        Ok(C::Rules(Args {
            project: None,
            config: None
        }))
    );
    assert_eq!(
        p(&["rules", "alpha", "--config", "x.toml"]),
        Ok(C::Rules(Args {
            project: Some("alpha".into()),
            config: Some("x.toml".into())
        }))
    );
    assert!(p(&["rules", "a", "b"]).is_err());
    assert!(p(&["rules", "--nope"]).is_err());
    let with = p(&["rules", "--config", "x.toml"]).unwrap();
    assert!(crate::authority::authorize(&with, crate::lead::Actor::User, None).is_ok());
}

#[test]
fn rules_reports_one_project_or_all() {
    let f = Fixture::new();
    origin(&f.path("alpha"), "git@github.com:you/dotfiles.git");
    let dir = f.path("crew").join("repos");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("dotfiles.md"),
        file("you/dotfiles", "push-main", false, ""),
    )
    .unwrap();
    let path = f.write(&f.toml());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = crate::repo_rules::cli::run(
        Args {
            project: Some("alpha".into()),
            config: Some(path.clone().into()),
        },
        &mut out,
        &mut err,
    );
    let out = String::from_utf8(out).unwrap();
    assert_eq!(code, ExitCode::SUCCESS, "{}", String::from_utf8_lossy(&err));
    assert!(out.contains(
        "alpha: you/dotfiles: rule file dotfiles.md → push-main (push the default branch, no PRs)"
    ));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        crate::repo_rules::cli::run(
            Args {
                project: None,
                config: Some(path.clone().into())
            },
            &mut out,
            &mut err
        ),
        ExitCode::SUCCESS
    );
    assert!(String::from_utf8(out)
        .unwrap()
        .contains("alpha: you/dotfiles"));
}
