//! `beagle crew gh <read>` run by a lead and the manager against a fake gh
//! (`Host::run_gh`): which repo, which login, crew's `--repo`, the exit
//! code, and the `gh.read` audit line.

use super::lead::H;
use super::repo_identity::harness;
use super::repo_rules_launch::{audit_lines, rules_dir};
use crate::lead::gh_user::with_token;
use crate::lead::Actor;

const LOGIN: &str = "your-login";
const GH: &str = "/opt/fake/bin/gh";

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

/// `alpha`'s lead started in a clone of acme/widgets (its rule file with
/// `extra`), running this command.
fn lead(extra: &str) -> H {
    let h = harness(extra, &[LOGIN]);
    h.start("alpha").unwrap();
    let pid = h.record("alpha").pid.unwrap();
    h.world.borrow_mut().ancestors = vec![4242, pid, 1];
    h
}

fn read(h: &H, actor: Actor, repo: Option<&str>, words: &[&str]) -> Result<i32, String> {
    h.run(actor, |c| c.gh_read(repo, &args(words)))
}

fn runs(h: &H) -> Vec<Vec<String>> {
    h.world.borrow().gh_runs.clone()
}

/// The `gh.read` audit lines.
fn audited(h: &H) -> Vec<serde_json::Value> {
    audit_lines(h)
        .into_iter()
        .filter(|l| l["action"] == "gh.read")
        .collect()
}

#[test]
fn a_lead_reads_its_own_repo_as_its_login() {
    let h = lead("gh_user = \"your-login\"");
    let words = ["pr", "checks", "4711", "--jq", ".headRefName"];
    assert_eq!(read(&h, Actor::Lead, None, &words), Ok(0));
    let plain = args(&[
        GH,
        "pr",
        "checks",
        "4711",
        "--jq",
        ".headRefName",
        "--repo",
        "acme/widgets",
    ]);
    assert_eq!(
        runs(&h),
        vec![with_token(plain, Some((LOGIN.to_owned(), GH.into())))]
    );
    let lines = audited(&h);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["result"], "ok");
    assert_eq!(lines[0]["project"], "alpha");
    assert_eq!(lines[0]["actor"]["kind"], "lead");
    assert_eq!(
        lines[0]["detail"],
        serde_json::json!({ "repo": "acme/widgets", "sub": "pr checks", "login_mapped": true })
    );
    let text = lines[0].to_string();
    assert!(
        !text.contains("4711") && !text.contains("headRefName"),
        "{text}"
    );
}

#[test]
fn an_unmapped_repo_runs_plain_gh_and_passes_its_exit_code_on() {
    let h = lead("");
    h.world.borrow_mut().gh_exit = 8;
    assert_eq!(read(&h, Actor::Lead, None, &["pr", "view", "3"]), Ok(8));
    assert_eq!(
        runs(&h),
        vec![args(&[GH, "pr", "view", "3", "--repo", "acme/widgets"])]
    );
    let line = &audited(&h)[0];
    assert_eq!(line["result"], "error");
    assert_eq!(line["detail"]["login_mapped"], false);
    assert_eq!(line["detail"]["reason"], "gh exited 8");
}

#[test]
fn the_manager_gives_the_repo_and_gets_that_repos_login() {
    let h = lead("gh_user = \"your-login\"");
    let e = read(&h, Actor::Manager, None, &["pr", "view", "1"]).unwrap_err();
    assert!(e.contains("give --repo <owner>/<repo>"), "{e}");
    let e = read(&h, Actor::Manager, Some("not a repo"), &["pr", "view", "1"]).unwrap_err();
    assert!(e.contains("--repo: give OWNER/REPO"), "{e}");
    assert!(runs(&h).is_empty(), "nothing ran");

    assert_eq!(
        read(
            &h,
            Actor::Manager,
            Some("Acme/Widgets"),
            &["pr", "view", "1"]
        ),
        Ok(0)
    );
    assert_eq!(runs(&h)[0][5], LOGIN, "as the repo's login");
    let line = audited(&h).pop().unwrap();
    assert_eq!(line["project"], "alpha", "the lead whose repo it is");
    assert_eq!(line["actor"]["kind"], "manager");

    // Another org's repo, with its own login: any repo may be read.
    std::fs::write(
        rules_dir(&h).join("other.md"),
        "+++\nmatch = \"other/*\"\nmerge = \"never\"\ngh_user = \"work-login\"\n+++\n- Rules.\n",
    )
    .unwrap();
    let words = ["run", "view", "9", "--log-failed"];
    assert_eq!(read(&h, Actor::Manager, Some("Other/Thing"), &words), Ok(0));
    let plain = args(&[
        GH,
        "run",
        "view",
        "9",
        "--log-failed",
        "--repo",
        "other/thing",
    ]);
    assert_eq!(
        runs(&h).pop().unwrap(),
        with_token(plain, Some(("work-login".to_owned(), GH.into())))
    );
    let line = audited(&h).pop().unwrap();
    assert!(line["project"].is_null(), "no lead works in it: {line}");
    assert_eq!(line["detail"]["repo"], "other/thing");
    assert_eq!(line["detail"]["login_mapped"], true);
}

#[test]
fn a_lead_may_read_another_repo_with_repo() {
    let h = lead("gh_user = \"your-login\"");
    assert_eq!(
        read(&h, Actor::Lead, Some("other/thing"), &["issue", "list"]),
        Ok(0)
    );
    assert_eq!(
        runs(&h),
        vec![args(&[GH, "issue", "list", "--repo", "other/thing"])],
        "no rule names a login for other/thing: plain gh"
    );
    let line = audited(&h).pop().unwrap();
    assert_eq!(line["project"], "alpha");
    assert_eq!(line["detail"]["login_mapped"], false);
}

#[test]
fn repo_view_gets_the_repo_as_its_argument() {
    let h = lead("");
    assert_eq!(
        read(&h, Actor::Lead, None, &["repo", "view", "--json", "name"]),
        Ok(0)
    );
    assert_eq!(
        runs(&h),
        vec![args(&[
            GH,
            "repo",
            "view",
            "acme/widgets",
            "--json",
            "name"
        ])]
    );
}

#[test]
fn refusals_run_nothing_and_are_audited_without_arguments() {
    let h = lead("gh_user = \"your-login\"");
    let e = read(&h, Actor::Lead, None, &["pr", "merge", "5", "--admin"]).unwrap_err();
    assert!(
        e.starts_with("gh refused: crew runs only these gh commands"),
        "{e}"
    );
    let e = read(&h, Actor::Lead, None, &["pr", "view", "5", "--web"]).unwrap_err();
    assert!(e.contains("--web opens a browser"), "{e}");
    let e = read(&h, Actor::Lead, None, &["pr", "view", "-Rother/thing"]).unwrap_err();
    assert!(e.contains("-R is crew's"), "{e}");
    assert!(runs(&h).is_empty(), "nothing ran");
    let lines = audited(&h);
    assert_eq!(lines.len(), 3);
    for l in &lines {
        assert_eq!(l["result"], "refused");
        assert_eq!(l["detail"]["repo"], "acme/widgets");
        let text = l.to_string();
        assert!(
            !text.contains("--admin") && !text.contains("other/thing"),
            "{text}"
        );
    }
}
