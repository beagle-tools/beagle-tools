//! Cloning a `repo` project as the repo's mapped GitHub login (task 19):
//! git asks gh for credentials, under crew's token script for that login,
//! so a repo in another org isn't "not found" to gh's active account.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::lead::gh_user::{credential_helper, CREDENTIAL_KEY, TOKEN_ARGV0};
use crate::workdir::{clone_argv, ensure_clone_as, Ensured};

/// A bare repo `<dir>/<name>.git` with one commit, as a file:// URL.
fn bare(dir: &Path, name: &str) -> String {
    let src = dir.join(format!("{name}-src"));
    let run = |args: &[&str], cwd: &Path| {
        let ok = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    };
    std::fs::create_dir_all(&src).unwrap();
    run(&["init", "-q", "-b", "main"], &src);
    std::fs::write(src.join("README.md"), name).unwrap();
    run(&["add", "."], &src);
    run(
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-qm",
            "init",
        ],
        &src,
    );
    let bare = dir.join(format!("{name}.git"));
    run(
        &[
            "clone",
            "-q",
            "--bare",
            src.to_str().unwrap(),
            bare.to_str().unwrap(),
        ],
        dir,
    );
    format!("file://{}", bare.display())
}

/// A stand-in `gh` that answers `auth token` with a fixed token and
/// records the login it was asked for.
fn fake_gh(dir: &Path) -> PathBuf {
    let gh = dir.join("gh");
    let log = dir.join("gh.log");
    std::fs::write(
        &gh,
        format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\n\
             [ \"$1 $2\" = \"auth token\" ] && [ \"$6\" = acme-bot ] && echo fake-token\n\
             [ \"$1 $2\" = \"auth git-credential\" ] && printf 'username=x\\npassword=%s\\n' \"$GH_TOKEN\"\n\
             exit 0\n",
            log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    gh
}

#[test]
fn the_clone_command_asks_gh_as_the_login() {
    let gh = PathBuf::from("/opt/gh");
    let argv = clone_argv(
        "https://github.com/acme/widgets.git",
        Path::new("/w/.widgets.cloning-1"),
        Some(("acme-bot".to_owned(), gh.clone())),
    );
    assert_eq!(&argv[..2], ["/bin/sh", "-c"]);
    assert_eq!(argv[3], TOKEN_ARGV0);
    assert_eq!(
        (argv[4].as_str(), argv[5].as_str()),
        ("/opt/gh", "acme-bot")
    );
    let git = &argv[6..];
    assert_eq!(
        git,
        [
            "git".to_owned(),
            "clone".to_owned(),
            "--quiet".to_owned(),
            "--config".to_owned(),
            format!("{CREDENTIAL_KEY}="),
            "--config".to_owned(),
            format!("{CREDENTIAL_KEY}={}", credential_helper(&gh, "acme-bot")),
            "--".to_owned(),
            "https://github.com/acme/widgets.git".to_owned(),
            "/w/.widgets.cloning-1".to_owned(),
        ]
    );
    // No login: plain git.
    let plain = clone_argv("file:///r.git", Path::new("/w/x"), None);
    assert_eq!(plain[0], "git");
    assert!(!plain.iter().any(|a| a.contains("credential")));
}

#[test]
fn a_clone_runs_under_the_token_script_for_the_login() {
    let tmp = tempfile::tempdir().unwrap();
    let url = bare(tmp.path(), "widgets");
    let gh = fake_gh(tmp.path());
    let dest = tmp.path().join("work").join("widgets");
    let got = ensure_clone_as(&url, &dest, Some(("acme-bot".to_owned(), gh))).unwrap();
    assert_eq!(got, Ensured::Cloned(url));
    assert_eq!(
        std::fs::read_to_string(dest.join("README.md")).unwrap(),
        "widgets"
    );
    let asked = std::fs::read_to_string(tmp.path().join("gh.log")).unwrap();
    assert!(
        asked.contains("auth token --hostname github.com --user acme-bot"),
        "{asked}"
    );
}

#[test]
fn git_in_the_clone_asks_for_the_logins_token_whoever_runs_it() {
    let tmp = tempfile::tempdir().unwrap();
    let url = bare(tmp.path(), "gadgets");
    let gh = fake_gh(tmp.path());
    let dest = tmp.path().join("gadgets");
    ensure_clone_as(&url, &dest, Some(("acme-bot".to_owned(), gh))).unwrap();
    // No GH_TOKEN in this environment: the clone's own helper gets it.
    let mut fill = Command::new("git")
        .args(["credential", "fill"])
        .current_dir(&dest)
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write as _;
        let mut stdin = fill.stdin.take().unwrap();
        stdin
            .write_all(b"protocol=https\nhost=github.com\n\n")
            .unwrap();
    }
    let out = fill.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("password=fake-token"), "{text}");
}
