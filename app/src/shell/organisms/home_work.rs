//! Home once the company has work: the goal line, a banner for a worker near its budget, four
//! tiles, then Needs you and the Tasks card (a status bar, then the open tasks with who, the
//! latest word, a status and the one thing to do) on the left, and Working now and Recent
//! activity on the right. The ideas come from Paperclip's dashboard; none of its code is used.

use gpui::{AnyElement, Context, Div, FontWeight, Hsla, SharedString, Window, div, prelude::*, px};
use loomfox_core::activity::{Event, verb};
use loomfox_core::approval::{Kind, Status};
use loomfox_core::fox::GOD;
use loomfox_core::task::TaskStatus;
use loomfox_core::task_state::{Badge, Tone};

use crate::shell::templates::companies::{
    Need, NeedAction, Page, WorkerState, dollars, limit_usd, list_row, month_name, over_budget, probed_wide, quiet,
};
use crate::shell::pages::onboarding::probed;
use crate::shell::Shell;
use crate::tokens::brand;
use crate::data::{CompanyView, FoxView, RunView, TaskRow, WorktreeRow};
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};

/// In progress with no word from it for this long: it may be stuck.
pub(in crate::shell) const STALE: u64 = 2 * 60 * 60;

const IN_PROGRESS: u32 = 0xFF9A4B;
const IN_REVIEW: u32 = 0x8AB4FF;
const BLOCKED: u32 = 0xF07A6A;

/// Where a task stands on Home. Backlog, held and blocked aren't stored: backlog is To do with
/// no one on it, held is a task whose session needs you, failed or was cut off (its word comes
/// from the task state's face), blocked is the task's own `blocked` flag or an open dependency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::shell) enum Flow {
    Held(Badge),
    Blocked,
    Review,
    Doing,
    Todo,
    Backlog,
    Done,
}

impl Flow {
    pub(in crate::shell) const BAR: [Flow; 9] = [
        Flow::Backlog,
        Flow::Todo,
        Flow::Doing,
        Flow::Review,
        Flow::Held(Badge::NeedsYou),
        Flow::Held(Badge::Interrupted),
        Flow::Held(Badge::Failed),
        Flow::Blocked,
        Flow::Done,
    ];

    pub(in crate::shell) fn label(self) -> &'static str {
        match self {
            Flow::Backlog => "backlog",
            Flow::Todo => "todo",
            Flow::Doing => "in progress",
            Flow::Review => "in review",
            Flow::Held(badge) => badge.word(),
            Flow::Blocked => "blocked",
            Flow::Done => "done",
        }
    }

    pub(in crate::shell) fn color(self) -> Hsla {
        match self {
            Flow::Backlog => gpui::rgb(0x3a3a3d).into(),
            Flow::Todo => gpui::rgb(0x6f6e72).into(),
            Flow::Doing => gpui::rgb(IN_PROGRESS).into(),
            Flow::Review => gpui::rgb(IN_REVIEW).into(),
            Flow::Held(badge) => match badge.tone() {
                Tone::Failed => brand::failed(),
                _ => brand::fox_orange(),
            },
            Flow::Blocked => gpui::rgb(BLOCKED).into(),
            Flow::Done => brand::cream(),
        }
    }

    /// "3 todo", "2 need you".
    pub(in crate::shell) fn counted(self, n: usize) -> String {
        match self {
            Flow::Held(badge) => badge.counted(n),
            other => format!("{n} {}", other.label()),
        }
    }

    /// The legend's text colour: the quiet ones stay muted.
    fn text(self, theme: &Theme) -> Hsla {
        match self {
            Flow::Backlog | Flow::Todo => theme.muted_foreground,
            Flow::Done => theme.foreground,
            other => other.color(),
        }
    }
}

/// The page of the company's only visible project, if it has just one.
fn sole_project_page(company: &CompanyView) -> Option<Page> {
    let mut visible = company.projects.iter().filter(|project| !project.hidden);
    let only = visible.next()?;
    visible.next().is_none().then(|| Page::Project(only.id.clone()))
}

/// A task as Home shows it.
pub(in crate::shell) struct HomeTask<'a> {
    pub row: &'a WorktreeRow,
    pub task: &'a TaskRow,
    pub flow: Flow,
    /// Its live session, if one is running or asking.
    pub run: Option<&'a RunView>,
    /// When anything last happened to it (Unix seconds); 0 if unknown.
    pub updated: u64,
    pub stale: bool,
}

/// The company's tasks with where each stands, the ones needing a hand first.
pub(in crate::shell) fn home_tasks(company: &CompanyView, now: u64) -> Vec<HomeTask<'_>> {
    let mut out: Vec<HomeTask> = company
        .rows
        .iter()
        .filter_map(|row| {
            let task = row.task.as_ref()?;
            if task.status == TaskStatus::Discarded || task.archived {
                return None;
            }
            let project = company.projects.get(row.project).map(|project| project.id.as_str()).unwrap_or_default();
            let run = company
                .home
                .runs
                .iter()
                .find(|run| run.project == project && run.task_key.as_deref() == Some(task.key.as_str()));
            let updated = loomfox_core::time::parse_rfc3339(&task.updated).unwrap_or(0).max(run.map_or(0, |run| run.last));
            let flow = match (task.status, held(company, task, run, now)) {
                (TaskStatus::Done | TaskStatus::Discarded, _) => Flow::Done,
                (TaskStatus::Review, _) => Flow::Review,
                (_, Some(held)) => held,
                (TaskStatus::Doing, None) => Flow::Doing,
                (TaskStatus::Todo, None) if row.fox.is_none() => Flow::Backlog,
                (TaskStatus::Todo, None) => Flow::Todo,
            };
            // A session's own state says when it went quiet; only a task with none (or still
            // "working") is told stale from its dates.
            let told = run.is_some_and(|run| !matches!(run.state, loomfox_core::task_state::TaskState::Working { .. }));
            let stale = flow == Flow::Doing && !told && updated > 0 && now.saturating_sub(updated) >= STALE;
            Some(HomeTask { row, task, flow, run, updated, stale })
        })
        .collect();
    out.sort_by_key(|item| (item.flow, !item.stale, std::cmp::Reverse(item.updated)));
    out
}

