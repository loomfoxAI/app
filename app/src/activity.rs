//! The activity log behind the sidebar's bell: agents that need you, agents that finished a
//! turn, tasks moved to Review, merges that failed and sessions that ended in an error. The
//! newest 200 are kept in the app's own folder (see [`crate::ui_state::state_dir`]).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

const FILE: &str = "activity.json";
/// How many events are kept.
pub const KEEP: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// An agent asks for a person: a permission prompt or a question.
    NeedsYou,
    /// An agent finished its turn.
    Finished,
    /// A task moved to Review.
    Review,
    /// A merge stopped on a conflict or an error.
    MergeFailed,
    /// A session's program ended with an error.
    Failed,
}

/// The inbox's filter chips, as Orca's: All, Needs you, Done, Failed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    NeedsYou,
    Done,
    Failed,
}

impl Filter {
    pub const ALL: [Filter; 4] = [Filter::All, Filter::NeedsYou, Filter::Done, Filter::Failed];

    pub fn label(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::NeedsYou => "Needs you",
            Filter::Done => "Done",
            Filter::Failed => "Failed",
        }
    }

    pub fn shows(self, kind: Kind) -> bool {
        match self {
            Filter::All => true,
            Filter::NeedsYou => kind == Kind::NeedsYou,
            Filter::Done => matches!(kind, Kind::Finished | Kind::Review),
            Filter::Failed => matches!(kind, Kind::MergeFailed | Kind::Failed),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub id: u64,
    /// Unix seconds.
    pub at: i64,
    pub kind: Kind,
    /// The company folder it happened in.
    pub company: String,
    /// The row's folder: a task's, or a project's repository.
    pub path: PathBuf,
    pub project: String,
    /// The task's title, for a task.
    pub task: Option<String>,
    /// A fox id.
    pub fox: Option<String>,
    /// The agent's name ("Claude Code").
    pub agent: Option<String>,
    /// What happened, in a sentence.
    pub text: String,
    #[serde(default)]
    pub read: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Log {
    #[serde(default)]
    pub events: Vec<Event>,
    #[serde(default)]
    pub next_id: u64,
}

impl Log {
    pub fn load() -> Self {
        crate::ui_state::read(FILE)
    }

    pub fn save(&self) {
        crate::ui_state::write(FILE, self)
    }

    /// Adds `event` (its id and time are set here), keeping the newest [`KEEP`].
    pub fn push(&mut self, mut event: Event) {
        self.next_id += 1;
        event.id = self.next_id;
        event.at = now();
        self.events.push(event);
        if self.events.len() > KEEP {
            let extra = self.events.len() - KEEP;
            self.events.drain(..extra);
        }
    }

    pub fn unread(&self, company: &str) -> usize {
        self.events.iter().filter(|event| event.company == company && !event.read).count()
    }

    pub fn mark_read(&mut self, id: u64) {
        if let Some(event) = self.events.iter_mut().find(|event| event.id == id) {
            event.read = true;
        }
    }

    pub fn mark_all_read(&mut self, company: &str) {
        for event in self.events.iter_mut().filter(|event| event.company == company) {
            event.read = true;
        }
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or_default()
}

/// "now", "5m", "2h", "3d", "6w", as the inbox's time column.
pub fn ago(at: i64, now: i64) -> String {
    let seconds = (now - at).max(0);
    match seconds {
        0..60 => "now".into(),
        60..3_600 => format!("{}m", seconds / 60),
        3_600..86_400 => format!("{}h", seconds / 3_600),
        86_400..604_800 => format!("{}d", seconds / 86_400),
        _ => format!("{}w", seconds / 604_800),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(company: &str, kind: Kind) -> Event {
        Event {
            id: 0,
            at: 0,
            kind,
            company: company.into(),
            path: PathBuf::from("/l/booking/work/1-fix-the-calendar"),
            project: "booking".into(),
            task: Some("Fix the booking calendar's time zones".into()),
            fox: Some("ren".into()),
            agent: Some("Claude Code".into()),
            text: "Claude Code needs your permission to run npm test".into(),
            read: false,
        }
    }

    #[test]
    fn the_log_keeps_the_newest_and_counts_unread_per_company() {
        let mut log = Log::default();
        for _ in 0..KEEP + 5 {
            log.push(event("/c/kitsune", Kind::NeedsYou));
        }
        log.push(event("/c/den", Kind::Failed));
        assert_eq!(log.events.len(), KEEP);
        assert_eq!(log.events.last().unwrap().id, KEEP as u64 + 6);
        assert_eq!((log.unread("/c/kitsune"), log.unread("/c/den")), (KEEP - 1, 1));
        let first = log.events[0].id;
        log.mark_read(first);
        assert_eq!(log.unread("/c/kitsune"), KEEP - 2);
        log.mark_all_read("/c/kitsune");
        assert_eq!((log.unread("/c/kitsune"), log.unread("/c/den")), (0, 1));
    }

    #[test]
    fn filters_and_times_read_like_the_inbox() {
        assert!(Filter::Done.shows(Kind::Review) && Filter::Done.shows(Kind::Finished));
        assert!(Filter::Failed.shows(Kind::MergeFailed) && !Filter::Failed.shows(Kind::NeedsYou));
        assert_eq!([ago(100, 130), ago(0, 300), ago(0, 7_200), ago(0, 172_800)], ["now", "5m", "2h", "2d"]);
    }
}
