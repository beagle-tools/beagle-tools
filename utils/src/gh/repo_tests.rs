use super::*;

fn parsed(s: &str) -> Option<String> {
    RepoRef::parse(s).map(|r| r.to_string())
}

#[test]
fn reads_every_documented_form() {
    let want = Some("acme/widgets".to_owned());
    for input in [
        "acme/widgets",
        " acme/widgets ",
        "acme/widgets#12",
        "https://github.com/acme/widgets",
        "https://github.com/acme/widgets/",
        "https://github.com/acme/widgets/pull/12",
        "https://github.com/acme/widgets/pull/12/files?w=1",
        "https://github.com/acme/widgets/issues/3#issuecomment-1",
        "https://www.github.com/acme/widgets",
        "HTTPS://GitHub.com/acme/widgets",
        "https://github.com/acme/widgets.git",
        "git@github.com:acme/widgets.git",
        "git@github.com:acme/widgets",
        "ssh://git@github.com/acme/widgets.git",
    ] {
        assert_eq!(parsed(input), want, "{input}");
    }
}

#[test]
fn keeps_the_spelling_and_keys_in_lowercase() {
    let r = RepoRef::parse("Acme/Widgets.rs").unwrap_or_else(|| unreachable!());
    assert_eq!(r.to_string(), "Acme/Widgets.rs");
    assert_eq!(r.key(), "acme/widgets.rs");
}

#[test]
fn anything_else_names_no_repo() {
    for input in [
        "",
        "widgets",
        "acme/",
        "/widgets",
        "acme/widgets/extra",
        "acme/widgets#",
        "acme/widgets#12a",
        "acme widgets/x",
        "src/../etc",
        "acme/..",
        "https://gitlab.com/acme/widgets",
        "https://github.com/acme",
        "https://github.com.evil.example/acme/widgets",
        "git@gitlab.com:acme/widgets.git",
        "ac_me/widgets",
        "12",
    ] {
        assert_eq!(parsed(input), None, "{input}");
    }
}

#[test]
fn logins_follow_githubs_rules() {
    for ok in ["octocat", "acme-bot", "a", "A1-b2"] {
        assert!(valid_login(ok), "{ok}");
    }
    for bad in [
        "",
        "-acme",
        "acme-",
        "ac--me",
        "acme_bot",
        "acme bot",
        &"a".repeat(40),
    ] {
        assert!(!valid_login(bad), "{bad}");
    }
}
