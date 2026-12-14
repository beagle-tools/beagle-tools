//! `beagle crew brain ls|show` (task 25) against throwaway git repos: a
//! lead reads the brains it may write from crew's clone, fetched first,
//! and never sees a local path.

use std::ffi::OsString;

use super::brain_land::{audit, caller, git, note, write, Origin};
use super::lead::H;
use crate::brain::apply::sha256_hex;
use crate::brain::cli::Brain;
use crate::brain::read::{Note, Read, Role, Snapshot, MAX_LISTED};
use crate::brain::Caller;
use crate::cli::{parse, Command};
use crate::lead::Actor;

fn read(h: &H, actor: Actor, who: &Caller, r: Read<'_>) -> Result<String, String> {
    h.run(actor, |c| c.brain_read("notes", who, r))
        .map(|lines| lines.join("\n"))
}

fn ls(h: &H, query: Option<&str>) -> String {
    read(h, Actor::Lead, &caller(), Read::List { query }).unwrap()
}

fn show(h: &H, want: &str) -> Result<String, String> {
    read(h, Actor::Lead, &caller(), Read::Show { note: want })
}

/// Commits `files` to the origin from its seed clone, as another writer.
fn push(o: &Origin, files: &[(&str, &str)]) {
    let seed = o.dir.path().join("seed");
    git(&seed, &["pull", "-q", "origin", "main"]);
    for (path, text) in files {
        let p = seed.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "-q", "-m", "more"]);
    git(&seed, &["push", "-q", "origin", "HEAD:main"]);
}

/// No temp folder, state folder or origin path in `text`.
fn no_paths(h: &H, o: &Origin, text: &str) {
    for p in [h.fx.dir.path(), o.dir.path()] {
        let p = p.display().to_string();
        assert!(!text.contains(&p), "{p} in {text}");
    }
    assert!(
        !text.contains("/tmp") && !text.contains("/var/folders"),
        "{text}"
    );
}

#[test]
fn ls_lists_home_and_hubs_first_with_excerpts() {
    let o = Origin::new();
    let h = o.harness();
    push(
        &o,
        &[
            (
                "notes/Retry budget.md",
                "---\ntitle: Retry budget\n---\n# Retry budget\n\nThree tries, then a backoff.\n",
            ),
            (
                "notes/area/Queues.md",
                "---\ntitle: Queues\ntags: [hub, infra]\n---\n# Queues\n\n- [[Retry budget]]\n",
            ),
            ("notes/.hidden/Secret.md", "hidden\n"),
            ("notes/raw.txt", "not a note\n"),
        ],
    );
    let out = ls(&h, None);
    let lines: Vec<&str> = out.lines().collect();
    assert!(
        lines[0].starts_with("brain notes: 4 notes, 2 hubs (crew's copy at ")
            && lines[0].ends_with(", just fetched)"),
        "{out}"
    );
    assert_eq!(lines[1], "- Home.md [home] — - [[Tools]]");
    assert_eq!(lines[2], "- Tools.md [hub] — - [[Home]] — start");
    assert_eq!(lines[3], "- area/Queues.md [hub] — - [[Retry budget]]");
    assert_eq!(lines[4], "- Retry budget.md — Three tries, then a backoff.");
    assert_eq!(lines.len(), 5, "{out}");
    no_paths(&h, &o, &out);
}

#[test]
fn a_query_keeps_notes_holding_every_word_titles_first() {
    let o = Origin::new();
    let h = o.harness();
    write(
        &h,
        Actor::Lead,
        &note("Retry budget", "Jobs retry three times."),
    )
    .unwrap();
    push(
        &o,
        &[(
            "notes/Workers.md",
            "# Workers\n\nA long line of prose before the words: a worker's job may retry once.\n",
        )],
    );
    let out = ls(&h, Some("RETRY job"));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[1], "2 matches:", "{out}");
    assert_eq!(lines[2], "- Retry budget.md — Jobs retry three times.");
    assert!(
        lines[3].starts_with("- Workers.md — …") && lines[3].contains("job may retry once."),
        "{out}"
    );
    let none = ls(&h, Some("kubernetes"));
    assert!(
        none.contains("no note holds every word of \"kubernetes\""),
        "{none}"
    );
    // The audit names the operation, never the query.
    let lines = audit(&h, "brain.read");
    assert_eq!(lines.len(), 2);
    assert!(!lines[0].detail.to_string().contains("retry"));
}

#[test]
fn show_finds_a_note_by_path_or_title_with_its_sha() {
    let o = Origin::new();
    let h = o.harness();
    let tools = o.show("notes/Tools.md").unwrap();
    for want in ["Tools.md", "Tools", "tools"] {
        let out = show(&h, want).unwrap();
        assert!(
            out.contains(&format!(
                "note: Tools.md [hub] · sha256 {}",
                sha256_hex(&tools)
            )),
            "{out}"
        );
        assert!(out.ends_with(tools.trim_end()), "{out}");
        no_paths(&h, &o, &out);
    }
    let missing = show(&h, "Nope").unwrap_err();
    assert!(
        missing.contains("no note `Nope`; `brain ls --query"),
        "{missing}"
    );
    // The sha it prints is the one an update's `base_sha256` wants.
    let mut change = note("Tools", "replaced");
    change[0].kind = crate::brain::Kind::Update;
    change[0].hubs.clear();
    change[0].base_sha256 = Some("0".repeat(64));
    let err = write(&h, Actor::Lead, &change).unwrap_err();
    assert!(
        err.contains("crew brain show --brain notes \"Tools.md\"`"),
        "{err}"
    );
    no_paths(&h, &o, &err);
    change[0].base_sha256 = Some(sha256_hex(&tools));
    write(&h, Actor::Lead, &change).unwrap();
}

