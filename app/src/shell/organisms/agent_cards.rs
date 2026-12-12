//! Code's Projects as worktree cards (the default layout in View options), after Orca's: each worktree
//! of a project is a card (main first, marked "primary"), with its branch line and, folded or
//! not, the agents working in it: their terminal tabs, one line each (status, the agent's logo,
//! what it is on, its name, how long ago), mail waiting for it, where it came from and the
//! commands it left running. The Task list layout keeps the flat task list, with your messages
//! above it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{App, Context};
use loomfox_agents::jobs::{self, Job, Scan, Subagent};
use loomfox_agents::session::{Tail, TurnClock};

use crate::shell::Shell;
use crate::tabs::OpenTab;
use crate::shell::organisms::terminal_view::Launch;

/// How often the shown sessions' logs are looked at again, off the UI thread.
const JOBS_EVERY: Duration = Duration::from_secs(2);

/// A session as last read off the UI thread: when its row's age counts from (its last
/// finished turn, else its start; Unix seconds) and, for a running Claude Code session, the
/// commands it left running and the subagents it started. Render only reads this.
#[derive(Clone, Default, PartialEq)]
pub(in crate::shell) struct JobsSeen {
    since: Option<u64>,
    jobs: Vec<Job>,
    pub agents: Vec<Subagent>,
}

/// Where the poll keeps reading a session: its records so far, its transcript's scan and the
/// log's length.
struct Reading {
    tail: Tail,
    clock: TurnClock,
    scan: Option<Scan>,
    session_len: u64,
}

/// Reads each of `wanted`'s sessions (with its jobs when asked): its new records, for when it
/// last finished a turn, and, if it grew, the new part of its transcript. Runs off the UI thread.
fn read_sessions(wanted: &HashMap<PathBuf, bool>, readings: &mut HashMap<PathBuf, Reading>) -> HashMap<PathBuf, JobsSeen> {
    readings.retain(|session, _| wanted.contains_key(session));
    let mut seen = HashMap::new();
    for (session, &wants_jobs) in wanted {
        let reading = readings.entry(session.clone()).or_insert_with(|| Reading {
            tail: Tail::new(session),
            clock: TurnClock::default(),
            scan: None,
            session_len: 0,
        });
        for record in reading.tail.poll() {
            reading.clock.feed(&record);
        }
        let (mut jobs, mut agents) = (Vec::new(), Vec::new());
        if wants_jobs {
            let len = std::fs::metadata(session).map_or(0, |meta| meta.len());
            if reading.scan.is_none() || len != reading.session_len {
                reading.session_len = len;
                if let Some(transcript) = jobs::transcript(session)
                    && reading.scan.as_ref().is_none_or(|scan| scan.path() != transcript)
                {
                    reading.scan = Some(Scan::new(&transcript));
                }
            }
            if let Some(scan) = reading.scan.as_mut() {
                jobs = scan.update().to_vec();
                agents = scan.subagents().to_vec();
            }
        }
        seen.insert(session.clone(), JobsSeen { since: reading.clock.since(), jobs, agents });
    }
    seen
}

impl Shell {

