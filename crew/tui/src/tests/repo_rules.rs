//! Repo rule files: parsing, matching, each mode's tool rules, push guard
//! and prompt, and a lead launched under one (`crew/docs/design.md`,
//! "Repo rules"). Every rules folder here is a temp folder.

use std::path::{Path, PathBuf};

use beagle_utils::claude_tools::GH_MERGE_DENY;

use super::Fixture;
use crate::config::{load, Config};
use crate::prompts::{render, Context, Role};
use crate::repo_rules::{
    find, load_dir, parse, repo_of_url, sanitise, Merge, Policy, RuleFile, MAX_BODY,
};
use crate::rules::{tool_rules, tool_rules_for, Session, ADMIN_DENY, PUSH_MAIN_DENY};

const PATH: &str = "/cfg/crew.toml";

pub(super) fn file(pattern: &str, merge: &str, admin: bool, body: &str) -> String {
    format!("+++\nmatch = \"{pattern}\"\nmerge = \"{merge}\"\nadmin = {admin}\n+++\n{body}")
}

fn rule(pattern: &str, merge: Merge, admin: bool) -> RuleFile {
    RuleFile {
        name: "widgets.md".to_owned(),
        pattern: pattern.to_owned(),
        merge,
        admin,
        identity: None,
        body: "- Squash merge.".to_owned(),
    }
}

fn policy(merge: Merge, admin: bool) -> Policy {
    Policy {
        repo: Some("acme/widgets".to_owned()),
        file: Some(rule("acme/widgets", merge, admin)),
        merge,
        admin,
        legacy: false,
    }
}

fn config(f: &Fixture, extra: &str) -> Config {
    load(&f.write(&(f.toml() + extra))).unwrap()
}

#[test]
fn a_rule_file_parses() {
    let r = parse(
        "widgets.md",
        &file("Acme/Widgets", "when-ready", true, "\n- Squash merge.\n"),
    )
    .unwrap();
    assert_eq!(r.pattern, "acme/widgets");
    assert_eq!(r.merge, Merge::WhenReady);
    assert!(r.admin);
    assert_eq!(r.body, "- Squash merge.");
    // `admin` defaults to false; `owner/*` is fine.
    let r = parse(
        "acme.md",
        "+++\nmatch = \"acme/*\"\nmerge = \"push-main\"\n+++\n",
    )
    .unwrap();
    assert_eq!(
        (r.merge, r.admin, r.body.as_str()),
        (Merge::PushMain, false, "")
    );
}

#[test]
fn bad_rule_files_say_why() {
    let cases = [
        ("no header", "match = 1"),
        ("+++\nmatch = \"acme/x\"\nmerge = \"never\"\n", "no closing"),
        (
            "+++\nmatch = \"acme/x\"\nmerge = \"never\"\nextra = 1\n+++\n",
            "unknown field",
        ),
        ("+++\nmerge = \"never\"\n+++\n", "missing field"),
        (
            "+++\nmatch = \"acme/x\"\nmerge = \"always\"\n+++\n",
            "unknown variant",
        ),
        (
            "+++\nmatch = \"acme\"\nmerge = \"never\"\n+++\n",
            "not `owner/repo`",
        ),
        (
            "+++\nmatch = \"*/*\"\nmerge = \"never\"\n+++\n",
            "not `owner/repo`",
        ),
        (
            "+++\nmatch = \"a/b/c\"\nmerge = \"never\"\n+++\n",
            "not `owner/repo`",
        ),
        (
            "+++\nmatch = \"../x\"\nmerge = \"never\"\n+++\n",
            "not `owner/repo`",
        ),
        (
            "+++\nmatch = \"acme/x\"\nmerge = \"never\"\nadmin = true\n+++\n",
            "admin = true only goes with",
        ),
        (
            "+++\nmatch = \"acme/x\"\nmerge = \"push-main\"\nadmin = true\n+++\n",
            "admin = true only goes with",
        ),
    ];
    for (text, want) in cases {
        let e = parse("x.md", text).unwrap_err();
        let want = if text == "no header" {
            "must start with"
        } else {
            want
        };
        assert!(e.contains(want), "{text:?}: {e}");
    }
    let long = file("acme/x", "never", false, &"a".repeat(MAX_BODY + 1));
    assert!(parse("x.md", &long).unwrap_err().contains("at most"));
}

#[test]
fn bodies_lose_control_characters() {
    assert_eq!(sanitise("a\u{1b}[31mb\r\nc\td\u{7}\0"), "a[31mb\nc\td");
    let r = parse(
        "x.md",
        &file("acme/x", "never", false, "ok\u{1b}]0;title\u{7}"),
    )
    .unwrap();
    assert_eq!(r.body, "ok]0;title");
}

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
    ] {
        assert_eq!(repo_of_url(url).as_deref(), Some("acme/widgets"), "{url}");
    }
    for url in ["", "https://github.com/acme", "git@github.com:widgets.git"] {
        assert_eq!(repo_of_url(url), None, "{url}");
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
}

