//! Code's Projects as worktree cards (the default layout in View options), after Orca's: each worktree
//! of a project is a card (main first, marked "primary"), with its branch line and, folded or
//! not, the agents working in it: their terminal tabs, one line each (status, the agent's logo,
//! what it is on, its name, how long ago), mail waiting for it, where it came from and the
//! commands it left running. The Task list layout keeps the flat task list, with your messages
//! above it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{Animation, AnimationExt, AnyElement, App, Context, FontWeight, SharedString, div, prelude::*, px, relative};
use loomfox_agents::jobs::{self, Job, Scan};
use loomfox_agents::SessionStatus;
use loomfox_agents::session::{Tail, TurnClock};
use loomfox_core::task::TaskStatus;

use crate::shell::Shell;
use crate::shell::atoms::changes;
use crate::ui::motion;
use crate::shell::templates::companies::{Need, NeedParts};
use crate::shell::molecules::foxes::fox_badge;
use crate::shell::templates::companies::probed_wide as wide;
use crate::shell::pages::onboarding::probed;
use crate::tokens::brand;
use crate::data::WorktreeRow;
use crate::tokens::icons::{CHEVRON_DOWN, CHEVRON_RIGHT, MAIL, SQUARE_TERMINAL, icon};
use crate::panes::PaneId;
use crate::tabs::OpenTab;
use crate::shell::organisms::terminal_view::Launch;
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};

/// How often the shown sessions' logs are looked at again, off the UI thread.
const JOBS_EVERY: Duration = Duration::from_secs(2);
const FACE: f32 = 22.0;
/// An agent row: its height and its logo's size; the lines under it start under its title.
const ROW: f32 = 24.0;
const LOGO: f32 = 13.0;
const INDENT: f32 = 42.0;
/// The title keeps this much before the agent's name gives way.
const TITLE_MIN: f32 = 110.0;
/// The face of whose session it is, the logo's height and a little more.
const ROW_FACE: f32 = 14.0;
/// Where the face sits: right after the logo, or at the end before the age.
const FACE_AFTER_LOGO: bool = false;

/// A session as last read off the UI thread: when its row's age counts from (its last
/// finished turn, else its start; Unix seconds) and, for a running Claude Code session, the
/// commands it left running. Render only reads this.
#[derive(Clone, Default, PartialEq)]
pub(in crate::shell) struct JobsSeen {
    since: Option<u64>,
    jobs: Vec<Job>,
}

/// Where the poll keeps reading a session: its records so far, its transcript's scan and the
/// log's length.
struct Reading {
    tail: Tail,
    clock: TurnClock,
    scan: Option<Scan>,
    session_len: u64,
}

/// An agent in a card: one of the worktree's terminal tabs, and where it sits.
struct AgentTab {
    pane: PaneId,
    ix: usize,
    tab: OpenTab,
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
        let mut jobs = Vec::new();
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
            }
        }
        seen.insert(session.clone(), JobsSeen { since: reading.clock.since(), jobs });
    }
    seen
}

/// A card's place: main, then workers' own folders, then tasks Doing, Review, To do, Done.
fn rank(row: &WorktreeRow) -> (u8, u32) {
    match &row.task {
        None if row.fox.is_none() => (0, 0),
        None => (1, 0),
        Some(task) => {
            let status = match task.status {
                TaskStatus::Doing => 2,
                TaskStatus::Review => 3,
                TaskStatus::Todo => 4,
                _ => 5,
            };
            (status, task.n.unwrap_or(u32::MAX))
        },
    }
}

fn mail_badge(count: impl IntoElement, probe: String) -> AnyElement {
    probed(
        probe,
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(2.0))
            .px(px(4.0))
            .rounded(px(7.0))
            .bg(brand::apricot())
            .text_color(gpui::black())
            .text_size(px(10.0))
            .font_weight(FontWeight::SEMIBOLD)
            .child(icon(MAIL).size(px(10.0)).text_color(gpui::black()))
            .child(count),
    )
}

fn unread_dot() -> gpui::Div {
    div().flex_none().size(px(7.0)).rounded_full().bg(brand::fox_orange())
}