#[test]
fn reads_see_other_writers_and_strip_terminal_codes() {
    let o = Origin::new();
    let h = o.harness();
    assert!(!ls(&h, None).contains("Fresh"));
    push(
        &o,
        &[(
            "notes/Fresh.md",
            "# Fresh\n\nred \u{1b}[31mtext\u{1b}[0m and \u{202e}reversed\u{7} bell\n",
        )],
    );
    assert!(ls(&h, None).contains("- Fresh.md — red text and reversed bell"));
    let out = show(&h, "Fresh.md").unwrap();
    assert!(out.contains("red text and reversed bell"), "{out}");
    assert!(!out.contains('\u{1b}') && !out.contains('\u{202e}') && !out.contains('\u{7}'));
}

#[test]
fn a_failed_fetch_reads_crews_last_copy_and_says_so() {
    let o = Origin::new();
    let h = o.harness();
    ls(&h, None);
    std::fs::rename(
        o.dir.path().join("origin.git"),
        o.dir.path().join("gone.git"),
    )
    .unwrap();
    let out = ls(&h, None);
    assert!(
        out.lines()
            .next()
            .unwrap()
            .ends_with("the fetch failed, so it may be behind)"),
        "{out}"
    );
    assert!(out.contains("- Tools.md [hub]"));
    no_paths(&h, &o, &out);
}

#[test]
fn only_a_lead_reads_and_only_its_projects_brains() {
    let o = Origin::new();
    let h = o.harness();
    for actor in [Actor::User, Actor::Manager] {
        let err = read(&h, actor, &caller(), Read::List { query: None }).unwrap_err();
        assert!(
            err.starts_with("brain_refused: only a lead reads brains"),
            "{err}"
        );
    }
    let beta = Caller {
        project: "beta".to_owned(),
        session: None,
        task: None,
    };
    let err = read(&h, Actor::Lead, &beta, Read::List { query: None }).unwrap_err();
    assert!(
        err.contains("project `beta` may not read the brain `notes`") && err.contains(": none"),
        "{err}"
    );
    let other = h.run(Actor::Lead, |c| {
        c.brain_read("other", &caller(), Read::List { query: None })
    });
    assert!(other.unwrap_err().contains("brains: notes)"));
    assert!(
        !h.state().root().join("brain/clone").exists(),
        "nothing cloned"
    );
    let refused = audit(&h, "brain.read");
    assert_eq!(refused.len(), 4);
    assert!(refused.iter().all(|l| l.result == "refused"));
}

#[test]
fn ls_caps_its_listing() {
    let notes = (0..MAX_LISTED + 7)
        .map(|i| Note {
            path: format!("n{i:03}.md"),
            title: format!("n{i:03}"),
            role: Role::Note,
            text: Some(format!("# n{i:03}\n\nbody {i}\n")),
        })
        .collect();
    let snap = Snapshot {
        brain: "notes".to_owned(),
        commit: "abc1234".to_owned(),
        fresh: true,
        notes,
        skipped: 3,
    };
    let out = crate::brain::read::list(&snap, None);
    assert_eq!(out.len(), 1 + MAX_LISTED + 1);
    assert_eq!(out.last().unwrap(), "… and 10 more; narrow it with --query");
}

fn args(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

#[test]
fn brain_ls_and_show_parse() {
    let cmd = |w: &[&str]| parse(args(w));
    assert_eq!(
        cmd(&["brain", "ls", "--brain", "notes", "--query", "retry job"]),
        Ok(Command::Brain(Brain::Ls {
            brain: "notes".to_owned(),
            query: Some("retry job".to_owned())
        }))
    );
    assert_eq!(
        cmd(&["brain", "ls", "--brain=notes"]),
        Ok(Command::Brain(Brain::Ls {
            brain: "notes".to_owned(),
            query: None
        }))
    );
    // An unquoted note name with a space is one note.
    assert_eq!(
        cmd(&["brain", "show", "--brain", "notes", "Retry", "budget.md"]),
        Ok(Command::Brain(Brain::Show {
            brain: "notes".to_owned(),
            note: "Retry budget.md".to_owned()
        }))
    );
    for flag in ["--help", "-h"] {
        assert_eq!(
            cmd(&["brain", "show", flag]),
            Ok(Command::Brain(Brain::Help(crate::brain::cli::READ_HELP)))
        );
    }
    for bad in [
        &["brain", "ls"][..],
        &["brain", "ls", "--brain", "notes", "extra"],
        &["brain", "ls", "--brain", "a", "--brain", "b"],
        &["brain", "show", "--brain", "notes"],
        &["brain", "show", "--brain", "notes", "--query", "x", "a.md"],
        &["brain", "show", "--config", "x", "--brain", "notes", "a.md"],
        &["brain", "cat", "--brain", "notes"],
    ] {
        assert!(cmd(bad).is_err(), "{bad:?}");
    }
}
