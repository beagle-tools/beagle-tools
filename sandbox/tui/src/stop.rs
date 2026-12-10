//! Why a sandbox run ended: one enum shared by the runner, `state.json`,
//! the checkpoint, scout and the push event (`sandbox/docs/design.md`,
//! "Stop reasons").

use std::fmt;

/// Why a run stopped. The `snake_case` name is what files and events hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StopReason {
    /// The plan's "done when" checks pass.
    Done,
    /// A credential can't be minted or refreshed, or a call failed with an
    /// auth error (Claude's included).
    BlockedAuth,
    /// A forbidden command was attempted, or a sandbox PR was non-draft.
    CriticalCommand,
    /// The spend or iteration limit was reached.
    Budget,
    /// The wall-clock limit was reached.
    Timeout,
    /// Three iterations without a new commit, scout change or checkpoint.
    NoProgress,
    /// The agent needs a decision or something outside its reach.
    AgentBlocked,
    /// `beagle sandbox stop`, a signal, or the container died.
    Killed,
}

impl StopReason {
    /// The name in `state.json`, `stop.json` and events.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::BlockedAuth => "blocked_auth",
            Self::CriticalCommand => "critical_command",
            Self::Budget => "budget",
            Self::Timeout => "timeout",
            Self::NoProgress => "no_progress",
            Self::AgentBlocked => "agent_blocked",
            Self::Killed => "killed",
        }
    }

    /// The runner's exit code for this reason.
    #[must_use]
    pub fn exit_code(self) -> u8 {
        match self {
            Self::Done => 0,
            Self::BlockedAuth => 10,
            Self::CriticalCommand => 11,
            Self::Budget => 12,
            Self::Timeout => 13,
            Self::NoProgress => 14,
            Self::AgentBlocked => 15,
            Self::Killed => 16,
        }
    }
}

impl fmt::Display for StopReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