impl Shell {
    /// A worktree's agents: its terminal tabs, pane by pane.
    fn agent_tabs(&self, path: &Path) -> Vec<AgentTab> {
        let Some(layout) = self.tab_sets.get(path) else { return Vec::new() };
        layout
            .order()
            .into_iter()
            .filter_map(|pane| Some((pane, layout.pane(pane)?)))
            .flat_map(|(pane, tabs)| {
                tabs.tabs.iter().enumerate().filter(|(_, tab)| tab.terminal().is_some()).map(move |(ix, tab)| AgentTab {
                    pane,
                    ix,
                    tab: tab.clone(),
                })
            })
            .collect()
    }

    /// What was last read of `session` (its jobs only if `wants_jobs`), and asks the poll to
    /// keep reading it. No file is touched here.
    fn session_seen(&self, session: &Path, wants_jobs: bool) -> JobsSeen {
        self.tasks.jobs_wanted.borrow_mut().insert(session.to_path_buf(), wants_jobs);
        let mut seen = self.tasks.jobs.borrow().get(session).cloned().unwrap_or_default();
        if !wants_jobs {
            seen.jobs.clear();
        }
        seen
    }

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

    /// Project `project`'s worktrees as cards (none while the project is folded).
    pub(in crate::shell) fn worktree_cards(&self, project: usize, theme: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(company) = self.company_view() else { return Vec::new() };
        let ui = self.company_ui();
        let Some(view) = company.projects.get(project) else { return Vec::new() };
        if ui.collapsed_projects.contains(&view.id) {
            return Vec::new();
        }
        let options = self.view_options();
        let hide_outside = ui.hide_outside.contains(&view.id);
        let show_archived = ui.show_archived.contains(&view.id);
        let archived = |row: &WorktreeRow| row.task.as_ref().is_some_and(|task| task.archived);
        let mut rows: Vec<&WorktreeRow> = company
            .rows
            .iter()
            // Archived ones (no folder) only when the project's menu shows them, last.
            .filter(|row| row.project == project && (if archived(row) { show_archived } else { row.exists }))
            .filter(|row| (row.task.is_none() && row.fox.is_none()) || crate::shell::organisms::workers::shown(&options, row))
            .filter(|row| !row.task.as_ref().is_some_and(|task| options.hide_legacy && task.legacy))
            .filter(|row| !(hide_outside && crate::shell::organisms::tasks::made_outside(row)))
            .collect();
        rows.sort_by_key(|row| (archived(row), rank(row)));
        // The first listed project's main card starts open; every other starts folded.
        let first = self.listed_projects().first() == Some(&project);
        rows.into_iter()
            .enumerate()
            .map(|(k, row)| self.worktree_card(project, k, row, first && k == 0, theme, cx))
            .collect()
    }

