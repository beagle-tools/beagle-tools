//! Claude Code's tool rules: the `--allowedTools` / `--disallowedTools`
//! flags a session starts with, and the GitHub write guard's deny list.
//!
//! Shared by `beagle agent` (agentd's headless runs) and `beagle crew` (its
//! manager and leads), so both enforce one list. Deny rules win over allow
//! rules in Claude Code, which is the only way to allow a command family
//! minus its dangerous members (`Bash(git:*)` without `Bash(git push:*)`).

use crate::shell::quote;

/// The GitHub writes that are not pushes, as Claude deny rules: merging,
/// approving, and any `gh api` call that is not a read. agentd adds them to
/// every run unless its manifest sets `allow_github_writes: true` (its `gh`
/// shim refuses the same commands); crew adds them to every role, minus
/// `gh pr merge` for a project with `merge_on_green`.
pub const GH_WRITE_DENY: &[&str] = &[
    "Bash(gh pr merge:*)",
    "Bash(gh pr review --approve:*)",
    "Bash(gh pr review -a:*)",
    "Bash(gh api -X POST:*)",
    "Bash(gh api -X PATCH:*)",
    "Bash(gh api -X PUT:*)",
    "Bash(gh api -X DELETE:*)",
    "Bash(gh api --method POST:*)",
    "Bash(gh api --method PATCH:*)",
    "Bash(gh api --method PUT:*)",
    "Bash(gh api --method DELETE:*)",
];

/// The [`GH_WRITE_DENY`] rule that stops merging.
pub const GH_MERGE_DENY: &str = "Bash(gh pr merge:*)";

/// One session's allow and deny rules, in order. Order is kept and nothing
/// is de-duplicated here, so the flags are exactly what the caller built.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolRules {
    /// Rules the session may use without asking (`--allowedTools`).
    pub allow: Vec<String>,
    /// Rules the session may never use, whatever `allow` says
    /// (`--disallowedTools`).
    pub deny: Vec<String>,
}

impl ToolRules {
    /// The flags as separate argv words: `--allowedTools <a,b>` when there
    /// is any allow rule, then `--disallowedTools <c,d>` when there is any
    /// deny rule. For a `Command`, which needs no quoting.
    pub fn args(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.allow.is_empty() {
            out.push("--allowedTools".to_owned());
            out.push(self.allow.join(","));
        }
        if !self.deny.is_empty() {
            out.push("--disallowedTools".to_owned());
            out.push(self.deny.join(","));
        }
        out
    }

    /// The same flags for a shell command line, each value single-quoted
    /// and each flag preceded by one space (empty when there are no rules):
    /// ` --allowedTools 'a,b' --disallowedTools 'c,d'`.
    pub fn shell_args(&self) -> String {
        let mut out = String::new();
        if !self.allow.is_empty() {
            out.push_str(" --allowedTools ");
            out.push_str(&quote(&self.allow.join(",")));
        }
        if !self.deny.is_empty() {
            out.push_str(" --disallowedTools ");
            out.push_str(&quote(&self.deny.join(",")));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(allow: &[&str], deny: &[&str]) -> ToolRules {
        ToolRules {
            allow: allow.iter().map(|s| (*s).to_owned()).collect(),
            deny: deny.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    #[test]
    fn no_rules_no_flags() {
        assert_eq!(ToolRules::default().args(), Vec::<String>::new());
        assert_eq!(ToolRules::default().shell_args(), "");
    }

    #[test]
    fn allow_then_deny_joined_with_commas() {
        let r = rules(&["Bash(git:*)", "Read"], &["Bash(git push:*)"]);
        assert_eq!(
            r.args(),
            [
                "--allowedTools",
                "Bash(git:*),Read",
                "--disallowedTools",
                "Bash(git push:*)"
            ]
        );
        assert_eq!(
            r.shell_args(),
            " --allowedTools 'Bash(git:*),Read' --disallowedTools 'Bash(git push:*)'"
        );
    }

    #[test]
    fn each_flag_only_when_it_has_rules() {
        assert_eq!(rules(&[], &["X"]).shell_args(), " --disallowedTools 'X'");
        assert_eq!(rules(&["Y"], &[]).args(), ["--allowedTools", "Y"]);
    }

    #[test]
    fn shell_values_are_quoted() {
        assert_eq!(
            rules(&["Bash(echo 'hi':*)"], &[]).shell_args(),
            " --allowedTools 'Bash(echo '\\''hi'\\'':*)'"
        );
    }

    #[test]
    fn the_merge_rule_is_part_of_the_github_guard() {
        assert!(GH_WRITE_DENY.contains(&GH_MERGE_DENY));
    }
}
