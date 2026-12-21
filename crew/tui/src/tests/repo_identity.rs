//! A repo rule file's identity (`crew/docs/design.md`, "Repo identity"):
//! the header fields, a lead's gh login and git author against a fake gh,
//! the token script against a fake `gh` program, and the reports.

use std::path::Path;
use std::process::{Command, ExitCode};

use super::lead::H;
use super::repo_rules_launch::{audit_lines, check, origin, rules_dir};
use super::Fixture;
use crate::fakes::flag;
use crate::lead::gh_user::{not_signed_in, with_token, TOKEN_ARGV0};
use crate::repo_rules::{parse, Identity};

pub(super) const LOGIN: &str = "your-login";
const ID: u64 = 4242;
pub(super) const NOREPLY: &str = "4242+your-login@users.noreply.github.com";

pub(super) fn rule(extra: &str) -> String {
    format!("+++\nmatch = \"acme/*\"\nmerge = \"never\"\n{extra}\n+++\n- Rules.\n")
}

/// A harness whose `alpha` is a clone of acme/widgets under `rule(extra)`,
/// with gh signed in as `signed_in` and knowing [`LOGIN`]'s id.
pub(super) fn harness(extra: &str, signed_in: &[&str]) -> H {
    let h = H::new("");
    origin(&h.fx.path("alpha"), "git@github.com:acme/widgets.git");
    std::fs::write(rules_dir(&h).join("acme.md"), rule(extra)).unwrap();
    let mut w = h.world.borrow_mut();
    w.gh_logins = signed_in.iter().map(|s| (*s).to_owned()).collect();
    w.gh_ids.insert(LOGIN.to_owned(), ID);
    drop(w);
    h
}

