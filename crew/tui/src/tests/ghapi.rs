//! `beagle crew gh api`'s allowlist (`ghapi/mod.rs`): the REST shapes the
//! review skills use, the flags, the refusals and the command line. Pure:
//! no gh, no files. GraphQL documents: `ghapi_graphql.rs`.

use std::ffi::OsString;

use crate::cli::{parse as parse_cli, Command};
use crate::ghapi::cli::Args;
use crate::ghapi::{allowed, classify, Call, Kind};

pub(super) const OWN: &str = "acme/widgets";

pub(super) fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

pub(super) fn ok(words: &[&str]) -> Call {
    classify(&args(words), OWN).unwrap_or_else(|r| panic!("{words:?}: {r:?}"))
}

/// The refusal's reason.
pub(super) fn no(words: &[&str]) -> String {
    match classify(&args(words), OWN) {
        Ok(c) => panic!("{words:?} was allowed: {c:?}"),
        Err(r) => r.reason,
    }
}

pub(super) fn call(kind: Kind, endpoint: &str, thread: Option<&str>) -> Call {
    Call {
        kind,
        endpoint: endpoint.to_owned(),
        thread: thread.map(str::to_owned),
    }
}

#[test]
fn rest_reads_in_the_own_repo_are_allowed() {
    let get = |e: &str| call(Kind::RestGet, e, None);
    let q = ".[] | select(.user.login==\"claude[bot]\")";
    assert_eq!(
        ok(&["repos/acme/widgets/pulls/1/reviews", "-q", q]),
        get("repos/acme/widgets/pulls/1/reviews")
    );
    // The query string never reaches the audit's endpoint.
    assert_eq!(
        ok(&["repos/acme/widgets/contents/action.yml?ref=abc"]),
        get("repos/acme/widgets/contents/action.yml")
    );
    assert_eq!(
        ok(&["repos/acme/widgets/branches/main/protection"]),
        get("repos/acme/widgets/branches/main/protection")
    );
    // A leading `/`, another case, an explicit GET with query fields.
    assert_eq!(
        ok(&[
            "/repos/Acme/Widgets/pulls",
            "-X",
            "GET",
            "-f",
            "state=open",
            "-i"
        ]),
        get("repos/Acme/Widgets/pulls")
    );
    assert_eq!(
        ok(&[
            "--paginate",
            "repos/acme/widgets",
            "--silent",
            "-t",
            "{{.id}}"
        ]),
        get("repos/acme/widgets")
    );
}

#[test]
fn the_three_rest_writes_are_allowed_with_exactly_their_fields() {
    let write = |e: &str| call(Kind::RestWrite, e, None);
    let e = "repos/acme/widgets/pulls/1/comments";
    assert_eq!(
        ok(&[e, "-f", "body=Fixed in abc.", "-F", "in_reply_to=123"]),
        write(e)
    );
    let e = "repos/acme/widgets/pulls/1/comments/123/replies";
    assert_eq!(ok(&["--method", "POST", e, "-f", "body=…"]), write(e));
    assert_eq!(ok(&["-XPOST", e, "-fbody=x"]), write(e));
    assert_eq!(ok(&["--method=post", e, "--raw-field=body=x"]), write(e));
    let e = "repos/acme/widgets/pulls/comments/123/reactions";
    assert_eq!(ok(&[e, "-f", "content=+1"]), write(e));
    assert_eq!(ok(&["-X=POST", e, "-F=content=eyes"]), write(e));
}

#[test]
fn other_methods_repos_and_paths_are_refused() {
    let own = "repos/acme/widgets/pulls/comments/1";
    for method in [
        ["--method", "DELETE"],
        ["-X", "PATCH"],
        ["-X", "delete"],
        ["--method=PUT", ""],
    ] {
        let mut a: Vec<&str> = method.iter().copied().filter(|m| !m.is_empty()).collect();
        a.push(own);
        let r = classify(&args(&a), OWN).unwrap_err();
        assert!(r.reason.ends_with("is not allowed"), "{a:?}: {}", r.reason);
        assert_eq!(r.kind, Some(Kind::RestWrite));
        assert_eq!(r.endpoint.as_deref(), Some(own));
    }
    let protection = "repos/acme/widgets/branches/main/protection";
    assert!(no(&["-XPUT", protection, "-F", "enforce_admins=true"]).contains("PUT"));
    assert!(no(&["-X=DELETE", protection]).contains("DELETE"));
    // Another repo: no writes, and no REST reads either.
    let other = no(&[
        "repos/other/thing/pulls/1/comments",
        "-f",
        "body=x",
        "-F",
        "in_reply_to=1",
    ]);
    assert!(
        other.contains("other/thing is not this session's repo"),
        "{other}"
    );
    assert!(no(&["repos/other/thing/pulls"]).contains("not this session's repo"));
    assert!(no(&["user"]).contains("not under repos/acme/widgets/"));
    no(&["https://api.github.com/repos/acme/widgets"]);
    assert!(no(&["repos/{owner}/{repo}/pulls"]).contains("not this session's repo"));
    // Climbing out of the repo, however spelled.
    for path in [
        "repos/acme/widgets/../../repos/other/thing/pulls",
        "repos/acme/widgets/%2e%2e/%2E%2E/user",
        "repos/acme/widgets/contents/%2F%2e%2e",
        "repos/acme/widgets//pulls",
        "repos/acme/widgets/./pulls",
        "repos/acme/widgets/pulls\\..",
    ] {
        assert!(no(&[path]).contains("no `..`"), "{path}");
    }
    // A POST that is not one of the three.
    assert!(
        no(&["repos/acme/widgets/issues/1/comments", "-f", "body=x"]).contains("not on the list")
    );
    assert!(no(&["repos/acme/widgets/pulls/1/merge", "-X", "PUT"]).contains("PUT"));
    assert!(no(&[
        "repos/acme/widgets/pulls/x/comments",
        "-f",
        "body=x",
        "-F",
        "in_reply_to=1"
    ])
    .contains("not on the list"));
}

