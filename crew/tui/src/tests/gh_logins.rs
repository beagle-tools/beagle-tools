//! The unmapped-repo warning in `beagle crew rules` (`repo_rules/cli.rs`):
//! a lead's repo no rule file gives a `gh_user`, while gh holds more than
//! one login. `tests/setup.rs` covers the same warning in `setup`.

use super::lead::H;
use super::repo_identity::harness;
use crate::fakes::FakeHost;
use crate::repo_rules::cli::{run_on, Args};
use crate::repo_rules::login_warnings;

/// `beagle crew rules` on `h`'s crew.toml: its output, and whether it
/// asked gh (`gh_logins` is never asked when every repo has a login).
fn rules(h: &H) -> String {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args = Args {
        project: None,
        config: Some(h.fx.path("crew.toml").into()),
    };
    let code = run_on(args, &FakeHost(&h.world), &mut out, &mut err);
    assert_eq!(
        code,
        std::process::ExitCode::SUCCESS,
        "{}",
        String::from_utf8_lossy(&err)
    );
    String::from_utf8(out).unwrap()
}

const WARNING: &str = "warning: alpha: acme/widgets has no gh_user in any rule file, and gh \
                       holds 2 logins: crew runs its gh as whichever is active. Set gh_user in \
                       its rule file.";

#[test]
fn an_unmapped_repo_warns_only_when_gh_holds_two_logins() {
    let h = harness("", &["your-login", "work-login"]);
    let out = rules(&h);
    assert!(
        out.contains("alpha: acme/widgets: rule file acme.md"),
        "{out}"
    );
    assert!(out.contains(WARNING), "{out}");
    assert_eq!(out.matches("warning:").count(), 1, "{out}");

    let one = harness("", &["your-login"]);
    assert!(!rules(&one).contains("warning:"));

    let mapped = harness("gh_user = \"your-login\"", &["your-login", "work-login"]);
    assert!(!rules(&mapped).contains("warning:"));
}

#[test]
fn the_warning_needs_both_an_unmapped_repo_and_several_logins() {
    let unmapped = [("alpha".to_owned(), "acme/widgets".to_owned())];
    let two = ["a".to_owned(), "b".to_owned()];
    assert_eq!(login_warnings(&unmapped, &two).len(), 1);
    assert_eq!(login_warnings(&unmapped, &two[..1]), Vec::<String>::new());
    assert_eq!(login_warnings(&[], &two), Vec::<String>::new());
}
