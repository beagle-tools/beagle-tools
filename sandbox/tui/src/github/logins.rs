//! The allow-list of GitHub logins user mode may run as, and which one a
//! plan gets.
//!
//! ```text
//! Keychain beagle-sandbox.github.v2 / user-logins     one login per line,
//!   * <default-login>                                 the default marked `* `
//!   <other-login>
//!
//! (an older single `user-login` item reads as a list of one, the default;
//!  the next change writes the list and deletes the old item)
//!
//! plan's ## Repo                   list                      the run uses
//!   owner/name, base main, as B    A (default), B        ─▶  B
//!   owner/name, base main          A (default), B        ─▶  A
//!   owner/name, base main, as C    A (default), B        ─▶  refused: C is not on the list
//!   owner/name, base main          A, B (no default)     ─▶  refused: name one
//!   owner/name, base main          (empty)               ─▶  no login: the App, if stored
//!
//! with no `as`, the user's mapping file (github.toml) for owner/name first:
//!   owner/name → B (repo, org or default entry)  A, B    ─▶  B
//!   owner/name → C                               A, B    ─▶  refused: store C
//!   no file, or no entry matches                         ─▶  as above
//! ```

use beagle_utils::gh::mapping::Source;

use super::user::{valid_login, NEEDS_APPROVAL, USER_LOGIN};
use super::SecretStore;

/// Why a run uses its login, in the order that wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The plan's `as <login>`.
    As,
    /// The mapping's `[repos]` entry for the plan's repo.
    Repo,
    /// The mapping's `[orgs]` entry for the repo's owner.
    Org,
    /// The mapping's `default`.
    Default,
    /// Nothing named or mapped: the stored default login.
    None,
}

impl Why {
    /// `as`, `repo`, `org`, `default` or `none`, as run.toml keeps it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::As => "as",
            Self::Repo => "repo",
            Self::Org => "org",
            Self::Default => "default",
            Self::None => "none",
        }
    }

    /// Reads [`Why::as_str`].
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        [Self::As, Self::Repo, Self::Org, Self::Default, Self::None]
            .into_iter()
            .find(|w| w.as_str() == s)
    }

    /// Where the login came from, for a log or status line.
    #[must_use]
    pub fn describe(self) -> &'static str {
        match self {
            Self::As => "named by the plan",
            Self::Repo => "github.toml [repos] entry",
            Self::Org => "github.toml [orgs] entry",
            Self::Default => "github.toml default",
            Self::None => "the stored default",
        }
    }
}

impl From<Source> for Why {
    fn from(s: Source) -> Self {
        match s {
            Source::Repo => Self::Repo,
            Source::Org => Self::Org,
            Source::Default => Self::Default,
        }
    }
}

/// The login a run uses and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    /// A stored login, as stored.
    pub login: String,
    /// Where it came from.
    pub why: Why,
}

/// The Keychain account (under [`super::SERVICE`]) holding the list.
pub const USER_LOGINS: &str = "user-logins";

/// Most logins the list holds.
const MAX_LOGINS: usize = 32;

/// The stored logins, in the order they were added, and the default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Logins {
    /// Every allowed login, as GitHub spells it.
    pub list: Vec<String>,
    /// The login a plan that names none runs as; one of `list`.
    pub default: Option<String>,
}

impl Logins {
    /// The stored spelling of `login` (GitHub logins ignore case), if listed.
    #[must_use]
    pub fn find(&self, login: &str) -> Option<&str> {
        self.list
            .iter()
            .find(|l| l.eq_ignore_ascii_case(login))
            .map(String::as_str)
    }

    /// Whether `login` is the default.
    #[must_use]
    pub fn is_default(&self, login: &str) -> bool {
        self.default
            .as_deref()
            .is_some_and(|d| d.eq_ignore_ascii_case(login))
    }

