//! The stack of draft PRs `sbx-pr` keeps (`sandbox/docs/design.md`,
//! "Stacked draft PRs"): the plan's `## PRs` lines, one branch
//! `sandbox/<id>/NN-slug` each (or the plan's own names,
//! [`crate::branches`]), every one based on the one before, and the
//! record of what has been opened in `out/stack.json`.
//!
//! ```text
//! <base> ◄─ sandbox/<id>/01-a (draft, base <base>) ◄─ sandbox/<id>/02-b (draft, base 01-a) ◄─ …
//! ```
//!
//! Everything here is pure: the `sbx-pr` binary runs git and gh.

use std::fmt::Write as _;

use crate::json::{self, quote, Value};

/// One `## PRs` line: `NN-slug: what it holds`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// `NN-slug`, the branch's last part.
    pub name: String,
    /// What the PR holds.
    pub scope: String,
    /// Its own branch (`… -> branch <name>`), when the line names one.
    pub branch: Option<String>,
}

/// What `sbx-pr` reads from the plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The frontmatter's `title`.
    pub title: String,
    /// `owner/name` from `## Repo`, when it has one.
    pub repo: Option<String>,
    /// The base branch from `## Repo` (`base <branch>`).
    pub base: String,
    /// The frontmatter's `branch_prefix`: stack branches are
    /// `<prefix>/NN-slug` instead of `sandbox/<id>/NN-slug`.
    pub prefix: Option<String>,
    /// The `## PRs` lines, in stack order.
    pub entries: Vec<Entry>,
}

/// `## Repo`'s words, without the punctuation around them.
fn repo_words(text: &str) -> Vec<&str> {
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| matches!(c, ',' | '`' | '.' | ';' | '(' | ')')))
        .filter(|w| !w.is_empty())
        .collect()
}

/// The first `owner/name` word.
fn repo_of(words: &[&str]) -> Option<String> {
    words
        .iter()
        .find(|w| {
            w.split_once('/').is_some_and(|(o, n)| {
                !o.is_empty() && !n.is_empty() && !n.contains('/') && valid_branch(w)
            })
        })
        .map(|w| (*w).to_owned())
}

/// The plan's `owner/name` from `## Repo`, when it has one; the policy
/// hook keeps `gh` writes on it.
#[must_use]
pub fn plan_repo(text: &str) -> Option<String> {
    repo_of(&repo_words(&section(text, "Repo").join(" ")))
}

/// The lines of `## <name>`, up to the next `## ` heading.
fn section<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if let Some(h) = line.strip_prefix("## ") {
            inside = h.trim() == name;
            continue;
        }
        if inside {
            out.push(line);
        }
    }
    out
}

/// `NN-slug`: two digits, a hyphen, lowercase letters, digits and hyphens.
pub fn valid_name(name: &str) -> bool {
    let Some((nn, slug)) = name.split_once('-') else {
        return false;
    };
    nn.len() == 2
        && nn.chars().all(|c| c.is_ascii_digit())
        && !slug.is_empty()
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// A branch name git and a shell both take as one plain word.
pub fn valid_branch(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(['-', '/'])
        && !s.ends_with(['/', '.'])
        && !s.contains("..")
        && !s.contains("//")
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
}

/// A sandbox id: letters, digits, `-`, `_`, `.`; no slashes.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && !id.contains('/') && valid_branch(id)
}

/// `BEAGLE_SANDBOX_ID` from a NUL-separated environment block (PID 1's).
pub fn id_in_environ(raw: &[u8]) -> Option<String> {
    raw.split(|b| *b == 0)
        .filter_map(|kv| std::str::from_utf8(kv).ok())
        .find_map(|kv| kv.strip_prefix("BEAGLE_SANDBOX_ID="))
        .map(str::to_owned)
}

/// # Errors
///
/// When PID 1 was started with another id than `id` (`None`: unknown).
pub fn check_pid1(id: &str, pid1: Option<String>) -> Result<(), String> {
    match pid1 {
        Some(real) if real != id => Err(format!(
            "BEAGLE_SANDBOX_ID is {id}, but this sandbox is {real}"
        )),
        _ => Ok(()),
    }
}

/// `sandbox/<id>/<name>`.
pub fn branch(id: &str, name: &str) -> String {
    format!("sandbox/{id}/{name}")
}

