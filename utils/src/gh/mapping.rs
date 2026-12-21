//! Which GitHub account a repo uses: the user's own mapping file,
//! `$XDG_CONFIG_HOME/beagle/github.toml`, read the same way by every tool
//! that signs something in to GitHub (the sandbox, agentd), so they never
//! disagree.
//!
//! ```toml
//! default = "octocat"        # optional: when no org or repo matches
//!
//! [orgs]                     # owner → account, for every repo of that owner
//! acme = "acme-bot"
//!
//! [repos]                    # owner/repo → account; beats its org
//! "acme/widgets" = "octocat"
//! ```
//!
//! Owners and repos match case-insensitively. The lookup only returns a
//! name; whether `gh` holds that account is the caller's (and
//! `beagle doctor`'s) business. A missing file is no mapping; a file that
//! doesn't read is an error naming the file and line, never a fallback.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::repo::{valid_login, valid_owner, RepoRef};
use crate::paths;

/// The file's name under `$XDG_CONFIG_HOME/beagle/`.
pub const FILE_NAME: &str = "github.toml";

/// Where an account came from, most specific first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A `[repos]` entry for the exact `owner/repo`.
    Repo,
    /// An `[orgs]` entry for the owner.
    Org,
    /// The file's `default`.
    Default,
}

impl Source {
    /// `repo`, `org` or `default`, as commands print it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Repo => "repo",
            Self::Org => "org",
            Self::Default => "default",
        }
    }
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why the mapping file couldn't be used. [`fmt::Display`] is
/// `<file>:<line>: <what>` (the line when known).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    /// The mapping file.
    pub path: PathBuf,
    /// The 1-based line the problem is on, when known.
    pub line: Option<usize>,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "{}:{line}: {}", self.path.display(), self.message),
            None => write!(f, "{}: {}", self.path.display(), self.message),
        }
    }
}

impl std::error::Error for Error {}

/// The mapping: lowercase keys, accounts as written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mapping {
    default: Option<String>,
    orgs: BTreeMap<String, String>,
    repos: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    default: Option<String>,
    #[serde(default)]
    orgs: BTreeMap<String, String>,
    #[serde(default)]
    repos: BTreeMap<String, String>,
}

/// `$XDG_CONFIG_HOME/beagle/github.toml` (`~/.config/beagle/github.toml`);
/// `None` without a home directory.
#[must_use]
pub fn path() -> Option<PathBuf> {
    paths::xdg_config_home().map(|dir| dir.join("beagle").join(FILE_NAME))
}

/// The mapping in the user's file; `Ok(None)` when there is no file (or
/// no home directory), so everything behaves as it would without one.
///
/// # Errors
/// When the file exists but can't be read or doesn't parse.
pub fn load() -> Result<Option<Mapping>, Error> {
    match path() {
        Some(p) => load_from(&p),
        None => Ok(None),
    }
}

/// [`load`] for `path`.
///
/// # Errors
/// As [`load`].
pub fn load_from(path: &Path) -> Result<Option<Mapping>, Error> {
    match std::fs::read_to_string(path) {
        Ok(text) => Mapping::parse(&text, path).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error {
            path: path.to_owned(),
            line: None,
            message: format!("can't read it: {e}"),
        }),
    }
}

