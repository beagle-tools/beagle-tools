//! A project's working copy under the work root (`crew/docs/design.md`,
//! "Working copies"): `[projects.X] repo` as a clone URL, the clone itself,
//! and the check that a folder is a clone of a repo.
//!
//! Crew runs plain `git` with the user's own config (identity, signing,
//! credential helpers): it never writes an identity into a clone. It never
//! overwrites a folder, and a failed clone leaves nothing behind.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// How long a clone may take before crew gives up on it.
const CLONE_TIMEOUT: Duration = Duration::from_mins(30);

/// How long a quick `git` query may take.
const QUERY_TIMEOUT: Duration = Duration::from_secs(30);

/// Where task worktrees go inside a clone (Claude Code's own folder).
pub const WORKTREES: &str = ".claude/worktrees/";

/// The URL `git clone` gets for `repo`: `<owner>/<name>` becomes
/// `https://github.com/<owner>/<name>.git`; a URL (`https://…`, `ssh://…`,
/// `file://…`, `git@host:path`) is used as is. `None` when it is neither.
pub fn clone_url(repo: &str) -> Option<String> {
    let repo = repo.trim();
    if repo.is_empty() || repo.starts_with('-') || repo.chars().any(char::is_whitespace) {
        return None;
    }
    if let Some((owner, name)) = repo.split_once('/') {
        let part = |s: &str| {
            !s.is_empty()
                && !s.starts_with('.')
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        };
        if part(owner) && part(name) {
            let name = name.strip_suffix(".git").unwrap_or(name);
            return Some(format!("https://github.com/{owner}/{name}.git"));
        }
    }
    let url = repo.split_once("://").is_some_and(|(scheme, rest)| {
        ["https", "http", "ssh", "git", "file"].contains(&scheme) && !rest.is_empty()
    });
    // scp-like `user@host:path`.
    let scp = repo
        .split_once(':')
        .is_some_and(|(host, path)| host.contains('@') && !host.contains('/') && !path.is_empty());
    (url || scp).then(|| repo.to_owned())
}

/// Whether two repo spellings name the same repo: `owner/name`,
/// `https://github.com/owner/name(.git)`, `git@github.com:owner/name.git`
/// and `ssh://git@github.com/owner/name` all match.
pub fn same_repo(a: &str, b: &str) -> bool {
    match (normalize(a), normalize(b)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// `host/path` without scheme, user, `.git` or a trailing `/`, lowercased
/// (GitHub names are case-insensitive); a `file://` URL is its path.
fn normalize(repo: &str) -> Option<String> {
    let url = clone_url(repo)?;
    let rest = match url.split_once("://") {
        Some(("file", path)) => path.to_owned(),
        Some((_, rest)) => rest.to_owned(),
        // scp-like: `user@host:path` → `host/path`.
        None => url.replacen(':', "/", 1),
    };
    let rest = match rest.split_once('/') {
        Some((host, path)) => {
            let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
            format!("{host}/{path}")
        }
        None => rest,
    };
    let rest = rest.trim_end_matches('/');
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    Some(rest.to_lowercase())
}

/// What [`ensure_clone`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ensured {
    /// The folder was already a clone of the repo.
    Existing,
    /// Crew cloned it now, from this URL.
    Cloned(String),
}

/// Makes `dest` a clone of `repo`: clones it when `dest` is missing, keeps
/// it when it already is one, and refuses (never overwrites) a folder that
/// isn't. The clone is made next to `dest` and renamed into place, so a
/// failed one leaves nothing behind.
pub fn ensure_clone(repo: &str, dest: &Path) -> Result<Ensured, String> {
    ensure_clone_as(repo, dest, None)
}

/// [`ensure_clone`], cloning as `login` (a GitHub login and its `gh`) when
/// given: git runs under crew's token script, so gh's credential helper
/// answers with that login's token instead of gh's active account (a repo
/// in another org is "not found" to the wrong one). The token never
/// passes through crew.
pub fn ensure_clone_as(
    repo: &str,
    dest: &Path,
    login: Option<(String, PathBuf)>,
) -> Result<Ensured, String> {
    let url = clone_url(repo).ok_or_else(|| {
        format!("`{repo}` is not <owner>/<name> or a git URL; fix its repo in crew.toml")
    })?;
    if std::fs::symlink_metadata(dest).is_ok() {
        return match is_clone_of(dest, repo) {
            Ok(()) => Ok(Ensured::Existing),
            Err(why) => Err(format!(
                "{} exists but {why}; crew never overwrites a folder: move it away, or set \
                 the project's dir to it",
                dest.display()
            )),
        };
    }
    let parent = dest
        .parent()
        .ok_or_else(|| format!("{} has no parent folder", dest.display()))?;
    std::fs::create_dir_all(parent).map_err(|e| format!("work root {}: {e}", parent.display()))?;
    let name = dest
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let tmp = parent.join(format!(".{name}.cloning-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let result = clone_into(&url, &tmp, login).and_then(|()| {
        exclude_worktrees(&tmp);
        std::fs::rename(&tmp, dest).map_err(|e| format!("move into {}: {e}", dest.display()))
    });
    if let Err(e) = result {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(format!("clone {url} into {}: {e}", dest.display()));
    }
    Ok(Ensured::Cloned(url))
}

fn clone_into(url: &str, tmp: &Path, login: Option<(String, PathBuf)>) -> Result<(), String> {
    let argv = clone_argv(url, tmp, login);
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..]).env("GIT_TERMINAL_PROMPT", "0");
    let out = beagle_utils::process::output_with_timeout(&mut cmd, CLONE_TIMEOUT)
        .map_err(|e| format!("git: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(last_line(&out.stderr))
    }
}