impl Plan {
    /// Reads the title, `## Repo` and `## PRs` (`plan check` has already
    /// checked their shapes; this checks again what it relies on).
    pub fn parse(text: &str) -> Result<Plan, String> {
        let title = crate::branches::front_value(text, "title").unwrap_or_default();
        let prefix = crate::branches::front_value(text, "branch_prefix");
        let repo_text = section(text, "Repo").join(" ");
        let words = repo_words(&repo_text);
        let repo = repo_of(&words);
        let base = words
            .windows(2)
            .find(|w| w[0].trim_end_matches(':').eq_ignore_ascii_case("base"))
            .map(|w| w[1].to_owned())
            .filter(|b| valid_branch(b))
            .ok_or("the plan's ## Repo has no `base <branch>`")?;
        let mut entries = Vec::new();
        for line in section(text, "PRs") {
            let item = line.trim().trim_start_matches(['-', '*']).trim_start();
            if item.is_empty() {
                continue;
            }
            let (name, scope) = item
                .split_once(':')
                .filter(|(n, s)| valid_name(n.trim()) && !s.trim().is_empty())
                .ok_or_else(|| format!("## PRs: `{item}` is not `NN-slug: what it holds`"))?;
            let name = name.trim().to_owned();
            let expected = format!("{:02}", entries.len() + 1);
            if !name.starts_with(&expected) {
                return Err(format!(
                    "## PRs: expected PR {expected} here, found `{name}`"
                ));
            }
            let (scope, branch) = crate::branches::split_branch(scope);
            if scope.is_empty() {
                return Err(format!("## PRs: `{item}` says nothing about what it holds"));
            }
            entries.push(Entry {
                name,
                scope,
                branch,
            });
        }
        if entries.is_empty() {
            return Err("the plan has no ## PRs lines".to_owned());
        }
        let plan = Plan {
            title,
            repo,
            base,
            prefix,
            entries,
        };
        plan.check_branches()?;
        Ok(plan)
    }

    /// Where `name` is in the stack.
    pub fn index(&self, name: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.name == name)
    }

    /// The names, for error messages.
    pub fn names(&self) -> String {
        self.entries
            .iter()
            .map(|e| e.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The draft PR's title: `[NN/total] scope`, at most 120 characters.
    pub fn pr_title(&self, i: usize) -> String {
        let e = &self.entries[i];
        let mut t = format!("[{:02}/{:02}] {}", i + 1, self.entries.len(), e.scope);
        if t.chars().count() > 120 {
            t = t.chars().take(119).collect::<String>() + "…";
        }
        t
    }
}

/// One stack branch as `sbx-pr` last left it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pr {
    /// `NN-slug`.
    pub name: String,
    /// Its branch: `sandbox/<id>/NN-slug`, or the one the plan names.
    pub branch: String,
    /// The branch it is based on: the previous one, or the plan's base.
    pub base: String,
    /// The base's commit the branch was last built on (for `restack`).
    pub base_sha: Option<String>,
    /// The draft PR, once opened.
    pub number: Option<u64>,
    /// Its URL, once opened.
    pub url: Option<String>,
}

/// `out/stack.json`: what the runner reads at a stop.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Record {
    /// The sandbox id it belongs to.
    pub sandbox: String,
    /// The plan's base branch.
    pub base: String,
    /// In stack order.
    pub prs: Vec<Pr>,
}