#[test]
fn the_rules_folder_loads_md_files_and_refuses_ambiguity() {
    let f = Fixture::new();
    let dir = f.path("repos");
    // A missing folder is no rules.
    assert_eq!(load_dir(&dir).unwrap(), Vec::new());
    std::fs::create_dir_all(dir.join("sub.md")).unwrap();
    std::fs::write(dir.join("acme.md"), file("acme/*", "never", false, "x")).unwrap();
    std::fs::write(dir.join("notes.txt"), "not a rule file").unwrap();
    std::fs::write(
        dir.join("widgets.md"),
        file("acme/widgets", "when-ready", false, "y"),
    )
    .unwrap();
    let files = load_dir(&dir).unwrap();
    let names: Vec<_> = files.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["acme.md", "widgets.md"]);
    // Two files for one match: an error naming both.
    std::fs::write(dir.join("again.md"), file("ACME/*", "push-main", false, "")).unwrap();
    let e = load_dir(&dir).unwrap_err();
    assert!(
        e.iter()
            .any(|p| p.starts_with("again.md") && p.contains("acme.md")),
        "{e:?}"
    );
    std::fs::remove_file(dir.join("again.md")).unwrap();
    // A symlink never grants: it may point anywhere a session can write.
    let outside = f.path("outside.md");
    std::fs::write(&outside, file("you/dotfiles", "push-main", false, "")).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("link.md")).unwrap();
    let e = load_dir(&dir).unwrap_err();
    assert!(e.iter().any(|p| p.contains("symlink")), "{e:?}");
    std::fs::remove_file(dir.join("link.md")).unwrap();
    // An oversized file and a broken header are each reported.
    std::fs::write(dir.join("big.md"), "x".repeat(20_000)).unwrap();
    std::fs::write(dir.join("bad.md"), "no header").unwrap();
    let e = load_dir(&dir).unwrap_err();
    assert_eq!(e.len(), 2, "{e:?}");
}

#[test]
fn merge_on_green_still_works_as_the_legacy_override() {
    let f = Fixture::new();
    let c = config(&f, "").clone();
    let text = f
        .toml()
        .replace("brains = [\"personal\"]", "merge_on_green = true");
    let legacy = load(&f.write(&text)).unwrap();
    assert_eq!(Policy::legacy(&c, "alpha").merge, Merge::Never);
    let p = Policy::legacy(&legacy, "alpha");
    assert_eq!(
        (p.merge, p.admin, p.legacy),
        (Merge::WhenReady, false, true)
    );
    // It raises a `never` file; it never lowers or changes a stronger one.
    let never = Policy::new(
        &legacy,
        "alpha",
        Some("acme/widgets".into()),
        Some(rule("acme/widgets", Merge::Never, false)),
    );
    assert_eq!((never.merge, never.legacy), (Merge::WhenReady, true));
    let push = Policy::new(
        &legacy,
        "alpha",
        Some("acme/widgets".into()),
        Some(rule("acme/widgets", Merge::PushMain, false)),
    );
    assert_eq!((push.merge, push.legacy), (Merge::PushMain, false));
}

#[test]
fn each_mode_sets_the_leads_denies() {
    let f = Fixture::new();
    let c = config(&f, "");
    let rules = |p: &Policy| tool_rules_for(&c, Session::Lead("alpha"), p, Path::new(PATH), None);
    let has =
        |r: &beagle_utils::claude_tools::ToolRules, rule: &str| r.deny.iter().any(|d| d == rule);

    // No file: exactly today's rules.
    assert_eq!(
        rules(&Policy::default()),
        tool_rules(&c, Session::Lead("alpha"), Path::new(PATH), None)
    );
    let never = rules(&policy(Merge::Never, false));
    assert!(has(&never, GH_MERGE_DENY));
    assert!(PUSH_MAIN_DENY.iter().all(|r| has(&never, r)));

    let ready = rules(&policy(Merge::WhenReady, false));
    assert!(!has(&ready, GH_MERGE_DENY));
    assert!(ADMIN_DENY.iter().all(|r| has(&ready, r)));
    assert!(PUSH_MAIN_DENY.iter().all(|r| has(&ready, r)));

    let admin = rules(&policy(Merge::WhenReady, true));
    assert!(!has(&admin, GH_MERGE_DENY));
    assert!(!ADMIN_DENY.iter().any(|r| has(&admin, r)));

    let push = rules(&policy(Merge::PushMain, false));
    assert!(has(&push, GH_MERGE_DENY));
    assert!(!PUSH_MAIN_DENY.iter().any(|r| has(&push, r)));
    for kept in [
        "Bash(git push --force:*)",
        "Bash(git push -f:*)",
        "Bash(git push --delete:*)",
        "Bash(git push --no-verify:*)",
        "Bash(gh pr review --approve:*)",
        "Bash(gh api:*)",
    ] {
        assert!(has(&push, kept) && has(&admin, kept), "{kept}");
    }

    // The manager ignores a lead's policy.
    let manager = tool_rules_for(
        &c,
        Session::Manager,
        &policy(Merge::PushMain, false),
        Path::new(PATH),
        None,
    );
    assert!(has(&manager, GH_MERGE_DENY));
    assert!(PUSH_MAIN_DENY.iter().all(|r| has(&manager, r)));
}