    /// Every [`JOBS_EVERY`], reads the sessions the cards last showed, off the UI thread, and
    /// redraws when something changed.
    pub(in crate::shell) fn poll_sessions(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut readings: HashMap<PathBuf, Reading> = HashMap::new();
            let mut wanted: HashMap<PathBuf, bool> = HashMap::new();
            loop {
                cx.background_executor().timer(JOBS_EVERY).await;
                let Ok(shown) = this.update(cx, |this, _| std::mem::take(&mut *this.tasks.jobs_wanted.borrow_mut())) else { return };
                // Nothing drawn since the last look: keep reading what was.
                if !shown.is_empty() {
                    wanted = shown;
                }
                if wanted.is_empty() {
                    continue;
                }
                let asked = wanted.clone();
                let (back, seen) = cx
                    .background_executor()
                    .spawn(async move {
                        let seen = read_sessions(&asked, &mut readings);
                        (readings, seen)
                    })
                    .await;
                readings = back;
                let gone = this.update(cx, |this, cx| {
                    if *this.tasks.jobs.borrow() != seen {
                        *this.tasks.jobs.borrow_mut() = seen;
                        cx.notify();
                    }
                });
                if gone.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Every 1.5s, off the UI thread: which shells have an agent running in front, so their
    /// rows show its logo (and the terminal glyph again once it quits).
    pub(in crate::shell) fn watch_front_agents(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let specs = loomfox_agents::catalog::builtins();
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
                let Ok(shells) = this.update(cx, |this, cx| {
                    this.tab_sets
                        .values()
                        .flat_map(|set| set.tabs())
                        .filter_map(|tab| tab.terminal().cloned())
                        .filter_map(|view| Some((view.read(cx).shell_pid()?, view)))
                        .collect::<Vec<_>>()
                }) else {
                    return;
                };
                let pids: Vec<u32> = shells.iter().map(|(pid, _)| *pid).collect();
                let specs_now = specs.clone();
                let fronts =
                    cx.background_executor().spawn(async move { crate::foreground::agents_in_front(&pids, &specs_now) }).await;
                let _ = this.update(cx, |_, cx| {
                    let mut moved = false;
                    for (pid, view) in shells {
                        let front = fronts.get(&pid).cloned();
                        if view.update(cx, |view, cx| view.set_front_agent(front, cx)) {
                            view.update(cx, |_, cx| cx.notify());
                            moved = true;
                        }
                    }
                    if moved {
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

}

use crate::foreground::{clean_title, is_agent_name};

/// The prompt an agent was started with, when its last argument is one: not an option, and not
/// an option's value.
fn prompt_arg(args: &[String]) -> Option<&str> {
    let prompt = match args {
        [] => None,
        [only] => Some(only),
        [.., before, last] => (!before.starts_with('-')).then_some(last),
    }?;
    (!prompt.starts_with('-') && !prompt.trim().is_empty()).then_some(prompt.as_str())
}

/// What an agent's row reads: the task it's on, else the name you gave its tab, else its
/// conversation's name (the title the agent sets, unless that's only its own name), else the
/// first line of its prompt, else the agent's name (`names[0]`).
fn agent_title(
    task: Option<&str>,
    named: Option<&str>,
    program: Option<&str>,
    names: &[&str],
    prompt: Option<&str>,
    folder: &str,
) -> String {
    let conversation = program.map(clean_title).filter(|title| {
        !title.is_empty() && !names.iter().any(|name| title.eq_ignore_ascii_case(name))
    });
    let prompt = prompt.and_then(|prompt| prompt.lines().map(str::trim).find(|line| !line.is_empty()));
    [task, named, conversation, prompt]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|title| !title.is_empty())
        // Never the agent's own name: its logo already says that.
        .unwrap_or(folder)
        .to_string()
}

impl Shell {
    /// What a tab reads as in the tab bar: the name it was given; a terminal by
    /// [`session_title`] without its task (the header shows that); anything else by its own title.
    pub(in crate::shell) fn tab_bar_title(&self, tab: &OpenTab, path: &Path, cx: &App) -> String {
        let Some(terminal) = tab.terminal().filter(|_| tab.name.is_none()) else { return tab.title(cx) };
        let view = terminal.read(cx);
        // The header above already reads the task's title, so a tab reads its own conversation
        // (or prompt), and the task's title only when it has nothing else.
        let own = session_title(view, None, None, path);
        let folder = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        if own != folder {
            return own;
        }
        let task = view
            .session_path()
            .and_then(|session| self.company_view()?.runs.get(session))
            .and_then(|run| run.title.as_deref());
        session_title(view, task, None, path)
    }
}

/// What a terminal reads as, in its sidebar row and its tab alike: an agent (or a shell with
/// one in front) by [`agent_title`], a plain shell by [`shell_title`].
pub(in crate::shell) fn session_title(view: &crate::shell::organisms::terminal_view::TerminalView, task: Option<&str>, named: Option<&str>, path: &Path) -> String {
    let front = view.front_agent();
    let agent = match view.launch() {
        Launch::Agent(spec) => Some(spec),
        Launch::Shell => front,
    };
    match agent {
        Some(spec) => {
            let folder = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            agent_title(
                task,
                named,
                view.program_title(),
                &[spec.name.as_str(), spec.command.as_str(), spec.id.as_str()],
                prompt_arg(&spec.args),
                &folder,
            )
        }
        None => shell_title(named, view.program_title(), path),
    }
}

/// What a shell's row reads: the name you gave it, else the title its program set (a path's
/// last folder: shells set their folder as the title), else the folder it opened in.
fn shell_title(named: Option<&str>, program: Option<&str>, folder: &Path) -> String {
    if let Some(named) = named.map(str::trim).filter(|named| !named.is_empty()) {
        return named.to_string();
    }
    let folder_name = || folder.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    // An agent's own name left as the title after it quit says nothing a row needs.
    let Some(title) = program.map(clean_title).filter(|title| !title.is_empty() && !is_agent_name(title)) else {
        return folder_name();
    };
    if !title.contains('/') && !title.contains('~') {
        return title.to_string();
    }
    match title.rsplit(['/', ':', ' ']).next().map(str::trim) {
        Some(last) if !last.is_empty() && last != "~" => last.to_string(),
        _ => folder_name(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_read_as_the_task_then_the_tab_then_the_conversation_then_the_prompt() {
        let names = ["Claude Code", "claude", "claude"];
        assert_eq!(agent_title(Some("Add SMS reminders"), Some("mine"), Some("✳ Fixing auth"), &names, Some("hi"), "4-sms"), "Add SMS reminders");
        assert_eq!(agent_title(None, Some("mine"), Some("✳ Fixing auth"), &names, Some("hi"), "4-sms"), "mine");
        assert_eq!(agent_title(None, None, Some("✳ Fixing auth"), &names, Some("hi"), "4-sms"), "Fixing auth");
        assert_eq!(agent_title(None, None, Some("⠂ Claude Code"), &names, Some("\n  Look at the login page\nthen more"), "4-sms"), "Look at the login page");
        assert_eq!(agent_title(None, None, None, &names, None, "4-sms"), "4-sms");
        assert_eq!(agent_title(None, None, Some("✳ Claude Code"), &names, None, "4-sms"), "4-sms");
        assert_eq!(clean_title("✳ \"Quoted\" title"), "\"Quoted\" title");
    }

    #[test]
    fn shells_read_as_their_folder_never_as_shell() {
        let folder = Path::new("/w/work/4-sms");
        assert_eq!(shell_title(Some("server"), Some("zsh"), folder), "server");
        assert_eq!(shell_title(None, None, folder), "4-sms");
        assert_eq!(shell_title(None, Some("~/code/booking"), folder), "booking");
        assert_eq!(shell_title(None, Some("mina@mac: ~/code/booking"), folder), "booking");
        assert_eq!(shell_title(None, Some("mina@mac:~"), folder), "4-sms");
        assert_eq!(shell_title(None, Some("npm run dev"), folder), "npm run dev");
        assert_eq!(shell_title(None, Some("✳ Claude Code"), folder), "4-sms");
    }

    #[test]
    fn a_prompt_is_the_last_argument_only_when_no_option_takes_it() {
        let args = |list: &[&str]| list.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
        assert_eq!(prompt_arg(&args(&["Fix the login"])), Some("Fix the login"));
        assert_eq!(prompt_arg(&args(&["-c", "projects={}", "Fix the login"])), Some("Fix the login"));
        assert_eq!(prompt_arg(&args(&["--model", "opus"])), None);
        assert_eq!(prompt_arg(&args(&["--yolo"])), None);
        assert_eq!(prompt_arg(&[]), None);
    }

    #[test]
    fn status_icons_map_each_state() {
        use loomfox_agents::SessionStatus::*;
        use crate::tokens::brand;
        assert_eq!(crate::shell::status_color(Working), brand::working());
        assert_eq!(crate::shell::status_color(Ready), brand::ready());
        assert_eq!(crate::shell::status_color(Failed), brand::failed());
        assert_eq!(crate::shell::status_color(NeedsYou), brand::fox_orange());
        assert_eq!(crate::shell::status_color(Idle), brand::idle());
        assert_ne!(brand::working(), brand::ready(), "green means done, not working");
    }

    #[test]
    fn spinners_turn_only_where_they_can_be_seen() {
        use gpui::{Bounds, point, px, size};
        let rect = |y: f32, h: f32| Bounds::new(point(px(0.0), px(y)), size(px(200.0), px(h)));
        let screen = rect(0.0, 800.0);
        let list = rect(100.0, 300.0);
        assert!(crate::shell::spin_visible(true, list, screen, rect(150.0, 12.0)));
        // Scrolled out of its list, past the window's edge, or in a window in the background.
        assert!(!crate::shell::spin_visible(true, list, screen, rect(500.0, 12.0)));
        assert!(!crate::shell::spin_visible(true, screen, screen, rect(900.0, 12.0)));
        assert!(!crate::shell::spin_visible(false, list, screen, rect(150.0, 12.0)));
    }
}
