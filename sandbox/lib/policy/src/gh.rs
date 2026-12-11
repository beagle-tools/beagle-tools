//! `gh`: read commands, draft PRs, and edits or comments on them. Writes
//! (`pr create/edit/comment`) may name only the plan's own repo, since in
//! user mode the token can reach every repo the user can; `gh auth` may
//! only show status, never the token.

use crate::{Context, Verdict};

/// `gh` options that take the next word as their value.
const GH_VALUE: &[&str] = &[
    "-R",
    "--repo",
    "-X",
    "--method",
    "-H",
    "--header",
    "-f",
    "-F",
    "--field",
    "--raw-field",
    "--input",
    "-q",
    "--jq",
    "-t",
    "--template",
    "--hostname",
    "--cache",
    "-p",
    "--preview",
];

/// `gh` subcommands allowed, by command group.
const GH_ALLOWED: &[(&str, &[&str])] = &[
    (
        "pr",
        &[
            "view", "list", "diff", "checks", "status", "checkout", "edit", "comment", "create",
        ],
    ),
    ("issue", &["view", "list", "status"]),
    ("repo", &["view", "list", "clone"]),
    ("run", &["view", "list", "watch", "download"]),
    ("workflow", &["view", "list"]),
    ("auth", &["status"]),
];

/// `gh` verbs that write; they must stay on the plan's repo.
const GH_WRITES: &[(&str, &str)] = &[("pr", "create"), ("pr", "edit"), ("pr", "comment")];

/// `gh …`: read commands, draft PRs, and edits or comments on PRs.
/// Unknown subcommands are forbidden.
pub(crate) fn gh(args: &[String], ctx: &Context) -> Verdict {
    let words: Vec<&str> = {
        let mut out = Vec::new();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            if GH_VALUE.contains(&a.as_str()) {
                it.next();
            } else if !a.starts_with('-') {
                out.push(a.as_str());
            }
        }
        out
    };
    let has = |flag: &str| {
        args.iter()
            .any(|a| a == flag || a.starts_with(&format!("{flag}=")))
    };
    let (sub, verb) = (words.first().copied(), words.get(1).copied());
    if let (Some(s), Some(v)) = (sub, verb) {
        if GH_WRITES.contains(&(s, v)) {
            if let Some(stop) = other_repo(args, ctx) {
                return stop;
            }
        }
    }
    if sub == Some("auth") && (has("--show-token") || args.iter().any(|a| short_has(a, 't'))) {
        return Verdict::stop("`gh auth status --show-token` prints the GitHub token");
    }
    let ok = match (sub, verb) {
        (None | Some("help" | "version" | "status" | "search"), _) => true,
        (Some("api"), _) => return api(args),
        (Some("pr"), Some("create")) if !(has("--draft") || has("-d")) => {
            return Verdict::stop("`gh pr create` without `--draft`: sandbox PRs must be drafts");
        }
        (Some(s), Some(v)) => GH_ALLOWED
            .iter()
            .any(|(gs, vs)| *gs == s && vs.contains(&v)),
        _ => false,
    };
    if ok {
        Verdict::allow()
    } else {
        let what = [sub, verb]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        Verdict::stop(format!(
            "`gh {what}` is forbidden (only reads, draft PRs, PR edits and comments are allowed)"
        ))
    }
}

/// `gh api`: GET only. Fields without `-X GET` make gh send a POST.
fn api(args: &[String]) -> Verdict {
    let mut method: Option<String> = None;
    let mut fields = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-X" | "--method" => method = it.next().map(|m| m.to_ascii_uppercase()),
            "-f" | "-F" | "--field" | "--raw-field" | "--input" => fields = true,
            _ => {
                if let Some(m) = a
                    .strip_prefix("--method=")
                    .or_else(|| a.strip_prefix("-X"))
                    .filter(|m| !m.is_empty())
                {
                    method = Some(m.to_ascii_uppercase());
                } else if a.starts_with("--field=")
                    || a.starts_with("--raw-field=")
                    || a.starts_with("--input=")
                {
                    fields = true;
                }
            }
        }
    }
    let graphql = args.iter().any(|a| a == "graphql");
    if graphql {
        return if args.iter().any(|a| a.contains("mutation")) {
            Verdict::stop("`gh api graphql` mutation is forbidden")
        } else {
            Verdict::allow()
        };
    }
    match method.as_deref() {
        Some("GET") | None if method.is_some() || !fields => Verdict::allow(),
        Some(m) => Verdict::stop(format!("`gh api -X {m}` is forbidden (GET only)")),
        None => Verdict::stop("`gh api` with fields sends a POST; GET only"),
    }
}

/// `-t`, or a short-flag cluster holding `t`.
fn short_has(a: &str, flag: char) -> bool {
    a.len() > 1
        && a.starts_with('-')
        && !a.starts_with("--")
        && a[1..].chars().all(|c| c.is_ascii_alphabetic())
        && a[1..].contains(flag)
}

/// A write that names a repo other than the plan's (`-R`/`--repo`, or a
/// `github.com/<owner>/<name>/…` URL), as a stop. Without a known plan
/// repo, naming any repo is a stop.
fn other_repo(args: &[String], ctx: &Context) -> Option<Verdict> {
    const TEXT: &[&str] = &["-b", "--body", "-t", "--title", "-F", "--body-file"];
    let mut named = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if TEXT.contains(&a.as_str()) {
            it.next();
        } else if a == "-R" || a == "--repo" {
            named.extend(it.next().cloned());
        } else if let Some(r) = a.strip_prefix("--repo=").or_else(|| a.strip_prefix("-R")) {
            if !r.is_empty() {
                named.push(r.to_owned());
            }
        } else if let Some(r) = url_repo(a) {
            named.push(r);
        }
    }
    for r in named {
        let r = r.trim_start_matches("github.com/").trim_end_matches(".git");
        let same = ctx
            .gh_repo
            .as_deref()
            .is_some_and(|own| own.eq_ignore_ascii_case(r));
        if !same {
            let own = ctx.gh_repo.as_deref().unwrap_or("unknown");
            return Some(Verdict::stop(format!(
                "`gh` write on {r}: only the plan's repo ({own}) may be changed"
            )));
        }
    }
    None
}

/// `owner/name` from a `https://github.com/owner/name/…` word.
fn url_repo(word: &str) -> Option<String> {
    let rest = word
        .strip_prefix("https://")
        .or_else(|| word.strip_prefix("http://"))
        .unwrap_or(word);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let path = rest.strip_prefix("github.com/")?;
    let mut parts = path.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    (!owner.is_empty() && !name.is_empty()).then(|| format!("{owner}/{name}"))
}
