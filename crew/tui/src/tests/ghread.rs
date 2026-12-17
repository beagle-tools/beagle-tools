//! `beagle crew gh <read>`'s command line and allowlist (`ghread/mod.rs`):
//! the read commands, crew's own `--repo`, what is refused and why, gh's
//! command line, and the prompts that point sessions at it.

use std::ffi::OsString;

use super::prompts::ctx;
use crate::cli::{parse, Command};
use crate::ghread::{argv, check, repo_name, Args, Read, READS};
use crate::prompts::{render, Role};

fn os(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

fn words(w: &[&str]) -> Vec<String> {
    w.iter().map(|s| (*s).to_owned()).collect()
}

fn read_args(cmd: &[&str]) -> Args {
    match parse(os(cmd)) {
        Ok(Command::GhRead(a)) => a,
        other => panic!("{cmd:?}: {other:?}"),
    }
}

#[test]
fn gh_api_still_goes_to_the_api_allowlist() {
    match parse(os(&[
        "gh",
        "api",
        "--repo",
        "acme/widgets",
        "repos/acme/widgets",
    ])) {
        Ok(Command::GhApi(a)) => {
            assert_eq!(a.repo.as_deref(), Some("acme/widgets"));
            assert_eq!(a.args, ["repos/acme/widgets"]);
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        parse(os(&["gh", "api", "--help"])),
        Ok(Command::GhApi(a)) if a.help
    ));
}

#[test]
fn every_read_parses_with_crews_repo_flag_taken_out() {
    for sub in READS {
        let mut cmd = vec!["gh"];
        cmd.extend(sub.split(' '));
        let tail: &[&str] = if sub == "repo view" {
            &["--json", "name"]
        } else {
            &["12", "--json", "state"]
        };
        cmd.extend(tail);
        cmd.extend(["--repo", "Acme/Widgets"]);
        let a = read_args(&cmd);
        assert_eq!(a.repo.as_deref(), Some("Acme/Widgets"), "{sub}");
        assert!(
            !a.words.iter().any(|w| w == "--repo" || w.contains("Acme")),
            "{sub}"
        );
        assert_eq!(
            check(&a.words),
            Ok(Read {
                sub,
                args: words(tail)
            }),
            "{sub}"
        );
    }
    // --repo anywhere, in either spelling; or left out (a lead's own).
    let a = read_args(&[
        "gh",
        "--repo=acme/widgets",
        "run",
        "view",
        "9",
        "--log-failed",
    ]);
    assert_eq!(a.repo.as_deref(), Some("acme/widgets"));
    assert_eq!(a.words, words(&["run", "view", "9", "--log-failed"]));
    assert_eq!(read_args(&["gh", "pr", "status"]).repo, None);
    assert!(read_args(&["gh", "--help"]).help);
    for (cmd, why) in [
        (&["gh"][..], "give a read"),
        (
            &["gh", "pr", "view", "--repo"][..],
            "--repo: needs OWNER/REPO",
        ),
        (
            &["gh", "pr", "view", "--repo", "a/b", "--repo=c/d"][..],
            "--repo: given twice",
        ),
    ] {
        let e = parse(os(cmd)).unwrap_err();
        assert!(e.contains(why), "{cmd:?}: {e}");
    }
}

#[test]
fn writes_and_other_commands_are_refused_with_what_is_allowed() {
    for cmd in [
        &["pr", "merge", "1"][..],
        &["pr", "create", "--fill"],
        &["pr", "comment", "1", "-b", "hi"],
        &["pr", "review", "1", "--approve"],
        &["pr", "edit", "1"],
        &["pr", "close", "1"],
        &["run", "rerun", "9"],
        &["run", "watch", "9"],
        &["issue", "create"],
        &["repo", "delete"],
        &["api", "graphql"],
        &["pr"],
        &["auth", "token"],
        &["pr", "--web", "view"],
    ] {
        let e = check(&words(cmd)).unwrap_err();
        assert!(
            e.starts_with("crew runs only these gh commands: pr view, pr checks, pr diff"),
            "{cmd:?}: {e}"
        );
    }
}

#[test]
fn flags_beyond_reading_are_refused_without_quoting_them() {
    for (arg, why) in [
        ("--web", "--web opens a browser"),
        ("--web=true", "--web opens a browser"),
        ("-w", "-w (--web) opens a browser"),
        ("--hostname", "--hostname is not allowed"),
        ("--hostname=ghe.example.com", "--hostname is not allowed"),
        ("-R", "-R is crew's"),
        ("-Rother/thing", "-R is crew's"),
        ("--watch", "--watch waits"),
        ("-cw", "short flags one at a time"),
        ("-L50", "short flags one at a time"),
        ("https://github.com/other/thing/pull/1", "not a URL"),
        ("github.com/other/thing/pull/1", "not a URL"),
    ] {
        let e = check(&words(&["pr", "view", arg])).unwrap_err();
        assert!(e.contains(why), "{arg}: {e}");
        if arg.len() > 3 && !arg.starts_with("--") {
            assert!(!e.contains(arg), "the reason quotes {arg}: {e}");
        }
    }
    for ok in [
        &["run", "view", "9", "--log-failed"][..],
        &["run", "view", "9", "--log"],
        &["pr", "checks", "12", "--required"],
        &["pr", "list", "-L", "5", "-s", "merged"],
        &["pr", "view", "12", "--json", "state", "-q", ".state"],
        &["pr", "diff", "12", "--name-only"],
        &["repo", "view", "-b", "main", "--json", "name"],
    ] {
        assert!(check(&words(ok)).is_ok(), "{ok:?}");
    }
    // repo view takes the repo as its argument, and crew gives it.
    let e = check(&words(&["repo", "view", "other/thing"])).unwrap_err();
    assert!(e.contains("crew names the repo"), "{e}");
}

#[test]
fn gh_gets_crews_repo_last_or_as_repo_views_argument() {
    let pr = check(&words(&["pr", "view", "12", "--comments"])).unwrap();
    assert_eq!(
        argv("/bin/gh", &pr, "acme/widgets"),
        words(&[
            "/bin/gh",
            "pr",
            "view",
            "12",
            "--comments",
            "--repo",
            "acme/widgets"
        ])
    );
    let repo = check(&words(&["repo", "view", "--json", "name"])).unwrap();
    assert_eq!(
        argv("gh", &repo, "acme/widgets"),
        words(&["gh", "repo", "view", "acme/widgets", "--json", "name"])
    );
}

#[test]
fn repo_names_are_owner_slash_repo() {
    assert_eq!(
        repo_name("Acme/Wid-gets.js").as_deref(),
        Some("acme/wid-gets.js")
    );
    for bad in [
        "acme", "a/b/c", "-x/y", "a/ b", "../x", "a/", "/b", "a/.git",
    ] {
        assert_eq!(repo_name(bad), None, "{bad}");
    }
}

#[test]
fn the_prompts_send_reads_through_crew_gh() {
    let manager = render(Role::Manager, &ctx(false));
    let lead = render(Role::Lead, &ctx(false));
    for (label, text) in [("manager", &manager), ("lead", &lead)] {
        for p in [
            "crew runs it as that repo's GitHub login",
            "Never run plain `gh` on another\n  org's repo",
            "`beagle crew gh",
        ] {
            let flat = text.replace("\n  ", " ");
            assert!(
                flat.contains(&p.replace("\n  ", " ")),
                "{label}: missing {p:?}"
            );
        }
    }
    assert!(manager.contains("--repo <owner>/<repo>`:"));
    assert!(lead.contains("(leave out `--repo` for\n  your own repo)"));
}
