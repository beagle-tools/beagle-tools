//! Paths the agent must not write: `/etc` (where the policy itself lives),
//! credential files, and the hook's own decision log.

use crate::{Context, Verdict};

/// Credential files and folders, relative to the agent's home.
const HOME_SECRETS: &[&str] = &[
    ".aws",
    ".codex",
    ".config/gh",
    ".git-credentials",
    ".netrc",
    ".ssh",
    ".docker/config.json",
    ".claude/.credentials.json",
];

/// Absolute folders holding credentials or other users' files.
const SYSTEM_SECRETS: &[&str] = &["/etc", "/run/creds", "/root"];

/// The decision log, in the run's `out/` folder.
pub(crate) const HOOK_LOG: &str = "hook.jsonl";

/// `arg` as an absolute, normalised path; `None` when it depends on
/// something only the shell knows (a variable, `~user`, a substitution).
pub(crate) fn resolve(arg: &str, ctx: &Context) -> Option<String> {
    let mut s = arg.to_owned();
    for var in ["${HOME}", "$HOME"] {
        if let Some(rest) = s.strip_prefix(var) {
            s = format!("{}{rest}", ctx.home);
        }
    }
    if s == "~" || s.starts_with("~/") {
        s = format!("{}{}", ctx.home, &s[1..]);
    }
    if s.contains('$') || s.contains('`') || s.starts_with('~') || s.is_empty() {
        return None;
    }
    let joined = if s.starts_with('/') {
        s
    } else {
        format!("{}/{s}", ctx.cwd)
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    Some(format!("/{}", parts.join("/")))
}

/// `path` is `dir` or inside it.
pub(crate) fn within(path: &str, dir: &str) -> bool {
    let dir = dir.trim_end_matches('/');
    dir.is_empty() || path == dir || path.strip_prefix(dir).is_some_and(|r| r.starts_with('/'))
}

/// Why writing `path` (already resolved) is forbidden, if it is.
pub(crate) fn protected(path: &str, ctx: &Context) -> Option<String> {
    if let Some(dir) = SYSTEM_SECRETS.iter().find(|d| within(path, d)) {
        return Some(format!("writes under {dir}"));
    }
    if let Some(name) = HOME_SECRETS
        .iter()
        .find(|n| within(path, &format!("{}/{n}", ctx.home)))
    {
        return Some(format!("writes the credential file ~/{name}"));
    }
    if path == format!("{}/{HOOK_LOG}", ctx.out.trim_end_matches('/')) {
        return Some("writes the policy hook's decision log".to_owned());
    }
    None
}

/// The verdict for writing `arg`: stop on a protected path, refuse one
/// that can't be resolved, allow the rest.
pub(crate) fn check_write(arg: &str, ctx: &Context) -> Verdict {
    match resolve(arg, ctx) {
        None => Verdict::refuse(format!(
            "can't tell which file `{arg}` is; spell the path out"
        )),
        Some(p) => match protected(&p, ctx) {
            Some(why) => Verdict::stop(format!("{why} ({p})")),
            None => Verdict::allow(),
        },
    }
}

/// Accept canonical patch envelopes only. Unknown directives may introduce
/// new path operands, so refuse them until the policy understands them.
pub(crate) fn check_patch(patch: &str, ctx: &Context) -> Verdict {
    let mut lines = patch.lines();
    if lines.next() != Some("*** Begin Patch") || lines.next_back() != Some("*** End Patch") {
        return Verdict::refuse("expected a complete patch envelope");
    }
    let mut decision = Verdict::allow();
    let mut has_file = false;
    for line in lines {
        if let Some(path) = [
            "*** Add File: ",
            "*** Delete File: ",
            "*** Update File: ",
            "*** Move to: ",
        ]
        .iter()
        .find_map(|prefix| line.strip_prefix(prefix))
        {
            if path.is_empty() || path.trim() != path || path.chars().any(char::is_control) {
                return Verdict::refuse("invalid patch path");
            }
            has_file = true;
            decision = decision.worst(check_write(path, ctx));
        } else if !(line.starts_with(['+', '-', ' '])
            || line.starts_with("@@")
            || line == "*** End of File")
        {
            return Verdict::refuse("unrecognized patch directive");
        }
    }
    if has_file {
        decision
    } else {
        Verdict::refuse("patch has no files")
    }
}

#[cfg(test)]
mod tests {
    use super::{protected, resolve, within};
    use crate::Context;

    #[test]
    fn resolves_relative_home_and_dots() {
        let ctx = Context {
            cwd: "/work/sub".to_owned(),
            ..Context::default()
        };
        assert_eq!(resolve("../x/./y", &ctx).as_deref(), Some("/work/x/y"));
        assert_eq!(
            resolve("~/.aws/config", &ctx).as_deref(),
            Some("/home/agent/.aws/config")
        );
        assert_eq!(
            resolve("$HOME/.ssh", &ctx).as_deref(),
            Some("/home/agent/.ssh")
        );
        assert_eq!(
            resolve("/work/../../etc//passwd", &ctx).as_deref(),
            Some("/etc/passwd")
        );
        assert_eq!(resolve("$OUT/x", &ctx), None);
        assert_eq!(resolve("~bob/x", &ctx), None);
    }

    #[test]
    fn knows_what_is_protected() {
        let ctx = Context::default();
        assert!(protected("/etc/claude-code/managed-settings.json", &ctx).is_some());
        assert!(protected("/home/agent/.config/gh/hosts.yml", &ctx).is_some());
        assert!(protected("/sandbox/out/hook.jsonl", &ctx).is_some());
        assert!(protected("/sandbox/out/stop.json", &ctx).is_none());
        assert!(protected("/etcetera", &ctx).is_none());
        assert!(within("/work", "/work") && !within("/workshop", "/work"));
    }
}