#[test]
fn no_session_may_edit_the_rules_folder() {
    let f = Fixture::new();
    let c = config(&f, "");
    for session in [Session::Manager, Session::Lead("alpha")] {
        let r = tool_rules(&c, session, Path::new(PATH), None);
        assert!(r
            .deny
            .contains(&"Edit(~/.config/beagle/crew/repos/**)".to_owned()));
        // Beside the crew.toml in use, by absolute path.
        assert!(
            r.deny.contains(&"Edit(//cfg/crew/repos/**)".to_owned()),
            "{:?}",
            r.deny
        );
    }
    let moved = config(&f, "").clone();
    let moved = Config {
        repo_rules_dir: Some(PathBuf::from("/rules")),
        ..moved
    };
    let r = tool_rules(&moved, Session::Lead("alpha"), Path::new(PATH), None);
    assert!(r.deny.contains(&"Edit(//rules/**)".to_owned()));
}

#[test]
fn repo_rules_dir_must_be_absolute() {
    let f = Fixture::new();
    let text = format!("repo_rules_dir = \"rules\"\n{}", f.toml());
    let e = load(&f.write(&text)).unwrap_err();
    assert!(e.iter().any(|p| p.starts_with("repo_rules_dir:")), "{e:?}");
    let text = format!("repo_rules_dir = \"~/rules\"\n{}", f.toml());
    assert!(load(&f.write(&text)).is_ok());
}

fn lead_ctx(p: Policy) -> Context {
    let f = Fixture::new();
    let c = config(&f, "");
    Context::lead_with(&c, "alpha", Path::new("/work/alpha"), p)
}

#[test]
fn the_prompt_carries_the_users_rules_framed_as_theirs() {
    let text = render(Role::Lead, &lead_ctx(policy(Merge::WhenReady, false)));
    assert!(
        text.contains("## Merge rules for acme/widgets (from the user's rule file widgets.md)"),
        "{text}"
    );
    assert!(
        text.contains("standing instructions for\nacme/widgets only")
            || text.contains("standing instructions for acme/widgets only")
    );
    assert!(text.contains("grant nothing"));
    assert!(text.contains("Mode: when-ready."));
    assert!(text.contains("never add `--admin`"));
    assert!(text.contains("\n- Squash merge.\n"));
    assert!(text.contains("allows merging your own PRs"));
    assert!(!text.contains("Merging is the user's step"));
    assert!(!text.contains("{{"));

    let admin = render(Role::Lead, &lead_ctx(policy(Merge::WhenReady, true)));
    assert!(admin.contains("Mode: when-ready with admin."));

    let never = render(Role::Lead, &lead_ctx(policy(Merge::Never, false)));
    assert!(never.contains("Mode: never."));
    assert!(never.contains("Merging is the user's step"));

    let push = render(Role::Lead, &lead_ctx(policy(Merge::PushMain, false)));
    assert!(push.contains("Mode: push-main."));
    assert!(push.contains("Push your commits straight to the default branch"));
    assert!(!push.contains("Push feature branches and open pull requests."));
    assert!(!push.contains("force-push, push to the default branch"));
    assert!(!push.contains("Merging is the user's step"));
    assert!(!push.contains("allows merging your own PRs"));

    // No file: no section, and the prompt is today's.
    let none = render(Role::Lead, &lead_ctx(Policy::default()));
    assert!(!none.contains("## Merge rules"));
    assert!(none.contains("Push feature branches and open pull requests."));
    // Workers and the manager never see the section.
    for role in [Role::Worker, Role::Manager] {
        assert!(!render(role, &lead_ctx(policy(Merge::PushMain, false))).contains("Merge rules"));
    }
}

#[test]
fn rule_text_in_the_body_is_never_a_template() {
    let mut p = policy(Merge::Never, false);
    p.file.as_mut().unwrap().body = "{{if may_merge}}merge{{end}} {{project_dir}}".to_owned();
    let text = render(Role::Lead, &lead_ctx(p));
    assert!(text.contains("{{if may_merge}}merge{{end}} {{project_dir}}"));
}
