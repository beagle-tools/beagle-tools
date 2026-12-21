//! What `plan check`, `auth status` and `doctor` say about which GitHub
//! login a run uses: the plan's `as <login>`, else the user's account
//! mapping (`~/.config/beagle/github.toml`) for its repo, else the
//! default. Pure over the stored logins and the mapping, so it is tested
//! without the Keychain.

use std::io::Write;
use std::path::Path;

use beagle_utils::gh::mapping::{self, Mapping};

use super::mapped_in;
use crate::github::logins::Logins;

/// One status line: whether it is fine, whether a run needs it, the text.
pub type Line = (bool, bool, String);

/// `plan check`'s line for a plan whose `## Repo` is `repo`, naming
/// `named` with `as`: the login a run would use and why.
///
/// # Errors
/// What would stop the run as `blocked_auth`, with the command that fixes it.
pub fn account_line(
    repo: &str,
    named: Option<&str>,
    logins: &Logins,
    mapping: Option<&Mapping>,
) -> Result<String, String> {
    let mapped = named.is_none().then(|| mapped_in(mapping, repo)).flatten();
    match logins.pick(named, mapped.as_ref().map(|(l, s)| (l.as_str(), *s)))? {
        Some(p) => Ok(format!(
            "github: runs as {} ({} for {repo})",
            p.login,
            p.why.describe()
        )),
        None => Ok("github: runs as the GitHub App (no login stored, named or mapped)".to_owned()),
    }
}

/// `auth status` / `doctor`'s lines on the mapping at `path`: absent, its
/// accounts, an account in it that isn't a stored login (plans it picks
/// would stop), or a file that doesn't read (every plan without `as`
/// would stop).
#[must_use]
pub fn mapping_lines(
    logins: &Logins,
    mapping: Result<Option<Mapping>, mapping::Error>,
    path: Option<&Path>,
) -> Vec<Line> {
    let shown = path.map_or_else(
        || format!("~/.config/beagle/{}", mapping::FILE_NAME),
        |p| p.display().to_string(),
    );
    match mapping {
        Ok(None) => vec![(
            true,
            false,
            format!("github: no account mapping ({shown}): a plan without `as <login>` runs as the default"),
        )],
        Err(e) => vec![(false, true, format!("github: account mapping {e}"))],
        Ok(Some(m)) => {
            let accounts = m.accounts();
            let mut lines = vec![(
                true,
                false,
                format!(
                    "github: account mapping {shown}: a plan without `as <login>` runs as its repo's account ({})",
                    if accounts.is_empty() {
                        "none listed".to_owned()
                    } else {
                        accounts.join(", ")
                    }
                ),
            )];
            for a in accounts.iter().filter(|a| logins.find(a).is_none()) {
                lines.push((
                    false,
                    false,
                    format!("github: `{a}` in the account mapping is not a stored login, so plans it picks stop blocked_auth: run `beagle sandbox auth set-github-user {a}`"),
                ));
            }
            lines
        }
    }
}

/// [`mapping_lines`] for the user's real mapping file and stored logins.
#[must_use]
pub fn mapping_status(store: &dyn crate::auth::SecretStore) -> Vec<Line> {
    // A list that doesn't load is `auth status`'s GitHub line's to report;
    // here it only means no account counts as stored.
    let logins = crate::github::logins::load(store).unwrap_or_default();
    let path = mapping::path();
    mapping_lines(&logins, mapping::load(), path.as_deref())
}

/// `plan check`'s login line, after the plan passed (`code`, returned
/// as is: a warning never fails the check): the login a run would
/// use and why (`as`, the account mapping, the default), or a warning
/// with the fix when the run would stop `blocked_auth`. Reads the stored
/// logins and the mapping file, so it is kept out of `plan_check`.
pub fn plan_check_line(
    code: std::process::ExitCode,
    file: &Path,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> std::process::ExitCode {
    if code != std::process::ExitCode::SUCCESS {
        return code;
    }
    let Ok(text) = std::fs::read_to_string(file) else {
        return code;
    };
    let Ok(repo) = crate::run::plan_info::Repo::from_plan(&text) else {
        return code;
    };
    let line = crate::github::logins::load(&crate::github::keychain()).and_then(|logins| {
        let mapping = if repo.login.is_none() {
            beagle_utils::gh::mapping::load().map_err(|e| e.to_string())?
        } else {
            None
        };
        account_line(
            &repo.full(),
            repo.login.as_deref(),
            &logins,
            mapping.as_ref(),
        )
    });
    match line {
        Ok(l) => {
            let _ = writeln!(out, "{l}");
        }
        Err(e) => {
            let _ = writeln!(
                err,
                "{}: warning: a run would stop blocked_auth: github: {e}",
                file.display()
            );
        }
    }
    code
}

#[cfg(test)]
#[path = "tests_account.rs"]
mod tests;
