//! The plan file: the one input a sandbox run takes (`sandbox/docs/design.md`,
//! "Plan file").
//!
//! A plan is Markdown with TOML frontmatter between `+++` fences and a fixed
//! set of `##` sections. [`template`] writes one with a one-line example in
//! every section, each wrapped in `<…>` so [`check`] refuses it until the
//! user replaces it.

use std::fmt::Write as _;

pub mod account;
mod check;
mod decisions;
mod frontmatter;
mod parse;
mod repo_login;

pub use check::{check, Problem};
pub use frontmatter::{Author, EFFORTS, TOOLCHAINS};
pub use repo_login::{mapped_in, mapped_login, repo_login};

/// One fixed `##` section: its heading and the example line the template
/// puts under it.
#[derive(Debug, Clone, Copy)]
pub struct Section {
    /// The heading text, without `## `.
    pub heading: &'static str,
    /// The template's one-line example, a `<placeholder>` until filled in.
    pub example: &'static str,
}

/// Every section a plan must have, in the order the template writes them.
pub const SECTIONS: &[Section] = &[
    Section {
        heading: "Goal",
        example: "<One paragraph: what should exist when this is done. Example: the HTTP client retries 5xx responses with exponential backoff.>",
    },
    Section {
        heading: "Repo",
        example: "<owner/name and base branch, a repo the sandbox GitHub App is installed on. Example: your-user/your-repo, base main, optionally then: as your-login (a stored GitHub login other than the default)>",
    },
    Section {
        heading: "Context",
        example: "<What the agent needs to know first: files, docs, prior PRs. Example: src/client.rs holds the client; PR #42 tried a fixed delay and was closed.>",
    },
    Section {
        heading: "Done when",
        example: "- [ ] <A command whose exit code the runner checks, or a statement the agent verifies and cites. Example: cargo test -p client>",
    },
    Section {
        heading: "May",
        example: "<Extra allowed actions within the categories, or \"nothing extra\". Example: read the S3 buckets in the dev account.>",
    },
    Section {
        heading: "May not",
        example: "<Extra limits on top of the forbidden list, or \"nothing extra\". Example: add no new dependencies.>",
    },
    Section {
        heading: "Stop when",
        example: "<Plan-specific stop conditions, each ending the run as agent_blocked. Example: the fix needs a change to the public API.>",
    },
    Section {
        heading: "PRs",
        example: "- <NN-slug: what it holds, one line per PR in stack order (optionally then: -> branch your/branch-name; the default is sandbox/ID/NN-slug). Example: 01-extract-client: move the client into its own module>",
    },
    Section {
        heading: "Network",
        example: "<Extra hosts to allow beyond the defaults, or \"defaults only\". Example: crates.io, static.crates.io>",
    },
    Section {
        heading: "Budget",
        example: "<Wall clock, iterations, spend in USD, memory, CPUs. Example: 4h, 30 iterations, $20, 4g memory, 4 CPUs (the defaults)>",
    },
];

/// Sections a plan may have but need not. `## Decisions` holds answers
/// given between attempts (a lead's, or the user's), one dated line each:
/// `- 2026-12-11 (lead) Q: retry on 429 too? A: yes, same backoff.`
pub const OPTIONAL_SECTIONS: &[&str] = &["Decisions"];

/// A new plan titled `title`, created at `created` (RFC 3339): frontmatter,
/// then every section with its example.
#[must_use]
pub fn template(title: &str, created: &str) -> String {
    let mut out = format!(
        "+++\ntitle = {}\ncreated = {}\n+++\n",
        toml_string(title),
        toml_string(created)
    );
    for s in SECTIONS {
        let _ = write!(out, "\n## {}\n\n{}\n", s.heading, s.example);
    }
    out
}

/// Whether the plan asks for the browser image: `browser = true` in its
/// frontmatter. Anything else (absent, `false`, not a boolean, no
/// frontmatter) is `false`; [`check`] reports the malformed cases.
#[must_use]
pub fn browser(text: &str) -> bool {
    parse::parse(text)
        .frontmatter
        .and_then(|f| f.parse::<toml::Table>().ok())
        .and_then(|t| t.get("browser").and_then(toml::Value::as_bool))
        .unwrap_or(false)
}

