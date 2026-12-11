//! Where a task stands, from the task and its agent sessions: the one answer every surface
//! (Business mode's Home, tasks and worker cards, Code mode's cards and rows) shows, so none of
//! them guesses and none disagrees.
//!
//! [`derive`] reads only facts: the task's status, its latest session file (what the agent's
//! hooks last said, whether the program exited and how), whether the session host still runs
//! that program, the background jobs its transcript left open, and the clock. [`TaskState::face`]
//! is the one mapping from a state to its label, tone and the two questions every count asks:
//! does it need you, and is something running.
//!
//! A turn that ended without `loomfox done` is [`TaskState::StoppedNoReport`], not still in
//! progress; a program that is gone without saying so (a crash, a kill, the app or host
//! restarting) is [`TaskState::Interrupted`]; working evidence older than [`STALE_AFTER`] says
//! only when it last heard ("No update in 1h"), never that it still works.

use crate::task::TaskStatus;
use crate::usage::Session;

/// Working evidence older than this no longer says the agent works.
pub const STALE_AFTER: u64 = 30 * 60;
/// A task in progress with no agent session on it and no change for this long: no update.
pub const QUIET_TASK_AFTER: u64 = 2 * 60 * 60;
/// An agent that started but hasn't taken its first turn yet, for at most this long.
const STARTING_FOR: u64 = 5 * 60;

/// What the session host says of a session's program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Liveness {
    /// The host runs it.
    Alive,
    /// The host answered and doesn't run it.
    Gone,
    /// No answer from the host (yet): only the session file counts.
    Unknown,
}

/// A task's session, as [`derive`] reads it.
#[derive(Clone, Debug)]
pub struct SessionFacts<'a> {
    pub session: &'a Session,
    pub liveness: Liveness,
    /// Background commands its agent left running (Claude Code's `run_in_background` jobs).
    pub open_jobs: Vec<String>,
}

/// Where a task stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskState {
    /// Not started: no session yet, or none since it went back to the queue.
    Queued,
    /// In progress with no agent session on it (someone works on it by hand).
    NoSession,
    /// The agent is working; `detail` is what its hooks last said.
    Working { detail: Option<String> },
    /// The agent asks: a choice, or permission for a tool.
    NeedsYou { question: String, since: u64 },
    /// Its turn ended (or its program exited cleanly) and no report came: `loomfox done` was
    /// never run.
    StoppedNoReport { since: u64, last_message: Option<String> },
    /// Its turn ended and the commands it left in the background still run.
    Monitoring { commands: Vec<String> },
    /// The agent said its turn failed, or its program exited with an error.
    Failed { why: String, since: u64 },
    /// Its program is gone mid-work: killed, crashed, or the app or host restarted. Nothing
    /// resumes it yet: its terminal is where to start it again.
    Interrupted { since: u64 },
    /// Working evidence is old (`after_restart`: from before this app started, not heard from
    /// since). Only the last fact is told.
    Unverified { since: u64, after_restart: bool },
    /// A report arrived; it waits for review.
    Review,
    /// Done or discarded.
    Done,
}

/// The kinds of [`TaskState`], so tests can hold every one to a label and a classification.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Queued,
    NoSession,
    Working,
    NeedsYou,
    StoppedNoReport,
    Monitoring,
    Failed,
    Interrupted,
    Unverified,
    Review,
    Done,
}

impl Kind {
    pub const ALL: [Kind; 11] = [
        Kind::Queued,
        Kind::NoSession,
        Kind::Working,
        Kind::NeedsYou,
        Kind::StoppedNoReport,
        Kind::Monitoring,
        Kind::Failed,
        Kind::Interrupted,
        Kind::Unverified,
        Kind::Review,
        Kind::Done,
    ];
}

/// How a state is drawn: each surface picks its colour from this, never from the state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Something runs.
    Live,
    /// A person has to act.
    Attention,
    /// It went wrong.
    Failed,
    /// A report waits for review.
    Review,
    /// Nothing happens and nothing is wrong.
    Quiet,
    /// Finished.
    Finished,
}

/// What a person can do from a state's row, in the order shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Answer the agent's question in its terminal.
    Answer,
    /// Write to the agent: its next turn.
    Reply,
    /// Look at the work so far.
    Review,
    /// Finish the task as `loomfox done` would, with what there is.
    MarkDone,
    /// Bring the session's terminal up (for an interrupted one: where to start it again).
    OpenTerminal,
    /// End the agent's session (a row's one button while it works).
    Stop,
    /// Look in on a task that went quiet: its terminal, else its page.
    CheckIn,
}