    fn worktree_card(
        &self,
        project: usize,
        k: usize,
        row: &WorktreeRow,
        default_open: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(company) = self.company_view() else { return div().into_any_element() };
        let path = row.path.clone();
        let selected = self.selected.as_ref() == Some(&path);
        let status = self.worktree_status(&path, cx);
        // Its mark: a tab at work or asking says so first, then its task's state, then its
        // status; a card of no task with nothing on keeps its plain dot.
        let glyph = {
            use crate::shell::atoms::glyphs::Glyph;
            let now = loomfox_core::time::now_secs();
            match status {
                SessionStatus::Working if self.has_tab_status(&path, SessionStatus::Working, cx) => Some(Glyph::Working),
                SessionStatus::NeedsYou if self.has_tab_status(&path, SessionStatus::NeedsYou, cx) => Some(Glyph::NeedsYou),
                _ => self
                    .task_run(&path)
                    .map(|run| Glyph::of(&run.state))
                    .or_else(|| row.task.as_ref().map(|task| Glyph::of(&loomfox_core::task_state::derive(task.status, &[], 0, now))))
                    .or(match status {
                        SessionStatus::Working => Some(Glyph::Working),
                        SessionStatus::NeedsYou => Some(Glyph::NeedsYou),
                        SessionStatus::Failed => Some(Glyph::Failed),
                        _ => None,
                    }),
            }
        };
        let main = row.task.is_none() && row.fox.is_none();
        let detached = company.projects.get(project).is_some_and(|view| view.detached.is_some());
        let name = match (&row.task, &row.fox) {
            (Some(task), _) => task.title.clone(),
            (None, Some(fox)) => company.fox_name(fox),
            (None, None) => row.label.clone(),
        };
        let git = self.git.get(&path);
        let branch = git.and_then(|status| status.branch.clone()).unwrap_or_else(|| row.label.clone());
        let summary = if row.task.is_some() { crate::shell::organisms::tasks::git_line(self, row) } else { git.map(|status| status.summary()).unwrap_or_default() };
        let sub = match summary.as_str() {
            "" | "clean" => branch,
            summary => format!("{branch} · {summary}"),
        };
        let agents = self.agent_tabs(&path);
        let open = self.tasks.cards.get(&path).copied().unwrap_or(default_open);
        let count = match agents.len() {
            0 => "No agents".to_string(),
            1 => "1 agent".to_string(),
            n => format!("{n} agents"),
        };
        let header = {
            let path = path.clone();
            div()
                .id(("card-head", project * 1000 + k))
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(7.0))
                .px_1()
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| this.select_worktree(Some(path.clone()), window, cx)))
                .child({
                    match glyph {
                        Some(glyph) => probed(
                            format!("card-mark-{project}-{k}-{}", glyph.name()),
                            crate::shell::glyph_mark(glyph, 14.0, format!("card-{project}-{k}"), theme, cx),
                        ),
                        None => probed(
                            format!("card-mark-{project}-{k}-dot"),
                            div()
                                .flex_none()
                                .size(px(14.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(div().size(px(8.0)).rounded_full().bg(crate::shell::status_color(status))),
                        ),
                    }
                })
                .child(div().flex_shrink(1.0).min_w_0().truncate().text_sm().font_weight(FontWeight::SEMIBOLD).child(name))
                .when(main && !detached, |this| {
                    this.child(
                        div()
                            .flex_none()
                            .px(px(6.0))
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(theme.border)
                            .text_size(px(10.5))
                            .text_color(theme.muted_foreground)
                            .child("primary"),
                    )
                })
        };
        let fold = {
            let path = path.clone();
            div()
                .id(("card-fold", project * 1000 + k))
                .flex()
                .w_full()
                .items_center()
                .justify_between()
                .pl(px(19.0))
                .pr_1()
                .cursor_pointer()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.muted_foreground)
                .hover(|style| style.text_color(brand::apricot()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tasks.cards.insert(path.clone(), !open);
                    cx.notify();
                }))
                .child(count)
                .child(icon(if open { CHEVRON_DOWN } else { CHEVRON_RIGHT }).size(px(12.0)).text_color(theme.muted_foreground))
        };
        // Work handed to it just started: one 1px glint runs along the card's top edge.
        let glint_key = format!("card-status-{}", path.display());
        let started = changes::watch(&glint_key, &status);
        let glint = !motion::reduced(cx)
            && status == SessionStatus::Working
            && started.previous.is_some_and(|old| old != SessionStatus::Working)
            && changes::recent::<SessionStatus>(&glint_key, changes::paced(motion::ENTER * 2));
        let glint = glint.then(|| {
            let generation = started.generation;
            div()
                .absolute()
                .top_0()
                .h(px(1.0))
                .w(relative(0.3))
                .bg(brand::working().opacity(0.9))
                .with_animation(
                    SharedString::from(format!("glint-{}-{generation}", path.display())),
                    Animation::new(changes::paced(motion::ENTER * 2)).with_easing(motion::ease_out),
                    // From just off the left edge to just off the right.
                    |this, t| this.left(relative(-0.3 + 1.3 * t)).opacity(1.0 - t * t),
                )
        });
        let mut body: Vec<AnyElement> = Vec::new();
        if open {
            for (i, agent) in agents.iter().enumerate() {
                body.extend(self.card_agent_row(project, k, i, &path, agent, theme, cx));
            }
        }
        div()
            .mx(px(2.0))
            .mb_2()
            .pt(px(9.0))
            .pb(px(5.0))
            .px_2()
            .rounded(px(12.0))
            .overflow_hidden()
            .border_1()
            .border_color(if selected { theme.foreground.opacity(0.28) } else { theme.border })
            .bg(if selected { brand::panel_raised() } else { theme.background })
            .flex()
            .flex_col()
            .gap(px(3.0))
            .relative()
            .children(glint)
            // A task's card answers to its task row's name too.
            .child(match &row.task {
                Some(task) => wide(format!("task-{}", task.key), wide(format!("card-{project}-{k}"), header)),
                None => wide(format!("card-{project}-{k}"), header),
            })
            // Its branch and changes: a new count (main's after a merge) crossfades in.
            .child({
                let mono = self.mono.clone();
                let line = |text: String| {
                    div().w_full().pl(px(19.0)).truncate().font_family(mono.clone()).text_size(px(11.5)).text_color(theme.muted_foreground).child(text).into_any_element()
                };
                let key = format!("card-sub-{}", path.display());
                let change = changes::watch(&key, &sub);
                let old = change.previous.clone().filter(|_| change.changed()).map(line);
                changes::crossfade(&key, change.generation, old, line(sub))
            })
            // Where its task stands, when no tab can say: stopped without reporting, interrupted,
            // failed, no update in a while, monitoring, or after a restart.
            .children(self.task_run(&path).and_then(|run| {
                use loomfox_core::task_state::Kind;
                let face = run.state.face(loomfox_core::time::now_secs());
                matches!(run.state.kind(), Kind::StoppedNoReport | Kind::Interrupted | Kind::Failed | Kind::Unverified | Kind::Monitoring)
                    .then(|| {
                        wide(
                            format!("card-state-{project}-{k}"),
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .pl(px(19.0))
                                .text_size(px(11.5))
                                .text_color(crate::shell::tone_color(face.tone, theme))
                                .child(crate::shell::state_glyph(&run.state, 14.0, format!("card-state-{project}-{k}"), theme, cx))
                                .child(div().min_w_0().truncate().child(face.label)),
                        )
                    })
            }))
            // Named for its state too ("card-open-…", "card-shut-…"), for the checks.
            .child(wide(format!("card-fold-{project}-{k}"), wide(format!("card-{}-{project}-{k}", if open { "open" } else { "shut" }), fold)))
            .children(body)
            .into_any_element()
    }

    /// The row's status icon: a change crossfades from the old icon, and a run that finishes
    /// draws its check left to right (only the crossfade under Reduce Motion).
    fn row_status(&self, key: &str, status: SessionStatus, place: &str, cx: &App) -> AnyElement {
        let change = changes::watch(&format!("status-{key}"), &status);
        let icon_of = |status: SessionStatus| crate::shell::status_icon(status, format!("row-{place}"), cx);
        // Just now: a row drawn again later (a card reopened) shows the check as it is.
        let finished = change.changed()
            && status == SessionStatus::Ready
            && change.previous != Some(SessionStatus::Ready)
            && changes::recent::<SessionStatus>(&format!("status-{key}"), changes::paced(motion::ENTER));
        if finished {
            changes::log_start("done-check", place, change.generation);
        }
        let new = if finished && !motion::reduced(cx) {
            // The check draws once: revealed from its left edge on the entrance curve.
            let generation = change.generation;
            div()
                .w(px(12.0))
                .child(div().overflow_hidden().child(icon_of(status)).with_animation(
                    SharedString::from(format!("check-draw-{key}-{generation}")),
                    Animation::new(changes::paced(motion::ENTER)).with_easing(motion::ease_out),
                    |this, t| this.w(px(12.0 * t)),
                ))
                .into_any_element()
        } else {
            icon_of(status)
        };
        let old = change.previous.filter(|_| change.changed()).map(icon_of);
        changes::crossfade(&format!("status-{key}"), change.generation, old, new)
    }

    /// Mail waiting: the badge pops in when mail arrives (not when the page loads with it),
    /// and its count ticks.
    fn row_mail(&self, key: &str, mail: usize, arrived: bool, place: &str, cx: &App) -> AnyElement {
        let badge = mail_badge(changes::tick(&format!("mail-{key}"), mail, cx), format!("agent-mail-{place}"));
        changes::pop(&format!("mail-{key}"), 14.0, badge, arrived, cx)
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

    /// An agent in a card, one line after Orca's compact row: its status, its agent's logo (a
    /// terminal for a shell, unless an agent runs in front of it), what it is on (never the
    /// agent's own name), mail waiting for it or its jobs' fold, whose it is (a worker's portrait
    /// or letter, or your avatar) and how long ago it last finished a turn; hovering says whose
    /// by name, which agent, where.
    /// Under it where it came from, and its background jobs (folded with its chevron).
    #[allow(clippy::too_many_arguments)]
    fn card_agent_row(
        &self,
        project: usize,
        k: usize,
        i: usize,
        path: &Path,
        agent: &AgentTab,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(terminal) = agent.tab.terminal() else { return Vec::new() };
        let Some(company) = self.company_view() else { return Vec::new() };
        let view = terminal.read(cx);
        let status = view.status();
        let launch = view.launch().clone();
        let mail = view.waiting_mail();
        let running = view.exit().is_none();
        let session: Option<PathBuf> = view.session_path().map(Path::to_path_buf);
        let run = session.as_ref().and_then(|session| company.runs.get(session));
        let task_title = run.and_then(|run| run.title.clone());
        let has_run_title = task_title.is_some();
        let named = agent.tab.name.as_deref();
        // A shell the user typed `claude` into reads as that agent while it runs in front.
        let front = view.front_agent().cloned();
        let shown_agent = match &launch {
            Launch::Agent(spec) => Some(spec.clone()),
            Launch::Shell => front.clone(),
        };
        let folder = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let title = session_title(view, task_title.as_deref(), named, path);
        let place_key = format!("{project}-{k}-{i}");
        let selected = self.selected.as_deref() == Some(path)
            && self.tab_sets.get(path).is_some_and(|layout| layout.focused == agent.pane && layout.focused().active == agent.ix);
        let worker = run.and_then(|run| run.worker.clone()).or_else(|| agent.tab.fox.clone());
        // Whose session: the worker's name, or You; the logo already says which agent.
        let who = match &worker {
            Some(fox) => crate::shell::molecules::foxes::display(company.profile(fox), fox),
            None => "You".to_string(),
        };
        let logo = match &shown_agent {
            Some(spec) => probed(
                format!("agent-mark-{place_key}-{}", spec.id),
                crate::shell::atoms::logos::agent_mark(&spec.id, &spec.name, LOGO),
            ),
            None => probed(
                format!("agent-mark-{place_key}-shell"),
                icon(SQUARE_TERMINAL).size(px(LOGO)).text_color(theme.muted_foreground),
            ),
        };
        let tip = [Some(who.clone()), shown_agent.as_ref().map(|spec| spec.name.clone()), Some(folder.clone())]
            .into_iter()
            .flatten()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        // Whose it is, as a face: the worker's portrait (else their letter), or yours.
        let face = {
            let face = match &worker {
                Some(fox) => {
                    let profile = company.profile(fox);
                    crate::shell::molecules::foxes::fox_badge(
                        &crate::shell::molecules::foxes::display(profile, fox),
                        profile.and_then(|p| p.portrait.as_ref()),
                        ROW_FACE,
                    )
                },
                None => self.user_avatar(ROW_FACE, theme),
            };
            probed(format!("agent-face-{place_key}-{}", worker.as_deref().unwrap_or("you")), div().flex_none().child(face))
        };
        // Mail waiting takes the face's place: beside the badge the title would drop under its
        // least width.
        let face = (mail == 0).then_some(face);
        let (face_early, face_late) = if FACE_AFTER_LOGO { (face, None) } else { (None, face) };
        let wants_jobs = matches!(&launch, Launch::Agent(spec) if running && spec.id.starts_with("claude"));
        let seen = session.as_deref().map(|session| self.session_seen(session, wants_jobs)).unwrap_or_default();
        let jobs = seen.jobs;
        let now = loomfox_core::time::now_secs();
        let when = loomfox_core::time::age(seen.since.or(session.is_none().then(|| view.opened())).unwrap_or(now), now);
        let key = session.clone().unwrap_or_default();
        let folded = self.tasks.jobs_folded.contains(&key);
        let place = format!("{project}-{k}-{i}");
        // What its motions are remembered by: the session, or the tab, never the row's place.
        let watch_key = match &session {
            Some(session) => session.display().to_string(),
            None => format!("{}#{}-{}", path.display(), agent.pane, agent.ix),
        };
        // Every frame, so mail that comes, goes and comes back pops each time it comes.
        let mail_arrived = changes::watch(&format!("mail-seen-{watch_key}"), &(mail > 0)).changed()
            && changes::recent::<bool>(&format!("mail-seen-{watch_key}"), changes::paced(motion::ENTER));
        if mail_arrived {
            changes::log_start("mail-pop", &place, changes::watch(&format!("mail-seen-{watch_key}"), &(mail > 0)).generation);
        }
        let origin = session.as_ref().and_then(|session| company.origins.get(session));
        let mut chevron = (!jobs.is_empty()).then(|| {
            let key = key.clone();
            probed(
                format!("agent-jobs-{place}"),
                div()
                    .id(SharedString::from(format!("agent-jobs-{place}")))
                    .flex_none()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if !this.tasks.jobs_folded.remove(&key) {
                            this.tasks.jobs_folded.insert(key.clone());
                        }
                        cx.notify();
                    }))
                    .child(icon(if folded { CHEVRON_RIGHT } else { CHEVRON_DOWN }).size(px(12.0)).text_color(theme.muted_foreground)),
            )
        });
        // With a line under the row, the jobs' fold sits there and leaves the title its room.
        let line_chevron = if origin.is_some() { chevron.take() } else { None };
        let muted = if selected { theme.foreground.opacity(0.8) } else { theme.muted_foreground };
        let (pane, ix, target) = (agent.pane, agent.ix, path.to_path_buf());
        let row = div()
            .id(SharedString::from(format!("agent-{place}")))
            .w_full()
            .min_w_0()
            .h(px(ROW))
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(5.0))
            .rounded(px(6.0))
            .cursor_pointer()
            .text_size(px(12.0))
            .when(selected, |this| this.bg(theme.accent))
            .hover(|style| style.bg(theme.accent))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_worktree(Some(target.clone()), window, cx);
                this.activate_in(pane, ix, window, cx);
            }))
            .child(probed(format!("agent-status-{place}-{}", status_word(status)), self.row_status(&watch_key, status, &place, cx)))
            // Whose it is, for the checks, in the logo's box.
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .child(logo)
                    .child(probed(format!("agent-by-{place}-{}", worker.as_deref().unwrap_or("you")), div().size_0()))
                    // The tooltip's words, for the checks.
                    .child(probed(format!("agent-tip-{place}-{tip}"), div().size_0())),
            )
            .children(face_early)
            .child({
                let name = format!("agent-title-{place}");
                div()
                    .flex_1()
                    .min_w(px(TITLE_MIN))
                    .on_children_prepainted(move |bounds, _, _| {
                        if let Some(bounds) = bounds.first() {
                            crate::probe::record(name.clone(), *bounds);
                        }
                    })
                    .child({
                        // A new title crossfades in over the old one; ages never animate.
                        let color = theme.foreground.opacity(if selected { 1.0 } else { 0.9 });
                        let line = |text: String| div().w_full().truncate().text_color(color).child(text).into_any_element();
                        let change = changes::watch(&format!("title-{watch_key}"), &title);
                        let old = change.previous.clone().filter(|_| change.changed()).map(line);
                        changes::crossfade(&format!("title-{watch_key}"), change.generation, old, line(title.clone()))
                    })
                    // Marks that the row reads as its run's task.
                    .when(has_run_title, |title| title.child(probed(format!("agent-task-{place}"), div().size_0())))
            })
            .when(mail > 0, |row| row.child(self.row_mail(&watch_key, mail, mail_arrived, &place, cx)))
            .children(chevron)
            // Whose it is as a face; the tooltip says the name.
            .children(face_late)
            .child(probed(
                format!("agent-age-{place}"),
                div().flex_none().font_family(self.mono.clone()).text_size(px(10.5)).text_color(muted).child(when),
            ));
        // GPUI's own tooltip, on the row itself: the Tooltip atom's wrapper would size the row
        // to its content, so a long title pushed the mail and age out of the card.
        let row = row.tooltip(move |_, cx| cx.new(|_| RowTip(tip.clone())).into());
        let mut out = vec![wide(format!("agent-{place}"), row)];
        if let Some(origin) = origin {
            out.push(wide(
                format!("agent-origin-{place}"),
                div()
                    .w_full()
                    .pl(px(INDENT))
                    .pr_2()
                    .flex()
                    .gap(px(6.0))
                    .text_size(px(11.0))
                    .text_color(theme.muted_foreground)
                    .child(div().flex_1().min_w_0().truncate().child(match origin {
                        // The row already reads as the task.
                        crate::data::Origin::HandedOff { by, .. } if has_run_title => format!("↳ handed off by {by}"),
                        _ => origin.line(now),
                    }))
                    .children(line_chevron),
            ));
        }
        if !folded {
            for (j, job) in jobs.iter().enumerate() {
                let started = job.started.as_deref().and_then(loomfox_core::time::parse_rfc3339).map(|at| loomfox_core::time::age(at, now));
                out.push(wide(
                    format!("job-{place}-{j}"),
                    div()
                        .w_full()
                        .pl(px(INDENT))
                        .pr(px(9.0))
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .py(px(2.0))
                        // Only jobs still running are listed: they spin like a working agent.
                        .child(crate::shell::status_icon(SessionStatus::Working, format!("job-{place}-{j}"), cx))
                        .child(div().flex_1().min_w_0().truncate().text_xs().text_color(theme.foreground.opacity(0.8)).child(job.label.clone()))
                        .children(started.map(|started| div().flex_none().text_size(px(11.0)).text_color(theme.muted_foreground).child(started))),
                ));
            }
        }
        out
    }

    /// With the bell on: what waits on you from your workers, above the tasks. Each does what
    /// it does on Needs you: Answer a question, Settle a memory clash, Mark read a report.
    pub(in crate::shell) fn messages_group(&self, theme: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(company) = self.company_view() else { return Vec::new() };
        let now = loomfox_core::time::now_secs();
        let needs: Vec<Need> =
            crate::shell::templates::companies::needs(company, now).into_iter().filter(|need| matches!(need, Need::Mail(_) | Need::Memory(_))).collect();
        if needs.is_empty() {
            return Vec::new();
        }
        let mut out = vec![crate::shell::organisms::tasks::group_label("Messages".into(), theme).into_any_element()];
        for (ix, need) in needs.iter().enumerate() {
            let at = match need {
                Need::Mail(mail) => loomfox_core::time::parse_rfc3339(&mail.at),
                Need::Memory(run) => loomfox_core::time::parse_rfc3339(run.ended.as_deref().unwrap_or(&run.started)),
                _ => None,
            };
            let NeedParts { who, portrait, title, action, act, .. } = self.need_parts(company, need, now);
            let line = match at {
                Some(at) => format!("{who} → you · {}", loomfox_core::time::age(at, now)),
                None => format!("{who} → you"),
            };
            let button = Button::new(("msg-act", ix), action).variant(ButtonVariant::Outline).size(ButtonSize::Xs).on_click(cx.listener(
                // Settle opens the worker's settings here (need_action keeps to the mode).
                move |this, _, window, cx| this.need_action(act.clone(), window, cx),
            ));
            out.push(wide(
                format!("msg-{ix}"),
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_start()
                    .gap_2()
                    .px(px(6.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .child(div().flex_none().child(fox_badge(&who, portrait.as_ref(), FACE)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(div().truncate().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).child(title))
                            .child(div().truncate().text_size(px(11.5)).text_color(theme.muted_foreground).child(line)),
                    )
                    .child(div().flex_none().child(probed(format!("msg-act-{ix}"), button)))
                    .child(unread_dot().mt(px(6.0))),
            ));
        }
        out
    }

    /// With the bell on, a task row's extras: its agent's mark, waiting mail and where its run
    /// came from.
    pub(in crate::shell) fn task_extras(&self, path: &Path, cx: &gpui::App) -> (Option<(String, String)>, usize, Option<String>) {
        let agent = self.worktree_agent(path, cx);
        let terminals: Vec<_> = self.tab_sets.get(path).into_iter().flat_map(|set| set.tabs()).filter_map(OpenTab::terminal).collect();
        let mail = terminals.iter().map(|view| view.read(cx).waiting_mail()).sum();
        let origin = self.company_view().and_then(|company| {
            terminals.iter().find_map(|view| company.origins.get(view.read(cx).session_path()?)).map(|origin| origin.line(loomfox_core::time::now_secs()))
        });
        (agent, mail, origin)
    }
}

pub(in crate::shell) fn task_unread_dot() -> gpui::Div {
    unread_dot()
}

/// A status as one word, for the checks' probe names.
fn status_word(status: SessionStatus) -> &'static str {
    match status {
        SessionStatus::NeedsYou => "needs-you",
        SessionStatus::Failed => "failed",
        SessionStatus::Working => "working",
        SessionStatus::Ready => "ready",
        SessionStatus::Idle => "idle",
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

/// An agent row's hover label (whose it is, which agent, which folder), drawn as the Tooltip
/// atom draws its label.
struct RowTip(String);

impl Render for RowTip {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app: &App = cx;
        let theme = crate::tokens::theme::ActiveTheme::theme(app).clone();
        div()
            .max_w(px(320.0))
            .px_3()
            .py(px(6.0))
            .rounded(theme.radius_md())
            .bg(theme.foreground)
            .text_color(theme.background)
            .text_xs()
            .line_height(px(16.0))
            .child(self.0.clone())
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
        use SessionStatus::*;
        assert_eq!([NeedsYou, Failed, Working, Ready, Idle].map(status_word), ["needs-you", "failed", "working", "ready", "idle"]);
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