pub(super) fn git_all(dir: &Path, key: &str) -> Vec<String> {
    let out = std::process::Command::new("git")
        .args(["config", "--local", "--get-all", key])
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

pub(super) fn git_config(dir: &Path, key: &str) -> String {
    let out = Command::new("git")
        .args(["config", "--local", key])
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[test]
fn the_header_fields_are_validated() {
    let id = |extra: &str| parse("acme.md", &rule(extra)).map(|f| f.identity);
    assert_eq!(id("").unwrap(), None);
    assert_eq!(
        id("gh_user = \"your-login\"").unwrap(),
        Some(Identity {
            gh_user: Some(LOGIN.to_owned()),
            git_name: None,
            git_email: None,
        })
    );
    let both = id("git_name = \"Your Name\"\ngit_email = \"you@example.com\"").unwrap();
    assert_eq!(both.unwrap().name(), Some("Your Name"));
    for (extra, want) in [
        (
            "gh_user = \"-bad\"",
            "gh_user: `-bad` is not a GitHub login",
        ),
        ("gh_user = \"a b\"", "is not a GitHub login"),
        ("gh_user = \"a--b\"", "is not a GitHub login"),
        (
            "gh_user = \"your-login\"\ngit_email = \"nope\"",
            "git_email: `nope` is not an email",
        ),
        (
            "gh_user = \"your-login\"\ngit_email = \"a b@example.com\"",
            "not an email",
        ),
        (
            "gh_user = \"your-login\"\ngit_name = \"Evil <x@y.z>\"",
            "git_name:",
        ),
        ("git_name = \"Only Name\"", "go together"),
        ("git_email = \"you@example.com\"", "go together"),
        ("gh_user = 7", "header:"),
        ("gh_token = \"x\"", "header:"),
    ] {
        let e = id(extra).unwrap_err();
        assert!(e.contains(want), "{extra}: {e}");
    }
}

#[test]
fn a_lead_runs_gh_and_git_as_its_repos_login() {
    let h = harness("gh_user = \"your-login\"", &["someone-else", "Your-Login"]);
    h.start("alpha").unwrap();
    let rec = h.record("alpha");
    let w = h.world.borrow();
    let spec = &w.open_windows()[0].spec;
    // The window's shell gets the token itself, then becomes Claude.
    assert_eq!(spec.argv[..2], ["/bin/sh", "-c"]);
    assert_eq!(
        spec.argv[3..6],
        [TOKEN_ARGV0, "/opt/fake/bin/gh", LOGIN].map(str::to_owned)
    );
    assert_eq!(spec.argv[6], rec.claude.path.display().to_string());
    assert_eq!(
        flag(&spec.argv, "--session-id"),
        Some(rec.session_id.as_str())
    );
    // No token in anything Rex saves.
    assert!(spec.env.iter().all(|(k, _)| !k.contains("TOKEN")));
    // The clone's git author: the login and its noreply address.
    let alpha = h.fx.path("alpha");
    assert_eq!(git_config(&alpha, "user.name"), LOGIN);
    assert_eq!(git_config(&alpha, "user.email"), NOREPLY);
    assert_eq!(w.gh_id_lookups, [LOGIN]);
    // HTTPS pushes ask gh (GH_TOKEN), whatever the user's global helpers.
    assert_eq!(
        git_all(&alpha, crate::lead::gh_user::CREDENTIAL_KEY),
        [
            String::new(),
            crate::lead::gh_user::credential_helper(Path::new("/opt/fake/bin/gh"), "your-login")
        ]
    );
    let prompt = std::fs::read_to_string(&rec.role_prompt_file).unwrap();
    assert!(
        prompt.contains("as the GitHub login `your-login`") && prompt.contains("gh auth switch"),
        "{prompt}"
    );
    drop(w);
    let applied: Vec<_> = audit_lines(&h)
        .into_iter()
        .filter(|l| l["action"] == "identity.applied")
        .collect();
    assert_eq!(applied.len(), 1, "{applied:?}");
    assert_eq!(
        applied[0]["detail"],
        serde_json::json!({ "login": LOGIN, "repo": "acme/widgets" })
    );
    // The id is cached: a fresh session asks gh nothing more, and the
    // helper is set again, not added twice.
    h.lead("alpha", true).unwrap();
    assert_eq!(
        git_all(&alpha, crate::lead::gh_user::CREDENTIAL_KEY).len(),
        2
    );
    assert_eq!(h.world.borrow().gh_id_lookups, [LOGIN]);
    let cache = std::fs::read_to_string(h.fx.path("state").join("gh-users.json")).unwrap();
    assert!(cache.contains("\"your-login\": 4242"), "{cache}");
}

#[test]
fn a_login_gh_does_not_hold_refuses_the_lead_in_one_line() {
    let h = harness("gh_user = \"your-login\"", &["someone-else"]);
    let e = h.start("alpha").unwrap_err();
    assert_eq!(e, not_signed_in(LOGIN));
    assert_eq!(
        e,
        "`your-login` isn't signed in to gh: run `gh auth login` and pick it"
    );
    assert_eq!(h.windows(), 0);
    assert_eq!(git_config(&h.fx.path("alpha"), "user.email"), "");
}

#[test]
fn resume_and_fresh_apply_the_identity_again() {
    let h = harness("", &[LOGIN]);
    h.start("alpha").unwrap();
    assert_eq!(
        h.world.borrow().open_windows()[0].spec.argv[0],
        h.record("alpha").claude.path.display().to_string()
    );
    std::fs::write(
        rules_dir(&h).join("acme.md"),
        rule("gh_user = \"your-login\"\ngit_email = \"you@example.com\""),
    )
    .unwrap();
    let pid = h.record("alpha").pid.unwrap();
    h.world.borrow_mut().kill9(pid);
    h.lead("alpha", false).unwrap();
    let last = |h: &H| {
        h.world
            .borrow()
            .open_windows()
            .last()
            .unwrap()
            .spec
            .argv
            .clone()
    };
    assert_eq!(last(&h)[5], LOGIN);
    let alpha = h.fx.path("alpha");
    assert_eq!(git_config(&alpha, "user.email"), "you@example.com");
    assert!(
        h.world.borrow().gh_id_lookups.is_empty(),
        "an explicit git_email asks nothing"
    );
    h.lead("alpha", true).unwrap();
    assert_eq!(last(&h)[5], LOGIN);
}

#[test]
fn a_git_author_without_a_login_sets_only_git() {
    let h = harness(
        "git_name = \"Your Name\"\ngit_email = \"you@example.com\"",
        &[],
    );
    h.start("alpha").unwrap();
    let argv = h.world.borrow().open_windows()[0].spec.argv.clone();
    assert_ne!(argv[0], "/bin/sh");
    assert_eq!(git_config(&h.fx.path("alpha"), "user.name"), "Your Name");
}

/// A fake `gh` in `dir`: prints a token for `your-login` only when no
/// token came in from outside.
fn fake_gh(dir: &Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let gh = dir.join("gh");
    std::fs::write(
        &gh,
        "#!/bin/sh\n[ -n \"$GH_TOKEN$GITHUB_TOKEN\" ] && { echo leaked; exit 0; }\n\
         [ \"$*\" = \"auth token --hostname github.com --user your-login\" ] || exit 1\n\
         echo gho_fresh\n",
    )
    .unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    gh
}

#[test]
fn the_token_script_sets_gh_token_and_refuses_an_unknown_login() {
    let f = Fixture::new();
    let gh = fake_gh(&f.path(""));
    let show = vec![
        "/bin/sh".to_owned(),
        "-c".to_owned(),
        "printf '%s|%s' \"$GH_TOKEN\" \"${GITHUB_TOKEN-unset}\"".to_owned(),
    ];
    let run = |login: &str| {
        let argv = with_token(show.clone(), Some((login.to_owned(), gh.clone())));
        Command::new(&argv[0])
            .args(&argv[1..])
            .env("GH_TOKEN", "stale")
            .env("GITHUB_TOKEN", "stale")
            .output()
            .unwrap()
    };
    let out = run(LOGIN);
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "gho_fresh|unset");
    let out = run("stranger");
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        format!("beagle crew: {}\n", not_signed_in("stranger"))
    );
    assert_eq!(with_token(show.clone(), None), show);
}

#[test]
fn config_check_and_rules_show_the_identity() {
    let f = Fixture::new();
    origin(&f.path("alpha"), "git@github.com:acme/widgets.git");
    let dir = f.path("crew").join("repos");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("acme.md"), rule("gh_user = \"your-login\"")).unwrap();
    let (code, out, err) = check(&f.write(&f.toml()));
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    assert!(
        out.contains(
            "# alpha: acme/widgets: rule file acme.md → never (PR required, never merge); as \
             your-login, git author your-login <the noreply address of your-login>"
        ),
        "{out}"
    );
    std::fs::write(dir.join("acme.md"), rule("gh_user = \"bad login\"")).unwrap();
    let (code, _, err) = check(&f.write(&f.toml()));
    assert_eq!(code, ExitCode::FAILURE);
    assert!(err.contains("acme.md: gh_user:"), "{err}");
}
