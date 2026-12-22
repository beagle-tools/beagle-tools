use super::*;

fn plan() -> SandboxPlan {
    serde_yaml::from_str(
        "repo: acme/widgets\n\
         goal: The client retries 503s.\n\
         done_when: ['`cargo test`']\n\
         prs: ['01-retry: retry with backoff']\n",
    )
    .unwrap()
}

fn param(name: &str) -> ParamSpec {
    ParamSpec {
        name: name.to_owned(),
        required: true,
        default: None,
        description: None,
    }
}

#[test]
fn a_minimal_plan_is_valid_and_bases_on_main() {
    let p = plan();
    assert_eq!(p.base, "main");
    assert!(!p.browser);
    p.validate(&[]).unwrap();
}

#[test]
fn unknown_plan_keys_are_refused() {
    let err = serde_yaml::from_str::<SandboxPlan>(
        "repo: a/b\ngoal: g\ndone_when: [x]\nprs: ['01-a: b']\nbranch: x\n",
    )
    .unwrap_err();
    assert!(err.to_string().contains("branch"), "{err}");
}

#[test]
fn repo_must_be_owner_slash_name_unless_it_is_a_param() {
    let mut p = plan();
    p.repo = "widgets".to_owned();
    assert!(p.validate(&[]).unwrap_err().contains("owner/name"));
    p.repo = "{{repo}}".to_owned();
    p.validate(&[]).unwrap();
}

#[test]
fn done_when_and_prs_must_be_filled_and_numbered_in_order() {
    let mut p = plan();
    p.done_when.clear();
    assert!(p.validate(&[]).unwrap_err().contains("done_when"));

    let mut p = plan();
    p.prs.clear();
    assert!(p.validate(&[]).unwrap_err().contains("plan.prs"));

    let mut p = plan();
    p.prs = vec!["01-a: one".into(), "03-c: three".into()];
    assert!(p.validate(&[]).unwrap_err().contains("plan.prs[1]"));

    let mut p = plan();
    p.prs = vec!["01-: nothing".into()];
    assert!(p.validate(&[]).is_err());
}

#[test]
fn toolchains_effort_and_login_are_checked() {
    let mut p = plan();
    p.toolchains = vec!["rust".to_owned(), "cobol".to_owned()];
    assert!(p.validate(&[]).unwrap_err().contains("cobol"));

    let mut p = plan();
    p.effort = Some("huge".to_owned());
    assert!(p.validate(&[]).unwrap_err().contains("effort"));

    let mut p = plan();
    p.login = Some("not a login".to_owned());
    assert!(p.validate(&[]).unwrap_err().contains("login"));
    p.login = Some("octo-cat".to_owned());
    p.validate(&[]).unwrap();
}

#[test]
fn branches_and_author_are_read_and_checked() {
    let p: SandboxPlan = serde_yaml::from_str(
        "repo: acme/widgets\n\
         goal: g\n\
         done_when: [x]\n\
         branch_prefix: fix/retry\n\
         author: Pat Doe <pat@example.com>\n\
         prs:\n\
         \x20 - '01-a: one'\n\
         \x20 - {pr: '02-b: two', branch: 'docs/{{ticket}}'}\n",
    )
    .unwrap();
    assert_eq!(p.prs[0].branch(), None);
    assert_eq!(p.prs[1].line(), "02-b: two");
    assert_eq!(p.prs[1].branch(), Some("docs/{{ticket}}"));
    p.validate(&[]).unwrap();
    let err = p.validate(&[param("other")]).unwrap_err();
    assert!(err.contains("ticket"), "{err}");

    for (prefix, says) in [
        ("main", "main branch"),
        ("a b", "plain branch"),
        ("refs/x", "plain"),
    ] {
        let mut q = p.clone();
        q.branch_prefix = Some(prefix.to_owned());
        assert!(q.validate(&[]).unwrap_err().contains(says), "{prefix}");
    }
    let mut q = p.clone();
    q.prs[1] = PrEntry::Named(NamedPr {
        pr: "02-b: two".to_owned(),
        branch: "master".to_owned(),
    });
    assert!(q.validate(&[]).unwrap_err().contains("plan.prs[1].branch"));
    q.prs = vec![
        PrEntry::Named(NamedPr {
            pr: "01-a: one".to_owned(),
            branch: "x/y".to_owned(),
        }),
        PrEntry::Named(NamedPr {
            pr: "02-b: two".to_owned(),
            branch: "x/y".to_owned(),
        }),
    ];
    assert!(q.validate(&[]).unwrap_err().contains("two PRs"));

    for bad in [
        "Pat Doe",
        "<pat@example.com>",
        "Pat <pat>",
        "Pat <a b@example.com>",
    ] {
        let mut q = p.clone();
        q.author = Some(bad.to_owned());
        assert!(
            q.validate(&[]).unwrap_err().contains("plan.author"),
            "{bad}"
        );
    }
}

