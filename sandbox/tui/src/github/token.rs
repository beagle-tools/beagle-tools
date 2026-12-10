//! Installation tokens: the App's JWT exchanged for a 1-hour token that
//! works on the plan's one repo, with contents and pull-requests write,
//! and nothing else.
//!
//! ```text
//! AppKey.jwt(app id) ──▶ POST /app/installations/<id>/access_tokens
//!                          { repositories: [name], permissions: {contents: write,
//!                            pull_requests: write, metadata: read} }
//!                     ◀── { token, expires_at, permissions, repositories }
//!   checked: exactly that one repo, no permission beyond the three;
//!   anything else is revoked (DELETE /installation/token) and refused.
//! ```
//!
//! [`Minter`] keeps the current token and mints a new one when less than
//! [`REFRESH_BEFORE`] is left, which the runner (task 13) asks before every
//! iteration. The HTTP calls sit behind [`Http`] so tests use a fake.

use serde_json::{json, Value};
use time::OffsetDateTime;

use super::{Credentials, Identity, Repo, Secret};

/// GitHub's REST API.
pub const API: &str = "https://api.github.com";

/// The permissions every token asks for, and the most a token may carry.
pub const PERMISSIONS: [(&str, &str); 3] = [
    ("contents", "write"),
    ("pull_requests", "write"),
    ("metadata", "read"),
];

/// Mint a new token when the current one has less than this left. An
/// iteration may run up to its time limit, so this is generous.
pub const REFRESH_BEFORE: time::Duration = time::Duration::minutes(15);

/// One GitHub REST call. The real one is [`Reqwest`]; tests use a fake.
pub trait Http {
    /// Sends `method path` (path after [`API`], e.g. `/app`) with
    /// `Authorization: Bearer <bearer>` and an optional JSON body. Returns
    /// the status and the JSON body (`Null` when empty).
    ///
    /// # Errors
    /// Transport failures only; HTTP errors come back as a status.
    fn send(
        &self,
        method: &str,
        path: &str,
        bearer: &Secret,
        body: Option<&Value>,
    ) -> Result<(u16, Value), String>;
}

/// The real [`Http`]: blocking reqwest with rustls (already in the
/// workspace).
#[derive(Debug)]
pub struct Reqwest {
    client: reqwest::blocking::Client,
}

impl Reqwest {
    /// A client with a 30-second timeout.
    ///
    /// # Errors
    /// When the TLS stack can't start.
    pub fn new() -> Result<Self, String> {
        reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .user_agent(concat!("beagle-sandbox/", env!("CARGO_PKG_VERSION")))
            .build()
            .map(|client| Self { client })
            .map_err(|e| format!("HTTP client: {e}"))
    }
}

impl Http for Reqwest {
    fn send(
        &self,
        method: &str,
        path: &str,
        bearer: &Secret,
        body: Option<&Value>,
    ) -> Result<(u16, Value), String> {
        let method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|e| e.to_string())?;
        let mut auth = reqwest::header::HeaderValue::from_str(&format!("Bearer {}", bearer.0))
            .map_err(|_| "the credential has characters a header can't carry".to_owned())?;
        auth.set_sensitive(true);
        let mut request = self
            .client
            .request(method, format!("{API}{path}"))
            .header(reqwest::header::AUTHORIZATION, auth)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request
            .send()
            .map_err(|e| format!("{API}{path}: {}", e.without_url()))?;
        let status = response.status().as_u16();
        let text = response.text().map_err(|e| e.to_string())?;
        let json = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        Ok((status, json))
    }
}

/// A minted installation token and when it stops working.
#[derive(Debug, Clone)]
pub struct InstallationToken {
    /// The token (`ghs_…`); `Debug` hides it.
    pub secret: Secret,
    /// When GitHub stops accepting it (an hour after minting).
    pub expires_at: OffsetDateTime,
}

/// GitHub's error text for a failed call, for a person.
fn failure(what: &str, status: u16, body: &Value) -> String {
    let message = body
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("no message");
    let hint = match status {
        401 => " (check the App ID and private key: `beagle sandbox auth set-github`)",
        404 => " (check the installation ID, and that the App is installed)",
        422 => " (is the App installed on this repo? Add it under the installation's repository access)",
        _ => "",
    };
    format!("{what}: GitHub said {status} {message}{hint}")
}