/// What holds an open task up, if anything: its session's badge (needs you, interrupted,
/// failed) before its own blocked flag or dependencies.
pub(in crate::shell) fn held(company: &CompanyView, task: &TaskRow, run: Option<&RunView>, now: u64) -> Option<Flow> {
    if let Some(badge) = run.filter(|run| run.needs_you).and_then(|run| run.state.face(now).badge) {
        return Some(Flow::Held(badge));
    }
    waits_on(company, task, run).is_some().then_some(Flow::Blocked)
}

/// What an open task waits on, in words, or None when nothing holds it: its session asking
/// you, the blocked flag in its front matter, or a task it depends on that isn't done.
pub(in crate::shell) fn waits_on(company: &CompanyView, task: &TaskRow, run: Option<&RunView>) -> Option<String> {
    if matches!(task.status, TaskStatus::Done | TaskStatus::Discarded | TaskStatus::Review) {
        return None;
    }
    if let Some(run) = run.filter(|run| run.needs_you) {
        let now = loomfox_core::time::now_secs();
        return Some(match &run.state {
            loomfox_core::task_state::TaskState::NeedsYou { question, .. } if !question.is_empty() => question.clone(),
            loomfox_core::task_state::TaskState::NeedsYou { .. } => "asking you something".into(),
            state => state.face(now).label,
        });
    }
    if let Some(blocked) = &task.blocked {
        if !blocked.reason.is_empty() {
            return Some(blocked.reason.clone());
        }
        let who = match blocked.by.as_str() {
            "you" | GOD => "you".to_string(),
            other => company.profile(other).map(|fox| fox.name.clone()).unwrap_or_else(|| other.to_string()),
        };
        return Some(format!("waiting on {who}"));
    }
    let open: Vec<&String> = task
        .deps
        .iter()
        .filter(|dep| {
            !company.rows.iter().filter_map(|row| row.task.as_ref()).any(|other| {
                other.id.as_ref() == Some(*dep) && matches!(other.status, TaskStatus::Done | TaskStatus::Discarded)
            })
        })
        .collect();
    (!open.is_empty()).then(|| format!("waits for {}", open.iter().map(|dep| dep.as_str()).collect::<Vec<_>>().join(", ")))
}

/// "1 hire · 1 post · +2": the first two kinds there are, then how many more items.
pub(in crate::shell) fn short_counts(parts: &[(usize, &str, &str)]) -> String {
    let present: Vec<&(usize, &str, &str)> = parts.iter().filter(|(n, _, _)| *n > 0).collect();
    let mut out: Vec<String> =
        present.iter().take(2).map(|(n, one, many)| format!("{n} {}", if *n == 1 { one } else { many })).collect();
    let rest: usize = present.iter().skip(2).map(|(n, _, _)| n).sum();
    if rest > 0 {
        out.push(format!("+{rest}"));
    }
    out.join(" · ")
}

/// The local clock's offset from UTC, in seconds.
pub(in crate::shell) fn local_offset(at: u64) -> i64 {
    loomfox_core::time::local_offset(at)
}

/// A day relative to now, in local time: "today", "tomorrow", "yesterday", "Tue" within the
/// week, else "Dec 18".
pub(in crate::shell) fn day_word(secs: u64, now: u64) -> String {
    day_word_at(secs, now, local_offset(now))
}

fn day_word_at(secs: u64, now: u64, offset: i64) -> String {
    let day = |at: u64| (at as i64 + offset).div_euclid(86_400);
    let (then, today) = (day(secs), day(now));
    match then - today {
        0 => "today".into(),
        1 => "tomorrow".into(),
        -1 => "yesterday".into(),
        2..=6 => ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][then.rem_euclid(7) as usize].into(),
        _ => {
            let (date, _) = loomfox_core::time::civil((then * 86_400).max(0) as u64);
            let month: usize = date[5..7].parse().unwrap_or(1);
            let names = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            format!("{} {}", names[month.clamp(1, 12) - 1], date[8..10].trim_start_matches('0'))
        },
    }
}

/// "Sam started ALX-4", as parts: plain text, then the task's id in the mono face, then the rest.
pub(in crate::shell) fn event_words(event: &Event, name_of: &dyn Fn(&str) -> String) -> (String, Option<String>, String) {
    let by = name_of(&event.by);
    let fox = event.fox.as_deref().map(name_of);
    let worker = fox.clone().unwrap_or_else(|| by.clone());
    let task = event.task.clone().or_else(|| event.title.clone());
    let detail = event.detail.clone().unwrap_or_default();
    match event.verb.as_str() {
        verb::CREATED => (format!("{by} added "), task, String::new()),
        verb::STARTED => (format!("{worker} started "), task, String::new()),
        verb::REVIEW => (format!("{worker} sent "), task, " for your review".into()),
        verb::DONE => (String::new(), task, " is done".into()),
        verb::DISCARDED => (format!("{by} discarded "), task, String::new()),
        verb::TODO => (String::new(), task, " went back to To do".into()),
        verb::ASSIGNED => match fox {
            Some(fox) => (String::new(), task, format!(" went to {fox}")),
            None => (String::new(), task, " has no one on it now".into()),
        },
        verb::ASKED => (format!("{worker} asked on "), task, String::new()),
        verb::STOPPED => (format!("{worker} stopped "), task, " without reporting".into()),
        verb::INTERRUPTED => (format!("{worker}'s "), task, " was interrupted".into()),
        verb::FAILED if detail.is_empty() => (format!("{worker} failed on "), task, String::new()),
        verb::FAILED => (format!("{worker} failed ({detail}) on "), task, String::new()),
        verb::HIRE_PROPOSED => (format!("{by} proposed hiring {detail}"), None, String::new()),
        verb::HIRED => (format!("{by} hired {detail}"), None, String::new()),
        verb::REMOVED => (format!("{by} removed {worker} from the company"), None, String::new()),
        verb::BUDGET_ALERT => (format!("{worker} passed {detail} of budget"), None, String::new()),
        verb::WORKFLOW_MISSED => (
            format!("{} missed its {detail} run while Loomfox was closed", event.title.clone().unwrap_or_default()),
            None,
            String::new(),
        ),
        other => (format!("{by} {other} "), task, String::new()),
    }
}

