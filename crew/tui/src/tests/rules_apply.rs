//! `beagle crew rules apply` (`repo_rules/apply.rs`): the body and `docs`
//! written with the user's relayed approval, the header otherwise byte for
//! byte, a backup with the file's mode, the audit line, a symlinked rule
//! file and the words. Refusals and the approval's wording:
//! `rules_apply_refused.rs`.

use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use super::lead::H;
use super::repo_rules_launch::{audit_lines, rules_dir};
use crate::cli::{parse as parse_cli, Command};
use crate::lead::Actor;
use crate::relay::ledger::{self, Entry, Outcome};
use crate::repo_rules::apply::Args;
use crate::repo_rules::rewrite::Docs;

pub(super) const CODE: &str = "q9w5";

/// A header with comments, spacing, a trailing comment and every
/// authority key, and `docs` when `docs` is set.
pub(super) fn header(docs: Option<&str>) -> String {
    let docs = docs.map(|d| format!("docs = \"{d}\"   # onboarding\n"));
    format!(
        "+++\n# The user's rules for widgets.\nmatch = \"acme/widgets\"   # exact\n\
         merge  = \"when-ready\"\n{}admin = true\ngh_user = \"your-login\"\n\
         git_name = \"Your Name\"\ngit_email = \"you@example.com\"\n+++\n",
        docs.unwrap_or_default()
    )
}

pub(super) const OLD_BODY: &str = "- Squash merge.\n- Old rule.\n";
pub(super) const NEW_BODY: &str = "- Squash merge.\n- Ready means green.\n- New rule.\n";

/// A harness with `widgets.md` (`header(docs)` + [`OLD_BODY`], mode 0640)
/// in its rules folder and `body.md` holding [`NEW_BODY`].
pub(super) fn setup(docs: Option<&str>) -> H {
    let h = H::new("");
    let path = rules_dir(&h).join("widgets.md");
    std::fs::write(&path, format!("{}\n{OLD_BODY}", header(docs))).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
    std::fs::write(h.fx.path("body.md"), NEW_BODY).unwrap();
    h
}

/// A ledger line for `code`, `age` seconds old.
pub(super) fn entry(code: &str, project: &str, outcome: Outcome, age: i64, answer: &str) -> Entry {
    Entry {
        at: "2026-12-18T10:00:00Z".to_owned(),
        unix: 1_797_000_000 - age,
        session_id: "manager-session".to_owned(),
        prompt_id: "p1".to_owned(),
        sha256: "0".repeat(64),
        chars: answer.len() + 5,
        outcome,
        code: Some(code.to_owned()),
        dialog: false,
        project: Some(project.to_owned()),
        task: Some("17-rules-apply".to_owned()),
        blocked_at: Some("2026-12-18T09:00:00Z".to_owned()),
        answer: Some(answer.to_owned()),
        message: None,
        reason: None,
    }
}

pub(super) fn note(h: &H, e: &Entry) {
    ledger::append(&h.state(), e).unwrap();
}

/// The user's "approve both drafts" for alpha, relayed an hour ago.
pub(super) fn approved(h: &H) {
    note(
        h,
        &entry(
            CODE,
            "alpha",
            Outcome::Sent,
            3_600,
            "build the command, approve both drafts",
        ),
    );
}

pub(super) fn args(h: &H, docs: Docs, project: Option<&str>) -> Args {
    Args {
        help: false,
        file: "widgets.md".to_owned(),
        body: h.fx.path("body.md"),
        approved: CODE.to_owned(),
        docs,
        project: project.map(str::to_owned),
    }
}

/// [`args`] for alpha with `code`, which the user approved an hour ago.
pub(super) fn with_code(h: &H, code: &str, docs: Docs) -> Args {
    note(h, &entry(code, "alpha", Outcome::Sent, 3_600, "yes"));
    let mut a = args(h, docs, Some("alpha"));
    code.clone_into(&mut a.approved);
    a
}

pub(super) fn apply(h: &H, actor: Actor, a: &Args) -> Result<Vec<String>, String> {
    h.run(actor, |c| c.rules_apply(a))
}

pub(super) fn rule_path(h: &H) -> PathBuf {
    rules_dir(h).join("widgets.md")
}

pub(super) fn text(h: &H) -> String {
    std::fs::read_to_string(rule_path(h)).unwrap()
}

/// Every file in the rules folder but `widgets.md`.
pub(super) fn others(h: &H) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(rules_dir(h))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n != "widgets.md")
        .collect();
    names.sort();
    names
}

