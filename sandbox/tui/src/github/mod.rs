//! The sandbox's GitHub identity: a GitHub App owned by the user,
//! installed on chosen repos, with contents and pull-requests write and
//! metadata read. Branch rulesets on `main` (set up by hand,
//! `sandbox/docs/github-setup.md`) make merging and pushing to `main`
//! impossible whatever the token can do; this module is the token side.
//!
//! ```text
//! auth set-github --app-id N --installation-id N --key app.pem
//!      │ key parsed and checked, then stored; the user deletes the .pem
//!      ▼
//! Keychain  service beagle-sandbox.github (crate::auth's store): app-id, installation-id, private-key
//!      │ load (never prompts)
//!      ▼
//! token::Minter ── JWT (RS256) ──▶ installation token for owner/name only, 1 hour
//!      │                            (refreshed with < 15 min left)
//!      ▼
//! env::apply ──▶ podman exec --env GH_TOKEN --env GIT_CONFIG_* --env GIT_AUTHOR_* …
//! ```
//!
//! Or user mode ([`user`], [`logins`]): `auth set-github-user <login>`
//! adds a login to an allow-list, a plan picks one (`as <login>` in
//! `## Repo`, else the default), and runs take that login's token from the
//! host's `gh` instead, so commits and PRs are that user's own. Stored
//! logins win over the App.

pub mod check;
pub mod env;
pub mod jwt;
pub mod logins;
pub mod token;
pub mod user;

#[cfg(test)]
mod author_tests;
#[cfg(test)]
mod check_tests;
#[cfg(test)]
mod logins_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod token_tests;
#[cfg(test)]
mod user_tests;

use std::fmt;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

pub use crate::auth::{Keychain, SecretStore};
pub use jwt::AppKey;
pub use token::{Grant, Http, InstallationToken, Minter};

/// The Keychain service the App's values are stored under.
pub const SERVICE: &str = "beagle-sandbox.github.v2";

/// Where older builds kept them ([`crate::auth::Keychain`] moves
/// them over).
pub const LEGACY_SERVICE: &str = "beagle-sandbox.github";

/// Keychain accounts under [`SERVICE`].
const APP_ID: &str = "app-id";
const INSTALLATION_ID: &str = "installation-id";
const PRIVATE_KEY: &str = "private-key";

/// Largest key file `set-github` reads; GitHub's are ~1.7 KB.
const MAX_KEY_FILE: u64 = 16 * 1024;

/// The Keychain store the App lives in.
#[must_use]
pub fn keychain() -> Keychain {
    Keychain::new(SERVICE, LEGACY_SERVICE)
}

/// A credential (a JWT or an installation token). No `Display`, and
/// `Debug` hides it, so it can't end up in a log line by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(pub(crate) String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<hidden>)")
    }
}

/// What minting needs: the App, its installation and its key.
#[derive(Debug)]
pub struct Credentials {
    /// The App ID (the JWT's issuer).
    pub app_id: u64,
    /// The installation on the user's account.
    pub installation_id: u64,
    /// The App's private key.
    pub key: AppKey,
}

/// A repo as `owner/name`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    /// The account that owns it.
    pub owner: String,
    /// The repo name, the only one a token is minted for.
    pub name: String,
}

impl Repo {
    /// Parses `owner/name`.
    ///
    /// # Errors
    /// When it isn't one.
    pub fn parse(s: &str) -> Result<Self, String> {
        let ok = |p: &str| {
            !p.is_empty()
                && p.len() <= 100
                && p != "."
                && p != ".."
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        };
        match s.split_once('/') {
            Some((owner, name)) if ok(owner) && ok(name) => Ok(Self {
                owner: owner.to_owned(),
                name: name.to_owned(),
            }),
            _ => Err(format!("`{s}` is not a repo: give it as owner/name")),
        }
    }
}

impl fmt::Display for Repo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

/// The App's bot user, who sandbox commits are by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// The App's slug (its URL name).
    pub slug: String,
    /// The bot user's numeric id.
    pub user_id: u64,
}

impl Identity {
    /// `<slug>[bot]`, GitHub's name for the App's commits.
    #[must_use]
    pub fn name(&self) -> String {
        format!("{}[bot]", self.slug)
    }

    /// The bot's noreply address, which GitHub links to the App.
    #[must_use]
    pub fn email(&self) -> String {
        format!(
            "{}+{}[bot]@users.noreply.github.com",
            self.user_id, self.slug
        )
    }
}

