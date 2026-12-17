//! `beagle crew gh api` run by a lead, the manager and the user against a
//! fake gh (`Host::run_gh`): whose repo, which login, the thread check
//! before a mutation, the exit code, and the audit line.

use super::lead::H;
use super::repo_identity::harness;
use super::repo_rules_launch::{audit_lines, origin};
use crate::lead::gh_user::with_token;
use crate::lead::Actor;

const LOGIN: &str = "your-login";
const GH: &str = "/opt/fake/bin/gh";
const RESOLVE: &str = "query=mutation($id:ID!){ resolveReviewThread(input:{threadId:$id}){ \
                       thread{ isResolved } } }";
const REPLY_BODY: &str = "body=Fixed in abc.";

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

fn gh_api(h: &H, actor: Actor, repo: Option<&str>, words: &[&str]) -> Result<i32, String> {
    h.run(actor, |c| c.gh_api(repo, &args(words)))
}

fn runs(h: &H) -> Vec<Vec<String>> {
    h.world.borrow().gh_runs.clone()
}

/// The `gh.api` audit lines.
fn audited(h: &H) -> Vec<serde_json::Value> {
    audit_lines(h)
        .into_iter()
        .filter(|l| l["action"] == "gh.api")
        .collect()
}

#[test]
fn a_lead_runs_the_call_as_its_repos_login() {
    let h = lead("gh_user = \"your-login\"");
    let call = [
        "repos/acme/widgets/pulls/1/comments",
        "-f",
        REPLY_BODY,
        "-F",
        "in_reply_to=123",
    ];
    assert_eq!(gh_api(&h, Actor::Lead, None, &call), Ok(0));
    let mut plain = args(&[GH, "api"]);
    plain.extend(args(&call));
    // The token script fetches the login's token; crew never sees it.
    let want = with_token(plain, Some((LOGIN.to_owned(), GH.into())));
    assert_eq!(runs(&h), vec![want]);
    assert_eq!(runs(&h)[0][..2], ["/bin/sh", "-c"]);
    let lines = audited(&h);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["result"], "ok");
    assert_eq!(lines[0]["project"], "alpha");
    assert_eq!(lines[0]["actor"]["kind"], "lead");
    assert_eq!(
        lines[0]["detail"],
        serde_json::json!({
            "repo": "acme/widgets",
            "kind": "rest_write",
            "endpoint": "repos/acme/widgets/pulls/1/comments",
        })
    );
    // Never a field's value.
    let text = lines[0].to_string();
    assert!(
        !text.contains("Fixed in abc") && !text.contains("123"),
        "{text}"
    );
}

#[test]
fn without_a_login_crew_runs_plain_gh_and_passes_its_exit_code_on() {
    let h = lead("");
    h.world.borrow_mut().gh_exit = 4;
    let call = ["repos/acme/widgets/pulls/1/reviews", "-q", ".[].id"];
    assert_eq!(gh_api(&h, Actor::Lead, Some("ACME/Widgets"), &call), Ok(4));
    let mut want = args(&[GH, "api"]);
    want.extend(args(&call));
    assert_eq!(runs(&h), vec![want]);
    let line = &audited(&h)[0];
    assert_eq!(line["result"], "error");
    assert_eq!(line["detail"]["kind"], "rest_get");
    assert_eq!(line["detail"]["reason"], "gh exited 4");
}

#[test]
fn a_mutation_runs_only_on_a_thread_in_the_own_repo() {
    let h = lead("gh_user = \"your-login\"");
    {
        let mut w = h.world.borrow_mut();
        w.gh_threads
            .insert("PRRT_own".to_owned(), "Acme/Widgets".to_owned());
        w.gh_threads
            .insert("PRRT_other".to_owned(), "other/thing".to_owned());
    }
    let call = ["graphql", "-f", RESOLVE, "-f", "id=PRRT_own"];
    assert_eq!(gh_api(&h, Actor::Lead, None, &call), Ok(0));
    let r = runs(&h);
    assert_eq!(r.len(), 2, "the lookup, then the mutation");
    // The lookup runs as the same login, with the thread as a variable.
    assert_eq!(
        r[0][..6],
        with_token(vec![], Some((LOGIN.into(), GH.into())))[..]
    );
    assert!(r[0].contains(&"id=PRRT_own".to_owned()));
    assert!(r[0]
        .iter()
        .any(|a| a.contains("on PullRequestReviewThread")));
    assert_eq!(r[1].last().unwrap(), "id=PRRT_own");
    assert_eq!(
        audited(&h)[0]["detail"],
        serde_json::json!({
            "repo": "acme/widgets",
            "kind": "graphql_mutation",
            "endpoint": "resolveReviewThread",
        })
    );

    // Another repo's thread, or no thread at all: refused after the lookup.
    for (id, want) in [
        (
            "PRRT_other",
            "the review thread is in other/thing, not acme/widgets",
        ),
        ("PRRT_gone", "that id is not a pull request review thread"),
    ] {
        let before = runs(&h).len();
        let call = ["graphql", "-f", RESOLVE, "-f", &format!("id={id}")];
        let e = gh_api(&h, Actor::Lead, None, &call).unwrap_err();
        assert!(e.contains(want), "{e}");
        assert_eq!(runs(&h).len(), before + 1, "only the lookup ran");
        let line = audited(&h).pop().unwrap();
        assert_eq!(line["result"], "refused");
        assert_eq!(line["detail"]["kind"], "graphql_mutation");
        assert!(!line.to_string().contains(id), "no thread id in the audit");
    }
}

