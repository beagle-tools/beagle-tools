//! A lead's GitHub login and git author, from its repo rule file
//! (`crew/docs/design.md`, "Repo identity").
//!
//! ```text
//! rule: gh_user = X ─▶ X in `gh auth status`? no ─▶ refuse: "`X` isn't signed in to gh…"
//!                   ─▶ git config --local user.name / user.email in the lead's clone
//!                   ─▶ git config --local credential.https://github.com.helper = "", then
//!                      gh's helper with `gh auth token --user X` (git in the clone acts
//!                      as X whoever runs it, not as gh's active account)
//!                   ─▶ window: sh -c 'GH_TOKEN=$(gh auth token --user X) … exec claude …'
//!                   ─▶ audit identity.applied { login }
//! git_email unset ─▶ <id>+X@users.noreply.github.com, id from `gh api users/X`
//!                    asked once as X, then kept in <state>/gh-users.json
//! ```
//!
//! The token never passes through crew: the window's own shell asks gh for
//! it as Claude starts, so it is in no argument Rex saves, no file, prompt,
//! log or audit line.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::json;

use super::seat::Seat;
use super::Crew;
use crate::repo_rules::{noreply, Identity, Policy};

/// The cache of GitHub user ids in crew's state folder.
const IDS_FILE: &str = "gh-users.json";

/// The window's first program: gets the login's token from gh (with any
/// inherited token cleared) into `GH_TOKEN`, then becomes Claude. `$1` is
/// gh, `$2` the login, the rest Claude's command line.
const TOKEN_SCRIPT: &str = "t=$(env -u GH_TOKEN -u GITHUB_TOKEN -u GH_HOST \"$1\" auth token \
     --hostname github.com --user \"$2\") && [ -n \"$t\" ] || { echo \"beagle crew: \\`$2\\` \
     isn't signed in to gh: run \\`gh auth login\\` and pick it\" >&2; exit 1; }; \
     GH_TOKEN=$t; export GH_TOKEN; unset t GITHUB_TOKEN; shift 2; exec \"$@\"";

/// The clone's credential helper key for github.com over HTTPS.
pub const CREDENTIAL_KEY: &str = "credential.https://github.com.helper";

/// The helper crew sets in a lead's clone (and passes to its first clone)
/// for the rule's login: gh's own credential helper, given that login's
/// token by gh itself each time git asks. So git in the clone pushes and
/// fetches as `login` whoever runs it, whatever gh's active account is,
/// and the token is never in git's config or crew. Single-quoted for the
/// shell git runs it with; `login` is a checked GitHub login.
pub fn credential_helper(gh: &Path, login: &str) -> String {
    let gh = gh.display().to_string().replace('\'', "'\\''");
    format!(
        "!f() {{ GH_TOKEN=$('{gh}' auth token --hostname github.com --user '{login}') \
         && export GH_TOKEN && exec '{gh}' auth git-credential \"$@\"; }}; f"
    )
}

/// `$0` of the token script, as `ps` shows it for a moment.
pub const TOKEN_ARGV0: &str = "beagle-crew-gh";

/// The one line crew refuses a lead with when its login isn't in gh.
pub fn not_signed_in(login: &str) -> String {
    format!("`{login}` isn't signed in to gh: run `gh auth login` and pick it")
}

/// `GH_REPO` for a lead that may merge (`crew/docs/design.md`, "Repo
/// rules"): gh's "this repo" is then the matched one, never an `upstream`
/// remote or `gh repo set-default` (a fork's parent), so `gh pr merge <n>`
/// lands in the repo the rule file grants.
pub fn gh_repo_env(policy: &Policy) -> Option<(String, String)> {
    let repo = policy.repo.as_ref().filter(|_| policy.may_merge())?;
    Some(("GH_REPO".to_owned(), repo.clone()))
}

/// `argv` run under the token script for `token`'s login (with its gh),
/// or as it is without one.
pub fn with_token(argv: Vec<String>, token: Option<(String, PathBuf)>) -> Vec<String> {
    let Some((login, gh)) = token else {
        return argv;
    };
    let mut out = vec![
        "/bin/sh".to_owned(),
        "-c".to_owned(),
        TOKEN_SCRIPT.to_owned(),
        TOKEN_ARGV0.to_owned(),
        gh.display().to_string(),
        login,
    ];
    out.extend(argv);
    out
}

