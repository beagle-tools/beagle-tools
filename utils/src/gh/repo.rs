//! Which GitHub repo a piece of text names: `owner/repo`, `owner/repo#n`,
//! a github.com URL, or a git remote URL. Anything else names no repo, so a
//! caller scanning free-form values (job params, a plan's `## Repo`) never
//! mistakes a path or a word for one.

use std::fmt;

/// A GitHub repo, as written (GitHub matches both parts case-insensitively).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoRef {
    /// The owner: a user or an organization.
    pub owner: String,
    /// The repo's name, without `.git`.
    pub name: String,
}

impl fmt::Display for RepoRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

/// URL prefixes (lowercase) that put `owner/repo` right after them.
const PREFIXES: &[&str] = &[
    "https://github.com/",
    "http://github.com/",
    "https://www.github.com/",
    "ssh://git@github.com/",
    "git://github.com/",
    "git@github.com:",
];

impl RepoRef {
    /// Reads `owner/repo`, `owner/repo#n`,
    /// `https://github.com/owner/repo[/pull/n|/…]` or a git remote URL
    /// (`git@github.com:owner/repo.git`, `https://github.com/owner/repo.git`).
    /// `None` for anything else, including other hosts and bare words.
    #[must_use]
    pub fn parse(input: &str) -> Option<Self> {
        let s = input.trim();
        let lower = s.to_ascii_lowercase();
        if let Some(prefix) = PREFIXES.iter().find(|p| lower.starts_with(**p)) {
            let rest = s.get(prefix.len()..)?;
            let path = rest.split(['?', '#']).next().unwrap_or_default();
            let mut parts = path.split('/');
            let owner = parts.next()?;
            let name = parts.next()?;
            let name = name.strip_suffix(".git").unwrap_or(name);
            return Self::checked(owner, name);
        }
        let (repo, number) = match s.split_once('#') {
            Some((repo, n)) => (repo, Some(n)),
            None => (s, None),
        };
        if number.is_some_and(|n| n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit())) {
            return None;
        }
        let (owner, name) = repo.split_once('/')?;
        Self::checked(owner, name)
    }

    fn checked(owner: &str, name: &str) -> Option<Self> {
        (valid_owner(owner) && valid_name(name)).then(|| Self {
            owner: owner.to_owned(),
            name: name.to_owned(),
        })
    }

    /// `owner/repo` in lowercase, the key the mapping is matched on.
    #[must_use]
    pub fn key(&self) -> String {
        format!("{}/{}", self.owner, self.name).to_ascii_lowercase()
    }
}

/// A GitHub login or organization name: letters, digits and single
/// hyphens, not at either end, at most 39 characters.
#[must_use]
pub fn valid_login(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 39
        && !s.starts_with('-')
        && !s.ends_with('-')
        && !s.contains("--")
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// An owner. Older accounts break today's hyphen rules, so only the
/// character set and length are checked.
pub(crate) fn valid_owner(s: &str) -> bool {
    !s.is_empty() && s.len() <= 39 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// A repo name: letters, digits, `-`, `_`, `.`, and not `.` or `..`.
fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s != "."
        && s != ".."
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

#[cfg(test)]
#[path = "repo_tests.rs"]
mod tests;
