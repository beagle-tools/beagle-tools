// Tests fail loudly on setup errors; unwrap is the clearest way to do that.
#![allow(clippy::unwrap_used)]

use super::*;

const FILE: &str = r#"
default = "octocat"

[orgs]
acme = "acme-bot"
Globex = "globex-bot"

[repos]
"acme/widgets" = "octocat"
"#;

fn mapping(text: &str) -> Result<Mapping, Error> {
    Mapping::parse(text, Path::new("/cfg/beagle/github.toml"))
}

fn account(m: &Mapping, repo: &str) -> Option<(String, Source)> {
    m.resolve(&RepoRef::parse(repo).unwrap())
        .map(|(a, s)| (a.to_owned(), s))
}

#[test]
fn an_org_entry_covers_every_repo_of_the_owner() {
    let m = mapping(FILE).unwrap();
    assert_eq!(
        account(&m, "acme/gadgets"),
        Some(("acme-bot".to_owned(), Source::Org))
    );
    assert_eq!(
        account(&m, "https://github.com/acme/gadgets/pull/7"),
        Some(("acme-bot".to_owned(), Source::Org))
    );
}

#[test]
fn a_repo_entry_beats_its_org() {
    let m = mapping(FILE).unwrap();
    assert_eq!(
        account(&m, "acme/widgets#3"),
        Some(("octocat".to_owned(), Source::Repo))
    );
}

#[test]
fn names_match_case_insensitively() {
    let m = mapping(FILE).unwrap();
    assert_eq!(account(&m, "ACME/Widgets").unwrap().1, Source::Repo);
    assert_eq!(account(&m, "globex/tools").unwrap().0, "globex-bot");
}

#[test]
fn default_covers_what_nothing_else_does() {
    let m = mapping(FILE).unwrap();
    assert_eq!(
        account(&m, "octocat/hello"),
        Some(("octocat".to_owned(), Source::Default))
    );
}

#[test]
fn no_match_and_no_default_is_none() {
    let m = mapping("[orgs]\nacme = \"acme-bot\"\n").unwrap();
    assert_eq!(account(&m, "octocat/hello"), None);
    assert_eq!(mapping("").unwrap(), Mapping::default());
}

#[test]
fn a_missing_file_is_no_mapping() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(load_from(&dir.path().join("github.toml")).unwrap(), None);
}

#[test]
fn a_file_on_disk_loads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("github.toml");
    std::fs::write(&path, FILE).unwrap();
    let m = load_from(&path).unwrap().unwrap();
    assert_eq!(account(&m, "acme/x").unwrap().0, "acme-bot");
}

#[test]
fn a_bad_file_names_the_file_and_line() {
    let e = mapping("default = \"octocat\"\n[orgs]\nacme = \n").unwrap_err();
    assert_eq!(e.line, Some(3), "{e}");
    assert!(
        e.to_string().starts_with("/cfg/beagle/github.toml:3: "),
        "{e}"
    );

    let e = mapping("default = \"octocat\"\n[org]\nacme = \"acme-bot\"\n").unwrap_err();
    assert_eq!(e.line, Some(2), "{e}");
    assert!(e.message.contains("org"), "{e}");
}

#[test]
fn values_and_keys_must_be_github_names() {
    let e = mapping("[orgs]\n\nacme = \"not a login\"\n").unwrap_err();
    assert_eq!(e.line, Some(3));
    assert!(e.message.contains("not a GitHub login"), "{e}");

    let e = mapping("default = \"-x\"\n").unwrap_err();
    assert_eq!(e.line, Some(1));

    let e = mapping("[repos]\n\"acme\" = \"octocat\"\n").unwrap_err();
    assert_eq!(e.line, Some(2));
    assert!(e.message.contains("owner/repo"), "{e}");

    let e = mapping("[repos]\n\"https://github.com/acme/widgets\" = \"octocat\"\n").unwrap_err();
    assert!(e.message.contains("owner/repo"), "{e}");

    let e = mapping("[orgs]\n\"ac/me\" = \"octocat\"\n").unwrap_err();
    assert!(e.message.contains("not a GitHub owner"), "{e}");
}

#[test]
fn keys_differing_only_in_case_are_refused() {
    let e = mapping("[orgs]\nacme = \"a\"\nACME = \"b\"\n").unwrap_err();
    assert!(e.message.contains("twice"), "{e}");
    let e = mapping("[repos]\n\"acme/w\" = \"a\"\n\"Acme/W\" = \"b\"\n").unwrap_err();
    assert!(e.message.contains("twice"), "{e}");
}

#[test]
fn reports_accounts_gh_does_not_have() {
    let m = mapping(FILE).unwrap();
    assert_eq!(m.accounts(), vec!["acme-bot", "globex-bot", "octocat"]);
    assert_eq!(
        m.unknown_accounts(&["OctoCat", "acme-bot"]),
        vec!["globex-bot".to_owned()]
    );
    assert_eq!(
        m.unknown_accounts(&["octocat", "acme-bot", "globex-bot"]),
        Vec::<String>::new()
    );
}

#[test]
fn source_prints_as_commands_show_it() {
    assert_eq!(Source::Repo.to_string(), "repo");
    assert_eq!(Source::Org.as_str(), "org");
    assert_eq!(Source::Default.as_str(), "default");
}

#[test]
fn a_mapping_that_cant_be_read_names_the_file() {
    let dir = tempfile::tempdir().unwrap();
    // A directory where the file should be.
    let err = load_from(dir.path()).unwrap_err();
    assert_eq!((err.path.as_path(), err.line), (dir.path(), None));
    assert!(
        err.message.starts_with("can't read it: "),
        "{}",
        err.message
    );
    assert_eq!(
        err.to_string(),
        format!("{}: {}", dir.path().display(), err.message)
    );
}
