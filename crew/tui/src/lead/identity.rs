//! Is a pid really a lead's `claude`? (`crew/docs/design.md`, "Orphans":
//! crew never signals a process it can't attribute.) A presence file
//! outlives a `kill -9` and its pid can be reused; `pgrep -f <session id>`
//! also matches `less <id>.jsonl`. So before trusting either, and before
//! any SIGTERM, crew reads the pid's command line.
//!
//! ```text
//! ps -o command= -p <pid>
//!   program: the recorded claude path, a `claude*` binary, or
//!            node/bun running one                  ──▶ runs_claude
//!   + the session id as an argument
//!     (--session-id <id>, --resume <id>, --flag=<id>) ──▶ is_session
//! ```

use std::path::Path;

use super::Crew;
use crate::state::LeadRecord;

/// Interpreters a `claude` script may run under.
const INTERPRETERS: [&str; 3] = ["node", "bun", "deno"];

fn base(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

fn claude_word(word: &str) -> bool {
    base(word).starts_with("claude")
}

/// Whether `cmd` (a whole command line) runs `claude`: it starts with the
/// recorded binary `claude` (which may hold spaces), its program is a
/// `claude*` binary, or node/bun/deno runs one.
pub fn runs_claude(cmd: &str, claude: &Path) -> bool {
    let cmd = cmd.trim_start();
    let recorded = claude.display().to_string();
    let starts_with = |s: &str| {
        !recorded.is_empty()
            && s.strip_prefix(recorded.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
    };
    if starts_with(cmd) {
        return true;
    }
    let mut words = cmd.split_whitespace();
    let Some(program) = words.next() else {
        return false;
    };
    if claude_word(program) {
        return true;
    }
    if INTERPRETERS.iter().any(|i| base(program).starts_with(i)) {
        let rest = cmd[program.len()..].trim_start();
        return starts_with(rest) || rest.split_whitespace().next().is_some_and(claude_word);
    }
    false
}

/// Whether `cmd` names `session_id` as an argument of its own (not inside
/// a path such as `<id>.jsonl`).
pub fn names_session(cmd: &str, session_id: &str) -> bool {
    !session_id.is_empty()
        && cmd.split_whitespace().any(|w| {
            w == session_id
                || w.split_once('=')
                    .is_some_and(|(k, v)| k.starts_with("--") && v == session_id)
        })
}

/// Both: `cmd` is the `claude` of `session_id`.
pub fn is_session(cmd: &str, claude: &Path, session_id: &str) -> bool {
    runs_claude(cmd, claude) && names_session(cmd, session_id)
}

impl Crew<'_> {
    /// Whether `pid` runs `claude` (the record's binary or any `claude`).
    pub(super) fn runs_claude(&self, rec: &LeadRecord, pid: u32) -> bool {
        self.host
            .command_line(pid)
            .is_some_and(|c| runs_claude(&c, &rec.claude.path))
    }

    /// Whether `pid` is `rec`'s own `claude`: it runs `claude` and its
    /// command line names the session id. Required before any SIGTERM.
    pub(super) fn is_session(&self, rec: &LeadRecord, pid: u32) -> bool {
        self.host
            .command_line(pid)
            .is_some_and(|c| is_session(&c, &rec.claude.path, &rec.session_id))
    }
}