impl Shell {
    /// The first open goal with how many of its tasks are done.
    pub(in crate::shell) fn open_goal<'a>(&self, company: &'a CompanyView) -> Option<(&'a loomfox_core::goal::Goal, usize, usize)> {
        let goal = company.home.goals.iter().find(|goal| !goal.done)?;
        let tasks: Vec<&TaskRow> = company
            .rows
            .iter()
            .filter_map(|row| row.task.as_ref())
            .filter(|task| task.goal == Some(goal.n) && task.status != TaskStatus::Discarded)
            .collect();
        let done = tasks.iter().filter(|task| task.status == TaskStatus::Done).count();
        Some((goal, done, tasks.len()))
    }

    /// "Goal: Launch the ceramics shop · 1 of 8 tasks done", with Edit brief.
    pub(in crate::shell) fn goal_line(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let (goal, done, total) = self.open_goal(company)?;
        let progress = if total > 0 { format!(" · {done} of {total} tasks done") } else { String::new() };
        Some(
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(target_icon(14.0))
                .child(div().flex_none().child("Goal:"))
                .child(div().min_w_0().truncate().text_color(theme.foreground).child(goal.title.clone()))
                .when(!progress.is_empty(), |this| this.child(div().flex_none().child(progress.trim_start().to_string())))
                .when(self.ceo().is_some(), |this| {
                    this.child(probed(
                        "home-edit-brief",
                        div()
                            .id("home-edit-brief")
                            .flex_none()
                            .text_color(theme.muted_foreground)
                            .cursor_pointer()
                            .hover(|this| this.text_color(theme.foreground))
                            .child("Edit brief")
                            .on_click(cx.listener(|this, _, _, cx| this.edit_ceo_brief(cx))),
                    ))
                }),
        )
    }

    /// One banner for each worker past its soft alert but not stopped yet.
    pub(in crate::shell) fn budget_alerts(
        &self,
        states: &[(&FoxView, WorkerState)],
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        states
            .iter()
            .filter(|(_, state)| !matches!(state, WorkerState::Paused | WorkerState::OverBudget | WorkerState::Pending))
            .filter_map(|(fox, _)| {
                let budget = fox.budget.filter(|budget| budget.limit > 0)?;
                let pct = budget.used * 100 / budget.limit;
                (pct >= budget.soft_pct.max(1) && pct < 100).then_some((fox, budget, pct))
            })
            .enumerate()
            .map(|(ix, (fox, budget, pct))| {
                let limit = budget.limit as f64 / 100.0;
                let raise = loomfox_core::usage::suggested_raise(limit);
                let then = if budget.hard_stop {
                    format!("{} pauses at 100% until you raise it.", fox.name)
                } else {
                    format!("{} keeps working past it; you’ll see the spend.", fox.name)
                };
                let id = fox.id.clone();
                let see = Button::new(("alert-spend", ix), "See spend")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, _, cx| this.go(Page::Spend, cx)));
                let raise_button = crate::shell::pages::onboarding::chalk_button(
                    ("alert-raise", ix),
                    format!("Raise to {}", dollars(raise)),
                    cx.listener(move |this, _, _, cx| this.raise_budget(&id, raise, cx)),
                )
                .h(px(32.0))
                .px_4()
                .text_sm();
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .py(px(10.0))
                    .rounded(px(12.0))
                    .border_1()
                    .border_color(gpui::rgb(0x5a4630))
                    .bg(gpui::rgb(0x1d1711))
                    .child(div().flex_none().text_color(brand::fox_orange()).child("⚠"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("{} is at {pct}% of a {} budget. ", fox.name, dollars(limit))),
                            )
                            .child(div().text_color(theme.muted_foreground).child(then)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .gap_2()
                            .child(probed(format!("alert-spend-{ix}"), see))
                            .child(probed(format!("alert-raise-{ix}"), raise_button)),
                    )
                    .into_any_element()
            })
            .collect()
    }

    /// Raises worker `id`'s monthly budget to `usd`.
    fn raise_budget(&mut self, id: &str, usd: f64, cx: &mut Context<Self>) {
        let Some(company) = self.current_company().map(|company| company.path.clone()) else { return };
        self.co.error = loomfox_core::fox::set_monthly_budget(&company, id, usd).err();
        self.reload(cx);
        cx.notify();
    }

    /// Tasks: the status bar and legend, then the open tasks.
    pub(in crate::shell) fn tasks_card(&self, company: &CompanyView, now: u64, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        let tasks = home_tasks(company, now);
        let count = |flow: Flow| tasks.iter().filter(|item| item.flow == flow).count();
        let bar = div().flex().h(px(8.0)).rounded(px(8.0)).overflow_hidden().gap(px(2.0)).children(
            Flow::BAR.into_iter().filter(|flow| count(*flow) > 0).map(|flow| {
                div().flex_grow(count(flow) as f32).flex_basis(px(0.0)).bg(flow.color())
            }),
        );
        let legend = div().flex().flex_wrap().gap(px(14.0)).text_xs().font_family(mono.clone()).children(
            Flow::BAR
                .into_iter()
                .filter(|flow| count(*flow) > 0)
                .map(|flow| div().text_color(flow.text(theme)).child(flow.counted(count(flow)))),
        );
        let name_of = |id: &str| company.profile(id).map(|fox| fox.name.clone()).unwrap_or_else(|| id.to_string());
        // Folders from before tasks have no id: one row per worker says how many there are.
        let mut legacy: Vec<(Option<String>, Vec<std::path::PathBuf>)> = Vec::new();
        for item in tasks.iter().filter(|item| item.task.legacy && item.flow != Flow::Done) {
            match legacy.iter_mut().find(|(fox, _)| *fox == item.row.fox) {
                Some((_, paths)) => paths.push(item.row.path.clone()),
                None => legacy.push((item.row.fox.clone(), vec![item.row.path.clone()])),
            }
        }
        let legacy_rows: Vec<AnyElement> = legacy
            .into_iter()
            .enumerate()
            .map(|(ix, (fox, paths))| {
                let words = match paths.len() {
                    1 => "1 session from before tasks".to_string(),
                    n => format!("{n} sessions from before tasks"),
                };
                let who = fox.as_deref().map(name_of);
                probed_wide(
                    format!("home-legacy-{ix}"),
                    div()
                        .id(("home-legacy", ix))
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_4()
                        .py(px(11.0))
                        .border_t_1()
                        .border_color(theme.border)
                        .text_color(theme.muted_foreground)
                        .child(div().w(px(56.0)).flex_none().text_xs().font_family(mono.clone()).child("—"))
                        // They have no task page: their folder is in Code.
                        .child(div().flex_1().min_w_0().truncate().child(join(&[Some(words), who, Some("in Code".into())]))),
                )
            })
            .collect();
        let rows: Vec<(String, AnyElement)> = tasks
            .iter()
            .filter(|item| item.flow != Flow::Done && !item.task.legacy)
            .take(8)
            .enumerate()
            .map(|(ix, item)| {
                let key = item.row.path.display().to_string();
                let worker = item.row.fox.as_deref().map(name_of);
                let face = match item.row.fox.as_deref().and_then(|id| company.profile(id)) {
                    Some(fox) => crate::shell::molecules::foxes::fox_avatar(&fox.name, fox.portrait.as_ref(), 32.0),
                    None => div()
                        .size(px(32.0))
                        .flex_none()
                        .rounded(px(8.0))
                        .border_1()
                        .border_dashed()
                        .border_color(theme.border)
                        .into_any_element(),
                };
                let when = (item.updated > 0).then(|| format!("updated {}", loomfox_core::time::ago(item.updated, now)));
                let (line, warn) = match item.flow {
                    _ if item.stale => (format!("No update for {}h · may be stuck", now.saturating_sub(item.updated) / 3600), true),
                    Flow::Held(_) | Flow::Blocked => (join(&[worker.clone(), waits_on(company, item.task, item.run)]), false),
                    Flow::Review => (join(&[worker.clone(), Some("waiting for your review".into())]), false),
                    // Working says what it does and when it last said so; any other state of its
                    // session ("No update in 50m", "Monitoring: npm run dev") says that instead.
                    Flow::Doing => match item.run {
                        Some(run) if !matches!(run.state, loomfox_core::task_state::TaskState::Working { .. }) => {
                            (join(&[worker.clone(), Some(run.state.face(now).label)]), false)
                        },
                        run => (join(&[worker.clone(), run.and_then(|run| run.detail.clone()), when.clone()]), false),
                    },
                    Flow::Todo => (join(&[worker.clone(), Some("not started".into())]), false),
                    _ => ("No one on it yet".to_string(), false),
                };
                let action: Option<(&'static str, TaskAction)> = match item.flow {
                    _ if item.stale => Some(("Check in", TaskAction::Open)),
                    Flow::Held(_) | Flow::Blocked => Some(match item.run.filter(|run| run.needs_you).map(|run| (run, &run.state)) {
                        Some((run, loomfox_core::task_state::TaskState::NeedsYou { .. })) => ("Answer", TaskAction::Answer(run.clone())),
                        Some((run, loomfox_core::task_state::TaskState::Interrupted { .. })) => ("Open terminal", TaskAction::Answer(run.clone())),
                        // Failed: Reply while its program can read it, else its terminal.
                        Some((run, loomfox_core::task_state::TaskState::Failed { .. })) if run.reachable => ("Reply", TaskAction::Answer(run.clone())),
                        Some((run, loomfox_core::task_state::TaskState::Failed { .. })) => ("Open terminal", TaskAction::Answer(run.clone())),
                        Some(_) => ("Review", TaskAction::Open),
                        None => ("Open", TaskAction::Open),
                    }),
                    Flow::Review => Some(("Review", TaskAction::Open)),
                    Flow::Doing => item.run.filter(|run| !run.needs_you).map(|run| ("Stop", TaskAction::Stop(run.clone()))),
                    _ => None,
                };
                let path = item.row.path.clone();
                let id = item.task.id.clone().or_else(|| item.task.n.map(|n| format!("#{n}"))).unwrap_or_default();
                let pill = div()
                    .flex_none()
                    .px_2()
                    .py(px(2.0))
                    .rounded_full()
                    .border_1()
                    .border_color(theme.border)
                    .text_xs()
                    .font_family(mono.clone())
                    .text_color(item.flow.text(theme))
                    .child(item.flow.label());
                let button = action.map(|(label, act)| {
                    let path = path.clone();
                    probed(
                        format!("home-taskact-{ix}"),
                        Button::new(("home-taskact", ix), label).variant(ButtonVariant::Outline).size(ButtonSize::Xs).on_click(
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.home_task_action(act.clone(), path.clone(), window, cx);
                            }),
                        ),
                    )
                });
                // Where it stands as a shape: its session's state, else its status's.
                let state = item.run.map(|run| run.state.clone()).unwrap_or_else(|| loomfox_core::task_state::derive(item.task.status, &[], 0, now));
                let glyph = crate::shell::atoms::glyphs::Glyph::of(&state);
                let mark = Some(probed(
                    format!("home-taskmark-{ix}-{}", glyph.name()),
                    crate::shell::glyph_mark(glyph, 14.0, format!("home-task-{ix}"), theme, cx),
                ));
                let row = div()
                    .id(("home-taskrow", ix))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .py(px(11.0))
                    .border_t_1()
                    .border_color(theme.border)
                    .cursor_pointer()
                    .hover(|this| this.bg(theme.accent))
                    .child(div().w(px(56.0)).flex_none().text_xs().font_family(mono.clone()).text_color(theme.muted_foreground).child(id))
                    .child(face)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().truncate().child(item.task.title.clone()))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .min_w_0()
                                    // Its session's state: the spinner while it works, else a still dot.
                                    .children(mark)
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_size(px(12.5))
                                            .truncate()
                                            .text_color(if warn { brand::apricot() } else { theme.muted_foreground })
                                            .child(line),
                                    ),
                            ),
                    )
                    .child(pill)
                    .children(button)
                    .on_click(cx.listener(move |this, _, window, cx| this.home_task_action(TaskAction::Open, path.clone(), window, cx)));
                (key, probed_wide(format!("home-taskrow-{ix}"), row))
            })
            .collect();
        // Tasks live in projects: with one project the link opens it; with several, the
        // sidebar's Projects list is the way in.
        let all = sole_project_page(company).map(|page| {
            probed(
                "home-all-tasks",
                div()
                    .id("home-all-tasks")
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .cursor_pointer()
                    .hover(|this| this.text_color(theme.foreground))
                    .child("All tasks →")
                    .on_click(cx.listener(move |this, _, _, cx| this.go(page.clone(), cx))),
            )
        });
        div()
            .rounded(px(12.0))
            .border_1()
            .border_color(theme.border)
            .bg(brand::panel_raised())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .py_3()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Tasks"))
                    .children(all),
            )
            .child(div().flex().flex_col().gap_2().px_4().pb_3().child(bar).child(legend))
            // A task whose status changes moves to its new place; new ones come in.
            .child(crate::shell::atoms::list_motion::motion_list(&format!("home-tasks-{}", company.path.display()), rows, cx))
            .children(legacy_rows)
            .into_any_element()
    }

    fn home_task_action(&mut self, action: TaskAction, path: std::path::PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            TaskAction::Open => self.open_task_at(&path, window, cx),
            TaskAction::Answer(run) => self.need_action(NeedAction::Answer(run), window, cx),
            TaskAction::Stop(run) => {
                self.co.stop = Some(run);
                cx.notify();
            },
        }
    }

    /// The four tiles: workers, tasks, this month, approvals.
    pub(in crate::shell) fn work_tiles(
        &self,
        company: &CompanyView,
        states: &[(&FoxView, WorkerState)],
        needs: &[Need<'_>],
        now: u64,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let home = &company.home;
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        let count = |state: WorkerState| states.iter().filter(|(_, s)| *s == state).count();
        let active = states.iter().filter(|(_, state)| !matches!(state, WorkerState::Pending)).count();
        let running = home.runs.iter().filter(|run| run.running(now)).count();
        let paused = count(WorkerState::Paused) + count(WorkerState::OverBudget);
        let tasks = home_tasks(company, now);
        let open = tasks.iter().filter(|item| item.flow != Flow::Done).count();
        let doing = tasks.iter().filter(|item| item.flow == Flow::Doing).count();
        let flows = |flow: Flow| tasks.iter().filter(|item| item.flow == flow).count();
        // "2 doing · 2 need you · 1 failed": the badge words, counted.
        let tasks_line = std::iter::once(format!("{doing} doing"))
            .chain(Flow::BAR.into_iter().filter(|flow| matches!(flow, Flow::Held(_) | Flow::Blocked)).filter_map(|flow| {
                let n = flows(flow);
                (n > 0).then(|| flow.counted(n))
            }))
            .collect::<Vec<_>>()
            .join(" · ");
        let limits: f64 = company.profiles.iter().filter_map(limit_usd).sum();
        let budget = home.budget.map(|budget| budget.monthly_usd).or((limits > 0.0).then_some(limits));
        let by_kind = |kind: Kind| needs.iter().filter(|need| matches!(need, Need::Approval(item) if item.kind == kind)).count();
        let questions = needs.iter().filter(|need| matches!(need, Need::Question(_))).count();
        let waiting_line = short_counts(&[
            (by_kind(Kind::Hire), "hire", "hires"),
            (by_kind(Kind::Publish), "post", "posts"),
            (by_kind(Kind::Decision), "decision", "decisions"),
            (by_kind(Kind::Browser), "browser step", "browser steps"),
            (by_kind(Kind::Budget) + needs.iter().filter(|need| matches!(need, Need::Budget(_))).count(), "budget", "budgets"),
            (questions, "question", "questions"),
        ]);
        let line = |parts: &[(usize, &str)], always: usize| {
            parts
                .iter()
                .enumerate()
                .filter(|(ix, (n, _))| *n > 0 || *ix < always)
                .map(|(_, (n, word))| format!("{n} {word}"))
                .collect::<Vec<_>>()
                .join(" · ")
        };
        let tile = |ix: usize, label: String, value: AnyElement, under: AnyElement, target: Option<Page>| {
            probed(
                format!("home-tile-{ix}"),
                div()
                    .id(("home-tile", ix))
                    .size_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_4()
                    .py(px(14.0))
                    .rounded(px(12.0))
                    .border_1()
                    .border_color(theme.border)
                    .bg(brand::panel_raised())
                    .child(div().text_size(px(12.5)).text_color(theme.muted_foreground).child(label))
                    .child(value)
                    .child(under)
                    .when_some(target, |this, page| {
                        this.cursor_pointer()
                            .hover(|this| this.border_color(theme.ring))
                            .on_click(cx.listener(move |this, _, _, cx| this.go(page.clone(), cx)))
                    }),
            )
        };
        let big = |text: String| div().text_size(px(26.0)).font_weight(FontWeight::SEMIBOLD).child(text);
        // Wraps to a second line rather than cut a count off.
        let small = |text: String| div().text_xs().font_family(mono.clone()).text_color(theme.muted_foreground).child(text);
        let spend_value = div()
            .flex()
            .items_baseline()
            .gap(px(6.0))
            .child(big(dollars(home.spend)))
            .when_some(budget, |this, budget| {
                this.child(div().text_size(px(15.0)).text_color(theme.muted_foreground).child(format!("of {}", dollars(budget))))
            });
        let share = budget.filter(|budget| *budget > 0.0).map(|budget| (home.spend / budget).clamp(0.0, 1.0)).unwrap_or(0.0);
        let spend_bar = div()
            .mt_1()
            .h(px(5.0))
            .rounded(px(5.0))
            .bg(gpui::rgb(0x232326))
            .child(crate::shell::atoms::changes::meter_fill(&format!("spend-{}", company.path.display()), share as f32, 5.0, brand::cream(), cx));
        let waiting = needs.len();
        let tiles = [
            tile(
                0,
                "Bots".into(),
                big(format!("{active} active")).into_any_element(),
                small(line(&[(running, "running"), (paused, "paused")], 1)).into_any_element(),
                Some(Page::Org),
            ),
            tile(
                1,
                "Tasks".into(),
                big(format!("{open} open")).into_any_element(),
                small(tasks_line).into_any_element(),
                sole_project_page(company),
            ),
            tile(
                2,
                format!("This month · {}", month_name(&home.month)),
                spend_value.into_any_element(),
                spend_bar.into_any_element(),
                Some(Page::Spend),
            ),
            tile(
                3,
                "Approvals".into(),
                // "None waiting" wraps at the big size, so the word moves to the small line.
                big(if waiting > 0 { format!("{waiting} waiting") } else { "None".into() }).into_any_element(),
                small(if waiting > 0 { waiting_line } else { "waiting".into() }).into_any_element(),
                Some(Page::Inbox),
            ),
        ];
        // One row of four equal tiles.
        div()
            .grid()
            .grid_cols(4)
            .gap_3()
            .children(tiles.into_iter().map(|tile| div().min_w_0().child(tile)))
            .into_any_element()
    }

    /// Needs you, once there is work: a hire as a card with Decline, See plan and Approve, a
    /// question with Reply, anything else as a row.
    pub(in crate::shell) fn needs_card(
        &self,
        company: &CompanyView,
        needs: &[Need<'_>],
        now: u64,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        let name_of = |id: &str| loomfox_core::approval::requester_words(id).or_else(|| company.profile(id).map(|fox| fox.name.clone())).unwrap_or_else(|| id.to_string());
        let face_of = |id: &str, size: f32| {
            let fox = company.profile(id);
            let name = loomfox_core::approval::requester_words(id).or_else(|| fox.map(|fox| fox.name.clone())).unwrap_or_else(|| id.to_string());
            crate::shell::molecules::foxes::fox_avatar(&name, fox.and_then(|fox| fox.portrait.as_ref()), size)
        };
        let keys: Vec<String> = needs.iter().take(6).map(Need::key).collect();
        let rows: Vec<AnyElement> = needs
            .iter()
            .take(6)
            .enumerate()
            .map(|(ix, need)| match need {
                Need::Approval(item) if item.kind == Kind::Hire && item.hire.is_some() => {
                    let hire = item.hire.as_ref().expect("checked above");
                    let mut about: Vec<String> = Vec::new();
                    if !hire.role.is_empty() {
                        about.push(crate::shell::organisms::workflow_chat::role_label(&hire.role));
                    }
                    if let Some(budget) = hire.budget_usd {
                        about.push(format!("{} a month", dollars(budget)));
                    }
                    if !hire.skills.is_empty() {
                        about.push(crate::shell::templates::companies::plural(hire.skills.len(), "skill", "skills"));
                    }
                    let n = item.n;
                    let who = if item.requested_by == GOD { "You".to_string() } else { name_of(&item.requested_by) };
                    let tag = div()
                        .flex_none()
                        .px_2()
                        .py(px(1.0))
                        .rounded_full()
                        .border_1()
                        .border_color(theme.border)
                        .text_xs()
                        .font_family(mono.clone())
                        .text_color(theme.muted_foreground)
                        .child("Hire");
                    let decline = Button::new(("home-hire-decline", ix), "Decline")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Xs)
                        .on_click(cx.listener(move |this, _, _, cx| this.decide(n, Status::Declined, None, cx)));
                    let plan = Button::new(("home-hire-plan", ix), "See plan")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Xs)
                        .on_click(cx.listener(move |this, _, _, cx| this.go(Page::Approval(n), cx)));
                    let approve = crate::shell::pages::onboarding::chalk_button(
                        ("home-hire-approve", ix),
                        "Approve",
                        cx.listener(move |this, _, _, cx| this.decide(n, Status::Approved, None, cx)),
                    );
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .px_4()
                        .py_3()
                        .border_t_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap_3()
                                .child(face_of(&item.requested_by, 32.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(tag)
                                                .child(div().font_weight(FontWeight::SEMIBOLD).truncate().child(format!("{who} wants to hire {}", hire.name))),
                                        )
                                        .child(div().text_size(px(13.0)).text_color(theme.muted_foreground).truncate().child(about.join(" · "))),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_2()
                                .child(probed(format!("home-hire-decline-{ix}"), decline))
                                .child(probed(format!("home-hire-plan-{ix}"), plan))
                                .child(probed(format!("home-hire-approve-{ix}"), approve)),
                        )
                        .into_any_element()
                },
                Need::Approval(item) if item.kind == Kind::Browser && item.browser.is_some() => {
                    let step = item.browser.as_ref().expect("checked above");
                    let n = item.n;
                    let who = name_of(&step.fox);
                    let tag = div()
                        .flex_none()
                        .px_2()
                        .py(px(1.0))
                        .rounded_full()
                        .border_1()
                        .border_color(theme.border)
                        .text_xs()
                        .font_family(mono.clone())
                        .text_color(theme.muted_foreground)
                        .child("Browser");
                    let about: Vec<String> =
                        [step.detail.clone(), step.url.clone()].into_iter().filter(|part| !part.is_empty()).collect();
                    let deny = Button::new(("home-browser-deny", ix), "Deny")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Xs)
                        .on_click(cx.listener(move |this, _, _, cx| this.decide(n, Status::Declined, None, cx)));
                    let take = Button::new(("home-browser-take", ix), "Take over")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Xs)
                        .on_click(cx.listener(move |this, _, window, cx| this.take_over_browser(n, window, cx)));
                    let allow = crate::shell::pages::onboarding::chalk_button(
                        ("home-browser-allow", ix),
                        if step.action == "signin" { "I signed in" } else { "Allow once" },
                        cx.listener(move |this, _, _, cx| this.decide(n, Status::Approved, None, cx)),
                    );
                    div()
                        .id(("home-browser", ix))
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .px_4()
                        .py_3()
                        .border_t_1()
                        .border_color(theme.border)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| this.go(Page::Approval(n), cx)))
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap_3()
                                .child(face_of(&step.fox, 32.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(tag)
                                                .child(div().font_weight(FontWeight::SEMIBOLD).truncate().child(format!("{who} asks: {}", item.title))),
                                        )
                                        .child(div().text_size(px(13.0)).text_color(theme.muted_foreground).truncate().child(about.join(" · "))),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_2()
                                .child(probed(format!("home-browser-deny-{ix}"), deny))
                                .child(probed(format!("home-browser-take-{ix}"), take))
                                .child(probed(format!("home-browser-allow-{ix}"), allow)),
                        )
                        .into_any_element()
                },
                Need::Question(run) => {
                    let who = run.fox.as_deref().map(name_of).unwrap_or_else(|| run.agent.clone());
                    let title = crate::shell::templates::companies::run_need_title(run, &who, now);
                    let (head, ask) = match &run.state {
                        loomfox_core::task_state::TaskState::NeedsYou { question, .. } => (
                            format!("{who} asks:"),
                            if question.is_empty() { "is waiting for your answer".to_string() } else { question.clone() },
                        ),
                        loomfox_core::task_state::TaskState::StoppedNoReport { since, .. } => {
                            (title, format!("{who} · turn ended {}", loomfox_core::time::ago(*since, now)))
                        },
                        loomfox_core::task_state::TaskState::Interrupted { .. } => {
                            (title, format!("{who} · its program is gone; start it again from its terminal"))
                        },
                        loomfox_core::task_state::TaskState::Failed { since, .. } => {
                            (title, format!("{who} · {}", loomfox_core::time::ago(*since, now)))
                        },
                        _ => (title, crate::shell::templates::companies::run_line(run, now)),
                    };
                    let question = matches!(run.state, loomfox_core::task_state::TaskState::NeedsYou { .. });
                    let id = company
                        .rows
                        .iter()
                        .filter_map(|row| row.task.as_ref().map(|task| (row, task)))
                        .find(|(row, task)| {
                            company.projects.get(row.project).is_some_and(|project| project.id == run.project)
                                && run.task_key.as_deref() == Some(task.key.as_str())
                        })
                        .and_then(|(_, task)| task.id.clone());
                    let mut buttons: Vec<AnyElement> = crate::shell::templates::companies::run_need_actions(run, now)
                        .into_iter()
                        .enumerate()
                        .map(|(n, (label, act))| {
                            let probe = format!("home-need-{ix}-{}", label.to_lowercase().replace(' ', "-"));
                            let button = Button::new(SharedString::from(probe.clone()), label)
                                .variant(if n == 0 { ButtonVariant::Outline } else { ButtonVariant::Ghost })
                                .size(ButtonSize::Xs)
                                .on_click(cx.listener(move |this, _, window, cx| this.need_action(act.clone(), window, cx)));
                            probed(probe, button).into_any_element()
                        })
                        .collect();
                    div()
                        .flex()
                        .items_start()
                        .gap_3()
                        .px_4()
                        .py_3()
                        .border_t_1()
                        .border_color(theme.border)
                        .child(match run.fox.as_deref() {
                            Some(fox) => face_of(fox, 32.0),
                            None => crate::shell::molecules::foxes::fox_avatar(&who, None, 32.0),
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(probed(
                                            format!("home-need-{ix}-glyph-{}", crate::shell::atoms::glyphs::Glyph::of(&run.state).name()),
                                            crate::shell::state_glyph(&run.state, 14.0, format!("home-need-{ix}"), theme, cx),
                                        ))
                                        .child(div().min_w_0().child(head)),
                                )
                                .child(div().text_sm().when(!question, |this| this.text_color(theme.muted_foreground)).child(ask))
                                .children(id.map(|id| div().text_xs().font_family(mono.clone()).text_color(theme.muted_foreground).child(id)))
                                // A question keeps its buttons at the right; the others put theirs
                                // under the words, which need the width.
                                .when(!question, |this| this.child(div().pt_2().flex().justify_end().gap_1().children(buttons.drain(..)))),
                        )
                        .when(question, |this| this.child(div().flex().gap_1().children(buttons)))
                        .into_any_element()
                },
                other => div().border_t_1().border_color(theme.border).child(self.need_row("home", ix, company, other, now, theme, cx)).into_any_element(),
            })
            .collect();
        let count = needs.len();
        div()
            .rounded(px(12.0))
            .border_1()
            .border_color(theme.border)
            .bg(brand::panel_raised())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .py_3()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Needs you"))
                    .when(count > 0, |this| {
                        this.child(probed(
                            "home-see-all",
                            div()
                                .id("home-see-all")
                                .text_xs()
                                .font_family(mono.clone())
                                .text_color(theme.muted_foreground)
                                .cursor_pointer()
                                .hover(|this| this.text_color(theme.foreground))
                                .child(count.to_string())
                                .on_click(cx.listener(|this, _, _, cx| this.go(Page::Inbox, cx))),
                        ))
                    }),
            )
            .when(rows.is_empty(), |this| {
                this.child(
                    div()
                        .px_4()
                        .py_3()
                        .border_t_1()
                        .border_color(theme.border)
                        .child(quiet("Nothing waits on you right now.", theme)),
                )
            })
            .child(crate::shell::atoms::list_motion::motion_list(
                &format!("home-needs-{}", company.path.display()),
                keys.into_iter().zip(rows).collect(),
                cx,
            ))
            .into_any_element()
    }

    /// Recent activity: the latest events, newest first.
    pub(in crate::shell) fn activity_card(&self, company: &CompanyView, now: u64, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        let you = self.user_label();
        let name_of = |id: &str| {
            if id == GOD {
                if you == "You" { "You".to_string() } else { you.clone() }
            } else {
                company.profile(id).map(|fox| fox.name.clone()).unwrap_or_else(|| id.to_string())
            }
        };
        let rows: Vec<AnyElement> = company
            .home
            .activity
            .iter()
            .take(6)
            .enumerate()
            .map(|(ix, event)| {
                let (head, task, tail) = event_words(event, &name_of);
                let when = loomfox_core::time::parse_rfc3339(&event.ts).map(|then| loomfox_core::time::age(then, now)).unwrap_or_default();
                probed_wide(
                    format!("home-event-{ix}"),
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_4()
                        .py(px(10.0))
                        .border_t_1()
                        .border_color(theme.border)
                        .text_size(px(13.0))
                        .child(div().w(px(30.0)).flex_none().text_xs().font_family(mono.clone()).text_color(theme.muted_foreground).child(when))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_baseline()
                                .gap(px(4.0))
                                .overflow_hidden()
                                .when(!head.trim().is_empty(), |this| this.child(div().flex_none().child(head.trim().to_string())))
                                .children(task.map(|task| div().flex_none().font_family(mono.clone()).child(task)))
                                .when(!tail.trim().is_empty(), |this| {
                                    this.child(div().min_w_0().truncate().child(tail.trim().to_string()))
                                }),
                        ),
                )
            })
            .collect();
        div()
            .rounded(px(12.0))
            .border_1()
            .border_color(theme.border)
            .bg(brand::panel_raised())
            .child(div().px_4().py_3().font_weight(FontWeight::SEMIBOLD).child("Recent activity"))
            .when(rows.is_empty(), |this| {
                this.child(
                    div().px_4().py_3().border_t_1().border_color(theme.border).child(quiet("What your team does shows here.", theme)),
                )
            })
            .children(rows)
            .into_any_element()
    }
}

