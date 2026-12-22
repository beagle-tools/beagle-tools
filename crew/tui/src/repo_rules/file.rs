//! One rule file and the rules folder: parsing, sanitising, loading,
//! reading a lead's repo from its `origin`, and matching.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// The longest rule body crew puts into a prompt (bytes).
pub const MAX_BODY: usize = 8 * 1024;

/// The largest rule file crew reads (bytes).
pub const MAX_FILE: u64 = 16 * 1024;

/// How a lead lands its work in a repo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Merge {
    /// Open a pull request; merging is the user's step. The default.
    #[default]
    Never,
    /// Merge its own pull request once it is ready.
    WhenReady,
    /// No pull requests: push straight to the default branch.
    PushMain,
}

impl Merge {
    /// The word in rule files and reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Merge::Never => "never",
            Merge::WhenReady => "when-ready",
            Merge::PushMain => "push-main",
        }
    }
}

impl fmt::Display for Merge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One rule file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleFile {
    /// Its file name (`widgets.md`).
    pub name: String,
    /// `match`, lower-cased: `owner/repo` or `owner/*`.
    pub pattern: String,
    /// `merge`.
    pub merge: Merge,
    /// `admin`.
    pub admin: bool,
    /// `gh_user`, `git_name`, `git_email` ([`super::Identity`]).
    pub identity: Option<super::Identity>,
    /// `docs`: the repo's docs folder, relative to the repo root, that a
    /// fresh lead reads before its first task ([`valid_docs`]).
    pub docs: Option<String>,
    /// The rules, sanitised: no control characters bar newline and tab.
    pub body: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    #[serde(rename = "match")]
    pattern: String,
    merge: Merge,
    #[serde(default)]
    admin: bool,
    gh_user: Option<String>,
    git_name: Option<String>,
    git_email: Option<String>,
    docs: Option<String>,
}

/// Parses one rule file named `name`. `Err` says what is wrong.
pub fn parse(name: &str, text: &str) -> Result<RuleFile, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let rest = text
        .strip_prefix("+++\n")
        .or_else(|| text.strip_prefix("+++\r\n"))
        .ok_or("must start with a `+++` line, then the TOML header")?;
    let (header, body) = split_header(rest).ok_or("no closing `+++` line after the header")?;
    let h: Header = toml::from_str(header).map_err(|e| format!("header: {}", e.message()))?;
    let pattern = h.pattern.trim().to_ascii_lowercase();
    if !valid_pattern(&pattern) {
        return Err(format!(
            "match: `{}` is not `owner/repo` or `owner/*`",
            h.pattern
        ));
    }
    if h.admin && h.merge != Merge::WhenReady {
        return Err(format!(
            "admin = true only goes with merge = \"when-ready\" (this file says \"{}\")",
            h.merge
        ));
    }
    let identity = super::Identity::new(h.gh_user, h.git_name, h.git_email)?;
    let docs = match h.docs.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(d) if valid_docs(d) => Some(d.trim_end_matches('/').to_owned()),
        Some(d) => {
            return Err(format!(
                "docs: `{d}` must be a folder inside the repo, relative to its root \
                 (letters, digits, `.`, `_`, `-`, ` `, `/`; no `..`)"
            ))
        }
    };
    let body = sanitise(body);
    if body.len() > MAX_BODY {
        return Err(format!(
            "the rules are {} bytes; at most {MAX_BODY}",
            body.len()
        ));
    }
    Ok(RuleFile {
        name: name.to_owned(),
        pattern,
        merge: h.merge,
        admin: h.admin,
        identity,
        docs,
        body,
    })
}

/// Whether `docs` is a folder path inside a repo: relative, at most 200
/// characters, plain characters only, and no `.` or `..` segment.
pub fn valid_docs(docs: &str) -> bool {
    docs.len() <= 200
        && !docs.starts_with(['/', '~'])
        && docs
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._- /".contains(&b))
        && docs
            .trim_end_matches('/')
            .split('/')
            .all(|s| !s.is_empty() && s != "." && s != "..")
}

/// The header and the body after the closing `+++` line.
fn split_header(rest: &str) -> Option<(&str, &str)> {
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end_matches(['\r', '\n']) == "+++" {
            return Some((&rest[..at], &rest[at + line.len()..]));
        }
        at += line.len();
    }
    None
}

/// `text` without [`hidden`] characters, `\r\n` as `\n`, trimmed.
pub fn sanitise(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .filter(|&c| !hidden(c))
        .collect::<String>()
        .trim()
        .to_owned()
}

/// A character that can hide or reorder text in a prompt: a control
/// character (bar newline and tab), a zero-width or bidi format character
/// (U+200B-U+200F, U+202A-U+202E, U+2060-U+2064, U+2066-U+2069), a BOM
/// (U+FEFF) or a Unicode tag (U+E0000-U+E007F).
pub fn hidden(c: char) -> bool {
    (c.is_control() && !matches!(c, '\n' | '\t'))
        || matches!(c,
            '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}'
            | '\u{e0000}'..='\u{e007f}')
}

