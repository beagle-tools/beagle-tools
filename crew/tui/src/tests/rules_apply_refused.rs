//! `beagle crew rules apply` refusals: each leaves the rule file byte for
//! byte as it was, writes no backup or temp file, and is audited as
//! `rules.apply` refused. Then which answers approve.

use super::lead::H;
use super::rules_apply::{
    apply, approved, args, audited, entry, note, others, rule_path, setup, text, with_code, CODE,
};
use crate::lead::Actor;
use crate::relay::ledger::Outcome;
use crate::repo_rules::apply::Args;
use crate::repo_rules::approval::approves;
use crate::repo_rules::rewrite::Docs;
use crate::repo_rules::MAX_BODY;

/// Refused by `actor`: the error, with the file untouched and nothing
/// beside it.
fn refused(h: &H, actor: Actor, a: &Args) -> String {
    let before = text(h);
    let n = audited(h).len();
    let e = apply(h, actor, a).unwrap_err();
    assert_eq!(text(h), before, "{e}");
    assert_eq!(others(h), Vec::<String>::new(), "{e}");
    let lines = audited(h);
    assert_eq!(lines.len(), n + 1, "{e}");
    assert_eq!(lines[n]["result"], "refused");
    assert_eq!(lines[n]["detail"]["reason"], e.as_str());
    e
}

fn manager(h: &H, a: &Args) -> String {
    refused(h, Actor::Manager, a)
}

fn alpha(h: &H) -> Args {
    args(h, Docs::Keep, Some("alpha"))
}

#[test]
fn only_a_plain_rule_file_name_in_the_folder() {
    let h = setup(None);
    approved(&h);
    for (file, want) in [
        ("other.md", "no rule file other.md in "),
        ("../widgets.md", "give a rule file's name"),
        ("sub/widgets.md", "give a rule file's name"),
        ("/etc/widgets.md", "give a rule file's name"),
        ("widgets", "give a rule file's name"),
        (".md", "give a rule file's name"),
        (".hidden.md", "give a rule file's name"),
    ] {
        let mut a = alpha(&h);
        file.clone_into(&mut a.file);
        let e = manager(&h, &a);
        assert!(e.contains(want), "{file}: {e}");
    }
}

#[test]
fn the_body_and_docs_are_checked() {
    let h = setup(None);
    approved(&h);
    for body in [
        "+++\nmatch = \"acme/*\"\nmerge = \"push-main\"\n+++\n- x\n",
        "\n  +++\n- x\n",
    ] {
        std::fs::write(h.fx.path("body.md"), body).unwrap();
        let e = manager(&h, &alpha(&h));
        assert!(e.contains("starts with `+++`"), "{e}");
    }
    std::fs::write(h.fx.path("body.md"), "x".repeat(MAX_BODY + 1)).unwrap();
    let e = manager(&h, &alpha(&h));
    assert!(
        e.contains(&format!("the rules are {} bytes", MAX_BODY + 1)),
        "{e}"
    );
    std::fs::write(h.fx.path("body.md"), "x".repeat(20_000)).unwrap();
    assert!(manager(&h, &alpha(&h)).contains("20000 bytes; at most 16384"));
    std::fs::write(h.fx.path("body.md"), "- Merge \u{202e}never\n").unwrap();
    let e = manager(&h, &alpha(&h));
    assert!(e.contains("hidden character, U+202E"), "{e}");
    std::fs::remove_file(h.fx.path("body.md")).unwrap();
    assert!(manager(&h, &alpha(&h)).contains("body.md"));

    std::fs::write(h.fx.path("body.md"), "- New.\n").unwrap();
    for docs in ["../x", "/abs", "~/docs", "a/../b", "d\"oc"] {
        let e = manager(&h, &args(&h, Docs::Set(docs.to_owned()), Some("alpha")));
        assert!(e.starts_with(&format!("--docs `{docs}`")), "{docs}: {e}");
    }
}

#[test]
fn the_approval_must_be_a_relayed_yes_for_this_project_within_a_week() {
    let h = setup(None);
    let e = manager(&h, &alpha(&h));
    assert!(
        e.contains("no answer with that code in the relay ledger"),
        "{e}"
    );

    for outcome in [Outcome::Refused, Outcome::Pending, Outcome::UnknownCode] {
        note(&h, &entry(CODE, "alpha", outcome, 60, "yes"));
    }
    let mut dialog = entry(CODE, "alpha", Outcome::Sent, 60, "yes");
    dialog.dialog = true;
    note(&h, &dialog);
    let e = manager(&h, &alpha(&h));
    assert!(e.contains("was relayed to a lead's block"), "{e}");

    note(&h, &entry(CODE, "beta", Outcome::Sent, 60, "yes"));
    let e = manager(&h, &alpha(&h));
    assert!(e.contains("another project's block, not alpha's"), "{e}");

    note(
        &h,
        &entry(CODE, "alpha", Outcome::Sent, 7 * 86_400 + 1, "yes"),
    );
    let e = manager(&h, &alpha(&h));
    assert!(e.contains("more than 7 days ago"), "{e}");

    note(
        &h,
        &entry(CODE, "alpha", Outcome::Sent, 60, "I don't approve, redo it"),
    );
    note(&h, &entry(CODE, "alpha", Outcome::Sent, 30, "wait"));
    let e = manager(&h, &alpha(&h));
    assert!(e.contains("doesn't approve it"), "{e}");
    assert!(!e.contains("redo"), "never the answer's words: {e}");

    // Another code's yes doesn't count either.
    note(&h, &entry("zz11", "alpha", Outcome::Sent, 30, "yes"));
    assert!(manager(&h, &alpha(&h)).contains("doesn't approve it"));

    // Exactly 7 days old still counts.
    note(
        &h,
        &entry(CODE, "alpha", Outcome::Sent, 7 * 86_400, "yes, apply it"),
    );
    apply(&h, Actor::Manager, &alpha(&h)).unwrap();
}