/// The word on a task's badge and in the Tasks counts, for a state that holds the task up.
/// "blocked" is not one of them: that is the task's own front matter (`blocked`, `deps`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Badge {
    NeedsYou,
    Interrupted,
    Failed,
}

impl Badge {
    pub fn word(self) -> &'static str {
        match self {
            Badge::NeedsYou => "needs you",
            Badge::Interrupted => "interrupted",
            Badge::Failed => "failed",
        }
    }

    /// "1 needs you", "2 need you", "2 failed".
    pub fn counted(self, n: usize) -> String {
        match self {
            Badge::NeedsYou if n != 1 => format!("{n} need you"),
            badge => format!("{n} {}", badge.word()),
        }
    }

    pub fn tone(self) -> Tone {
        match self {
            Badge::NeedsYou | Badge::Interrupted => Tone::Attention,
            Badge::Failed => Tone::Failed,
        }
    }
}

/// A state as every surface shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Face {
    /// "Working", "Needs you: Allow Bash?", "Stopped without reporting", "No update in 1h", …
    pub label: String,
    pub tone: Tone,
    /// Belongs in Needs you.
    pub needs_you: bool,
    /// An agent's program is on it: counted in "N running".
    pub running: bool,
    pub actions: &'static [Action],
    /// What its task's badge says, when the state holds the task up.
    pub badge: Option<Badge>,
}

impl TaskState {
    pub fn kind(&self) -> Kind {
        match self {
            TaskState::Queued => Kind::Queued,
            TaskState::NoSession => Kind::NoSession,
            TaskState::Working { .. } => Kind::Working,
            TaskState::NeedsYou { .. } => Kind::NeedsYou,
            TaskState::StoppedNoReport { .. } => Kind::StoppedNoReport,
            TaskState::Monitoring { .. } => Kind::Monitoring,
            TaskState::Failed { .. } => Kind::Failed,
            TaskState::Interrupted { .. } => Kind::Interrupted,
            TaskState::Unverified { .. } => Kind::Unverified,
            TaskState::Review => Kind::Review,
            TaskState::Done => Kind::Done,
        }
    }

    /// The state's name, as its badge says it: one of the eleven every surface shows.
    pub fn name(&self) -> &'static str {
        match self {
            TaskState::Queued => "Queued",
            TaskState::NoSession => "No agent",
            TaskState::Working { .. } => "Working",
            TaskState::Monitoring { .. } => "Monitoring",
            TaskState::Unverified { after_restart: false, .. } => "No update",
            TaskState::Unverified { after_restart: true, .. } => "After restart",
            TaskState::NeedsYou { .. } => "Needs you",
            TaskState::StoppedNoReport { .. } => "Stopped without reporting",
            TaskState::Interrupted { .. } => "Interrupted",
            TaskState::Failed { .. } => "Failed",
            TaskState::Review => "In review",
            TaskState::Done => "Done",
        }
    }

    /// The one button a task's row shows: Stop while its agent works, Check in once it went
    /// quiet, else the first of [`Face::actions`]. None when there is nothing to do.
    pub fn row_action(&self, now: u64) -> Option<Action> {
        let face = self.face(now);
        if face.running && !face.needs_you {
            return Some(if face.tone == Tone::Live { Action::Stop } else { Action::CheckIn });
        }
        face.actions.first().copied()
    }

    /// The one mapping from a state to what is shown and counted.
    pub fn face(&self, now: u64) -> Face {
        use Action::*;
        let face = |label: String, tone, needs_you, running, actions| Face { label, tone, needs_you, running, actions, badge: None };
        let badge = match self {
            TaskState::NeedsYou { .. } | TaskState::StoppedNoReport { .. } => Some(Badge::NeedsYou),
            TaskState::Interrupted { .. } => Some(Badge::Interrupted),
            TaskState::Failed { .. } => Some(Badge::Failed),
            _ => None,
        };
        let face = match self {
            TaskState::Queued => face("Queued".into(), Tone::Quiet, false, false, &[]),
            TaskState::NoSession => face("No agent on it".into(), Tone::Quiet, false, false, &[]),
            TaskState::Working { .. } => face("Working".into(), Tone::Live, false, true, &[OpenTerminal]),
            TaskState::NeedsYou { question, .. } => {
                let label = if question.is_empty() { "Needs you".to_string() } else { format!("Needs you: {question}") };
                face(label, Tone::Attention, true, true, &[Answer, OpenTerminal])
            },
            TaskState::StoppedNoReport { .. } => {
                face("Stopped without reporting".into(), Tone::Attention, true, false, &[Reply, Review, MarkDone])
            },
            TaskState::Monitoring { commands } => {
                let label = match commands.as_slice() {
                    [one] => format!("Monitoring: {one}"),
                    many => format!("Monitoring {} background jobs", many.len()),
                };
                face(label, Tone::Live, false, true, &[OpenTerminal, Review])
            },
            TaskState::Failed { why, .. } => face(format!("Failed: {why}"), Tone::Failed, true, false, &[Reply, OpenTerminal]),
            TaskState::Interrupted { since } => face(
                format!("Interrupted {}", crate::time::ago(*since, now)),
                Tone::Attention,
                true,
                false,
                &[OpenTerminal, Review],
            ),
            TaskState::Unverified { since, after_restart: true } => {
                face(format!("Working {}, after restart", crate::time::ago(*since, now)), Tone::Quiet, false, true, &[OpenTerminal])
            },
            TaskState::Unverified { since, after_restart: false } => face(
                format!("No update in {}", crate::time::age(*since, now)),
                Tone::Quiet,
                false,
                true,
                &[OpenTerminal],
            ),
            TaskState::Review => face("In review".into(), Tone::Review, false, false, &[Review]),
            TaskState::Done => face("Done".into(), Tone::Finished, false, false, &[]),
        };
        Face { badge, ..face }
    }
}