/// Mints a token for `repo` only, with [`PERMISSIONS`] only.
///
/// # Errors
/// GitHub's refusal, or a token that came back wider than asked (which is
/// revoked first).
pub fn mint(
    http: &dyn Http,
    creds: &Credentials,
    repo: &Repo,
    now: OffsetDateTime,
) -> Result<InstallationToken, String> {
    let jwt = Secret(creds.key.jwt(creds.app_id, now.unix_timestamp())?);
    let permissions: serde_json::Map<String, Value> = PERMISSIONS
        .iter()
        .map(|(k, v)| ((*k).to_owned(), json!(v)))
        .collect();
    let body = json!({ "repositories": [repo.name], "permissions": permissions });
    let path = format!("/app/installations/{}/access_tokens", creds.installation_id);
    let (status, reply) = http.send("POST", &path, &jwt, Some(&body))?;
    if status != 201 {
        return Err(failure("mint an installation token", status, &reply));
    }
    let token = reply
        .get("token")
        .and_then(Value::as_str)
        .ok_or("GitHub's reply has no token")?;
    let token = Secret(token.to_owned());
    if let Err(e) = check_scope(&reply, repo) {
        let _ = http.send("DELETE", "/installation/token", &token, None);
        return Err(format!(
            "GitHub gave a wider token than asked; revoked it: {e}"
        ));
    }
    let expires_at = reply
        .get("expires_at")
        .and_then(Value::as_str)
        .and_then(|s| OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).ok())
        .ok_or("GitHub's reply has no valid expires_at")?;
    Ok(InstallationToken {
        secret: token,
        expires_at,
    })
}

/// The token must cover exactly `repo` and at most [`PERMISSIONS`].
fn check_scope(reply: &Value, repo: &Repo) -> Result<(), String> {
    let repos: Vec<&str> = reply
        .get("repositories")
        .and_then(Value::as_array)
        .map(|r| {
            r.iter()
                .filter_map(|r| r.get("full_name").and_then(Value::as_str))
                .collect()
        })
        .unwrap_or_default();
    let want = repo.to_string();
    if !matches!(repos.as_slice(), [only] if only.eq_ignore_ascii_case(&want)) {
        return Err(format!("repositories {repos:?}, not just {want}"));
    }
    let granted = reply
        .get("permissions")
        .and_then(Value::as_object)
        .ok_or("no permissions in the reply")?;
    for (name, level) in granted {
        let level = level.as_str().unwrap_or("?");
        let allowed = PERMISSIONS
            .iter()
            .any(|(n, l)| n == name && (level == *l || (level == "read" && *l == "write")));
        if !allowed {
            return Err(format!("permission {name}: {level}"));
        }
    }
    Ok(())
}

/// The App's bot identity, for commit authorship: `GET /app` (JWT) for the
/// slug, then the bot user's id for its noreply address.
///
/// # Errors
/// GitHub's refusal.
pub fn identity(
    http: &dyn Http,
    creds: &Credentials,
    token: &InstallationToken,
    now: OffsetDateTime,
) -> Result<Identity, String> {
    let jwt = Secret(creds.key.jwt(creds.app_id, now.unix_timestamp())?);
    let (status, app) = http.send("GET", "/app", &jwt, None)?;
    if status != 200 {
        return Err(failure("read the App", status, &app));
    }
    let slug = app
        .get("slug")
        .and_then(Value::as_str)
        .filter(|s| super::valid_slug(s))
        .ok_or("GitHub's App has no usable slug")?
        .to_owned();
    let path = format!("/users/{slug}%5Bbot%5D");
    let (status, user) = http.send("GET", &path, &token.secret, None)?;
    if status != 200 {
        return Err(failure("read the App's bot user", status, &user));
    }
    let id = user
        .get("id")
        .and_then(Value::as_u64)
        .ok_or("the bot user has no id")?;
    Ok(Identity { slug, user_id: id })
}

/// The token and identity of one run, refreshed as they age.
#[derive(Debug)]
pub struct Grant {
    /// The current token.
    pub token: InstallationToken,
    /// Who sandbox commits are by.
    pub identity: Identity,
}

/// Keeps one repo's token fresh across a run (task 13 calls
/// [`Minter::current`] before every iteration).
pub struct Minter<'a> {
    http: &'a dyn Http,
    creds: Credentials,
    repo: Repo,
    grant: Option<Grant>,
}

impl std::fmt::Debug for Minter<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Minter")
            .field("repo", &self.repo)
            .field("grant", &self.grant)
            .finish_non_exhaustive()
    }
}

impl<'a> Minter<'a> {
    /// Nothing minted yet.
    #[must_use]
    pub fn new(http: &'a dyn Http, creds: Credentials, repo: Repo) -> Self {
        Self {
            http,
            creds,
            repo,
            grant: None,
        }
    }

    /// The token, minting one when there is none or it has less than
    /// [`REFRESH_BEFORE`] left. The identity is read once.
    ///
    /// # Errors
    /// GitHub's refusal (the run stops with `blocked_auth`).
    pub fn current(&mut self, now: OffsetDateTime) -> Result<&Grant, String> {
        let fresh = self
            .grant
            .as_ref()
            .is_some_and(|g| g.token.expires_at - now > REFRESH_BEFORE);
        if !fresh {
            let token = mint(self.http, &self.creds, &self.repo, now)?;
            let identity = match self.grant.take() {
                Some(old) => old.identity,
                None => identity(self.http, &self.creds, &token, now)?,
            };
            self.grant = Some(Grant { token, identity });
        }
        self.grant.as_ref().ok_or_else(|| "no token".to_owned())
    }
}