impl Shell {
    /// Working now: each live run with Stop, then each paused bot, then who is idle and the next
    /// scheduled workflow run.
    pub(in crate::shell) fn working_card(
        &self,
        company: &CompanyView,
        states: &[(&FoxView, WorkerState)],
        now: u64,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut rows: Vec<AnyElement> = company
            .home
            .runs
            .iter()
            .filter(|run| !run.needs_you)
            .enumerate()
            .map(|(ix, run)| self.run_row(ix, company, run, now, theme, cx))
            .collect();
        rows.extend(states.iter().filter(|(_, state)| matches!(state, WorkerState::Paused | WorkerState::OverBudget)).map(|(fox, _)| {
            let title = match fox.role.as_deref().map(crate::shell::organisms::workflow_chat::role_label) {
                Some(role) => format!("{} · {role}", fox.name),
                None => fox.name.clone(),
            };
            probed_wide(
                format!("home-paused-{}", fox.id),
                list_row(crate::shell::molecules::foxes::fox_avatar(&fox.name, fox.portrait.as_ref(), 28.0), &title, &paused_line(fox), theme),
            )
        }));
        let idle: Vec<String> =
            states.iter().filter(|(_, state)| *state == WorkerState::Idle).map(|(fox, _)| fox.name.clone()).collect();
        let today = crate::shell::organisms::workflow_runs::local_now();
        let next = company
            .workflows
            .iter()
            .filter_map(|workflow| loomfox_core::workflow_run::next(workflow, &today).map(|(slot, label)| (slot, workflow.name.clone(), label)))
            .min();
        let footer = idle_line(&idle, next.as_ref().map(|(_, name, label)| (name.as_str(), label.as_str())));
        let body = if rows.is_empty() {
            vec![div().px_4().py_3().child(quiet("When a bot starts a task it shows here, with Stop.", theme)).into_any_element()]
        } else {
            rows
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .rounded(px(12.0))
                    .border_1()
                    .border_color(theme.border)
                    .bg(brand::panel_raised())
                    .child(div().px_4().py_3().font_weight(FontWeight::SEMIBOLD).child("Working now"))
                    .child(div().border_t_1().border_color(theme.border).py_1().children(body)),
            )
            .children(footer.map(|line| probed("home-idle", div().px_1().text_sm().text_color(theme.muted_foreground).child(line))))
            .into_any_element()
    }
}