#[test]
fn inputs_are_plain_file_names() {
    for bad in ["../secrets", "/etc/passwd", "a/b.md", ".env", ""] {
        let mut p = plan();
        p.inputs = vec![bad.to_owned()];
        assert!(p.validate(&[]).is_err(), "{bad} should be refused");
    }
    let mut p = plan();
    p.inputs = vec!["context.md".to_owned()];
    p.validate(&[]).unwrap();
}

#[test]
fn placeholders_must_name_declared_params_once_any_are_declared() {
    let mut p = plan();
    p.goal = "Fix {{ticket}} in {{repo}}".to_owned();
    // Free-form agent: anything goes until the run.
    p.validate(&[]).unwrap();
    // Declared params close the set.
    let err = p.validate(&[param("ticket")]).unwrap_err();
    assert!(err.contains("`repo`"), "{err}");
    p.validate(&[param("ticket"), param("repo")]).unwrap();
}

#[test]
fn placeholder_parsing_and_substitution() {
    assert_eq!(placeholders("a {{x}} b {{ y }}").unwrap(), vec!["x", "y"]);
    assert!(placeholders("a {{x").is_err());
    assert!(placeholders("a {{}}").is_err());
    assert!(placeholders("a {{x y}}").is_err());
    // Single braces are code, not placeholders.
    assert_eq!(placeholders("fn f() { x }").unwrap(), Vec::<&str>::new());

    let lookup = |name: &str| (name == "t").then(|| "ABC-1".to_owned());
    assert_eq!(
        substitute("fix {{t}} now", &lookup).unwrap(),
        "fix ABC-1 now"
    );
    assert!(substitute("{{nope}}", &lookup)
        .unwrap_err()
        .contains("nope"));
}

#[test]
fn logins_and_repos() {
    assert!(is_login("octocat"));
    assert!(is_login("octo-cat9"));
    assert!(!is_login("-octo"));
    assert!(!is_login("octo--cat"));
    assert!(!is_login(&"a".repeat(40)));
    assert!(is_repo("acme/widgets.rs"));
    assert!(!is_repo("acme/"));
    assert!(!is_repo("acme/widgets/x"));
}

#[test]
fn empty_fields_a_known_effort_and_an_open_author_are_checked() {
    for field in ["repo", "base", "goal"] {
        let mut p = plan();
        match field {
            "repo" => p.repo = " ".to_owned(),
            "base" => p.base = String::new(),
            _ => p.goal = String::new(),
        }
        assert_eq!(
            p.validate(&[]).unwrap_err(),
            format!("plan.{field} must not be empty")
        );
    }
    let mut p = plan();
    p.effort = Some(EFFORTS[0].to_owned());
    p.validate(&[]).unwrap();
    p.author = Some("Pat <pat@example.com".to_owned());
    assert!(p.validate(&[]).unwrap_err().contains("plan.author"));
    assert!(substitute("{{open", &|_| None)
        .unwrap_err()
        .contains("unclosed"));
}

#[test]
fn only_the_sandbox_runner_takes_a_plan_and_it_takes_no_worktree() {
    let p = plan();
    let check =
        |runner, plan: Option<&SandboxPlan>, isolation| check_agent(runner, plan, isolation, &[]);
    assert!(check(Runner::Sandbox, None, Isolation::None)
        .unwrap_err()
        .contains("requires a plan"));
    assert!(check(Runner::Sandbox, Some(&p), Isolation::Worktree)
        .unwrap_err()
        .contains("takes no isolation"));
    assert_eq!(check(Runner::Sandbox, Some(&p), Isolation::None), Ok(()));
    assert!(check(Runner::Claude, Some(&p), Isolation::None)
        .unwrap_err()
        .contains("only for runner: sandbox"));
    assert_eq!(check(Runner::Script, None, Isolation::None), Ok(()));
}