/// A GitHub-style owner or repo name: `A-Z a-z 0-9 . _ -`, not `.` or `..`.
fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn valid_pattern(p: &str) -> bool {
    match p.split_once('/') {
        Some((owner, repo)) => valid_name(owner) && (repo == "*" || valid_name(repo)),
        None => false,
    }
}

/// Reads every `*.md` file directly in `dir` (sorted by name). A missing
/// folder is no rules. `Err` lists every problem, each starting with the
/// file's name: unreadable or oversized files, bad headers, symlinks, and
/// two files with the same `match`.
pub fn load_dir(dir: &Path) -> Result<Vec<RuleFile>, Vec<String>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(vec![format!("{}: {e}", dir.display())]),
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "md"))
        .collect();
    paths.sort();
    let mut files: Vec<RuleFile> = Vec::new();
    let mut problems = Vec::new();
    for path in paths {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match read_one(&path, &name) {
            Ok(Some(file)) => {
                if let Some(other) = files.iter().find(|f| f.pattern == file.pattern) {
                    problems.push(format!(
                        "{name}: match = \"{}\" is also {}; one file per repo or owner",
                        file.pattern, other.name
                    ));
                } else {
                    files.push(file);
                }
            }
            Ok(None) => {}
            Err(e) => problems.push(format!("{name}: {e}")),
        }
    }
    if problems.is_empty() {
        Ok(files)
    } else {
        Err(problems)
    }
}

/// One file: `None` for a folder named `*.md`.
fn read_one(path: &Path, name: &str) -> Result<Option<RuleFile>, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink() {
        return Err("is a symlink; rule files must be plain files in the rules folder".into());
    }
    if !meta.is_file() {
        return Ok(None);
    }
    if meta.len() > MAX_FILE {
        return Err(format!("{} bytes; at most {MAX_FILE}", meta.len()));
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    parse(name, &text).map(Some)
}

/// `owner/repo` (lower-cased) from a git remote URL: `https://host/o/r`,
/// `ssh://git@host[:port]/o/r`, `git@host:o/r`, an SSH alias `alias:o/r`,
/// each with or without `.git` and a trailing `/`. The host is not kept.
pub fn repo_of_url(url: &str) -> Option<String> {
    let url = url.trim();
    let path = match url.split_once("://") {
        Some((_, rest)) => rest.split_once('/')?.1,
        None => url.split_once(':').map_or(url, |(_, p)| p),
    };
    // Names are compared lower-cased, so `.GIT` is the same suffix.
    let path = path.trim_end_matches('/').to_ascii_lowercase();
    let path = path.strip_suffix(".git").unwrap_or(&path);
    let mut parts = path.rsplit('/');
    let repo = parts.next()?;
    let owner = parts.next()?;
    (valid_name(owner) && valid_name(repo)).then(|| format!("{owner}/{repo}"))
}

/// The `owner/repo` of `dir`'s `origin` remote, when it has one crew can
/// read.
pub fn origin(dir: &Path) -> Option<String> {
    repo_of_url(&origin_url(dir)?)
}

/// `host/owner/repo` of `dir`'s `origin` ([`host_of_url`]): what the
/// push guard lets a `push-main` lead push `main` to.
pub fn origin_key(dir: &Path) -> Option<String> {
    let url = origin_url(dir)?;
    Some(format!("{}/{}", host_of_url(&url)?, repo_of_url(&url)?))
}

fn origin_url(dir: &Path) -> Option<String> {
    crate::brain::git::git(dir, &["config", "--get", "remote.origin.url"]).ok()
}

/// The host of a git remote URL, lower-cased, without user or port
/// (`https://x@github.com:443/o/r` and `git@github.com:o/r` are both
/// `github.com`; an SSH alias `work:o/r` is `work`). `None` for a local
/// path. The push guard reads URLs the same way (`url_key`).
pub fn host_of_url(url: &str) -> Option<String> {
    let url = url.trim().to_ascii_lowercase();
    let host = match url.split_once("://") {
        Some(("file", _)) => return None,
        Some((_, rest)) => rest.split_once('/')?.0,
        None if url.starts_with(['/', '.']) => return None,
        None => url.split_once(':')?.0,
    };
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = host.split_once(':').map_or(host, |(h, _)| h);
    (!host.is_empty() && !host.contains('/')).then(|| host.to_owned())
}

/// The file for `repo` (`owner/repo`, lower-cased): the exact one, else
/// the owner's `owner/*`. Patterns are unique ([`load_dir`]), so there is
/// at most one of each.
pub fn find<'a>(files: &'a [RuleFile], repo: &str) -> Option<&'a RuleFile> {
    let repo = repo.to_ascii_lowercase();
    let owner = repo.split_once('/').map(|(o, _)| o)?;
    let any = format!("{owner}/*");
    files
        .iter()
        .find(|f| f.pattern == repo)
        .or_else(|| files.iter().find(|f| f.pattern == any))
}
