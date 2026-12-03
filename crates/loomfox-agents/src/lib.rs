//! Agent sessions: a fox running a CLI agent (Claude Code, Codex, ...) on a worktree.
//!
//! Only the types the UI needs exist so far. The app runs each session in a PTY through
//! `loomfox-term`; reading agent state (waiting on you, thinking) from the agent itself comes
//! later, so status is derived from the process alone.

pub mod hook;
pub mod session;

use std::fmt;
use std::path::PathBuf;

/// The CLI agent behind a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentKind {
    Claude,
    Codex,
    Other(String),
}

impl AgentKind {
    /// The lowercase name shown in the UI, such as `claude`.
    pub fn label(&self) -> &str {
        match self {
            AgentKind::Claude => "claude",
            AgentKind::Codex => "codex",
            AgentKind::Other(name) => name,
        }
    }
}

impl AgentKind {
    /// The command that starts the agent CLI, looked up on the login shell's PATH.
    pub fn command(&self) -> &str {
        self.label()
    }
}

impl fmt::Display for AgentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Where a session stands, in the order the UI sorts them: what needs you first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    /// Waiting on a person: a question, a permission prompt, a review.
    NeedsYou,
    /// The agent is running.
    Working,
    /// Finished and ready to look at.
    Ready,
    /// Nothing happening.
    Idle,
}

impl SessionStatus {
    /// From the process alone: running is working, a clean exit is ready, anything else
    /// (a failure, a signal) needs you. `exit` is `None` while running and `Some(code)` after,
    /// with `code` `None` when a signal ended it.
    pub fn from_exit(exit: Option<Option<i32>>) -> Self {
        match exit {
            None => SessionStatus::Working,
            Some(Some(0)) => SessionStatus::Ready,
            Some(_) => SessionStatus::NeedsYou,
        }
    }

    /// What a tab shows. The process exit wins (0 is ready, anything else needs you). While it
    /// runs, the agent's latest reported status counts; without one, a shell sitting at a
    /// prompt is idle and an agent is working.
    pub fn effective(is_shell: bool, reported: Option<SessionStatus>, exit: Option<Option<i32>>) -> Self {
        if exit.is_some() {
            return Self::from_exit(exit);
        }
        match reported {
            Some(status) => status,
            None if is_shell => SessionStatus::Idle,
            None => SessionStatus::Working,
        }
    }

    /// The status a worktree shows for its sessions: the most urgent one, idle with none.
    pub fn most_urgent(statuses: impl IntoIterator<Item = SessionStatus>) -> Self {
        statuses.into_iter().min().unwrap_or(SessionStatus::Idle)
    }

    pub fn label(self) -> &'static str {
        match self {
            SessionStatus::NeedsYou => "needs you",
            SessionStatus::Working => "working",
            SessionStatus::Ready => "ready",
            SessionStatus::Idle => "idle",
        }
    }
}

/// One agent session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    /// The fox running it; `None` for your own shell.
    pub fox: Option<String>,
    /// What it was asked to do, as the tab title.
    pub task: String,
    pub agent: AgentKind,
    pub status: SessionStatus,
    /// The worktree it runs in.
    pub worktree: PathBuf,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_sort_needs_you_first() {
        let mut statuses = [SessionStatus::Idle, SessionStatus::Ready, SessionStatus::NeedsYou, SessionStatus::Working];
        statuses.sort();
        assert_eq!(
            statuses,
            [SessionStatus::NeedsYou, SessionStatus::Working, SessionStatus::Ready, SessionStatus::Idle]
        );
    }

    #[test]
    fn agent_labels() {
        assert_eq!(AgentKind::Claude.to_string(), "claude");
        assert_eq!(AgentKind::Codex.label(), "codex");
        assert_eq!(AgentKind::Other("gemini".into()).label(), "gemini");
    }

    #[test]
    fn status_from_process_exit() {
        assert_eq!(SessionStatus::from_exit(None), SessionStatus::Working);
        assert_eq!(SessionStatus::from_exit(Some(Some(0))), SessionStatus::Ready);
        assert_eq!(SessionStatus::from_exit(Some(Some(127))), SessionStatus::NeedsYou);
        assert_eq!(SessionStatus::from_exit(Some(None)), SessionStatus::NeedsYou);
    }

    #[test]
    fn effective_status_precedence() {
        use SessionStatus::*;
        assert_eq!(SessionStatus::effective(true, None, None), Idle);
        assert_eq!(SessionStatus::effective(false, None, None), Working);
        assert_eq!(SessionStatus::effective(false, Some(NeedsYou), None), NeedsYou);
        assert_eq!(SessionStatus::effective(false, Some(Ready), None), Ready);
        // The process exit beats whatever the agent said last.
        assert_eq!(SessionStatus::effective(false, Some(Working), Some(Some(0))), Ready);
        assert_eq!(SessionStatus::effective(false, Some(Ready), Some(Some(1))), NeedsYou);
        assert_eq!(SessionStatus::effective(true, None, Some(None)), NeedsYou);
    }

    #[test]
    fn statuses_serialize_snake_case() {
        assert_eq!(serde_json::to_string(&SessionStatus::NeedsYou).unwrap(), "\"needs_you\"");
    }

    #[test]
    fn most_urgent_status_wins() {
        let statuses = [SessionStatus::Ready, SessionStatus::Working, SessionStatus::NeedsYou];
        assert_eq!(SessionStatus::most_urgent(statuses), SessionStatus::NeedsYou);
        assert_eq!(SessionStatus::most_urgent([]), SessionStatus::Idle);
    }
}
