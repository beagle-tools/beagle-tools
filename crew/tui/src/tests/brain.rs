//! `beagle crew brain write`, the pure parts: the request, path checks,
//! re-applying a change to upstream text, the scan config and the CLI.

use std::ffi::OsString;

use crate::brain::apply::{self, Applied};
use crate::brain::cli::Brain;
use crate::brain::scan::Scanner as _;
use crate::brain::{check_path, parse_request, scan, subject, Change, Kind, Patch};
use crate::cli::{parse, Command};

fn add(path: &str, content: &str) -> Change {
    Change {
        path: path.to_owned(),
        kind: Kind::Add,
        content: Some(content.to_owned()),
        patch: None,
        base_sha256: None,
        hubs: Vec::new(),
    }
}

const NOTE: &str = "---\ntitle: Retry budget\ntags: [a, b]\ncreated: 2026-12-01\nupdated: 2026-12-01\n---\n# Retry budget\n\n## Details\n\nold text\n\n## Related\n\n- [[Home]]\n";

#[test]
fn paths_stay_inside_the_brain_and_are_markdown() {
    for ok in ["Note.md", "area/Some Note.md", "a/b/c.md"] {
        assert!(check_path(ok).is_ok(), "{ok}");
    }
    for bad in [
        "../x.md",
        "a/../b.md",
        "/abs.md",
        "~/x.md",
        "./x.md",
        "a//b.md",
        ".obsidian/x.md",
        "a/.git/x.md",
        "x.txt",
        "x",
        ".md",
        "a\\b.md",
        "a\nb.md",
        "[[x]].md",
        "",
    ] {
        assert!(check_path(bad).is_err(), "{bad:?} should be refused");
    }
}