/// Where a task stands. `sessions`: the task's sessions in any order (the latest started one
/// counts); `app_started`: when this app started (Unix seconds), so evidence from before it is
/// told as such.
pub fn derive(status: TaskStatus, sessions: &[SessionFacts], app_started: u64, now: u64) -> TaskState {
    match status {
        TaskStatus::Done | TaskStatus::Discarded => return TaskState::Done,
        TaskStatus::Review => return TaskState::Review,
        TaskStatus::Todo | TaskStatus::Doing => {},
    }
    let Some(facts) = sessions.iter().max_by_key(|facts| (facts.session.started, facts.session.last)) else {
        return if status == TaskStatus::Doing { TaskState::NoSession } else { TaskState::Queued };
    };
    let state = session_state(facts, app_started, now);
    // Sent back to the queue: a session that is over no longer speaks for it.
    if status == TaskStatus::Todo && !state.face(now).running {
        return TaskState::Queued;
    }
    state
}

/// [`derive`] for a task as listed: `updated` is when the task itself last changed (Unix
/// seconds, 0 if unknown). One in progress with no session on it that hasn't changed for
/// [`QUIET_TASK_AFTER`] says only when it was last heard of.
pub fn for_task(status: TaskStatus, sessions: &[SessionFacts], updated: u64, app_started: u64, now: u64) -> TaskState {
    match derive(status, sessions, app_started, now) {
        TaskState::NoSession if updated > 0 && now.saturating_sub(updated) >= QUIET_TASK_AFTER => {
            TaskState::Unverified { since: updated, after_restart: false }
        },
        state => state,
    }
}

