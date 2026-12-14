//! What the runner reads from a plan that passed `plan check`: its slug,
//! the repo to clone, and the Done-when items it can run itself.

use std::path::Path;

use beagle_utils::text::slugify;

use crate::plan;

/// The plan's `## Repo`: `owner/name, base <branch>[, as <login>]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Repo {
    pub owner: String,
    pub name: String,
    pub base: String,
    /// The stored GitHub login to run as (`as <login>`); `None` is the
    /// default login.
    pub login: Option<String>,
}

impl Repo {
    /// Reads `## Repo` (`plan check` has already insisted on both parts).
    pub(crate) fn from_plan(text: &str) -> Result<Self, String> {
        let body = plan::section(text, "Repo").ok_or("the plan has no ## Repo")?;
        let joined = body.join(" ");
        let words: Vec<&str> = joined
            .split_whitespace()
            .map(|w| w.trim_matches(|c: char| matches!(c, ',' | '`' | '.' | ';' | '(' | ')')))
            .filter(|w| !w.is_empty())
            .collect();
        let (owner, name) = words
            .iter()
            .find_map(|w| {
                let (o, n) = w.split_once('/')?;
                (is_part(o) && is_part(n)).then(|| (o.to_owned(), n.to_owned()))
            })
            .ok_or("## Repo has no `owner/name`")?;
        let base = words
            .windows(2)
            .find(|w| w[0].trim_end_matches(':').eq_ignore_ascii_case("base"))
            .map(|w| w[1].to_owned())
            .filter(|b| is_branch(b))
            .ok_or("## Repo has no `base <branch>`")?;
        let login = plan::repo_login(&joined).map_err(|e| format!("## Repo: {e}"))?;
        Ok(Self {
            owner,
            name,
            base,
            login,
        })
    }

    /// `owner/name`.
    pub(crate) fn full(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }

    /// The HTTPS clone URL (the proxy allows only HTTPS to github.com).
    pub(crate) fn clone_url(&self) -> String {
        format!("https://github.com/{}/{}.git", self.owner, self.name)
    }
}

/// A GitHub owner or repo name.
fn is_part(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(['.', '-'])
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// A branch name git and a shell both take as one plain word.
fn is_branch(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && !s.contains("..")
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
}

/// One `## Done when` checklist item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DoneItem {
    /// An item that is one code span, `` `cargo test -p foo` ``: the runner
    /// runs it in `/work` and needs exit 0.
    Command(String),
    /// Anything else: the agent verifies it and cites the evidence.
    Statement(String),
}

/// The `## Done when` items, in order.
pub(crate) fn done_items(text: &str) -> Vec<DoneItem> {
    let Some(body) = plan::section(text, "Done when") else {
        return Vec::new();
    };
    body.iter()
        .filter_map(|line| {
            let rest = line.trim_start().strip_prefix(['-', '*'])?.trim_start();
            let rest = rest
                .strip_prefix("[ ]")
                .or_else(|| rest.strip_prefix("[x]"))
                .or_else(|| rest.strip_prefix("[X]"))?
                .trim();
            Some(rest)
        })
        .filter(|item| !item.is_empty())
        .map(|item| {
            let bare = item.trim_end_matches('.');
            match bare
                .strip_prefix('`')
                .and_then(|s| s.strip_suffix('`'))
                .filter(|cmd| !cmd.contains('`') && !cmd.trim().is_empty())
            {
                Some(cmd) => DoneItem::Command(cmd.trim().to_owned()),
                None => DoneItem::Statement(item.to_owned()),
            }
        })
        .collect()
}

/// The plan's slug for the sandbox id: its `title` when that is a plan
/// name (as `plan new` writes it), else the title made into one (cut to
/// 40 characters), else the file's stem made into one.
pub(crate) fn slug(text: &str, file: &Path) -> String {
    let title = plan::title(text).unwrap_or_default();
    if plan::valid_name(&title) {
        return title;
    }
    let from_title = slugify(&title, 40);
    if !from_title.is_empty() {
        return from_title;
    }
    let stem = file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    match slugify(stem, 40) {
        s if s.is_empty() => "plan".to_owned(),
        s => s,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_title_that_is_not_a_plan_name_is_made_into_one() {
        // Too long: cut on a dash, so the id reads like the title instead
        // of the file's stem (`plan` for a plan agentd wrote).
        let long = "+++\ntitle = \"sandbox-pilot-sandbox-pilot-20261214192117-f606e32a\"\n+++\n";
        assert_eq!(
            slug(long, Path::new("/d/plan.md")),
            "sandbox-pilot-sandbox-pilot"
        );
        let prose = "+++\ntitle = \"Retry the uploader\"\n+++\n";
        assert_eq!(slug(prose, Path::new("plan.md")), "retry-the-uploader");
        // Nothing usable in the title or the stem.
        assert_eq!(
            slug("+++\ntitle = \"!!\"\n+++\n", Path::new("x/!.md")),
            "plan"
        );
    }
}
