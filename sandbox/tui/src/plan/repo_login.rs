//! The login a plan runs as: `as <login>` in its `## Repo`
//! (`your-user/your-repo, base main, as <login>`). It must be one of the
//! logins stored with `beagle sandbox auth set-github-user`; a plan
//! without one runs as the default login.

use crate::github::user::valid_login;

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
