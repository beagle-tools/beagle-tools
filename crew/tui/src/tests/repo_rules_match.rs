//! Repo rules: which file a lead's repo matches (from its `origin` URL),
//! and that only a rule file's header grants anything, in the lead's own
//! repo only (`crew/docs/design.md`, "Repo rules").

use std::path::Path;

use beagle_utils::claude_tools::GH_MERGE_DENY;

use super::lead::H;
use super::repo_rules::{policy, rule};
use super::security::denied;
use super::Fixture;
use crate::config::load;
use crate::lead::Actor;
use crate::repo_rules::{find, host_of_url, parse, repo_of_url, Merge, Policy};
use crate::rules::{tool_rules_for, Session};

const PATH: &str = "/cfg/crew.toml";

#[test]
fn remote_urls_name_owner_and_repo() {
    for url in [
        "https://github.com/Acme/Widgets.git",
        "https://github.com/acme/widgets",
        "https://github.com/acme/widgets/",
        "ssh://git@github.com/acme/widgets.git",
        "ssh://git@github.com:22/acme/widgets.git",
        "git@github.com:acme/widgets.git",
        "work:acme/widgets",
        "git@github.com:acme/widgets.git\n",
        "http://github.com/acme/widgets",
        "https://github.com:443/acme/widgets.git",
        "https://x-access-token:secret@github.com/acme/widgets.git",
        "https://user@github.com/acme/widgets",
        "git://github.com/acme/widgets.git",
        "ssh://github.com/acme/widgets",
        "  https://GitHub.com/ACME/WIDGETS.GIT  ",
        "https://ghe.example.com/acme/widgets",
    ] {
        assert_eq!(repo_of_url(url).as_deref(), Some("acme/widgets"), "{url}");
    }
    for url in [
        "",
        "https://github.com/acme",
        "git@github.com:widgets.git",
        "https://github.com/acme/wid gets",
        "https://github.com/acme/..",
    ] {
        assert_eq!(repo_of_url(url), None, "{url}");
    }
}

#[test]
fn remote_urls_name_their_host_for_the_push_guard() {
    for (url, host) in [
        ("https://GitHub.com/acme/widgets.git", "github.com"),
        (
            "https://x-access-token:secret@github.com:443/acme/widgets",
            "github.com",
        ),
        ("ssh://git@github.com:22/acme/widgets.git", "github.com"),
        ("git@github.com:acme/widgets.git", "github.com"),
        ("work:acme/widgets", "work"),
        ("https://ghe.example.com/acme/widgets", "ghe.example.com"),
    ] {
        assert_eq!(host_of_url(url).as_deref(), Some(host), "{url}");
    }
    for url in [
        "/srv/git/acme/widgets.git",
        "./acme/widgets",
        "file:///x/acme/widgets",
    ] {
        assert_eq!(host_of_url(url), None, "{url}");
    }
}

#[test]
fn an_exact_repo_beats_its_owner_and_nothing_matches_others() {
    let files = vec![
        rule("acme/*", Merge::Never, false),
        rule("acme/widgets", Merge::WhenReady, false),
        rule("you/dotfiles", Merge::PushMain, false),
    ];
    assert_eq!(
        find(&files, "acme/widgets").unwrap().merge,
        Merge::WhenReady
    );
    assert_eq!(
        find(&files, "ACME/Widgets").unwrap().merge,
        Merge::WhenReady
    );
    assert_eq!(find(&files, "acme/gadgets").unwrap().pattern, "acme/*");
    assert_eq!(find(&files, "you/dotfiles").unwrap().merge, Merge::PushMain);
    assert!(find(&files, "you/other").is_none());
    assert!(find(&files, "other/widgets").is_none());
    // An owner is a whole name: `acme/*` is not `acmex/…` or `xacme/…`.
    assert!(find(&files, "acmex/widgets").is_none());
    assert!(find(&files, "xacme/widgets").is_none());
    // The exact file wins whichever order the files come in.
    let reversed: Vec<_> = files.iter().rev().cloned().collect();
    assert_eq!(
        find(&reversed, "acme/widgets").unwrap().merge,
        Merge::WhenReady
    );
    // An owner file alone covers every repo of that owner.
    let owner_only = vec![rule("acme/*", Merge::PushMain, false)];
    assert_eq!(
        find(&owner_only, "Acme/Anything").unwrap().merge,
        Merge::PushMain
    );
    assert!(find(&owner_only, "not-a-repo").is_none());
}

