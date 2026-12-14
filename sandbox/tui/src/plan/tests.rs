//! Tests for the plan format: the template, and every way `check` refuses a
//! plan.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use super::check::placeholders;
use super::*;

/// The filled example plan that ships with the tool.
const EXAMPLE: &str = include_str!("../../../examples/plan.md");

/// `EXAMPLE` with the section `heading` (its line and body) removed.
fn without_section(heading: &str) -> String {
    let mut out = String::new();
    let mut skipping = false;
    for line in EXAMPLE.lines() {
        if let Some(h) = line.strip_prefix("## ") {
            skipping = h == heading;
        }
        if !skipping {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// `EXAMPLE` with the body of `heading` replaced by `body`.
fn with_body(heading: &str, body: &str) -> String {
    let mut out = String::new();
    let mut skipping = false;
    for line in EXAMPLE.lines() {
        if let Some(h) = line.strip_prefix("## ") {
            skipping = h == heading;
            out.push_str(line);
            out.push('\n');
            if skipping {
                out.push_str(body);
                out.push('\n');
            }
            continue;
        }
        if !skipping {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn messages(text: &str) -> Vec<String> {
    check(text).iter().map(ToString::to_string).collect()
}

#[test]
fn the_example_plan_passes() {
    assert_eq!(messages(EXAMPLE), Vec::<String>::new());
}

#[test]
fn a_plan_with_crlf_line_endings_passes() {
    assert_eq!(
        messages(&EXAMPLE.replace('\n', "\r\n")),
        Vec::<String>::new()
    );
}

#[test]
fn each_missing_section_fails_by_name() {
    for section in SECTIONS {
        let got = messages(&without_section(section.heading));
        assert_eq!(
            got,
            vec![format!(
                "## {}: missing (add the heading and fill it in)",
                section.heading
            )],
            "{}",
            section.heading
        );
    }
}

#[test]
fn every_missing_section_is_listed_at_once() {
    let got = check("+++\ntitle = \"x\"\n+++\n");
    assert_eq!(got.len(), SECTIONS.len());
}

#[test]
fn an_empty_section_fails() {
    for section in SECTIONS {
        let got = messages(&with_body(section.heading, "\n  \n<!-- later -->\n"));
        assert_eq!(got.len(), 1, "{}: {got:?}", section.heading);
        assert!(
            got[0].ends_with(&format!(
                "## {}: empty (write what it asks for)",
                section.heading
            )),
            "{got:?}"
        );
    }
}

#[test]
fn the_template_fails_on_every_section_until_filled() {
    let text = template("demo", "2026-12-10T15:00:00Z");
    let got = messages(&text);
    assert_eq!(got.len(), SECTIONS.len(), "{got:?}");
    for (section, message) in SECTIONS.iter().zip(&got) {
        assert!(
            message.contains(&format!(
                "## {}: still holds placeholder text <",
                section.heading
            )),
            "{message}"
        );
    }
}

#[test]
fn the_template_has_frontmatter_and_every_section_in_order() {
    let text = template("demo", "2026-12-10T15:00:00Z");
    assert!(text.starts_with("+++\ntitle = \"demo\"\ncreated = \"2026-12-10T15:00:00Z\"\n+++\n"));
    let headings: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("## ")).collect();
    let want: Vec<&str> = SECTIONS.iter().map(|s| s.heading).collect();
    assert_eq!(headings, want);
    for s in SECTIONS {
        assert_eq!(s.example.lines().count(), 1, "{}: one line", s.heading);
        assert!(s.example.contains("Example: "), "{}", s.heading);
    }
}

#[test]
fn placeholder_text_is_rejected_with_its_line() {
    let text = with_body("Goal", "Make retries work for <service name>.");
    let got = check(&text);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(
        got[0].message,
        "## Goal: still holds placeholder text <service name> (replace it with the real thing)"
    );
    let line = got[0].line.unwrap();
    assert_eq!(
        text.lines().nth(line - 1),
        Some("Make retries work for <service name>.")
    );
}

#[test]
fn what_counts_as_a_placeholder() {
    assert_eq!(placeholders("fill <this in>"), vec!["<this in>"]);
    assert_eq!(placeholders("<a> and <b>"), vec!["<a>", "<b>"]);
    // Generics, inline code, autolinks, comparisons and comments are fine.
    assert_eq!(placeholders("returns Vec<String>"), Vec::<String>::new());
    assert_eq!(
        placeholders("branch `sandbox/<id>/01-x`"),
        Vec::<String>::new()
    );
    assert_eq!(
        placeholders("see <https://example.com/docs>"),
        Vec::<String>::new()
    );
    assert_eq!(placeholders("when n < 3 and m > 2"), Vec::<String>::new());
    assert_eq!(placeholders("<!-- note -->"), Vec::<String>::new());
    assert_eq!(placeholders("an unclosed <tag"), Vec::<String>::new());
}

#[test]
fn frontmatter_problems() {
    let body = EXAMPLE.split_once("+++\n\n").unwrap().1;
    assert_eq!(
        messages(body),
        vec!["line 1: frontmatter: missing; the plan must start with TOML between `+++` lines holding `title = \"…\"`"]
    );
    assert_eq!(
        messages(&format!("+++\ncreated = \"x\"\n+++\n\n{body}")),
        vec!["line 1: frontmatter: `title` is missing"]
    );
    assert_eq!(
        messages(&format!("+++\ntitle = \"<name>\"\n+++\n\n{body}")),
        vec!["line 1: frontmatter: `title` still holds placeholder text <name>"]
    );
    let bad = messages(&format!("+++\ntitle = \n+++\n\n{body}"));
    assert!(
        bad[0].starts_with("line 1: frontmatter: not valid TOML"),
        "{bad:?}"
    );
}

#[test]
fn unknown_and_duplicate_sections_fail() {
    let text = format!("{EXAMPLE}\n## Notes\n\nhi\n\n## Goal\n\nagain\n");
    let got = messages(&text);
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got[0].contains("## Notes: not a plan section (the sections are Goal, Repo,"));
    assert!(got[1].contains("## Goal: appears again (first at line "));
}

#[test]
fn headings_inside_code_blocks_do_not_count() {
    let text = with_body(
        "Context",
        "```md\n## Goal\n<not a placeholder check>\n```\nThe client lives in src/client.rs.",
    );
    assert_eq!(messages(&text), Vec::<String>::new());
}

#[test]
fn repo_needs_owner_name_and_base() {
    let got = messages(&with_body("Repo", "the widgets repo, base main"));
    assert!(
        got[0].ends_with("## Repo: name the repo as owner/name"),
        "{got:?}"
    );
    let got = messages(&with_body("Repo", "acme/widgets"));
    assert!(
        got[0].ends_with("## Repo: name the base branch (`base main`)"),
        "{got:?}"
    );
    assert_eq!(
        messages(&with_body("Repo", "`acme/widgets`\n\nbase: develop")),
        Vec::<String>::new()
    );
}

#[test]
fn repo_may_name_one_login_with_as() {
    for ok in [
        "acme/widgets, base main, as octo-user",
        "acme/widgets, base main (as `octo-user`)",
    ] {
        assert_eq!(
            messages(&with_body("Repo", ok)),
            Vec::<String>::new(),
            "{ok}"
        );
    }
    for (bad, says) in [
        (
            "acme/widgets, base main, as",
            "needs a GitHub login after it",
        ),
        (
            "acme/widgets, base main, as octo_user",
            "is not a GitHub login",
        ),
        ("acme/widgets, base main, as a, as b", "not several"),
    ] {
        let got = messages(&with_body("Repo", bad));
        assert!(got.len() == 1 && got[0].contains(says), "{bad}: {got:?}");
    }
}

#[test]
fn done_when_needs_a_checklist() {
    let got = messages(&with_body("Done when", "The tests pass."));
    assert!(
        got[0].contains("## Done when: needs at least one checklist item"),
        "{got:?}"
    );
}

#[test]
fn prs_are_numbered_slugs_in_order() {
    let got = messages(&with_body("PRs", "- 01-first: one\n- 03-third: three"));
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(
        got[0].contains("## PRs: expected PR 02 here, found 03"),
        "{got:?}"
    );
    let got = messages(&with_body("PRs", "- First PR: the client"));
    assert!(
        got[0].contains("## PRs: `- First PR: the client` is not `NN-slug: what it holds`"),
        "{got:?}"
    );
}

#[test]
fn plan_names() {
    assert!(valid_name("fix-retry"));
    assert!(valid_name("demo2"));
    for bad in ["", "-x", "Fix", "a b", "a_b", &"x".repeat(41)] {
        assert!(!valid_name(bad), "{bad:?}");
    }
}

#[test]
fn browser_must_be_a_boolean() {
    let with = |line: &str| EXAMPLE.replacen("+++\n", &format!("+++\n{line}\n"), 1);
    for ok in ["browser = true", "browser = false"] {
        assert_eq!(messages(&with(ok)), Vec::<String>::new(), "{ok}");
    }
    for bad in ["browser = \"yes\"", "browser = 1"] {
        assert_eq!(
            messages(&with(bad)),
            vec!["line 1: frontmatter: `browser` must be `true` or `false` (true runs the plan in the browser image)"],
            "{bad}"
        );
    }
}

#[test]
fn browser_is_read_from_the_frontmatter() {
    let with = |line: &str| EXAMPLE.replacen("+++\n", &format!("+++\n{line}\n"), 1);
    assert!(browser(&with("browser = true")));
    assert!(!browser(&with("browser = false")));
    assert!(!browser(&with("browser = \"true\"")));
    assert!(!browser(EXAMPLE));
    assert!(!browser("no frontmatter"));
}

#[test]
fn toolchains_must_be_a_list_of_known_languages() {
    let bare = EXAMPLE.replacen("toolchains = [\"rust\"]\n", "", 1);
    let with = |line: &str| bare.replacen("+++\n", &format!("+++\n{line}\n"), 1);
    assert_eq!(toolchains(EXAMPLE), ["rust"]);
    assert_eq!(toolchains(&bare), Vec::<String>::new());
    for ok in [
        "toolchains = []",
        "toolchains = [\"python\", \"rust\"]",
        "toolchains = [\"go\", \"terraform\", \"pnpm\"]",
    ] {
        assert_eq!(messages(&with(ok)), Vec::<String>::new(), "{ok}");
    }
    assert_eq!(
        toolchains(&with("toolchains = [\"terraform\", \"go\", \"pnpm\"]")),
        ["terraform", "go", "pnpm"]
    );
    let known = "\"go\", \"pnpm\", \"python\", \"rust\", \"terraform\"";
    let shape = format!("line 1: frontmatter: `toolchains` must be a list of {known}");
    let unknown = format!("line 1: frontmatter: `toolchains`: unknown `java`; use any of {known}");
    for (bad, says) in [
        ("toolchains = \"rust\"", &shape),
        ("toolchains = [1]", &shape),
        ("toolchains = [\"java\"]", &unknown),
    ] {
        let got = messages(&with(bad));
        assert!(
            got.len() == 1 && got[0].starts_with(says.as_str()),
            "{bad}: {got:?}"
        );
        assert_eq!(toolchains(&with(bad)), Vec::<String>::new(), "{bad}");
    }
}

#[test]
fn network_hosts_are_checked_like_net_allow() {
    for bad in ["10.0.0.1", "docs.rs:443", "under_score.example.com"] {
        let got = messages(&with_body("Network", &format!("docs.rs, {bad}")));
        assert_eq!(got.len(), 1, "{bad}: {got:?}");
        assert!(got[0].contains("## Network: `"), "{got:?}");
        assert!(got[0].contains("is not a host name"), "{got:?}");
        assert!(
            got[0].starts_with("line "),
            "points at the section: {got:?}"
        );
    }
    for ok in ["defaults only", "docs.rs, .example.com", "Docs.RS"] {
        assert_eq!(
            messages(&with_body("Network", ok)),
            Vec::<String>::new(),
            "{ok}"
        );
    }
}

#[test]
fn budget_must_be_readable() {
    assert_eq!(check(&with_body("Budget", "3h, 20 iterations, $5")), []);
    let found = messages(&with_body("Budget", "as much as it takes"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("## Budget: can't read `as much as it takes`"),
        "{found:?}"
    );
    let found = messages(&with_body("Budget", "$0"));
    assert!(found[0].contains("more than $0"), "{found:?}");
}

#[test]
fn the_templates_budget_example_reads_once_filled() {
    let example = SECTIONS
        .iter()
        .find(|s| s.heading == "Budget")
        .map(|s| s.example.trim_start_matches('<').trim_end_matches('>'))
        .unwrap();
    let (_, filled) = example.split_once("Example: ").unwrap();
    assert!(crate::budget::Limits::parse(filled).is_ok(), "{filled}");
}