#[test]
fn only_a_lead_for_its_own_project_or_the_manager_or_user_naming_one() {
    let h = setup(None);
    approved(&h);
    note(&h, &entry("b2b2", "beta", Outcome::Sent, 60, "yes"));
    let e = manager(&h, &args(&h, Docs::Keep, None));
    assert!(e.contains("give --project <slug>"), "{e}");
    let e = refused(&h, Actor::User, &args(&h, Docs::Keep, Some("../x")));
    assert!(e.starts_with("`../x` is not a project slug"), "{e}");
    for actor in [Actor::Watcher, Actor::Sweep] {
        let e = refused(&h, actor, &alpha(&h));
        assert!(e.contains("may not run `beagle crew rules apply`"), "{e}");
    }

    h.start("alpha").unwrap();
    let pid = h.record("alpha").pid.unwrap();
    h.world.borrow_mut().ancestors = vec![4242, pid, 1];
    let mut beta = args(&h, Docs::Keep, Some("beta"));
    "b2b2".clone_into(&mut beta.approved);
    let e = refused(&h, Actor::Lead, &beta);
    assert_eq!(
        e,
        "--project beta: a lead applies rules only for its own project, alpha"
    );
    // Without --project a lead gets its own project: beta's code fails.
    beta.project = None;
    assert!(refused(&h, Actor::Lead, &beta).contains("not alpha's"));

    // No lead session among the parents: refused.
    h.world.borrow_mut().ancestors = vec![4242, 1];
    let e = refused(&h, Actor::Lead, &alpha(&h));
    assert_eq!(e, "no lead found for this session");
}

#[test]
fn a_broken_rule_file_is_left_to_the_user() {
    let h = setup(None);
    approved(&h);
    let path = rule_path(&h);
    std::fs::write(&path, "+++\nmatch = \"acme/widgets\"\n+++\n- x\n").unwrap();
    let e = manager(&h, &alpha(&h));
    assert!(e.contains("the user fixes it by hand"), "{e}");
}

#[test]
fn an_approval_writes_each_file_once() {
    let h = setup(None);
    approved(&h);
    let other = rule_path(&h).with_file_name("other.md");
    std::fs::write(
        &other,
        "+++\nmatch = \"acme/other\"\nmerge = \"never\"\n+++\n- Old.\n",
    )
    .unwrap();
    apply(&h, Actor::Manager, &alpha(&h)).unwrap();

    // The same code on the same file again, with another body: refused.
    std::fs::write(h.fx.path("body.md"), "- Something else.\n").unwrap();
    let (before, backups) = (text(&h), others(&h));
    let e = apply(&h, Actor::Manager, &alpha(&h)).unwrap_err();
    assert_eq!(
        e,
        "code q9w5 already applied to widgets.md; ask the user for a new approval"
    );
    assert_eq!((text(&h), others(&h)), (before.clone(), backups));
    let last = audited(&h).pop().unwrap();
    assert_eq!(
        (&last["result"], &last["detail"]["reason"]),
        (&"refused".into(), &e.as_str().into())
    );

    // The same code on another file: allowed ("approve both drafts").
    let mut a = alpha(&h);
    "other.md".clone_into(&mut a.file);
    apply(&h, Actor::Manager, &a).unwrap();
    assert!(std::fs::read_to_string(&other)
        .unwrap()
        .ends_with("+++\n\n- Something else.\n"));
    assert!(apply(&h, Actor::Manager, &a)
        .unwrap_err()
        .contains("already applied to other.md"));

    // A new approval writes widgets.md again.
    apply(&h, Actor::Manager, &with_code(&h, "n3w1", Docs::Keep)).unwrap();
    assert_eq!(
        text(&h),
        before.replace(
            "- Squash merge.\n- Ready means green.\n- New rule.\n",
            "- Something else.\n"
        )
    );
}

#[test]
fn an_approval_starts_with_yes_or_says_approve() {
    for yes in [
        "yes",
        "Yes, apply it",
        "YES.",
        "build the command, approve both drafts",
        "Approved!",
        "looks good, approved",
        "approve, no changes",
        "build the command, approve both drafts, Deploys: leads never deploy; staging on \
         merge, prod only by my approval",
    ] {
        assert!(approves(yes), "{yes}");
    }
    for no in [
        "",
        "no",
        "yesterday's draft is wrong",
        "I don't approve",
        "I don’t approve this",
        "not approved",
        "never approve that",
        "disapprove",
        "wait",
        "approval pending",
        "hmm, I won't approve those drafts",
        "drafts: not approved; rewrite them",
        "wait\nnever approve this",
    ] {
        assert!(!approves(no), "{no}");
    }
}

#[test]
fn an_answer_that_starts_with_no_never_approves() {
    for no in [
        "no, approve the other one",
        "No. Approved drafts only after review",
        "nope, approve it next week",
        "don't, I approve the old one",
        "Dont: approve later",
        "never mind the wording. Approved",
        "not yet; approve tomorrow",
    ] {
        assert!(!approves(no), "{no}");
    }
    // Relayed as the answer to this code, it refuses the apply.
    let h = setup(None);
    note(
        &h,
        &entry(
            CODE,
            "alpha",
            Outcome::Sent,
            60,
            "no, approve the other one",
        ),
    );
    let e = manager(&h, &alpha(&h));
    assert!(e.contains("doesn't approve it"), "{e}");
}