    /// The text stored in the Keychain.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        for l in &self.list {
            if self.is_default(l) {
                text.push_str("* ");
            }
            text.push_str(l);
            text.push('\n');
        }
        text
    }

    /// Reads [`Logins::to_text`]'s format.
    ///
    /// # Errors
    /// On anything that isn't a login, a repeat, or more than one default.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut out = Self::default();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let (default, login) = match line.strip_prefix("* ") {
                Some(rest) => (true, rest.trim()),
                None => (false, line),
            };
            if !valid_login(login) {
                return Err(format!("`{login}` is not a GitHub login"));
            }
            if out.find(login).is_some() {
                return Err(format!("{login} is listed twice"));
            }
            if default {
                if out.default.is_some() {
                    return Err("more than one default login".to_owned());
                }
                out.default = Some(login.to_owned());
            }
            out.list.push(login.to_owned());
        }
        if out.list.len() > MAX_LOGINS {
            return Err(format!("more than {MAX_LOGINS} logins"));
        }
        Ok(out)
    }

    /// Adds `login` (or keeps it, respelled as GitHub spells it) and makes
    /// it the default when `make_default` or when there is no default yet.
    ///
    /// # Errors
    /// When the list is full.
    pub fn add(&mut self, login: &str, make_default: bool) -> Result<(), String> {
        let was_default = self.is_default(login);
        let full = self.list.len() >= MAX_LOGINS;
        match self.list.iter_mut().find(|l| l.eq_ignore_ascii_case(login)) {
            Some(l) => login.clone_into(l),
            None if full => {
                return Err(format!("the list already holds {MAX_LOGINS} logins"));
            }
            None => self.list.push(login.to_owned()),
        }
        if make_default || self.default.is_none() || was_default {
            self.default = Some(login.to_owned());
        }
        Ok(())
    }

    /// Removes `login`. When it was the default and one login is left,
    /// that one becomes the default.
    ///
    /// # Errors
    /// When it isn't on the list.
    pub fn remove(&mut self, login: &str) -> Result<(), String> {
        let at = self
            .list
            .iter()
            .position(|l| l.eq_ignore_ascii_case(login))
            .ok_or_else(|| format!("{login} is not on the list"))?;
        self.list.remove(at);
        if self.is_default(login) {
            self.default = match self.list.as_slice() {
                [only] => Some(only.clone()),
                _ => None,
            };
        }
        Ok(())
    }

    /// The login a plan runs as: the one it names, which must be listed,
    /// else the default. `None` only when the list is empty and the plan
    /// names none (the App, when stored, is used then).
    ///
    /// # Errors
    /// When the plan names a login not on the list, or names none and
    /// there is no default.
    pub fn for_plan(&self, named: Option<&str>) -> Result<Option<String>, String> {
        match (named, &self.default) {
            (Some(n), _) => self.find(n).map(|l| Some(l.to_owned())).ok_or_else(|| {
                format!(
                    "the plan runs `as {n}`, which is not a stored login ({}); add it with `beagle sandbox auth set-github-user {n}`",
                    self.summary()
                )
            }),
            (None, Some(d)) => Ok(Some(d.clone())),
            (None, None) if self.list.is_empty() => Ok(None),
            (None, None) => Err(format!(
                "the plan names no login and none is the default ({}); add `, as <login>` to its ## Repo or run `beagle sandbox auth set-github-user <login> --default`",
                self.summary()
            )),
        }
    }

    /// The login a run uses: the plan's `as <login>`, else `mapped` (the
    /// mapping file's account for the plan's repo), else the default; see
    /// [`Logins::for_plan`]. A mapped account must be stored too.
    ///
    /// # Errors
    /// As [`Logins::for_plan`], and when the mapped account isn't stored:
    /// one line with the `set-github-user` command that stores it.
    pub fn pick(
        &self,
        named: Option<&str>,
        mapped: Option<(&str, Source)>,
    ) -> Result<Option<Pick>, String> {
        if let Some(n) = named {
            return self.listed(n, Why::As).map(Some);
        }
        match mapped {
            Some((login, source)) => self.listed(login, Why::from(source)).map(Some),
            None => Ok(self.for_plan(None)?.map(|login| Pick {
                login,
                why: Why::None,
            })),
        }
    }

    /// `login`, picked for `why`, as a [`Pick`] when it is stored.
    ///
    /// # Errors
    /// When it isn't: `` `<login>` (<why>) has no stored credentials … ``
    /// with the command that stores it.
    pub fn listed(&self, login: &str, why: Why) -> Result<Pick, String> {
        self.find(login)
            .map(|l| Pick {
                login: l.to_owned(),
                why,
            })
            .ok_or_else(|| {
                let from = match why {
                    Why::As => String::new(),
                    other => format!(" ({})", other.describe()),
                };
                format!(
                    "`{login}`{from} has no stored credentials in the sandbox ({}): run `beagle sandbox auth set-github-user {login}`",
                    self.summary()
                )
            })
    }

    /// `a (default), b`, or `none stored`.
    #[must_use]
    pub fn summary(&self) -> String {
        if self.list.is_empty() {
            return "none stored".to_owned();
        }
        self.list
            .iter()
            .map(|l| {
                if self.is_default(l) {
                    format!("{l} (default)")
                } else {
                    l.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Maps the store's needs-approval error to the user-mode hint.
fn read(store: &dyn SecretStore, account: &str) -> Result<Option<String>, String> {
    store.get(account).map_err(|e| {
        if e == crate::auth::NEEDS_APPROVAL {
            NEEDS_APPROVAL.to_owned()
        } else {
            e
        }
    })
}

/// The stored list. An older single `user-login` item (from before the
/// list) reads as a list of one, the default.
///
/// # Errors
/// When the store can't be read or holds something that isn't a list.
pub fn load(store: &dyn SecretStore) -> Result<Logins, String> {
    let broken = |e: String| {
        format!("the stored GitHub logins are invalid ({e}); store them again with `beagle sandbox auth set-github-user --clear`, then `set-github-user <login>`")
    };
    if let Some(text) = read(store, USER_LOGINS)? {
        return Logins::parse(&text).map_err(broken);
    }
    match read(store, USER_LOGIN)? {
        None => Ok(Logins::default()),
        Some(v) if valid_login(v.trim()) => {
            let login = v.trim().to_owned();
            Ok(Logins {
                list: vec![login.clone()],
                default: Some(login),
            })
        }
        Some(_) => Err(broken("the single stored login".to_owned())),
    }
}

/// Stores `logins` and deletes the older single-login item; an empty list
/// deletes both.
///
/// # Errors
/// The store's error.
pub fn save(store: &dyn SecretStore, logins: &Logins) -> Result<(), String> {
    if logins.list.is_empty() {
        store.delete(USER_LOGINS)?;
    } else {
        store.delete(USER_LOGINS)?;
        store.set(USER_LOGINS, &logins.to_text())?;
    }
    store.delete(USER_LOGIN)?;
    Ok(())
}

/// The login a plan naming `named` (its `as <login>`) runs as, from the
/// stored list; see [`Logins::for_plan`].
///
/// # Errors
/// As [`load`] and [`Logins::for_plan`].
pub fn for_plan(store: &dyn SecretStore, named: Option<&str>) -> Result<Option<String>, String> {
    load(store)?.for_plan(named)
}

/// Whether `login` is still on the stored list; the runner asks every
/// round, so removing a login stops the runs that use it.
///
/// # Errors
/// When it isn't, or the list can't be read.
pub fn still_listed(store: &dyn SecretStore, login: &str) -> Result<(), String> {
    if load(store)?.find(login).is_some() {
        Ok(())
    } else {
        Err(format!(
            "{login} is no longer a stored login (`beagle sandbox auth set-github-user {login}` adds it back)"
        ))
    }
}