fn session_state(facts: &SessionFacts, app_started: u64, now: u64) -> TaskState {
    let session = facts.session;
    let since = session.last;
    let status = session.status.as_deref();
    // A hook with nothing to say writes its event's name ("Stop", "UserPromptSubmit"): no words.
    let detail = session
        .detail
        .clone()
        .filter(|detail| !detail.is_empty() && !detail.chars().all(|ch| ch.is_ascii_alphabetic()));
    let turn_ended = matches!(status, Some("ready") | Some("idle"));
    let failed = |why: Option<String>| TaskState::Failed { why: why.unwrap_or_else(|| "the agent's turn failed".into()), since };
    if session.exited {
        return match session.exit_code {
            Some(0) => TaskState::StoppedNoReport { since, last_message: detail },
            Some(code) => failed(Some(format!("exited with code {code}"))),
            None if status == Some("failed") => failed(detail),
            // A signal after the turn ended (its tab closed): it stopped, it wasn't cut off.
            None if turn_ended => TaskState::StoppedNoReport { since, last_message: detail },
            None => TaskState::Interrupted { since },
        };
    }
    if status == Some("failed") {
        return failed(detail);
    }
    if facts.liveness == Liveness::Gone {
        return if turn_ended { TaskState::StoppedNoReport { since, last_message: detail } } else { TaskState::Interrupted { since } };
    }
    let age = now.saturating_sub(since);
    match status {
        Some("needs_you") => TaskState::NeedsYou { question: detail.unwrap_or_default(), since },
        Some("ready") | Some("idle") if !facts.open_jobs.is_empty() => TaskState::Monitoring { commands: facts.open_jobs.clone() },
        // Started, before its first turn.
        Some("idle") if age < STARTING_FOR && session.started >= session.last.saturating_sub(STARTING_FOR) => {
            TaskState::Working { detail: Some("Starting".into()) }
        },
        Some("ready") | Some("idle") => TaskState::StoppedNoReport { since, last_message: detail },
        // Working, or no hooks to say: evidence counts only while it is fresh and from this run.
        _ => {
            let restored = since < app_started && facts.liveness != Liveness::Alive;
            if restored {
                TaskState::Unverified { since, after_restart: true }
            } else if age >= STALE_AFTER {
                TaskState::Unverified { since, after_restart: false }
            } else {
                TaskState::Working { detail }
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;
    const HOUR: u64 = 3600;

    fn session(status: Option<&str>, last_ago: u64) -> Session {
        Session {
            id: "2026-12-10-090000-0e".into(),
            agent: "claude".into(),
            task: Some("1-bright-heron".into()),
            started: NOW - 2 * HOUR,
            last: NOW - last_ago,
            status: status.map(str::to_string),
            ..Session::default()
        }
    }

    fn facts(session: &Session, liveness: Liveness) -> SessionFacts<'_> {
        SessionFacts { session, liveness, open_jobs: Vec::new() }
    }

    fn state(session: &Session, liveness: Liveness) -> TaskState {
        derive(TaskStatus::Doing, &[facts(session, liveness)], NOW - 3 * HOUR, NOW)
    }

    #[test]
    fn every_state_has_a_label_and_a_place_in_the_counts() {
        let examples = [
            TaskState::Queued,
            TaskState::NoSession,
            TaskState::Working { detail: None },
            TaskState::NeedsYou { question: "Allow Bash?".into(), since: NOW },
            TaskState::StoppedNoReport { since: NOW, last_message: None },
            TaskState::Monitoring { commands: vec!["npm run dev".into()] },
            TaskState::Failed { why: "rate limited".into(), since: NOW },
            TaskState::Interrupted { since: NOW - HOUR },
            TaskState::Unverified { since: NOW - HOUR, after_restart: false },
            TaskState::Review,
            TaskState::Done,
        ];
        for kind in Kind::ALL {
            assert!(examples.iter().any(|state| state.kind() == kind), "no example of {kind:?}");
        }
        for state in &examples {
            let face = state.face(NOW);
            assert!(!face.label.is_empty(), "{state:?}");
            // Needing you and running are both answered; nothing that needs you is hidden as quiet.
            if face.needs_you {
                assert!(matches!(face.tone, Tone::Attention | Tone::Failed), "{state:?}");
                assert!(!face.actions.is_empty(), "{state:?} needs you but offers nothing");
            }
            assert!(!face.label.to_lowercase().contains("unverifiable"), "{}", face.label);
            // A state that needs you holds its task up, and its badge says so in the same tone.
            assert_eq!(face.needs_you, face.badge.is_some(), "{state:?}");
            if let Some(badge) = face.badge {
                assert_eq!(badge.tone(), face.tone, "{state:?}");
                assert_ne!(badge.word(), "blocked");
            }
        }
        let badge = |state: &TaskState| state.face(NOW).badge;
        assert_eq!(badge(&examples[3]), Some(Badge::NeedsYou));
        assert_eq!(badge(&examples[4]), Some(Badge::NeedsYou));
        assert_eq!(badge(&examples[6]), Some(Badge::Failed));
        assert_eq!(badge(&examples[7]), Some(Badge::Interrupted));
        assert_eq!(Badge::NeedsYou.counted(1), "1 needs you");
        assert_eq!(Badge::NeedsYou.counted(2), "2 need you");
        assert_eq!(Badge::Failed.counted(2), "2 failed");
    }

    /// The screenshot: the task is doing, its Claude session ended its turn an hour ago and no
    /// report came. Not "in progress", not dropped: stopped without reporting, in Needs you.
    #[test]
    fn a_turn_that_ended_without_a_report_needs_you() {
        let quiet = session(Some("ready"), HOUR);
        let stopped = state(&quiet, Liveness::Alive);
        assert_eq!(stopped, TaskState::StoppedNoReport { since: NOW - HOUR, last_message: None });
        let mut said = session(Some("ready"), HOUR);
        said.detail = Some("Stop".into());
        assert_eq!(state(&said, Liveness::Alive), stopped, "an event's name is no message");
        said.detail = Some("The tests pass; the PR is open.".into());
        assert!(matches!(state(&said, Liveness::Alive), TaskState::StoppedNoReport { last_message: Some(_), .. }));
        let face = stopped.face(NOW);
        assert!(face.needs_you && !face.running);
        assert_eq!(face.label, "Stopped without reporting");
        assert_eq!(face.actions, &[Action::Reply, Action::Review, Action::MarkDone]);
        // The same after the app restarted, before the host answered, or with the program gone.
        assert_eq!(state(&quiet, Liveness::Unknown).kind(), Kind::StoppedNoReport);
        assert_eq!(state(&quiet, Liveness::Gone).kind(), Kind::StoppedNoReport);
        // A clean exit without a report too.
        let mut exited = session(Some("working"), HOUR);
        exited.exited = true;
        exited.exit_code = Some(0);
        assert_eq!(state(&exited, Liveness::Gone).kind(), Kind::StoppedNoReport);
    }

    #[test]
    fn every_state_has_one_name_and_one_row_button() {
        let names = [
            (TaskState::Queued, "Queued", None),
            (TaskState::Working { detail: None }, "Working", Some(Action::Stop)),
            (TaskState::Monitoring { commands: vec!["npm run dev".into()] }, "Monitoring", Some(Action::Stop)),
            (TaskState::Unverified { since: NOW - HOUR, after_restart: false }, "No update", Some(Action::CheckIn)),
            (TaskState::Unverified { since: NOW - HOUR, after_restart: true }, "After restart", Some(Action::CheckIn)),
            (TaskState::NeedsYou { question: "Which tone?".into(), since: NOW }, "Needs you", Some(Action::Answer)),
            (TaskState::StoppedNoReport { since: NOW, last_message: None }, "Stopped without reporting", Some(Action::Reply)),
            (TaskState::Interrupted { since: NOW }, "Interrupted", Some(Action::OpenTerminal)),
            (TaskState::Failed { why: "exit 1".into(), since: NOW }, "Failed", Some(Action::Reply)),
            (TaskState::Review, "In review", Some(Action::Review)),
            (TaskState::Done, "Done", None),
        ];
        for (state, name, action) in &names {
            assert_eq!(state.name(), *name);
            assert_eq!(state.row_action(NOW), *action, "{state:?}");
            // A state that needs you offers the same first button in its row as in Needs you.
            let face = state.face(NOW);
            if face.needs_you {
                assert_eq!(state.row_action(NOW), face.actions.first().copied());
            }
        }
        let distinct: std::collections::HashSet<&str> = names.iter().map(|(state, _, _)| state.name()).collect();
        assert_eq!(distinct.len(), names.len());
        assert_eq!(TaskState::Review.face(NOW).tone, Tone::Review);
    }

    #[test]
    fn a_task_in_progress_with_no_session_and_no_change_has_no_update() {
        let quiet = for_task(TaskStatus::Doing, &[], NOW - 3 * HOUR, 0, NOW);
        assert_eq!(quiet, TaskState::Unverified { since: NOW - 3 * HOUR, after_restart: false });
        assert_eq!(quiet.face(NOW).label, "No update in 3h");
        assert_eq!(for_task(TaskStatus::Doing, &[], NOW - 10 * 60, 0, NOW), TaskState::NoSession);
        assert_eq!(for_task(TaskStatus::Doing, &[], 0, 0, NOW), TaskState::NoSession);
        assert_eq!(for_task(TaskStatus::Todo, &[], NOW - 3 * HOUR, 0, NOW), TaskState::Queued);
        // A session speaks for the task, however old the task's own change.
        let working = session(Some("working"), 60);
        assert_eq!(for_task(TaskStatus::Doing, &[facts(&working, Liveness::Alive)], NOW - 5 * HOUR, 0, NOW).kind(), Kind::Working);
    }

    #[test]
    fn a_question_needs_you_with_its_text() {
        let mut asking = session(Some("needs_you"), 10 * 60);
        asking.detail = Some("Which database: Postgres or SQLite?".into());
        let state = state(&asking, Liveness::Alive);
        let face = state.face(NOW);
        assert_eq!(face.label, "Needs you: Which database: Postgres or SQLite?");
        assert!(face.needs_you && face.running);
        assert_eq!(face.actions, &[Action::Answer, Action::OpenTerminal]);
    }

    #[test]
    fn a_program_gone_mid_work_is_interrupted() {
        let working = session(Some("working"), 2 * 60);
        // The host restarted, crashed or the program was killed without an exit line.
        assert_eq!(state(&working, Liveness::Gone), TaskState::Interrupted { since: NOW - 2 * 60 });
        // Ended by a signal mid-turn.
        let mut killed = session(Some("working"), 2 * 60);
        killed.exited = true;
        assert_eq!(state(&killed, Liveness::Unknown).kind(), Kind::Interrupted);
        let face = state(&killed, Liveness::Unknown).face(NOW);
        assert!(face.needs_you && !face.running);
        assert_eq!(face.actions, &[Action::OpenTerminal, Action::Review]);
    }

    #[test]
    fn failures_say_why() {
        let mut failed = session(Some("failed"), 60);
        failed.detail = Some("API rate limit".into());
        assert_eq!(state(&failed, Liveness::Alive).face(NOW).label, "Failed: API rate limit");
        let mut crashed = session(Some("working"), 60);
        crashed.exited = true;
        crashed.exit_code = Some(2);
        assert_eq!(state(&crashed, Liveness::Gone).face(NOW).label, "Failed: exited with code 2");
    }

    #[test]
    fn background_jobs_after_the_turn_are_monitoring() {
        let quiet = session(Some("ready"), HOUR);
        let facts = SessionFacts { session: &quiet, liveness: Liveness::Alive, open_jobs: vec!["npm run dev".into()] };
        let state = derive(TaskStatus::Doing, &[facts], NOW - 3 * HOUR, NOW);
        let face = state.face(NOW);
        assert_eq!(face.label, "Monitoring: npm run dev");
        assert!(face.running && !face.needs_you);
    }

    #[test]
    fn old_evidence_tells_only_when_it_was_heard() {
        let working = session(Some("working"), HOUR);
        let face = state(&working, Liveness::Alive).face(NOW);
        assert_eq!(face.label, "No update in 1h");
        assert!(face.running && !face.needs_you);
        assert_eq!(state(&session(Some("working"), 60), Liveness::Alive), TaskState::Working { detail: None });
        // From before this app started and not heard from since: the last fact, after restart.
        let before = session(Some("working"), 60);
        let restarted = derive(TaskStatus::Doing, &[facts(&before, Liveness::Unknown)], NOW, NOW);
        assert_eq!(restarted.face(NOW).label, "Working 1m ago, after restart");
        assert_ne!(restarted.kind(), Kind::Working);
        // The host confirms it runs: fresh evidence counts again.
        assert_eq!(derive(TaskStatus::Doing, &[facts(&before, Liveness::Alive)], NOW, NOW).kind(), Kind::Working);
    }

    #[test]
    fn the_task_status_comes_first_and_the_latest_session_counts() {
        let quiet = session(Some("ready"), HOUR);
        assert_eq!(derive(TaskStatus::Review, &[facts(&quiet, Liveness::Alive)], 0, NOW), TaskState::Review);
        assert_eq!(derive(TaskStatus::Done, &[], 0, NOW), TaskState::Done);
        assert_eq!(derive(TaskStatus::Todo, &[], 0, NOW), TaskState::Queued);
        assert_eq!(derive(TaskStatus::Doing, &[], 0, NOW), TaskState::NoSession);
        // Back in the queue, an old session no longer speaks for it.
        assert_eq!(derive(TaskStatus::Todo, &[facts(&quiet, Liveness::Alive)], 0, NOW), TaskState::Queued);
        let mut newer = session(Some("working"), 60);
        newer.started = NOW - 120;
        let both = [facts(&quiet, Liveness::Alive), facts(&newer, Liveness::Alive)];
        assert_eq!(derive(TaskStatus::Doing, &both, 0, NOW).kind(), Kind::Working);
        // Just started, before its first turn.
        let mut starting = session(Some("idle"), 30);
        starting.started = NOW - 30;
        assert_eq!(derive(TaskStatus::Doing, &[facts(&starting, Liveness::Alive)], 0, NOW).face(NOW).label, "Working");
    }
}