fn string(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

impl Record {
    /// Parses `stack.json`.
    pub fn parse(text: &str) -> Result<Record, String> {
        let v = json::parse(text)?;
        let prs = match v.get("prs") {
            Some(Value::Array(items)) => items
                .iter()
                .map(|p| Pr {
                    name: string(p, "name").unwrap_or_default(),
                    branch: string(p, "branch").unwrap_or_default(),
                    base: string(p, "base").unwrap_or_default(),
                    base_sha: string(p, "base_sha"),
                    number: match p.get("number") {
                        Some(Value::Number(n)) => n.parse().ok(),
                        _ => None,
                    },
                    url: string(p, "url"),
                })
                .collect(),
            _ => Vec::new(),
        };
        Ok(Record {
            sandbox: string(&v, "sandbox").unwrap_or_default(),
            base: string(&v, "base").unwrap_or_default(),
            prs,
        })
    }

    /// The JSON text, one PR per line.
    pub fn to_json(&self) -> String {
        let opt = |s: &Option<String>| s.as_deref().map_or("null".to_owned(), quote);
        let prs: Vec<String> = self
            .prs
            .iter()
            .map(|p| {
                format!(
                    "    {{\"name\": {}, \"branch\": {}, \"base\": {}, \"base_sha\": {}, \"number\": {}, \"url\": {}}}",
                    quote(&p.name),
                    quote(&p.branch),
                    quote(&p.base),
                    opt(&p.base_sha),
                    p.number.map_or("null".to_owned(), |n| n.to_string()),
                    opt(&p.url),
                )
            })
            .collect();
        format!(
            "{{\n  \"sandbox\": {},\n  \"base\": {},\n  \"prs\": [\n{}\n  ]\n}}\n",
            quote(&self.sandbox),
            quote(&self.base),
            prs.join(",\n")
        )
    }

    /// The entry for `name`.
    pub fn get(&self, name: &str) -> Option<&Pr> {
        self.prs.iter().find(|p| p.name == name)
    }

    /// The entry for `name`, added (kept in plan order) when missing.
    pub fn entry(&mut self, plan: &Plan, id: &str, name: &str) -> &mut Pr {
        if let Some(at) = self.prs.iter().position(|p| p.name == name) {
            return &mut self.prs[at];
        }
        let i = plan.index(name).unwrap_or(usize::MAX);
        let base = match i.checked_sub(1) {
            Some(p) if p < plan.entries.len() => plan.branch(id, p),
            _ => plan.base.clone(),
        };
        let at = self
            .prs
            .iter()
            .position(|p| plan.index(&p.name).unwrap_or(usize::MAX) > i)
            .unwrap_or(self.prs.len());
        self.prs.insert(
            at,
            Pr {
                name: name.to_owned(),
                branch: plan.branch_of(id, name).unwrap_or_else(|| branch(id, name)),
                base,
                ..Pr::default()
            },
        );
        &mut self.prs[at]
    }
}

/// The PR number at the end of a `…/pull/<n>` URL.
pub fn pr_number(url: &str) -> Option<u64> {
    url.trim()
        .trim_end_matches('/')
        .rsplit_once("/pull/")
        .and_then(|(_, n)| n.parse().ok())
        .filter(|n| *n > 0)
}

/// A table cell: one line, no `|`.
fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace(['\n', '\r'], " ")
}

/// The body of the draft PR for `plan.entries[this]`: the plan's title,
/// this PR's scope and the whole stack, this PR marked.
pub fn body(plan: &Plan, record: &Record, id: &str, this: usize) -> String {
    let e = &plan.entries[this];
    let mut b = format!(
        "**Plan:** {} (sandbox `{id}`)\n\n## This PR\n\n`{}`: {}\n\n## Stack\n\n\
         Review and merge in order: each PR is based on the one above it, so it shows only its \
         own change.\n\n| | PR | Holds |\n|---|---|---|\n| | `{}` | the base branch |\n",
        cell(if plan.title.is_empty() {
            id
        } else {
            &plan.title
        }),
        e.name,
        e.scope,
        cell(&plan.base),
    );
    for (i, entry) in plan.entries.iter().enumerate() {
        let opened = record.get(&entry.name);
        let link = match opened.and_then(|p| Some((p.number?, p.url.as_deref()?))) {
            Some((n, url)) if i == this => format!("[#{n}]({url}) (this PR)"),
            Some((n, url)) => format!("[#{n}]({url})"),
            None if i == this => "this PR".to_owned(),
            None => "not opened yet".to_owned(),
        };
        let nn = &entry.name[..2];
        if i == this {
            let _ = writeln!(
                b,
                "| **{nn} →** | **{link}** | **{}** |",
                cell(&entry.scope)
            );
        } else {
            let _ = writeln!(b, "| {nn} | {link} | {} |", cell(&entry.scope));
        }
    }
    let _ = write!(
        b,
        "\nBranch `{}`. Opened as a draft by `sbx-pr` in sandbox `{id}`.\n",
        plan.branch(id, this)
    );
    b
}