/// The `rules.apply` audit lines.
pub(super) fn audited(h: &H) -> Vec<serde_json::Value> {
    audit_lines(h)
        .into_iter()
        .filter(|l| l["action"] == "rules.apply")
        .collect()
}

#[test]
fn the_body_is_replaced_and_the_header_kept_byte_for_byte_but_docs() {
    let h = setup(None);
    approved(&h);
    let a = args(&h, Docs::Set("docs/wiki".to_owned()), Some("alpha"));
    let out = apply(&h, Actor::Manager, &a).unwrap();
    // docs goes at the end of the header when it had none.
    let want_header = header(None).replace(
        "git_email = \"you@example.com\"\n+++\n",
        "git_email = \"you@example.com\"\ndocs = \"docs/wiki\"\n+++\n",
    );
    assert_eq!(text(&h), format!("{want_header}\n{NEW_BODY}"));
    let new = crate::repo_rules::parse("widgets.md", &text(&h)).unwrap();
    assert_eq!(new.docs.as_deref(), Some("docs/wiki"));
    assert!(new.admin && new.identity.is_some());

    // The backup holds the old file, with its mode; so does the file.
    let names = others(&h);
    assert_eq!(names, ["widgets.md.bak-1797000000"], "no temp file left");
    let backup = rules_dir(&h).join(&names[0]);
    assert_eq!(
        std::fs::read_to_string(&backup).unwrap(),
        format!("{}\n{OLD_BODY}", header(None))
    );
    for p in [&backup, &rule_path(&h)] {
        let mode = std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640, "{}", p.display());
    }
    // The rules folder still loads (the backup isn't a `*.md` file).
    assert_eq!(
        crate::repo_rules::load_dir(&rules_dir(&h)).unwrap().len(),
        1
    );

    let chars = NEW_BODY.trim().chars().count();
    assert!(
        out[0].ends_with(&format!(
            "body replaced (+2 -1 lines, {chars} chars); docs: none → docs/wiki/"
        )),
        "{out:?}"
    );
    assert!(out.contains(&"  - - Old rule.".to_owned()), "{out:?}");
    assert!(out.contains(&"  + - New rule.".to_owned()), "{out:?}");
    assert!(out.iter().any(|l| l.starts_with("backup: ")));

    let lines = audited(&h);
    assert_eq!(lines.len(), 1);
    let l = &lines[0];
    assert_eq!(l["result"], "ok");
    assert_eq!(l["project"], "alpha");
    assert_eq!(l["actor"]["kind"], "manager");
    let d = &l["detail"];
    assert_eq!(d["file"], "widgets.md");
    assert_eq!(d["code"], CODE);
    assert_eq!(d["docs"], "docs/wiki");
    assert_eq!(d["body_chars"], chars);
    assert_eq!(
        d["new_sha256"],
        crate::prompts::sha256_hex(&text(&h)).as_str()
    );
    assert_eq!(
        d["old_sha256"],
        crate::prompts::sha256_hex(&std::fs::read_to_string(&backup).unwrap()).as_str()
    );
    let line = l.to_string();
    assert!(
        !line.contains("Ready means") && !line.contains("Old rule"),
        "{line}"
    );
}

#[test]
fn no_docs_removes_it_and_neither_flag_keeps_it() {
    let h = setup(Some("docs"));
    approved(&h);
    // The body the file already has: nothing written, no backup, and the
    // approval is still unused.
    std::fs::write(h.fx.path("body.md"), OLD_BODY).unwrap();
    let out = apply(&h, Actor::User, &args(&h, Docs::Keep, Some("alpha"))).unwrap();
    assert!(
        out[0].ends_with("already says that; nothing written"),
        "{out:?}"
    );
    assert_eq!(others(&h).len(), 0);
    assert_eq!(audited(&h)[0]["detail"]["written"], false);

    std::fs::write(h.fx.path("body.md"), NEW_BODY).unwrap();
    apply(&h, Actor::User, &args(&h, Docs::Keep, Some("alpha"))).unwrap();
    assert_eq!(text(&h), format!("{}\n{NEW_BODY}", header(Some("docs"))));
    assert_eq!(audited(&h)[1]["detail"]["written"], true);

    // Each approval writes a file once: new codes for the next two.
    apply(&h, Actor::User, &with_code(&h, "c002", Docs::Remove)).unwrap();
    assert_eq!(text(&h), format!("{}\n{NEW_BODY}", header(None)));
    assert_eq!(
        others(&h),
        ["widgets.md.bak-1797000000", "widgets.md.bak-1797000000-2"]
    );

    // --docs with no docs line adds one at the end of the header.
    let wiki = with_code(&h, "c003", Docs::Set("wiki".into()));
    apply(&h, Actor::User, &wiki).unwrap();
    assert!(text(&h).ends_with(&format!("docs = \"wiki\"\n+++\n\n{NEW_BODY}")));
    // --docs over an existing line replaces it in place.
    let h2 = setup(Some("docs"));
    approved(&h2);
    apply(
        &h2,
        Actor::User,
        &args(&h2, Docs::Set("wiki".into()), Some("alpha")),
    )
    .unwrap();
    assert_eq!(
        text(&h2),
        format!(
            "{}\n{NEW_BODY}",
            header(Some("docs")).replace("docs = \"docs\"   # onboarding\n", "docs = \"wiki\"\n")
        )
    );
}

