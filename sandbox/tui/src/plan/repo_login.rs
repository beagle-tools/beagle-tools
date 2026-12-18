//! The login a plan runs as: `as <login>` in its `## Repo`
//! (`your-user/your-repo, base main, as <login>`), else the account the
//! user's mapping file (`~/.config/beagle/github.toml`, see
//! `beagle_utils::gh::mapping`) gives the plan's repo. Either must be one
//! of the logins stored with `beagle sandbox auth set-github-user`; a plan
//! with neither runs as the default login.

use beagle_utils::gh::mapping::{self, Mapping, Source};
use beagle_utils::gh::RepoRef;

use crate::github::user::valid_login;

/// The account `repo` (`owner/name`) maps to in the user's mapping file,
/// and why; `None` without a file or a match.
///
/// # Errors
/// When the file exists but doesn't read: `<file>:<line>: …`, never a
/// silent fallback to the default login.
pub fn mapped_login(repo: &str) -> Result<Option<(String, Source)>, String> {
    let mapping = mapping::load().map_err(|e| format!("the GitHub account mapping {e}"))?;
    Ok(mapped_in(mapping.as_ref(), repo))
}

/// [`mapped_login`] against an already-read mapping.
#[must_use]
pub fn mapped_in(mapping: Option<&Mapping>, repo: &str) -> Option<(String, Source)> {
    let repo = RepoRef::parse(repo)?;
    mapping?
        .resolve(&repo)
        .map(|(login, source)| (login.to_owned(), source))
}

/// The `as <login>` in `## Repo`'s text, if any.
///
/// # Errors
/// When `as` isn't followed by a GitHub login, or appears more than once,
/// so a typo never falls back to the default login.
pub fn repo_login(repo_text: &str) -> Result<Option<String>, String> {
    let words: Vec<&str> = repo_text
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| matches!(c, ',' | '`' | '.' | ';' | '(' | ')')))
        .filter(|w| !w.is_empty())
        .collect();
    let mut found = words
        .iter()
        .enumerate()
        .filter(|(_, w)| w.eq_ignore_ascii_case("as"))
        .map(|(i, _)| words.get(i + 1).copied());
    let first = found.next();
    if found.next().is_some() {
        return Err("name one login (`as <login>`), not several".to_owned());
    }
    match first {
        None => Ok(None),
        Some(Some(login)) if valid_login(login) => Ok(Some(login.to_owned())),
        Some(Some(other)) => Err(format!(
            "`as {other}`: `{other}` is not a GitHub login (`as <login>`)"
        )),
        Some(None) => Err("`as` needs a GitHub login after it (`as <login>`)".to_owned()),
    }
}