#[test]
fn a_write_takes_exactly_its_fields() {
    let comments = "repos/acme/widgets/pulls/1/comments";
    // A new review comment (no in_reply_to) is refused: only replies.
    let r = no(&[comments, "-f", "body=x"]);
    assert!(r.contains("exactly the fields body and in_reply_to"), "{r}");
    for extra in [
        vec![
            comments,
            "-f",
            "body=x",
            "-F",
            "in_reply_to=1",
            "-f",
            "path=a.rs",
        ],
        vec![
            comments,
            "-f",
            "body=x",
            "-f",
            "body=y",
            "-F",
            "in_reply_to=1",
        ],
        vec![
            "repos/acme/widgets/pulls/1/comments/2/replies",
            "-f",
            "body=x",
            "-f",
            "commit_id=a",
        ],
        vec![
            "repos/acme/widgets/pulls/comments/2/reactions",
            "-f",
            "content=+1",
            "-f",
            "x=y",
        ],
        vec![
            "repos/acme/widgets/pulls/comments/2/reactions?x=1",
            "-f",
            "content=+1",
        ],
        vec![
            "repos/acme/widgets/pulls/comments/2/reactions",
            "-X",
            "POST",
        ],
    ] {
        assert!(no(&extra).contains("exactly the fields"), "{extra:?}");
    }
}

#[test]
fn flags_crew_cant_check_are_refused() {
    let e = "repos/acme/widgets/pulls";
    assert!(no(&[e, "-H", "Accept: x"]).contains("-H/--header"));
    assert!(no(&[e, "--header=X-Y: z"]).contains("-H/--header"));
    assert!(no(&["graphql", "--input", "q.json"]).contains("--input"));
    assert!(no(&[e, "--hostname", "ghe.example.com"]).contains("--hostname"));
    let file = no(&[
        "repos/acme/widgets/pulls/1/comments",
        "-F",
        "body=@notes.md",
        "-F",
        "in_reply_to=1",
    ]);
    assert!(file.contains("reads a file"), "{file}");
    assert!(no(&["graphql", "-F", "query=@q.graphql"]).contains("reads a file"));
    for flag in [
        "--verbose",
        "-p",
        "--cache=1h",
        "--",
        "-iX",
        "--paginate=true",
        "-",
    ] {
        assert!(
            no(&[e, flag]).contains("not a gh api flag crew allows"),
            "{flag}"
        );
    }
    assert!(no(&[e, "--repo", "acme/widgets"]).contains("right after `gh api`"));
    assert!(no(&[e, "repos/acme/widgets/issues"]).contains("one endpoint"));
    assert!(no(&["-f", "body=x"]).contains("give the endpoint"));
    assert!(no(&[e, "-f", "novalue"]).contains("key=value"));
    assert!(no(&[e, "-X"]).contains("needs a value"));
    assert!(no(&[e, "-X", "GET", "--method", "GET"]).contains("--method once"));
}

#[test]
fn a_refusal_says_what_is_allowed_in_one_line() {
    let line = allowed(OWN);
    assert!(!line.contains('\n'));
    for part in [
        "GraphQL queries",
        "resolveReviewThread, unresolveReviewThread, addPullRequestReviewThreadReply",
        "GET repos/acme/widgets/…",
        "repos/acme/widgets/pulls/comments/<id>/reactions (-f content)",
    ] {
        assert!(line.contains(part), "{part}");
    }
}

#[test]
fn the_command_line_takes_repo_first_then_gh_apis_own_arguments() {
    let parse = |words: &[&str]| parse_cli(words.iter().map(OsString::from).collect());
    let cmd = |repo: Option<&str>, rest: &[&str]| {
        Command::GhApi(Args {
            repo: repo.map(str::to_owned),
            args: args(rest),
            help: false,
        })
    };
    assert_eq!(
        parse(&["gh", "api", "--repo", "acme/widgets", "repos/acme/widgets"]).unwrap(),
        cmd(Some("acme/widgets"), &["repos/acme/widgets"])
    );
    assert_eq!(
        parse(&[
            "gh",
            "api",
            "--repo=acme/widgets",
            "graphql",
            "-f",
            "query={ a }"
        ])
        .unwrap(),
        cmd(Some("acme/widgets"), &["graphql", "-f", "query={ a }"])
    );
    assert_eq!(
        parse(&["gh", "api", "-X", "POST", "x"]).unwrap(),
        cmd(None, &["-X", "POST", "x"])
    );
    assert!(matches!(
        parse(&["gh", "api", "--help"]).unwrap(),
        Command::GhApi(Args { help: true, .. })
    ));
    assert!(parse(&["gh"]).unwrap_err().contains("or `gh api …`"));
    // Anything but `api` is a read, checked (and refused) when it runs.
    assert!(matches!(
        parse(&["gh", "pr", "merge"]).unwrap(),
        Command::GhRead(_)
    ));
    assert!(parse(&["gh", "api"])
        .unwrap_err()
        .contains("give gh api's arguments"));
    assert!(parse(&["gh", "api", "--repo"])
        .unwrap_err()
        .contains("--repo: needs"));
    assert!(parse(&["gh", "api", "--repo", "a/b"])
        .unwrap_err()
        .contains("give gh api's"));
}
