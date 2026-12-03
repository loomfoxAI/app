//! Agent sessions: a fox running a CLI agent (Claude Code, Codex, ...) on a worktree.
//!
//! Only the types the UI needs exist so far. [`StubSessions`] serves a fixed sample so the Code
//! mode shell has something to draw; spawning agents in a PTY comes with `loomfox-term`.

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

impl fmt::Display for AgentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Where a session stands, in the order the UI sorts them: what needs you first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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

/// Lists the sessions of a worktree. The real implementation will read `sessions/*.jsonl` and
/// track live PTYs.
pub trait SessionSource {
    fn sessions(&self, worktree: &std::path::Path) -> Vec<Session>;
}

/// A fixed sample, the same for every worktree.
#[derive(Default)]
pub struct StubSessions;

impl SessionSource for StubSessions {
    fn sessions(&self, worktree: &std::path::Path) -> Vec<Session> {
        let session = |id: &str, fox: &str, task: &str, agent: AgentKind, status| Session {
            id: id.to_string(),
            fox: Some(fox.to_string()),
            task: task.to_string(),
            agent,
            status,
            worktree: worktree.to_path_buf(),
        };
        vec![
            session("s1", "ren", "Fix auth redirect loop", AgentKind::Claude, SessionStatus::NeedsYou),
            session("s2", "kit", "Add booking calendar", AgentKind::Codex, SessionStatus::Working),
            session("s3", "mika", "Write API tests", AgentKind::Claude, SessionStatus::Ready),
            session("s4", "sora", "Refactor payments", AgentKind::Other("gemini".into()), SessionStatus::Idle),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_sort_needs_you_first() {
        let mut statuses = [SessionStatus::Idle, SessionStatus::Ready, SessionStatus::NeedsYou, SessionStatus::Working];
        statuses.sort();
        assert_eq!(statuses, [SessionStatus::NeedsYou, SessionStatus::Working, SessionStatus::Ready, SessionStatus::Idle]);
    }

    #[test]
    fn agent_labels() {
        assert_eq!(AgentKind::Claude.to_string(), "claude");
        assert_eq!(AgentKind::Codex.label(), "codex");
        assert_eq!(AgentKind::Other("gemini".into()).label(), "gemini");
    }

    #[test]
    fn stub_sessions_point_at_the_worktree() {
        let tree = std::path::Path::new("/tmp/ren-fix-auth");
        let sessions = StubSessions.sessions(tree);
        assert_eq!(sessions.len(), 4);
        assert!(sessions.iter().all(|session| session.worktree == tree));
    }
}