impl Crew<'_> {
    /// The git author for `id`: `git_name` (else the login) and
    /// `git_email` (else the login's noreply address, its id looked up
    /// once as that login and cached).
    pub(crate) fn git_author(&self, id: &Identity) -> Result<(String, String), String> {
        let name = id.name().unwrap_or_default().to_owned();
        if let Some(e) = &id.git_email {
            return Ok((name, e.clone()));
        }
        let login = id
            .gh_user
            .as_deref()
            .ok_or("git_email: no address and no gh_user to make one from")?;
        Ok((name, noreply(self.gh_user_id(login)?, login)))
    }

    /// `login`'s GitHub user id: from the cache, else asked and cached.
    fn gh_user_id(&self, login: &str) -> Result<u64, String> {
        let path = self.state.root().join(IDS_FILE);
        let key = login.to_ascii_lowercase();
        let mut ids: BTreeMap<String, u64> = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        if let Some(id) = ids.get(&key) {
            return Ok(*id);
        }
        let id = self
            .host
            .gh_user_id(login)
            .map_err(|e| format!("the noreply address of `{login}`: {e}"))?;
        ids.insert(key, id);
        let text = serde_json::to_string_pretty(&ids).map_err(|e| e.to_string())?;
        beagle_utils::fs::write_atomic_with_mode(&path, format!("{text}\n").as_bytes(), 0o600)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(id)
    }

    /// `login` is one gh holds a token for; else the one-line refusal.
    pub(crate) fn require_signed_in(&self, login: &str) -> Result<(), String> {
        let logins = self.host.gh_logins()?;
        if logins.iter().any(|l| l.eq_ignore_ascii_case(login)) {
            Ok(())
        } else {
            Err(not_signed_in(login))
        }
    }

    /// Applies `policy`'s identity to a lead (`seat`) in `dir` before its
    /// window opens: takes back the keys an earlier rule had crew set
    /// (`identity_marks.rs`), refuses a login gh doesn't hold, sets the
    /// clone's repo-local `user.name`/`user.email`, audits `identity.applied`.
    /// The login and gh's path, for [`with_token`]; `None` when the rule
    /// names no login.
    pub(super) fn apply_identity(
        &self,
        seat: Seat<'_>,
        session: &str,
        policy: &Policy,
        dir: &Path,
    ) -> Result<Option<(String, PathBuf)>, String> {
        let Seat::Lead(project) = seat else {
            return Ok(None);
        };
        self.mark_identity(project, session, policy, dir);
        let Some(id) = policy.identity() else {
            return Ok(None);
        };
        let login = id.gh_user.clone();
        let gh = match &login {
            Some(l) => {
                self.require_signed_in(l)?;
                Some(
                    self.host
                        .gh_path()
                        .ok_or("can't find `gh`: is the GitHub CLI installed? (brew install gh)")?,
                )
            }
            None => None,
        };
        let (name, email) = self.git_author(id)?;
        for (key, value) in [("user.name", &name), ("user.email", &email)] {
            crate::brain::git::git(dir, &["config", "--local", key, value])
                .map_err(|e| format!("git config {key} in {}: {e}", dir.display()))?;
        }
        if let (Some(gh), Some(login)) = (&gh, &login) {
            // Repo-local config is read last: an empty value drops every
            // helper the user's global or included config set for
            // github.com, so git's HTTPS pushes ask gh, which uses GH_TOKEN.
            let _ =
                crate::brain::git::git(dir, &["config", "--local", "--unset-all", CREDENTIAL_KEY]);
            for value in [String::new(), credential_helper(gh, login)] {
                crate::brain::git::git(
                    dir,
                    &["config", "--local", "--add", CREDENTIAL_KEY, &value],
                )
                .map_err(|e| format!("git config {CREDENTIAL_KEY} in {}: {e}", dir.display()))?;
            }
        }
        self.audit(
            "identity.applied",
            project,
            Some(session),
            "ok",
            json!({ "login": login, "repo": policy.repo }),
        );
        Ok(login.zip(gh))
    }
}