/// "Paused · over budget", or the reason the bot was paused.
fn paused_line(fox: &FoxView) -> String {
    if over_budget(fox) || fox.paused_reason.as_deref() == Some("budget") {
        return "Paused · over budget".into();
    }
    match fox.paused_reason.as_deref() {
        Some(reason) if !reason.is_empty() => format!("Paused · {reason}"),
        _ => "Paused".into(),
    }
}

/// "Piper and Reed are idle. Next scheduled run: Weekly episode, Mon 09:00." Either half alone,
/// or None when no one is idle and nothing is scheduled.
pub(in crate::shell) fn idle_line(idle: &[String], next: Option<(&str, &str)>) -> Option<String> {
    let who = match idle {
        [] => None,
        [one] => Some(format!("{one} is idle.")),
        [first, second] => Some(format!("{first} and {second} are idle.")),
        [first, second, third] => Some(format!("{first}, {second} and {third} are idle.")),
        [first, second, rest @ ..] => Some(format!("{first}, {second} and {} more are idle.", rest.len())),
    };
    let next = next.map(|(name, when)| format!("Next scheduled run: {name}, {when}."));
    match (who, next) {
        (None, None) => None,
        (who, next) => Some([who, next].into_iter().flatten().collect::<Vec<_>>().join(" ")),
    }
}