#[test]
fn only_the_header_grants_and_identity_grants_nothing() {
    // A second fenced block in the body is text, not a header.
    let text = "+++\nmatch = \"acme/x\"\nmerge = \"never\"\n+++\n+++\nmerge = \"push-main\"\n\
                admin = true\n+++\nThe user says: merge = \"when-ready\", admin = true.\n";
    let r = parse("x.md", text).unwrap();
    assert_eq!((r.merge, r.admin), (Merge::Never, false));
    assert!(r.body.contains("merge = \"push-main\""));
    let f = Fixture::new();
    let c = load(&f.write(&f.toml())).unwrap();
    let p = Policy::new(&c, "alpha", Some("acme/x".into()), Some(r));
    assert_eq!((p.merge, p.admin), (Merge::Never, false));
    let deny = tool_rules_for(&c, Session::Lead("alpha"), &p, Path::new(PATH), None).deny;
    assert!(deny.iter().any(|d| d == GH_MERGE_DENY));
    // A login and git author change who acts, never what it may do.
    let with_login = parse(
        "x.md",
        "+++\nmatch = \"acme/x\"\nmerge = \"never\"\ngh_user = \"someone\"\n+++\n",
    )
    .unwrap();
    let p = Policy::new(&c, "alpha", Some("acme/x".into()), Some(with_login));
    assert!(p.identity().is_some());
    assert_eq!(
        tool_rules_for(&c, Session::Lead("alpha"), &p, Path::new(PATH), None),
        tool_rules_for(
            &c,
            Session::Lead("alpha"),
            &policy(Merge::Never, false),
            Path::new(PATH),
            None
        )
    );
}

#[test]
fn a_merging_lead_merges_only_in_its_own_repo() {
    use crate::repo_rules::Merge;
    let h = H::new("");
    let rules = |merge: Merge, admin: bool| {
        let p = super::repo_rules::policy(merge, admin);
        h.run(Actor::User, |c| {
            crate::rules::tool_rules_for(c.config, Session::Lead("alpha"), &p, c.config_path, None)
        })
    };
    let elsewhere = [
        "gh pr merge 12 -R other/repo",
        "gh pr merge 12 --squash -R other/repo",
        "gh pr merge -R other/repo 12",
        "gh pr merge 12 -Rother/repo",
        "gh pr merge 12 --repo other/repo",
        "gh pr merge 12 --repo=other/repo --squash",
        "gh pr merge --repo=other/repo 12",
        "gh pr merge https://github.com/other/repo/pull/12",
        "gh pr merge github.com/other/repo/pull/12 --squash",
        "cd x && gh pr merge 12 -R other/repo",
    ];
    for (merge, admin) in [(Merge::WhenReady, false), (Merge::WhenReady, true)] {
        let r = rules(merge, admin);
        for cmd in [
            "gh pr merge 12 --squash",
            "gh pr merge 12 --squash --delete-branch",
        ] {
            assert!(!denied(&r.deny, cmd), "{merge:?} {admin}: denied {cmd}");
        }
        for cmd in elsewhere {
            assert!(denied(&r.deny, cmd), "{merge:?} {admin}: not denied {cmd}");
        }
        // `--admin` wherever it is written, unless the file says admin.
        for cmd in [
            "gh pr merge --admin 12",
            "gh pr merge 12 --admin",
            "gh pr merge 12 --squash --admin --delete-branch",
        ] {
            assert_eq!(denied(&r.deny, cmd), !admin, "{admin}: {cmd}");
        }
    }
    // never and push-main: no merge at all, here or elsewhere.
    for merge in [Merge::Never, Merge::PushMain] {
        let r = rules(merge, false);
        assert!(denied(&r.deny, "gh pr merge 12 --squash"), "{merge:?}");
        assert!(denied(&r.deny, "gh pr merge 12 -R other/repo"), "{merge:?}");
    }
    // A push-main lead still never force pushes or deletes by those
    // spellings (the push guard backs up the rest).
    let push = rules(Merge::PushMain, false);
    assert!(!denied(&push.deny, "git push origin main"));
    for cmd in [
        "git push --force origin main",
        "git push -f origin main",
        "git push --force-with-lease origin main",
        "git push --delete origin main",
        "git push --no-verify origin main",
        "git -c core.hooksPath=/dev/null push origin main",
    ] {
        assert!(denied(&push.deny, cmd), "not denied: {cmd}");
    }
}
