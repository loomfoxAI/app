//! How an agent typed into a shell is doing. Such an agent gets no hooks, so its terminal stands
//! in for them, strongest signal first:
//!
//! 1. what the program reports about itself (OSC 7501, read by `loomfox-term`);
//! 2. a choice on its screen (needs you);
//! 3. the glyph its title starts with ([`title_status`]);
//! 4. whether it printed lately.
//!
//! A turn that was working and then rests is done ([`SessionStatus::Ready`]), not idle. When the
//! agent leaves the foreground its result stays until the next agent starts: failed when it said
//! `error` or exited non-zero (when the shell tells the exit code), else done.

use crate::SessionStatus;

/// Claude Code's title glyph at rest.
const CLAUDE_IDLE: char = '\u{2733}'; // ✳
// Gemini CLI's title glyphs (Qoder and DeepSeek Build titles use them too).
const GEMINI_WORKING: char = '\u{2726}'; // ✦
const GEMINI_SILENT_WORKING: char = '\u{23f2}'; // ⏲
const GEMINI_IDLE: char = '\u{25c7}'; // ◇
const GEMINI_PERMISSION: char = '\u{270b}'; // ✋

/// A spinner frame: braille, or the quarter circles Claude Code moved to in 2.1.228.
fn is_spinner(c: char) -> bool {
    matches!(c, '\u{2800}'..='\u{28ff}' | '\u{25d0}'..='\u{25d3}')
}

/// The status a Gemini glyph leading the title (or one of its ` | ` segments) shows.
fn leading_gemini_glyph(title: &str) -> Option<SessionStatus> {
    title.split(" | ").find_map(|segment| match segment.trim_start().chars().next()? {
        GEMINI_PERMISSION => Some(SessionStatus::NeedsYou),
        GEMINI_IDLE => Some(SessionStatus::Idle),
        GEMINI_WORKING | GEMINI_SILENT_WORKING => Some(SessionStatus::Working),
        _ => None,
    })
}

/// What an agent's terminal title (OSC 0/2) says: working, at rest or asking; `None` when it
/// says nothing. Claude Code drops these glyphs once the terminal speaks OSC 7501.
pub fn title_status(title: &str) -> Option<SessionStatus> {
    if title.is_empty() {
        return None;
    }
    if let Some(status) = leading_gemini_glyph(title) {
        return Some(status);
    }
    let mut chars = title.chars();
    if chars.next() == Some(CLAUDE_IDLE) && matches!(chars.next(), None | Some(' ')) {
        return Some(SessionStatus::Idle);
    }
    title.chars().any(is_spinner).then_some(SessionStatus::Working)
}

/// One look at the agent in front.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// What it reported (OSC 7501): working, needs you, ready, failed or idle.
    pub program: Option<SessionStatus>,
    /// A choice on its screen.
    pub asking: bool,
    /// What its title says ([`title_status`]).
    pub title: Option<SessionStatus>,
    /// It printed lately.
    pub printing: bool,
}

/// The status of the agent running in front of a shell, and of the last one after it leaves.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrontTracker {
    /// The status at the last look while an agent was in front.
    current: Option<SessionStatus>,
    /// It worked since it started: resting now means its turn is done.
    worked: bool,
    /// The exit code the shell gave (OSC 133 D) while it was in front.
    exit: Option<Option<i32>>,
    /// How the last agent ended, once it left.
    ended: Option<SessionStatus>,
    /// It left before the shell gave its exit code: the next code is its.
    awaiting_exit: bool,
}

impl FrontTracker {
    /// A new agent came to the front: the last one's result is forgotten.
    pub fn started(&mut self) {
        *self = Self::default();
    }

    /// Looks at the agent in front; returns its status.
    pub fn look(&mut self, look: Look) -> SessionStatus {
        let rest = |worked: bool| if worked { SessionStatus::Ready } else { SessionStatus::Idle };
        let status = match look {
            Look { program: Some(SessionStatus::Idle), .. } => rest(self.worked),
            Look { program: Some(status), .. } => status,
            Look { asking: true, .. } => SessionStatus::NeedsYou,
            Look { title: Some(SessionStatus::Idle), .. } => rest(self.worked),
            Look { title: Some(status), .. } => status,
            Look { printing: true, .. } => SessionStatus::Working,
            Look { .. } => rest(self.worked),
        };
        self.worked |= status == SessionStatus::Working;
        self.current = Some(status);
        status
    }

    /// The shell said the last command finished, with `code` if it gave one (OSC 133 D).
    pub fn finished(&mut self, code: Option<i32>) {
        if self.awaiting_exit {
            self.awaiting_exit = false;
            self.exit = Some(code);
            if code.is_some_and(|code| code != 0) {
                self.ended = Some(SessionStatus::Failed);
            }
        } else if self.current.is_some() && self.ended.is_none() {
            self.exit = Some(code);
        }
    }