#[test]
fn a_lead_may_not_aim_at_another_repo() {
    let h = lead("gh_user = \"your-login\"");
    let e = gh_api(
        &h,
        Actor::Lead,
        Some("other/thing"),
        &["repos/other/thing/pulls"],
    )
    .unwrap_err();
    assert!(
        e.contains("a lead calls only its own repo, acme/widgets"),
        "{e}"
    );
    // Without --repo the path is checked against its own repo.
    let e = gh_api(&h, Actor::Lead, None, &["repos/other/thing/pulls"]).unwrap_err();
    assert!(e.contains("other/thing is not this session's repo"), "{e}");
    assert!(e.contains("crew runs only GraphQL queries"), "{e}");
    for (words, why) in [
        (
            vec!["--method", "DELETE", "repos/acme/widgets/pulls/comments/1"],
            "DELETE",
        ),
        (vec!["-H", "X: y", "repos/acme/widgets"], "-H/--header"),
    ] {
        let e = gh_api(&h, Actor::Lead, None, &words).unwrap_err();
        assert!(e.contains(why), "{e}");
    }
    assert!(runs(&h).is_empty(), "nothing ran");
    let lines = audited(&h);
    assert_eq!(lines.len(), 4);
    assert!(lines.iter().all(|l| l["result"] == "refused"));
    assert_eq!(lines[2]["detail"]["kind"], "rest_write");
    assert_eq!(lines[2]["detail"]["reason"], "DELETE is not allowed");
}

#[test]
fn the_manager_and_the_user_name_a_leads_repo() {
    let h = lead("gh_user = \"your-login\"");
    let call = [
        "repos/acme/widgets/pulls/1/comments/2/replies",
        "-f",
        "body=ok",
    ];
    for actor in [Actor::Manager, Actor::User] {
        let e = gh_api(&h, actor, None, &call).unwrap_err();
        assert!(e.contains("give --repo <owner>/<repo>"), "{e}");
        let e = gh_api(&h, actor, Some("other/thing"), &["repos/other/thing"]).unwrap_err();
        assert!(
            e.contains("--repo other/thing: no crew lead works in it"),
            "{e}"
        );
    }
    assert_eq!(runs(&h), Vec::<Vec<String>>::new());
    assert_eq!(
        gh_api(&h, Actor::Manager, Some("acme/widgets"), &call),
        Ok(0)
    );
    assert_eq!(runs(&h).len(), 1);
    assert_eq!(runs(&h)[0][5], LOGIN, "as the repo's login");
    let line = audited(&h).pop().unwrap();
    assert_eq!(line["result"], "ok");
    assert_eq!(line["project"], "alpha", "the lead whose repo it is");
    assert_eq!(line["actor"]["kind"], "manager");
}

#[test]
fn a_lead_in_a_folder_with_no_origin_is_refused() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let pid = h.record("alpha").pid.unwrap();
    h.world.borrow_mut().ancestors = vec![pid];
    let e = gh_api(&h, Actor::Lead, None, &["repos/acme/widgets"]).unwrap_err();
    assert!(e.contains("no GitHub `origin` remote"), "{e}");
    // A lead's repo comes from its own record, not a claim.
    origin(&h.fx.path("beta"), "git@github.com:other/thing.git");
    h.world.borrow_mut().ancestors.clear();
    let e = gh_api(&h, Actor::Lead, Some("other/thing"), &["repos/other/thing"]).unwrap_err();
    assert!(e.contains("no lead found"), "{e}");
    assert_eq!(runs(&h), Vec::<Vec<String>>::new());
}