#[test]
fn a_request_is_a_list_or_an_object_and_is_checked() {
    let list = r#"[{"path":"A.md","kind":"add","content":"x","hubs":[{"hub":"Hub.md","summary":"one line"}]}]"#;
    assert_eq!(parse_request(list).unwrap().len(), 1);
    let obj = r###"{"changes":[{"path":"A.md","kind":"update","patch":{"heading":"## Details","text":"y"}}]}"###;
    assert_eq!(parse_request(obj).unwrap()[0].kind, Kind::Update);
    for (bad, why) in [
        ("[]", "no changes"),
        (r#"[{"path":"A.md","kind":"add"}]"#, "takes the note's"),
        (r#"[{"path":"A.md","kind":"update"}]"#, "either `content`"),
        (
            r###"[{"path":"A.md","kind":"add","content":"x","patch":{"heading":"## D","text":"y"}}]"###,
            "takes the note's",
        ),
        (
            r#"[{"path":"A.md","kind":"remove","content":"x"}]"#,
            "not valid JSON",
        ),
        (
            r#"[{"path":"A.md","kind":"add","content":"x","extra":1}]"#,
            "not valid JSON",
        ),
        (r#"[{"path":"../A.md","kind":"add","content":"x"}]"#, "`..`"),
        (
            r#"[{"path":"A.md","kind":"add","content":"x"},{"path":"A.md","kind":"add","content":"y"}]"#,
            "twice",
        ),
        (
            r#"[{"path":"A.md","kind":"add","content":"<<<<<<< HEAD\nx"}]"#,
            "conflict markers",
        ),
        (
            r#"[{"path":"A.md","kind":"add","content":"key # gitleaks:allow"}]"#,
            "skip the secret scan",
        ),
        (
            r#"[{"path":"A.md","kind":"add","content":"---\nupdated: 1\nupdated: 2\n---\n"}]"#,
            "more than one",
        ),
        (
            r#"[{"path":"A.md","kind":"add","content":"x","hubs":[{"hub":"A.md","summary":"s"}]}]"#,
            "own hub",
        ),
        (
            r#"[{"path":"A.md","kind":"add","content":"x","hubs":[{"hub":"H.md","summary":"two\nlines"}]}]"#,
            "one line",
        ),
        (
            r#"[{"path":"A.md","kind":"update","patch":{"heading":"Details","text":"y"}}]"#,
            "heading",
        ),
        (
            r#"[{"path":"A.md","kind":"update","content":"x","base_sha256":"abc"}]"#,
            "64 hex",
        ),
    ] {
        let e = parse_request(bad).expect_err(bad);
        assert!(e.contains(why), "{bad}: {e}");
    }
}

#[test]
fn the_commit_subject_names_the_brain_the_kind_and_the_title() {
    let one = [add("area/Retry budget.md", NOTE)];
    assert_eq!(subject("notes", &one), "notes: add Retry budget");
    let two = [add("x/Plain.md", "no frontmatter"), add("B.md", NOTE)];
    assert_eq!(subject("notes", &two), "notes: add Plain (+1 more)");
}

#[test]
fn updated_is_the_latest_date_and_only_ever_one_key() {
    let bumped = apply::bump_updated(NOTE, &["2026-12-11"]);
    assert!(bumped.contains("updated: 2026-12-11\n"), "{bumped}");
    assert_eq!(bumped.matches("updated:").count(), 1);
    // A later upstream date wins over today.
    let later = apply::bump_updated(NOTE, &["2026-12-11", "2027-01-05"]);
    assert!(later.contains("updated: 2027-01-05\n"), "{later}");
    // An older date never moves it back.
    let kept = apply::bump_updated(NOTE, &["2020-01-01"]);
    assert_eq!(kept, NOTE);
    // No frontmatter, or no key: left alone.
    assert_eq!(apply::bump_updated("plain\n", &["2026-12-11"]), "plain\n");
}

#[test]
fn an_add_is_idempotent_and_a_different_note_is_a_conflict() {
    let c = add("Retry budget.md", NOTE);
    let Applied::Write(text) = apply::apply_change(&c, None, "2026-12-11") else {
        panic!()
    };
    assert!(text.contains("updated: 2026-12-11"));
    // Upstream already has it, even written on another day.
    assert_eq!(
        apply::apply_change(&c, Some(&text), "2026-12-12"),
        Applied::Same
    );
    let other = NOTE.replace("old text", "someone else's text");
    assert!(matches!(
        apply::apply_change(&c, Some(&other), "2026-12-11"),
        Applied::Conflict(m) if m.contains("send an `update`")
    ));
}

#[test]
fn a_patch_replaces_one_section_and_checks_what_the_lead_read() {
    let mut c = add("N.md", "");
    c.kind = Kind::Update;
    c.content = None;
    c.patch = Some(Patch {
        heading: "## Details".to_owned(),
        text: "new text".to_owned(),
    });
    let Applied::Write(text) = apply::apply_change(&c, Some(NOTE), "2026-12-11") else {
        panic!()
    };
    assert!(
        text.contains("## Details\n\nnew text\n\n## Related\n"),
        "{text}"
    );
    assert!(!text.contains("old text"));
    assert_eq!(
        apply::apply_change(&c, Some(&text), "2026-12-11"),
        Applied::Same
    );
    // The lead read the section before someone changed it.
    c.base_sha256 = Some(apply::sha256_hex("an older text\n"));
    assert!(matches!(
        apply::apply_change(&c, Some(NOTE), "2026-12-11"),
        Applied::Conflict(_)
    ));
    c.base_sha256 = Some(apply::sha256_hex("old text\n"));
    assert!(matches!(
        apply::apply_change(&c, Some(NOTE), "2026-12-11"),
        Applied::Write(_)
    ));
    // A missing heading is appended.
    let appended = apply::replace_section("# T\n\ntext\n", "## New", "body\n");
    assert_eq!(appended, "# T\n\ntext\n\n## New\n\nbody\n");
    // Updating a note that doesn't exist is a conflict.
    assert!(matches!(
        apply::apply_change(&c, None, "2026-12-11"),
        Applied::Conflict(_)
    ));
}

#[test]
fn hub_links_are_added_only_when_missing() {
    let hub = "---\ntitle: Tools\nupdated: 2026-01-01\n---\n# Tools\n\n- [[Home]] — start\n";
    let next = apply::add_hub_link(hub, "Retry budget", "how many retries", "2026-12-11").unwrap();
    assert!(next.ends_with("- [[Home]] — start\n- [[Retry budget]] — how many retries\n"));
    assert!(next.contains("updated: 2026-12-11"));
    assert!(apply::add_hub_link(&next, "Retry budget", "again", "2026-12-12").is_none());
    for linked in ["see [[Home|the start]]", "see [[Home#Top]]", "[[Home]]"] {
        assert!(apply::links_to(linked, "Home"), "{linked}");
    }
    assert!(!apply::links_to("[[Homeward]]", "Home"));
}

#[test]
fn the_scan_config_extends_the_defaults_and_allows_listed_emails() {
    let text = scan::config_toml(&["me@example.com".to_owned()]);
    assert!(text.contains("useDefault = true"));
    for rule in [
        "crew-password-assignment",
        "crew-url-credentials",
        "crew-private-key",
        "crew-email",
    ] {
        assert!(text.contains(rule), "{rule}");
    }
    assert!(
        text.ends_with("regexes = ['''(?i)^me@example\\.com$''']\n"),
        "{text}"
    );
    assert!(toml::from_str::<toml::Value>(&text).is_ok(), "valid TOML");
    let hits = scan::parse_report(
        r#"[{"RuleID":"aws-access-token","File":"n/A.md","Secret":"REDACTED"}]"#,
    );
    assert_eq!(hits[0].rule, "aws-access-token");
    assert!(scan::Gitleaks { bin: None }
        .ready()
        .unwrap_err()
        .contains("brew install gitleaks"));
}

fn args(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

#[test]
fn brain_write_parses_its_brain_and_changes() {
    let want = Command::Brain(Brain::Write {
        brain: "notes".to_owned(),
        request: "c.json".to_owned(),
    });
    assert_eq!(
        parse(args(&["brain", "write", "--brain", "notes", "c.json"])),
        Ok(want.clone())
    );
    assert_eq!(
        parse(args(&[
            "brain",
            "write",
            "--brain=notes",
            "--request",
            "c.json"
        ])),
        Ok(want)
    );
    assert!(matches!(
        parse(args(&["brain", "write", "--brain", "notes", "-"])),
        Ok(Command::Brain(Brain::Write { request, .. })) if request == "-"
    ));
    for bad in [
        &["brain", "write", "c.json"][..],
        &["brain", "write", "--brain", "notes"],
        &["brain", "write", "--brain", "notes", "a.json", "b.json"],
        &[
            "brain", "write", "--brain", "notes", "--config", "x", "c.json",
        ],
        &["brain", "read"],
    ] {
        assert!(parse(args(bad)).is_err(), "{bad:?}");
    }
}

#[test]
fn brain_write_help_shows_the_changes_format() {
    // A lead in another repo can't read crew's docs (seen in the dry run).
    for flag in ["--help", "-h"] {
        assert_eq!(
            parse(args(&["brain", "write", flag])),
            Ok(Command::Brain(Brain::Help(crate::brain::cli::HELP)))
        );
    }
    let help = crate::brain::cli::HELP;
    for word in ["\"kind\": \"add\"", "\"hubs\"", "\"patch\"", "base_sha256"] {
        assert!(help.contains(word), "{word}");
    }
}