/// Whether `s` can be an App slug (and so go in a URL and a commit).
pub(crate) fn valid_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The App's values from the store.
///
/// # Errors
/// What is missing or broken, and how to fix it.
pub fn load(store: &dyn SecretStore) -> Result<Credentials, String> {
    let missing = || {
        "no GitHub App stored: follow sandbox/docs/github-setup.md, then `beagle sandbox auth set-github`"
            .to_owned()
    };
    let id = |account: &str| -> Result<u64, String> {
        let value = get(store, account)?.ok_or_else(missing)?;
        value
            .trim()
            .parse()
            .map_err(|_| format!("the stored {account} is not a number; set the App again"))
    };
    let app_id = id(APP_ID)?;
    let installation_id = id(INSTALLATION_ID)?;
    let pem = get(store, PRIVATE_KEY)?.ok_or_else(missing)?;
    let key = AppKey::from_pem(&pem).map_err(|e| format!("the stored private key: {e}"))?;
    Ok(Credentials {
        app_id,
        installation_id,
        key,
    })
}

/// A read from the store; the Keychain's "needs approval" names the
/// command that fixes it for the App.
fn get(store: &dyn SecretStore, account: &str) -> Result<Option<String>, String> {
    store.get(account).map_err(|e| {
        if e == crate::auth::NEEDS_APPROVAL {
            NEEDS_APPROVAL.to_owned()
        } else {
            e
        }
    })
}

/// What a read says when the Keychain wants approval for this build.
pub const NEEDS_APPROVAL: &str = "the Keychain wants approval for this build of beagle; store the App again with `beagle sandbox auth set-github`";

/// What `auth set-github` was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetGithub {
    /// `--app-id`.
    pub app_id: String,
    /// `--installation-id`.
    pub installation_id: String,
    /// `--key`: the `.pem` GitHub downloaded.
    pub key: std::path::PathBuf,
}

/// `auth set-github`: checks the IDs and the key, stores all three, and
/// tells the user to delete the `.pem`. Never prints the key.
pub fn set_github(
    store: &dyn SecretStore,
    args: &SetGithub,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    match stored(store, args) {
        Ok(()) => {
            let _ = writeln!(
                out,
                "stored the GitHub App in the Keychain ({SERVICE}).\n\
                 Now delete the key file, the Keychain has it: rm {}",
                shell_quote(&args.key)
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(err, "{}: auth set-github: {e}", crate::PROGRAM);
            ExitCode::FAILURE
        }
    }
}

fn stored(store: &dyn SecretStore, args: &SetGithub) -> Result<(), String> {
    for (flag, value) in [
        ("--app-id", &args.app_id),
        ("--installation-id", &args.installation_id),
    ] {
        if value.is_empty() || value.len() > 20 || !value.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!(
                "{flag} must be a number (from the App's settings page)"
            ));
        }
    }
    let pem = read_key(&args.key)?;
    AppKey::from_pem(&pem).map_err(|e| format!("{}: {e}", args.key.display()))?;
    // Deleted first, so the running build owns the new items.
    for (account, value) in [
        (APP_ID, args.app_id.as_str()),
        (INSTALLATION_ID, args.installation_id.as_str()),
        (PRIVATE_KEY, pem.as_str()),
    ] {
        store.delete(account)?;
        store.set(account, value)?;
    }
    Ok(())
}

fn read_key(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut pem = String::new();
    file.take(MAX_KEY_FILE + 1)
        .read_to_string(&mut pem)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if pem.len() as u64 > MAX_KEY_FILE {
        return Err(format!("{}: too big for a private key", path.display()));
    }
    Ok(pem)
}

/// `path` for a shell command line, in single quotes when it needs them.
fn shell_quote(path: &Path) -> String {
    let s = path.display().to_string();
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '-' | '_' | '~'))
    {
        s
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

/// `auth status`'s GitHub line. Never shows the key. Stored logins (user
/// mode) win over the App.
pub fn status(store: &dyn SecretStore, out: &mut dyn Write) -> ExitCode {
    match logins::load(store) {
        Ok(l) if !l.list.is_empty() => {
            let _ = writeln!(
                out,
                "github: as user {} (a plan picks one with `as <login>` in ## Repo, else the default; each token from `gh auth token --user <login>` each run; the App is not used)",
                l.summary()
            );
            return ExitCode::SUCCESS;
        }
        Ok(_) => {}
        Err(e) => {
            let _ = writeln!(out, "github: {e}");
            return ExitCode::FAILURE;
        }
    }
    match load(store) {
        Ok(c) => {
            let _ = writeln!(
                out,
                "github: App {} (installation {}), private key stored in the Keychain ({SERVICE})",
                c.app_id, c.installation_id
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(out, "github: {e}");
            ExitCode::FAILURE
        }
    }
}