impl Mapping {
    /// Reads the file's text; `path` only names it in errors.
    ///
    /// # Errors
    /// On TOML that doesn't parse, an unknown key, an account that isn't a
    /// GitHub login, an org or repo key that isn't one, or two keys that
    /// differ only in case.
    pub fn parse(text: &str, path: &Path) -> Result<Self, Error> {
        let fail = |line: Option<usize>, message: String| Error {
            path: path.to_owned(),
            line,
            message,
        };
        let raw: Raw = toml::from_str(text).map_err(|e| {
            let line = e.span().map(|s| line_at(text, s.start));
            fail(line, e.message().trim().to_owned())
        })?;
        let login = |key: &str, value: String| {
            if valid_login(&value) {
                Ok(value)
            } else {
                Err(fail(
                    line_of(text, key),
                    format!("`{value}` is not a GitHub login"),
                ))
            }
        };
        let mut out = Self {
            default: raw.default.map(|d| login("default", d)).transpose()?,
            ..Self::default()
        };
        for (org, account) in raw.orgs {
            if !valid_owner(&org) {
                return Err(fail(
                    line_of(text, &org),
                    format!("[orgs]: `{org}` is not a GitHub owner"),
                ));
            }
            let account = login(&org, account)?;
            if out.orgs.insert(org.to_ascii_lowercase(), account).is_some() {
                return Err(fail(line_of(text, &org), format!("[orgs]: `{org}` twice")));
            }
        }
        for (repo, account) in raw.repos {
            let parsed = RepoRef::parse(&repo).filter(|r| r.to_string() == repo);
            let Some(parsed) = parsed else {
                return Err(fail(
                    line_of(text, &repo),
                    format!("[repos]: `{repo}` is not `owner/repo`"),
                ));
            };
            let account = login(&repo, account)?;
            if out.repos.insert(parsed.key(), account).is_some() {
                return Err(fail(
                    line_of(text, &repo),
                    format!("[repos]: `{repo}` twice"),
                ));
            }
        }
        Ok(out)
    }

    /// The account `repo` uses and why: its `[repos]` entry, else its
    /// owner's `[orgs]` entry, else `default`. `None` when nothing matches.
    #[must_use]
    pub fn resolve(&self, repo: &RepoRef) -> Option<(&str, Source)> {
        if let Some(a) = self.repos.get(&repo.key()) {
            return Some((a, Source::Repo));
        }
        if let Some(a) = self.orgs.get(&repo.owner.to_ascii_lowercase()) {
            return Some((a, Source::Org));
        }
        self.default.as_deref().map(|a| (a, Source::Default))
    }

    /// Every account the file names, once each (case-insensitively), sorted.
    #[must_use]
    pub fn accounts(&self) -> Vec<&str> {
        let mut all: Vec<&str> = self
            .default
            .iter()
            .chain(self.orgs.values())
            .chain(self.repos.values())
            .map(String::as_str)
            .collect();
        all.sort_by_key(|a| a.to_ascii_lowercase());
        all.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        all
    }

    /// The accounts the file names that aren't in `known` (the logins
    /// `gh auth status` lists): each would fail at `gh auth token`.
    #[must_use]
    pub fn unknown_accounts(&self, known: &[&str]) -> Vec<String> {
        self.accounts()
            .into_iter()
            .filter(|a| !known.iter().any(|k| k.eq_ignore_ascii_case(a)))
            .map(str::to_owned)
            .collect()
    }
}

/// The account for `input` (anything [`RepoRef::parse`] reads) from the
/// user's file, with the repo it named and the source. `Ok(None)` when the
/// input names no repo, there is no file, or nothing matches.
///
/// # Errors
/// As [`load`].
pub fn resolve(input: &str) -> Result<Option<(RepoRef, String, Source)>, Error> {
    let Some(repo) = RepoRef::parse(input) else {
        return Ok(None);
    };
    let Some(mapping) = load()? else {
        return Ok(None);
    };
    Ok(mapping
        .resolve(&repo)
        .map(|(login, source)| (login.to_owned(), source))
        .map(|(login, source)| (repo, login, source)))
}

/// The 1-based line holding byte `at`.
fn line_at(text: &str, at: usize) -> usize {
    text.get(..at)
        .map_or(1, |before| before.matches('\n').count() + 1)
}

/// The first line that starts with `key` (bare or quoted).
fn line_of(text: &str, key: &str) -> Option<usize> {
    text.lines()
        .position(|l| {
            let l = l.trim_start();
            l.strip_prefix(key)
                .or_else(|| l.strip_prefix('"')?.strip_prefix(key)?.strip_prefix('"'))
                .is_some_and(|rest| rest.trim_start().starts_with('='))
        })
        .map(|i| i + 1)
}

#[cfg(test)]
#[path = "mapping_tests.rs"]
mod tests;
