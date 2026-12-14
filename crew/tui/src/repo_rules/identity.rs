//! A rule file's identity (`crew/docs/design.md`, "Repo identity"): the
//! GitHub login a lead's `gh` and `git` run as in that repo (`gh_user`),
//! and the git author its commits carry (`git_name`, `git_email`).
//!
//! ```text
//! gh_user = "your-login"      ─▶ GH_TOKEN from `gh auth token --user your-login`
//! git_name  (default: login)  ─▶ repo-local user.name
//! git_email (default: <id>+<login>@users.noreply.github.com) ─▶ user.email
//! ```

/// The identity fields of one rule file, validated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    /// `gh_user`: the GitHub login.
    pub gh_user: Option<String>,
    /// `git_name`.
    pub git_name: Option<String>,
    /// `git_email`.
    pub git_email: Option<String>,
}

impl Identity {
    /// The fields from a header; `None` when it sets none of them. `Err`
    /// says what is wrong.
    pub fn new(
        gh_user: Option<String>,
        git_name: Option<String>,
        git_email: Option<String>,
    ) -> Result<Option<Self>, String> {
        let gh_user = gh_user.map(|s| s.trim().to_owned());
        let git_name = git_name.map(|s| s.trim().to_owned());
        let git_email = git_email.map(|s| s.trim().to_owned());
        if let Some(l) = &gh_user {
            if !valid_login(l) {
                return Err(format!(
                    "gh_user: `{l}` is not a GitHub login (letters, digits and single `-`, \
                     at most 39)"
                ));
            }
        }
        if let Some(n) = &git_name {
            if !valid_name(n) {
                return Err(format!(
                    "git_name: `{n}` must be 1-100 characters with no `<`, `>` or control \
                     characters"
                ));
            }
        }
        if let Some(e) = &git_email {
            if !valid_email(e) {
                return Err(format!("git_email: `{e}` is not an email address"));
            }
        }
        if gh_user.is_none() && (git_name.is_some() != git_email.is_some()) {
            return Err(
                "git_name and git_email go together when there is no gh_user (its login and \
                 noreply address are the defaults)"
                    .to_owned(),
            );
        }
        if gh_user.is_none() && git_name.is_none() {
            return Ok(None);
        }
        Ok(Some(Self {
            gh_user,
            git_name,
            git_email,
        }))
    }

    /// The git author's name: `git_name`, else the login.
    pub fn name(&self) -> Option<&str> {
        self.git_name.as_deref().or(self.gh_user.as_deref())
    }

    /// The identity in one line for reports, e.g. `as your-login, git
    /// author your-login <noreply address of your-login>`.
    pub fn describe(&self) -> String {
        let email = match (&self.git_email, &self.gh_user) {
            (Some(e), _) => e.clone(),
            (None, Some(l)) => format!("the noreply address of {l}"),
            (None, None) => String::new(),
        };
        let author = format!("git author {} <{email}>", self.name().unwrap_or_default());
        match &self.gh_user {
            Some(l) => format!("as {l}, {author}"),
            None => author,
        }
    }
}

/// A GitHub login: letters, digits and single `-`, not at either end, at
/// most 39.
pub fn valid_login(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 39
        && !s.starts_with('-')
        && !s.ends_with('-')
        && !s.contains("--")
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// A git author name: 1-100 characters, no `<`, `>` or control characters.
pub fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.chars().count() <= 100
        && !s.chars().any(|c| c.is_control() || matches!(c, '<' | '>'))
}

/// A plain email address: `user@host.tld`, no whitespace, control
/// characters or `<>`, at most 254 bytes.
pub fn valid_email(s: &str) -> bool {
    s.len() <= 254
        && !s
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>'))
        && s.split_once('@').is_some_and(|(user, host)| {
            !user.is_empty()
                && host.contains('.')
                && !host.contains('@')
                && !host.starts_with('.')
                && !host.ends_with('.')
        })
}

/// GitHub's noreply address for `login` with user id `id`.
pub fn noreply(id: u64, login: &str) -> String {
    format!("{id}+{login}@users.noreply.github.com")
}
