#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use super::*;

fn p(args: &[&str]) -> Result<Args, String> {
    parse(args.iter().map(|s| (*s).to_owned()))
}

fn cmd(args: &[&str]) -> Command {
    p(args).unwrap().command
}

#[test]
fn bare_is_the_tui_and_help_version_guide_parse() {
    assert_eq!(cmd(&[]), Command::Tui);
    assert_eq!(cmd(&["--help"]), Command::Help);
    assert_eq!(cmd(&["-V"]), Command::Version);
    assert_eq!(cmd(&["guide"]), Command::Guide);
}

#[test]
fn new_needs_a_collection_and_a_title() {
    assert_eq!(
        cmd(&["new", "acme", "--title", "Pipeline", "--date", "2026-12-22"]),
        Command::New {
            collection: "acme".to_owned(),
            date: Some("2026-12-22".to_owned()),
            title: "Pipeline".to_owned(),
            body: None,
        }
    );
    assert!(p(&["new"]).is_err());
    assert!(p(&["new", "acme"]).unwrap_err().contains("--title"));
}

#[test]
fn section_takes_every_field() {
    assert_eq!(
        cmd(&[
            "section",
            "acme",
            "globex",
            "--title",
            "Globex",
            "--tag",
            "proposal",
            "--link",
            "https://example.com",
            "--body",
            "-",
        ]),
        Command::Section {
            collection: "acme".to_owned(),
            id: "globex".to_owned(),
            title: Some("Globex".to_owned()),
            tag: Some("proposal".to_owned()),
            link: Some("https://example.com".to_owned()),
            date: None,
            body: Some("-".to_owned()),
        }
    );
    assert!(p(&["section", "acme"]).is_err());
}

#[test]
fn read_commands_and_root_anywhere() {
    let a = p(&["--root", "/r", "show", "acme", "2026-12-22"]).unwrap();
    assert_eq!(a.root.as_deref(), Some("/r"));
    assert_eq!(
        a.command,
        Command::Show {
            collection: "acme".to_owned(),
            date: Some("2026-12-22".to_owned())
        }
    );
    let a = p(&["list", "--json", "--root=/x"]).unwrap();
    assert_eq!(a.root.as_deref(), Some("/x"));
    assert_eq!(
        a.command,
        Command::List {
            collection: None,
            json: true
        }
    );
    assert_eq!(
        cmd(&["path", "acme"]),
        Command::Path {
            collection: Some("acme".to_owned()),
            date: None
        }
    );
}

#[test]
fn usage_errors() {
    assert!(p(&["frobnicate"]).is_err());
    assert!(p(&["show", "acme", "2026-12-22", "extra"]).is_err());
    assert!(p(&["list", "--nope", "x"]).is_err());
    assert!(p(&["show", "acme", "--json"]).is_err());
    assert!(p(&["--root"]).is_err());
}