/// The command that clones `url` into `tmp`: plain `git clone`, or with
/// `login`, a clone whose own config asks gh for that login's token (so
/// git in it acts as `login` from then on), run under crew's token
/// script for that login.
pub fn clone_argv(url: &str, tmp: &Path, login: Option<(String, PathBuf)>) -> Vec<String> {
    let mut argv = ["git", "clone", "--quiet"].map(str::to_owned).to_vec();
    if let Some((user, gh)) = &login {
        use crate::lead::gh_user::{credential_helper, CREDENTIAL_KEY};
        // Kept in the clone's own config (and used for this clone): an
        // empty value drops the user's other github.com helpers.
        argv.extend([
            "--config".to_owned(),
            format!("{CREDENTIAL_KEY}="),
            "--config".to_owned(),
            format!("{CREDENTIAL_KEY}={}", credential_helper(gh, user)),
        ]);
    }
    argv.push("--".to_owned());
    argv.push(url.to_owned());
    argv.push(tmp.display().to_string());
    crate::lead::gh_user::with_token(argv, login)
}

/// Adds `.claude/worktrees/` to the clone's `.git/info/exclude` unless the
/// repo ignores it already, so task worktrees never show as untracked
/// files. Best effort: a failure only means `git status` shows them.
pub fn exclude_worktrees(clone: &Path) {
    let ignored = run(clone, &["check-ignore", "-q", "--no-index", WORKTREES]).is_ok();
    if ignored {
        return;
    }
    let Ok(git_dir) = run(clone, &["rev-parse", "--git-dir"]) else {
        return;
    };
    let info = clone.join(git_dir.trim()).join("info");
    let _ = std::fs::create_dir_all(&info);
    let path = info.join("exclude");
    let mut text = std::fs::read_to_string(&path).unwrap_or_default();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str("# crew: task worktrees (crew/docs/design.md, \"Working copies\")\n");
    text.push_str(WORKTREES);
    text.push('\n');
    let _ = std::fs::write(&path, text);
}

/// `Ok` when `dir` is the top of a git checkout whose `origin` is `repo`;
/// else why not, as a phrase (`is not a git checkout`).
pub fn is_clone_of(dir: &Path, repo: &str) -> Result<(), String> {
    let top = run(dir, &["rev-parse", "--show-toplevel"])
        .map_err(|_| "is not a git checkout".to_owned())?;
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if real(Path::new(top.trim())) != real(dir) {
        return Err(format!("is inside the checkout {}, not one", top.trim()));
    }
    origin_is(dir, repo)
}

/// `Ok` when `dir`'s `origin` is `repo` (`dir` may be inside a checkout);
/// else why not, as a phrase.
pub fn origin_is(dir: &Path, repo: &str) -> Result<(), String> {
    match run(dir, &["remote", "get-url", "origin"]) {
        Err(_) => Err("has no git remote `origin`".to_owned()),
        Ok(origin) if same_repo(origin.trim(), repo) => Ok(()),
        Ok(origin) => Err(format!("is a clone of {}, not {repo}", origin.trim())),
    }
}

/// `git -C <dir> <args>`'s stdout, or its last stderr line.
pub(crate) fn run(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = git();
    cmd.arg("-C").arg(dir).args(args);
    let out = beagle_utils::process::output_with_timeout(&mut cmd, QUERY_TIMEOUT)
        .map_err(|e| format!("git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(last_line(&out.stderr))
    }
}

/// `git` that never stops to ask for a password on the terminal (a
/// credential helper still answers).
fn git() -> Command {
    let mut cmd = Command::new("git");
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd
}

fn last_line(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let line = text
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("failed");
    crate::names::clean(line.trim(), 300)
}