    /// The agent left the foreground; returns how it ended.
    pub fn left(&mut self) -> SessionStatus {
        let failed = self.current == Some(SessionStatus::Failed)
            || self.exit.is_some_and(|code| code.is_some_and(|code| code != 0));
        let ended = if failed { SessionStatus::Failed } else if self.worked { SessionStatus::Ready } else { SessionStatus::Idle };
        self.awaiting_exit = self.exit.is_none();
        self.current = None;
        self.ended = Some(ended);
        ended
    }

    /// The exit code the shell gave for this agent (OSC 133 D), if it gave one.
    pub fn exit_code(&self) -> Option<i32> {
        self.exit.flatten()
    }

    /// The status to show: the agent in front's while one is, else how the last one ended.
    pub fn status(&self, in_front: bool) -> Option<SessionStatus> {
        if in_front { self.current } else { self.ended }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SessionStatus::*;

    #[test]
    fn titles_classify_by_their_leading_glyph() {
        assert_eq!(title_status("✳ Fix the login bug"), Some(Idle));
        assert_eq!(title_status("✳"), Some(Idle));
        assert_eq!(title_status("⠋ Fix the login bug"), Some(Working));
        assert_eq!(title_status("◐ Fix the login bug"), Some(Working));
        assert_eq!(title_status("✦ Gemini"), Some(Working));
        assert_eq!(title_status("◇  Ready (repo)"), Some(Idle));
        assert_eq!(title_status("✋ Action Required"), Some(NeedsYou));
        assert_eq!(title_status("zsh | ✋ Action Required"), Some(NeedsYou));
        assert_eq!(title_status("✳x not a glyph"), None, "the glyph leads a word");
        assert_eq!(title_status("~/repo"), None);
        assert_eq!(title_status(""), None);
    }

    #[test]
    fn a_turn_that_worked_and_went_quiet_is_done_not_idle() {
        let mut front = FrontTracker::default();
        assert_eq!(front.look(Look::default()), Idle, "nothing done yet");
        assert_eq!(front.look(Look { printing: true, ..Look::default() }), Working);
        assert_eq!(front.look(Look::default()), Ready);
        assert_eq!(front.status(true), Some(Ready));
    }

    #[test]
    fn signals_rank_report_then_screen_then_title_then_output() {
        let mut front = FrontTracker::default();
        let everything = Look { program: Some(Working), asking: true, title: Some(Idle), printing: false };
        assert_eq!(front.look(everything), Working, "the program's own report wins");
        assert_eq!(front.look(Look { program: None, ..everything }), NeedsYou, "then a choice on screen");
        let title = Look { title: Some(Idle), printing: true, ..Look::default() };
        assert_eq!(front.look(title), Ready, "then the title, over output, and after work it is done");
        assert_eq!(front.look(Look { program: Some(Idle), ..Look::default() }), Ready);
        assert_eq!(front.look(Look { program: Some(Failed), ..Look::default() }), Failed);
    }

    #[test]
    fn leaving_records_done_or_failed_until_the_next_agent() {
        let mut front = FrontTracker::default();
        front.look(Look { title: Some(Working), ..Look::default() });
        assert_eq!(front.left(), Ready);
        assert_eq!(front.status(false), Some(Ready));
        front.started();
        assert_eq!(front.status(false), None);
        front.look(Look::default());
        assert_eq!(front.left(), Idle, "it never worked");
    }

    #[test]
    fn an_exit_code_or_an_error_report_makes_it_failed() {
        let mut front = FrontTracker::default();
        front.look(Look { printing: true, ..Look::default() });
        front.finished(Some(1));
        assert_eq!(front.left(), Failed, "the shell's exit code came first");
        assert_eq!(front.exit_code(), Some(1));

        let mut front = FrontTracker::default();
        front.look(Look { printing: true, ..Look::default() });
        assert_eq!(front.left(), Ready);
        front.finished(Some(2));
        assert_eq!(front.status(false), Some(Failed), "the exit code came just after it left");
        assert_eq!(front.exit_code(), Some(2));
        front.finished(Some(0));
        front.finished(Some(1));
        assert_eq!(front.status(false), Some(Failed), "later commands are not its");

        let mut front = FrontTracker::default();
        front.look(Look { printing: true, ..Look::default() });
        assert_eq!(front.left(), Ready);
        front.finished(Some(0));
        front.finished(Some(1));
        assert_eq!(front.status(false), Some(Ready), "a later failing command is not the agent's");

        let mut front = FrontTracker::default();
        front.look(Look { program: Some(Failed), ..Look::default() });
        assert_eq!(front.left(), Failed, "it reported an error and left");
    }
}