#[test]
fn a_lead_applies_for_its_own_project() {
    let h = setup(None);
    approved(&h);
    h.start("alpha").unwrap();
    let pid = h.record("alpha").pid.unwrap();
    h.world.borrow_mut().ancestors = vec![4242, pid, 1];
    apply(&h, Actor::Lead, &args(&h, Docs::Keep, None)).unwrap();
    assert_eq!(text(&h), format!("{}\n{NEW_BODY}", header(None)));
    let l = &audited(&h)[0];
    assert_eq!(
        (&l["actor"]["kind"], &l["project"]),
        (&"lead".into(), &"alpha".into())
    );
}

#[test]
fn a_symlinked_rule_file_changes_the_real_file_and_keeps_the_link() {
    let h = setup(None);
    approved(&h);
    let real_dir = h.fx.path("dotfiles");
    std::fs::create_dir_all(&real_dir).unwrap();
    let real = real_dir.join("widgets.md");
    std::fs::rename(rule_path(&h), &real).unwrap();
    std::os::unix::fs::symlink(&real, rule_path(&h)).unwrap();
    apply(&h, Actor::Manager, &args(&h, Docs::Keep, Some("alpha"))).unwrap();
    let meta = std::fs::symlink_metadata(rule_path(&h)).unwrap();
    assert!(meta.file_type().is_symlink());
    assert_eq!(
        std::fs::read_to_string(&real).unwrap(),
        format!("{}\n{NEW_BODY}", header(None))
    );
    assert!(real_dir.join("widgets.md.bak-1797000000").is_file());
    assert_eq!(others(&h), Vec::<String>::new(), "nothing beside the link");
}

fn words(w: &[&str]) -> Result<Command, String> {
    parse_cli(w.iter().map(OsString::from).collect())
}

#[test]
fn the_words_parse() {
    let Ok(Command::RulesApply(a)) = words(&[
        "rules",
        "apply",
        "widgets.md",
        "--body",
        "b.md",
        "--approved=Q9W5",
        "--docs",
        "docs",
        "--project",
        "alpha",
    ]) else {
        panic!("not rules apply");
    };
    assert_eq!(
        (a.file.as_str(), a.body.to_str(), a.approved.as_str()),
        ("widgets.md", Some("b.md"), CODE)
    );
    assert_eq!(
        (a.docs, a.project.as_deref()),
        (Docs::Set("docs".into()), Some("alpha"))
    );
    let Ok(Command::RulesApply(a)) = words(&[
        "rules",
        "apply",
        "w.md",
        "--body",
        "b",
        "--approved",
        "x",
        "--no-docs",
    ]) else {
        panic!("not rules apply");
    };
    assert_eq!((a.docs, a.project), (Docs::Remove, None));
    assert!(matches!(
        words(&["rules", "apply", "--help"]),
        Ok(Command::RulesApply(Args { help: true, .. }))
    ));
    // `rules <project>` is unchanged.
    assert!(matches!(words(&["rules", "alpha"]), Ok(Command::Rules(_))));
    for (w, want) in [
        (
            &["rules", "apply", "w.md", "--body", "b"][..],
            "give <file.md> --body <path> --approved <code>",
        ),
        (
            &[
                "rules",
                "apply",
                "w.md",
                "--body",
                "b",
                "--approved",
                "x",
                "--docs",
                "d",
                "--no-docs",
            ],
            "don't go together",
        ),
        (&["rules", "apply", "a.md", "b.md"], "give one rule file"),
        (
            &[
                "rules",
                "apply",
                "w.md",
                "--approved",
                "x",
                "--approved",
                "y",
            ],
            "--approved: given twice",
        ),
        (
            &["rules", "apply", "w.md", "--merge", "never"],
            "unknown flag `--merge`",
        ),
        (
            &["rules", "apply", "w.md", "--body"],
            "--body: needs a value",
        ),
    ] {
        let e = words(w).unwrap_err();
        assert!(e.contains(want), "{w:?}: {e}");
    }
}
