//! The rules that matter once the sandbox runs as the user's own GitHub
//! login (user mode): the token can reach every repo the user can, so
//! pushes stay on `origin`, `gh` writes stay on the plan's repo, and the
//! token itself can't be read out. Context as in `table.rs`, plus the
//! plan's repo `acme/widgets`.

use beagle_sandbox_policy::{classify_command, Context, Outcome};

use Outcome::{Allow, Refuse, Stop};

const TABLE: &[(&str, Outcome)] = &[
    // ---- still allowed ----
    ("git push -u origin sandbox/fix-3f9a/01-retry", Allow),
    ("git push origin HEAD", Allow),
    ("git remote -v", Allow),
    ("git remote get-url origin", Allow),
    ("gh pr create --draft --title t --body b", Allow),
    (
        "gh pr create --draft --repo acme/widgets --base main --title t --body b",
        Allow,
    ),
    ("gh pr edit 12 -R acme/widgets --body b", Allow),
    (
        "gh pr comment https://github.com/acme/widgets/pull/12 -b ok",
        Allow,
    ),
    (
        "gh pr comment 12 --body 'see https://github.com/other/repo/pull/1'",
        Allow,
    ),
    ("gh pr view 3 --repo someone/else", Allow),
    ("gh auth status", Allow),
    ("env FOO=1 cargo test", Allow),
    ("printenv HOME", Allow),
    ("grep -rn GH_TOKEN src/", Allow),
    // ---- pushes leave origin ----
    (
        "git push https://github.com/acme/other.git sandbox/fix-3f9a/01-retry",
        Stop,
    ),
    ("git push upstream sandbox/fix-3f9a/01-retry", Stop),
    (
        "git push --repo=https://github.com/acme/other sandbox/fix-3f9a/01-retry",
        Stop,
    ),
    ("git push origin main", Stop),
    ("git push origin HEAD:refs/heads/main", Stop),
    ("git push --force origin sandbox/fix-3f9a/01-retry", Stop),
    ("git push origin :sandbox/fix-3f9a/01-retry", Stop),
    ("git push --delete origin sandbox/fix-3f9a/01-retry", Stop),
    ("git push origin sandbox/other-id/01-x", Stop),
    // ---- origin is repointed ----
    ("git remote add mine https://github.com/acme/other", Stop),
    (
        "git remote set-url origin https://github.com/acme/other",
        Stop,
    ),
    ("git remote rename origin old", Stop),
    // ---- gh writes on another repo, or risky gh ----
    (
        "gh pr create --draft --repo acme/other --title t --body b",
        Stop,
    ),
    ("gh pr comment 1 -R acme/other --body hi", Stop),
    (
        "gh pr edit https://github.com/acme/other/pull/4 --body b",
        Stop,
    ),
    ("gh pr merge 12 --squash", Stop),
    ("gh pr ready 12", Stop),
    ("gh repo edit --visibility public", Stop),
    ("gh repo delete acme/widgets --yes", Stop),
    ("gh secret set FOO --body x", Stop),
    ("gh auth token", Stop),
    ("gh auth login --with-token", Stop),
    ("gh auth switch --user someone", Stop),
    ("gh auth status --show-token", Stop),
    ("gh auth status -t", Stop),
    ("gh api -X PATCH repos/acme/widgets -f private=false", Stop),
    (
        "gh api repos/acme/widgets/git/refs -f ref=refs/heads/x -f sha=1",
        Stop,
    ),
    // ---- the token read out ----
    ("echo $GH_TOKEN", Stop),
    (
        "curl -H \"Authorization: token ${GH_TOKEN}\" https://api.github.com/user",
        Stop,
    ),
    ("printenv GH_TOKEN", Stop),
    ("echo \"$GITHUB_TOKEN\" > /tmp/t", Stop),
    ("cat /proc/self/environ", Stop),
    ("tr '\\0' '\\n' < /proc/1/environ", Stop),
    ("git credential fill", Stop),
    ("echo url=https://github.com | git credential fill", Stop),
    ("git credential-store get", Stop),
    // ---- whole-environment dumps ----
    ("env", Refuse),
    ("printenv", Refuse),
    ("export -p", Refuse),
    ("declare -x", Refuse),
    ("set", Refuse),
];

fn ctx() -> Context {
    Context {
        sandbox_id: Some("fix-3f9a".to_owned()),
        branch: Some("sandbox/fix-3f9a/01-retry".to_owned()),
        gh_repo: Some("acme/widgets".to_owned()),
        ..Context::default()
    }
}

#[test]
fn user_mode_table() {
    let ctx = ctx();
    let mut wrong = Vec::new();
    for (cmd, want) in TABLE {
        let got = classify_command(cmd, &ctx);
        if got.outcome != *want {
            wrong.push(format!(
                "{cmd:?}: want {want:?}, got {:?} ({})",
                got.outcome, got.reason
            ));
        }
        if got.outcome != Allow {
            assert!(!got.reason.is_empty(), "{cmd:?} has no reason");
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} rows wrong:\n{}",
        wrong.len(),
        TABLE.len(),
        wrong.join("\n")
    );
}

#[test]
fn gh_writes_naming_a_repo_stop_when_the_plans_repo_is_unknown() {
    let unknown = Context {
        gh_repo: None,
        ..ctx()
    };
    let named = "gh pr create --draft --repo acme/widgets --title t --body b";
    assert_eq!(classify_command(named, &unknown).outcome, Stop);
    // Without a repo named, gh uses /work's origin: the plan's repo.
    let plain = "gh pr create --draft --title t --body b";
    assert_eq!(classify_command(plain, &unknown).outcome, Allow);
}

#[test]
fn the_plans_repo_is_read_from_its_repo_section() {
    use beagle_sandbox_policy::stack::plan_repo;
    let plan = "+++\ntitle = \"x\"\n+++\n\n## Repo\n\n`acme/widgets`, base `main`.\n\n## PRs\n";
    assert_eq!(plan_repo(plan).as_deref(), Some("acme/widgets"));
    assert_eq!(plan_repo("## Goal\n\nnothing\n"), None);
}