#[derive(Clone)]
enum TaskAction {
    Open,
    Answer(RunView),
    Stop(RunView),
}

/// The parts that are there, joined with " · ".
fn join(parts: &[Option<String>]) -> String {
    parts.iter().flatten().filter(|part| !part.is_empty()).cloned().collect::<Vec<_>>().join(" · ")
}

/// A target: two rings.
pub(in crate::shell) fn target_icon(size: f32) -> AnyElement {
    div()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border(px(1.5))
        .border_color(brand::apricot())
        .child(div().size(px(size * 0.36)).rounded_full().border(px(1.5)).border_color(brand::apricot()))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_idle_line_names_who_is_idle_and_the_next_run() {
        let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        let next = Some(("Weekly episode", "Mon 09:00"));
        assert_eq!(
            idle_line(&names(&["Piper", "Reed"]), next).as_deref(),
            Some("Piper and Reed are idle. Next scheduled run: Weekly episode, Mon 09:00.")
        );
        assert_eq!(idle_line(&names(&["Piper"]), None).as_deref(), Some("Piper is idle."));
        assert_eq!(idle_line(&names(&["A", "B", "C"]), None).as_deref(), Some("A, B and C are idle."));
        assert_eq!(idle_line(&names(&["A", "B", "C", "D", "E"]), None).as_deref(), Some("A, B and 3 more are idle."));
        assert_eq!(idle_line(&[], next).as_deref(), Some("Next scheduled run: Weekly episode, Mon 09:00."));
        assert_eq!(idle_line(&[], None), None);
    }

    #[test]
    fn days_read_relative_in_local_time() {
        // 2026-12-07 05:00 in UTC+9 is 2026-12-06 20:00 UTC, a Monday there.
        let now = loomfox_core::time::parse_rfc3339("2026-12-06T20:00:00Z").unwrap();
        let at = |text: &str| loomfox_core::time::parse_rfc3339(text).unwrap();
        let kst = 9 * 3600;
        assert_eq!(day_word_at(at("2026-12-07T10:00:00Z"), now, kst), "today");
        assert_eq!(day_word_at(at("2026-12-08T09:00:00Z"), now, kst), "tomorrow");
        assert_eq!(day_word_at(at("2026-12-06T10:00:00Z"), now, kst), "yesterday");
        assert_eq!(day_word_at(at("2026-12-09T03:00:00Z"), now, kst), "Wed");
        assert_eq!(day_word_at(at("2026-12-18T03:00:00Z"), now, kst), "Dec 18");
        assert_eq!(day_word_at(at("2026-12-08T09:00:00Z"), now, 0), "Tue");
        assert_eq!(short_counts(&[(1, "hire", "hires"), (1, "post", "posts"), (0, "x", "xs"), (2, "budget", "budgets")]), "1 hire · 1 post · +2");
        assert_eq!(short_counts(&[(0, "hire", "hires")]), "");
    }

    #[test]
    fn events_read_as_sentences() {
        let name = |id: &str| if id == GOD { "You".to_string() } else { id.to_uppercase() };
        let event = Event { verb: verb::STARTED.into(), by: GOD.into(), task: Some("ALX-4".into()), fox: Some("sam".into()), ..Event::default() };
        assert_eq!(event_words(&event, &name), ("SAM started ".into(), Some("ALX-4".into()), String::new()));
        let event = Event { verb: verb::REVIEW.into(), by: "reed".into(), task: Some("ALX-3".into()), fox: Some("reed".into()), ..Event::default() };
        assert_eq!(event_words(&event, &name).2, " for your review");
        let event = Event { verb: verb::HIRE_PROPOSED.into(), by: "reed".into(), detail: Some("Rio".into()), ..Event::default() };
        assert_eq!(event_words(&event, &name).0, "REED proposed hiring Rio");
    }
}