/// The toolchains the plan asks for with `toolchains = ["go", "rust"]`
/// in its frontmatter; empty when absent or malformed ([`check`] reports
/// the malformed cases).
#[must_use]
pub fn toolchains(text: &str) -> Vec<String> {
    parse::parse(text)
        .frontmatter
        .and_then(|f| f.parse::<toml::Table>().ok())
        .and_then(|t| frontmatter::toolchains_of(&t).ok())
        .unwrap_or_default()
}

/// Claude Code's model and effort for every `claude -p` of a run: the
/// frontmatter's `model` and `effort`. `None` leaves Claude Code's default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Claude {
    /// `--model`: a model id or alias.
    pub model: Option<String>,
    /// `--effort`: one of [`EFFORTS`].
    pub effort: Option<String>,
}

impl Claude {
    /// The flags they add to `claude -p`: `--model M`, `--effort E`, each
    /// only when set.
    #[must_use]
    pub fn args(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(m) = &self.model {
            out.extend(["--model".to_owned(), m.clone()]);
        }
        if let Some(e) = &self.effort {
            out.extend(["--effort".to_owned(), e.clone()]);
        }
        out
    }

    /// For the log: `model opus, effort high`, or `Claude Code's defaults`.
    #[must_use]
    pub fn describe(&self) -> String {
        let model = self.model.as_deref().map(|m| format!("model {m}"));
        let effort = self.effort.as_deref().map(|e| format!("effort {e}"));
        let parts: Vec<String> = model.into_iter().chain(effort).collect();
        if parts.is_empty() {
            "Claude Code's defaults".to_owned()
        } else {
            parts.join(", ")
        }
    }
}

/// The plan's [`Claude`] choices; unset when absent or malformed
/// ([`check`] reports the malformed cases).
#[must_use]
pub fn claude(text: &str) -> Claude {
    let table = parse::parse(text)
        .frontmatter
        .and_then(|f| f.parse::<toml::Table>().ok())
        .unwrap_or_default();
    Claude {
        model: frontmatter::model_of(&table).ok().flatten(),
        effort: frontmatter::effort_of(&table).ok().flatten(),
    }
}

/// The commit author the plan sets with `author = "Name <email>"`;
/// `None` when absent or malformed ([`check`] reports the malformed case).
#[must_use]
pub fn author(text: &str) -> Option<Author> {
    parse::parse(text)
        .frontmatter
        .and_then(|f| f.parse::<toml::Table>().ok())
        .and_then(|t| frontmatter::author_of(&t).ok().flatten())
}

/// The frontmatter's `title`, when there is one.
#[must_use]
pub fn title(text: &str) -> Option<String> {
    parse::parse(text)
        .frontmatter
        .and_then(|f| f.parse::<toml::Table>().ok())
        .and_then(|t| {
            t.get("title")
                .and_then(toml::Value::as_str)
                .map(str::to_owned)
        })
}

/// `s` as a TOML basic string.
fn toml_string(s: &str) -> String {
    toml::Value::String(s.to_owned()).to_string()
}

/// The body lines of the plan's first `## <heading>` section, `None` when
/// it has none. Headings inside fenced code blocks don't count.
#[must_use]
pub fn section<'a>(text: &'a str, heading: &str) -> Option<Vec<&'a str>> {
    parse::parse(text)
        .sections
        .into_iter()
        .find(|s| s.heading == heading)
        .map(|s| s.body)
}

/// Whether `name` is a plan name: lowercase letters, digits and `-`,
/// starting with a letter or digit. It becomes part of the sandbox id and
/// its branch names, so it stays short and plain.
#[must_use]
pub fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && name.len() <= 40
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_branches;
#[cfg(test)]
mod tests_claude;
#[cfg(test)]
mod tests_decisions;
#[cfg(test)]
mod tests_frontmatter_keys;
