//! The Workflows list and how runs stand: filter chips, each workflow's schedule, this run's
//! steps, last and next run and its On switch, templates and "Ask <lead> to set one up" (the
//! Workflows board); with a run open, the run status board (each workflow's status and
//! progress, and the run's steps with the approval it waits on); and a saved workflow's This
//! run, Past runs and settings cards (the WorkflowDetail boards).

use gpui::{AnyElement, Context, Div, FontWeight, Hsla, SharedString, Window, div, prelude::*, px};
use loomfox_core::approval::{Approval, Status as Decision};
use loomfox_core::workflow::{Step, Who, Workflow};
use loomfox_core::workflow_run::{self, Run, Status, StepRun, StepState};

use crate::data::CompanyView;
use crate::shell::Shell;
use crate::shell::atoms::glyphs::Glyph;
use crate::shell::organisms::workflow_chart::step_number;
use crate::shell::organisms::workflow_chat::{lead_of, role_label};
use crate::shell::pages::onboarding::probed;
use crate::shell::pages::workflows::{panel, who_label};
use crate::shell::templates::companies::{Page, card, page_scroll, probed_wide};
use crate::tokens::brand;
use crate::tokens::icons::{CHECK, CIRCLE_HELP, PLUS, icon};
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::switch::Switch;

/// The width of the steps column: room for a folded run's four pips.
const STEPS_W: f32 = 200.0;

/// The Workflows list's filter chips.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::shell) enum WfFilter {
    #[default]
    All,
    /// Its latest run hasn't finished.
    Working,
    /// Its latest run failed.
    Failed,
    /// Switched off.
    Paused,
}

impl WfFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::Working, Self::Failed, Self::Paused];

    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Working => "Working",
            Self::Failed => "Failed",
            Self::Paused => "Paused",
        }
    }

    /// Whether `workflow`, whose newest run is `latest`, shows under this chip.
    pub fn matches(self, workflow: &Workflow, latest: Option<&Run>) -> bool {
        match self {
            Self::All => true,
            Self::Working => latest.is_some_and(|run| !run.status.finished()),
            Self::Failed => latest.is_some_and(|run| run.status == Status::Failed),
            Self::Paused => workflow.paused,
        }
    }
}

/// Seconds since the Unix epoch of an RFC 3339 stamp.
/// How many past runs a workflow's page lists before All.
const PAST_RUNS: usize = 5;

fn secs(stamp: &str) -> Option<u64> {
    loomfox_core::time::parse_rfc3339(stamp)
}

/// Dollars as the pages show them: "$0.40".
/// `2026-12-08` as "Dec 8".
fn month_day(date: &str) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut parts = date.split('-').skip(1).filter_map(|part| part.parse::<usize>().ok());
    match (parts.next(), parts.next()) {
        (Some(month @ 1..=12), Some(day)) => format!("{} {day}", MONTHS[month - 1]),
        _ => date.to_string(),
    }
}

fn usd(amount: f64) -> String {
    format!("${amount:.2}")
}

/// A run's word for how it stands, the task-state token's: "Working", "Needs you", "Paused",
/// "Done", "Stopped", "Failed".
pub(in crate::shell) fn status_word(status: Status) -> &'static str {
    Glyph::of_run(status).word()
}

/// A run's colour: its task-state shape's (a quiet one's words stay muted).
fn status_color(status: Status, theme: &Theme) -> Hsla {
    let glyph = Glyph::of_run(status);
    if glyph.quiet() { theme.muted_foreground } else { glyph.color(theme) }
}

/// A step's state as a task-state shape: Working, Needs you (a step for you), Paused (asking
/// about its budget or who takes it), Failed, Stopped, Done, Queued.
pub(in crate::shell) fn step_glyph(state: StepState) -> Glyph {
    match state {
        StepState::Done => Glyph::Done,
        StepState::Working => Glyph::Working,
        StepState::WaitingYou => Glyph::NeedsYou,
        StepState::Paused => Glyph::Paused,
        StepState::Failed => Glyph::Failed,
        StepState::Stopped => Glyph::Stopped,
        StepState::Queued => Glyph::Queued,
    }
}

/// A step's colour: its shape's, muted when quiet.
fn step_color(state: StepState, theme: &Theme) -> Hsla {
    let glyph = step_glyph(state);
    if glyph.quiet() { theme.muted_foreground } else { glyph.color(theme) }
}

/// The list's Last run: "Working · step 2 of 5" while it runs, "Done 31m ago · $0.40" or
/// "Failed 6d ago · tests failed" once it has ended. `cost` is what its steps spent, if known.
pub(in crate::shell) fn last_run_text(run: &Run, steps: usize, now: u64, cost: Option<f64>) -> String {
    let at = (run.step + 1).min(steps.max(1));
    if !run.status.finished() {
        return format!("{} · step {at} of {steps}", status_word(run.status));
    }
    let when = run.ended.as_deref().or(Some(run.started.as_str())).and_then(secs).map(|then| loomfox_core::time::ago(then, now));
    let mut text = match when {
        Some(when) => format!("{} {when}", status_word(run.status)),
        None => status_word(run.status).to_string(),
    };
    match run.status {
        Status::Done => {
            if let Some(cost) = cost.filter(|cost| *cost > 0.0) {
                text.push_str(&format!(" · {}", usd(cost)));
            }
        },
        _ if !run.reason.is_empty() => text.push_str(&format!(" · {}", run.reason.trim_end_matches('.'))),
        _ => {},
    }
    text
}

/// One step's line in a run: "Done in 6m", "Working · 12m", "Needs you · waiting 8m",
/// "Queued · will land in Needs you"; "Not reached" once the run has ended (`over`: stopped or
/// failed) before it, so nothing promises Needs you.
pub(in crate::shell) fn step_text(state: StepState, took: Option<&StepRun>, who: &Who, over: bool, now: u64) -> String {
    let started = took.and_then(|step| secs(&step.started));
    let since = || started.map(|then| loomfox_core::time::age(then, now));
    match state {
        StepState::Done => match (started, took.and_then(|step| step.ended.as_deref()).and_then(secs)) {
            (Some(from), Some(to)) => format!("Done in {}", loomfox_core::time::short_age(to.saturating_sub(from).max(60))),
            _ => "Done".into(),
        },
        StepState::Working => since().map(|age| format!("Working · {age}")).unwrap_or_else(|| "Working".into()),
        StepState::WaitingYou => since().map(|age| format!("Needs you · waiting {age}")).unwrap_or_else(|| "Needs you".into()),
        StepState::Paused => "Paused · asking you".into(),
        StepState::Failed => "Failed".into(),
        StepState::Stopped => "Stopped".into(),
        StepState::Queued if over => "Not reached".into(),
        StepState::Queued if *who == Who::You => "Queued · will land in Needs you".into(),
        StepState::Queued => "Queued".into(),
    }
}

/// Whether step `ix` is next: queued, right after the step a still-going run is on.
pub(in crate::shell) fn is_next(states: &[StepState], ix: usize) -> bool {
    ix > 0 && states.get(ix) == Some(&StepState::Queued) && matches!(states[ix - 1], StepState::Working | StepState::WaitingYou | StepState::Paused)
}

/// A step's line in a run, as [`step_text`] says it, except that the next step (one for a bot)
/// says whom it waits for: "Queued · waits for Fern".
fn run_step_text(states: &[StepState], ix: usize, run: &Run, workflow: &Workflow, company: &CompanyView, now: u64) -> String {
    let step = &workflow.steps[ix];
    match ix.checked_sub(1).and_then(|prev| workflow.steps.get(prev)).filter(|_| step.who != Who::You && is_next(states, ix)) {
        Some(prev) => format!("Queued · waits for {}", who_name(prev, took(run, ix - 1), company)),
        None => step_text(states[ix], took(run, ix), &step.who, run.status.finished(), now),
    }
}

/// Who does a step, by name: "you", the bot who took it, else its bot or choice.
fn who_name(step: &Step, taken: Option<&StepRun>, company: &CompanyView) -> String {
    match (&step.who, taken.and_then(|step| step.worker.as_deref())) {
        (Who::You, _) => "you".to_string(),
        (_, Some(worker)) => company.profile(worker).map(|fox| fox.name.clone()).unwrap_or_else(|| worker.to_string()),
        (who, None) => who_label(who, company),
    }
}

/// The last time run `run` took step `ix` (a step sent back is taken again).
fn took(run: &Run, ix: usize) -> Option<&StepRun> {
    run.steps.iter().rev().find(|step| step.step == ix)
}

/// What a run's steps spent this month, None when none of them has a known cost.
fn run_cost(run: &Run, company: &CompanyView) -> Option<f64> {
    let costs: Vec<f64> = run.steps.iter().filter_map(|step| step.dispatch).filter_map(|n| company.dispatch_usd.get(&n).copied()).collect();
    (!costs.is_empty()).then(|| costs.iter().sum())
}

fn step_cost(step: Option<&StepRun>, company: &CompanyView) -> Option<f64> {
    step.and_then(|step| step.dispatch).and_then(|n| company.dispatch_usd.get(&n).copied())
}

/// A run step's marker: a check when done, the step's number while on it or before.
fn step_dot(n: usize, state: StepState, theme: &Theme, mono: SharedString) -> Div {
    let base = div().size(px(20.0)).flex_none().rounded_full().flex().items_center().justify_center().text_size(px(10.0)).font_family(mono);
    // The task-state token's colour: amber working, orange needs you or stopped, red failed,
    // warm white done, grey paused and queued.
    let color = step_glyph(state).tint();
    match state {
        StepState::Done => base.bg(color.opacity(0.18)).child(icon(CHECK).size(px(11.0)).text_color(color)),
        StepState::Queued | StepState::Paused => base.border_1().border_color(theme.border).text_color(theme.muted_foreground).child(n.to_string()),
        StepState::Failed | StepState::Stopped => base.bg(color.opacity(0.2)).text_color(color).child(n.to_string()),
        StepState::Working | StepState::WaitingYou => base.bg(color).text_color(brand::ink()).child(n.to_string()),
    }
}

/// A step's state as its task-state glyph (still: the run list redraws, it doesn't spin).
fn state_glyph(state: StepState, _theme: &Theme) -> AnyElement {
    let glyph = step_glyph(state);
    gpui::svg().data(glyph.svg()).size(px(12.0)).flex_none().text_color(glyph.tint()).into_any_element()
}

/// Who a step's face shows: the worker who took it, its worker, or you; None for a worker
/// choice nobody has taken yet.
fn step_face(who: &Who, took: Option<&StepRun>, company: &CompanyView, theme: &Theme, size: f32) -> AnyElement {
    let worker = took.and_then(|step| step.worker.as_deref()).or(match who {
        Who::Worker { id } => Some(id.as_str()),
        _ => None,
    });
    match (who, worker) {
        (Who::You, _) => crate::shell::molecules::foxes::you_avatar(size, theme),
        (_, Some(id)) => {
            let fox = company.profiles.iter().find(|fox| fox.id == id);
            let name = fox.map(|fox| fox.name.as_str()).unwrap_or(id);
            crate::shell::molecules::foxes::fox_badge(name, fox.and_then(|fox| fox.portrait.as_ref()), size)
        },
        (_, None) => icon(CIRCLE_HELP).size(px(size)).text_color(theme.muted_foreground).into_any_element(),
    }
}

/// From this many steps a run's pips fold: its done steps in one, the step it is on, the next,
/// and "+N" for the rest.
const FOLD_FROM: usize = 5;

/// One pip of "Steps · this run".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::shell) enum Pip {
    /// This many done steps, as one check.
    Done(usize),
    /// Step `ix`, its face and state.
    Step(usize),
    /// This many steps after the ones shown.
    More(usize),
}

/// The pips for a run's step `states`: every step while there are fewer than [`FOLD_FROM`],
/// else the done ones folded, the one it is on (the first not done), the next and "+N".
pub(in crate::shell) fn pips(states: &[StepState]) -> Vec<Pip> {
    let len = states.len();
    if len < FOLD_FROM {
        return (0..len).map(Pip::Step).collect();
    }
    let Some(on) = states.iter().position(|state| *state != StepState::Done) else {
        return vec![Pip::Done(len)];
    };
    let mut out = Vec::new();
    if on > 0 {
        out.push(Pip::Done(on));
    }
    out.push(Pip::Step(on));
    if on + 1 < len {
        out.push(Pip::Step(on + 1));
    }
    if on + 2 < len {
        out.push(Pip::More(len - on - 2));
    }
    out
}

/// A pip's frame: a pill.
fn pip(theme: &Theme) -> Div {
    div().flex().flex_none().items_center().gap_1().pl(px(3.0)).pr(px(6.0)).py(px(2.0)).rounded_full().border_1().border_color(theme.border).bg(brand::panel_raised())
}

/// "Steps · this run": each step's face and state (a run's, else all queued) with › between;
/// from five steps the done ones fold into one check, then the step it is on, the next and
/// "+N", over a bar of how far it got.
fn step_dots(workflow: &Workflow, run: Option<&Run>, company: &CompanyView, theme: &Theme, mono: SharedString) -> Div {
    let states = match run {
        Some(run) => workflow_run::step_states(run, workflow.steps.len()),
        None => vec![StepState::Queued; workflow.steps.len()],
    };
    let plan = pips(&states);
    let folded = states.len() >= FOLD_FROM;
    let mut row = div().flex().items_center().gap_1();
    for (at, item) in plan.iter().enumerate() {
        if at > 0 {
            row = row.child(div().flex_none().text_xs().text_color(theme.muted_foreground).child("›"));
        }
        row = row.child(match *item {
            Pip::Step(ix) => {
                let taken = run.and_then(|run| took(run, ix));
                pip(theme).child(step_face(&workflow.steps[ix].who, taken, company, theme, 16.0)).child(state_glyph(states[ix], theme))
            },
            Pip::Done(n) => pip(theme)
                .px(px(6.0))
                .child(state_glyph(StepState::Done, theme))
                .child(div().text_xs().font_family(mono.clone()).child(n.to_string())),
            Pip::More(n) => pip(theme).px(px(6.0)).text_xs().font_family(mono.clone()).text_color(theme.muted_foreground).child(format!("+{n}")),
        });
    }
    if !folded {
        return row;
    }
    // How far it got: the done steps, then the one it is on in its state's colour.
    let total = states.len() as f32;
    let done = states.iter().filter(|state| **state == StepState::Done).count();
    let on = states.iter().find(|state| **state != StepState::Done).copied();
    let bar = div()
        .relative()
        .h(px(3.0))
        .w_full()
        .rounded_full()
        .bg(theme.border)
        .overflow_hidden()
        .child(div().absolute().left_0().top_0().h_full().w(gpui::relative(done as f32 / total)).bg(step_glyph(StepState::Done).tint().opacity(0.55)))
        .children(on.filter(|state| run.is_some() && *state != StepState::Queued).map(|state| {
            div().absolute().top_0().h_full().left(gpui::relative(done as f32 / total)).w(gpui::relative(1.0 / total)).bg(step_glyph(state).tint())
        }));
    div().flex().flex_col().gap_1().child(row).child(bar)
}

fn chip(id: String, label: String, on: bool, theme: &Theme) -> gpui::Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .px_3()
        .py_1()
        .rounded_full()
        .border_1()
        .text_sm()
        .cursor_pointer()
        .when(on, |this| this.border_color(brand::fox_orange()).bg(brand::fox_orange().opacity(0.14)).text_color(theme.foreground))
        .when(!on, |this| this.border_color(theme.border).text_color(theme.muted_foreground).hover(|this| this.text_color(theme.foreground)))
        .child(label)
}

/// A workflow template: its name and line on the card, and what Describe it is filled with.
struct Template {
    name: &'static str,
    line: &'static str,
    describe: &'static str,
}

/// `{lead}` is the company's lead's name.
const TEMPLATES: [Template; 3] = [
    Template {
        name: "Code review loop",
        line: "One bot builds, another reviews, and it goes back until it passes.",
        describe: "When I start it, one bot builds the change and another reviews it. If the review finds problems, it goes back to the builder until the review passes. Then I approve it.",
    },
    Template {
        name: "Incident response",
        line: "{lead} opens an incident, assigns a fix and writes the summary.",
        describe: "When I start it, {lead} opens an incident and works out what broke, assigns the fix to the bot who knows that part, and writes a short summary for me to approve.",
    },
    Template {
        name: "Onboard a new bot",
        line: "Hand a new hire skills, memory and a first small task.",
        describe: "When I start it, {lead} gives a new bot the skills and memory they need, then hands them a first small task, and I approve how it went.",
    },
];

impl Shell {
    /// The Workflows page: the list, and (with a run open) the run status panel beside it.
    pub(in crate::shell) fn workflows_page(&self, company: &CompanyView, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        let latest = |workflow: &Workflow| company.workflow_runs.get(&workflow.id).and_then(|runs| runs.first());
        let lead = lead_of(company).map(|fox| (fox.id.clone(), fox.name.clone(), fox.portrait.clone()));
        let status = self.wf.status.as_ref().and_then(|id| company.workflows.iter().find(|workflow| workflow.id == *id));
        let waiting: Vec<&Workflow> = company.workflows.iter().filter(|workflow| latest(workflow).is_some_and(|run| run.status == Status::WaitingYou)).collect();

        let new = probed(
            "wf-new",
            Button::new("wf-new", "New workflow")
                .size(ButtonSize::Sm)
                .rounded_full()
                .leading(icon(PLUS).size(px(14.0)))
                .on_click(cx.listener(|this, _, window, cx| this.new_workflow(window, cx))),
        );
        let ask = lead.clone().map(|(id, name, portrait)| {
            probed(
                "wf-ask-lead",
                Button::new("wf-ask-lead", format!("Ask {name} to set one up"))
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .rounded_full()
                    .leading(crate::shell::molecules::foxes::fox_badge(&name, portrait.as_ref(), 16.0))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_direct(id.clone(), cx))),
            )
        });
        let subtitle = match status {
            Some(_) => {
                let count = |is: &dyn Fn(Status) -> bool| company.workflows.iter().filter(|workflow| latest(workflow).is_some_and(|run| is(run.status))).count();
                format!(
                    "{} workflows · {} working · {} need you · {} failed",
                    company.workflows.len(),
                    count(&|status| status == Status::Running),
                    count(&|status| matches!(status, Status::WaitingYou | Status::Paused)),
                    count(&|status| status == Status::Failed),
                )
            },
            None => "Repeatable work your team runs on its own, on a schedule or when you start it.".to_string(),
        };
        let header = div()
            .flex()
            .items_start()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child("Workflows"))
                    .child(probed("wf-subtitle", div().text_sm().text_color(theme.muted_foreground).child(subtitle))),
            )
            .children(ask)
            .child(new);

        if company.workflows.is_empty() {
            let empty = probed(
                "wf-empty",
                div().text_color(theme.muted_foreground).child(
                    "No workflows yet. A workflow runs bots step by step, on a schedule or when you start it: \
                     a weekly report, or a fix that waits for your approval. Describe one and Loomfox drafts the steps.",
                ),
            );
            let body = div().flex().flex_col().gap_6().max_w(px(1100.0)).child(header).child(empty).child(self.wf_templates(company, theme, cx));
            return page_scroll("workflows-scroll", body);
        }

        // Runs waiting on you: one line that opens the first.
        let banner = waiting.first().filter(|_| status.is_none()).map(|first| {
            let id = first.id.clone();
            probed(
                "wf-waiting",
                div()
                    .id("wf-waiting")
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(brand::apricot().opacity(0.4))
                    .bg(brand::apricot().opacity(0.08))
                    .text_sm()
                    .cursor_pointer()
                    .child(div().size(px(8.0)).rounded_full().bg(brand::apricot()))
                    .child(div().flex_1().child(match waiting.len() {
                        1 => format!("1 run is waiting on your approval: {}", first.name),
                        n => format!("{n} runs are waiting on your approval"),
                    }))
                    .child(div().text_color(brand::apricot()).child("See run status →"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.wf.status = Some(id.clone());
                        cx.notify();
                    })),
            )
        });

        let body = match status {
            Some(open) => {
                let table = self.wf_status_table(company, open, theme, mono.clone(), cx);
                let side = self.wf_run_panel(company, open, theme, mono.clone(), window, cx);
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(header)
                    .child(div().w_full().flex().items_start().gap_4().child(div().flex_1().min_w_0().child(table)).child(div().w(px(340.0)).flex_none().overflow_hidden().child(side)))
            },
            None => div()
                .flex()
                .flex_col()
                .gap_5()
                .max_w(px(1180.0))
                .child(header)
                .children(banner)
                .child(self.wf_filter_chips(company, theme, cx))
                .child(self.wf_list_table(company, theme, mono.clone(), cx))
                .child(self.wf_templates(company, theme, cx)),
        };
        page_scroll("workflows-scroll", body)
    }

    fn wf_filter_chips(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let latest = |workflow: &Workflow| company.workflow_runs.get(&workflow.id).and_then(|runs| runs.first());
        let chips = WfFilter::ALL.into_iter().map(|filter| {
            let count = company.workflows.iter().filter(|workflow| filter.matches(workflow, latest(workflow))).count();
            let name = format!("wf-filter-{}", filter.label().to_lowercase());
            probed(
                name.clone(),
                chip(name, format!("{} {count}", filter.label()), self.wf.filter == filter, theme).on_click(cx.listener(move |this, _, _, cx| {
                    this.wf.filter = filter;
                    cx.notify();
                })),
            )
        });
        div().flex().items_center().gap_2().children(chips).into_any_element()
    }

    /// The Workflows table: Workflow, Runs when, Steps · this run, Last run, Next, On.
    fn wf_list_table(&self, company: &CompanyView, theme: &Theme, mono: SharedString, cx: &mut Context<Self>) -> AnyElement {
        let now = loomfox_core::time::now_secs();
        let local = crate::shell::organisms::workflow_runs::local_now();
        let head = |text: &'static str, w: Option<f32>| {
            let cell = div().text_xs().font_family(mono.clone()).text_color(theme.muted_foreground).child(text);
            match w {
                Some(w) => cell.w(px(w)).flex_none(),
                None => cell.flex_1().min_w_0(),
            }
        };
        let header = div()
            .w_full()
            .flex()
            .items_center()
            .gap_4()
            .px_4()
            .py_2()
            .child(head("Workflow", None))
            .child(head("Runs when", Some(150.0)))
            .child(head("Steps · this run", Some(STEPS_W)))
            .child(head("Last run", Some(200.0)))
            .child(head("Next", Some(110.0)))
            .child(head("On", Some(44.0)));
        let mut rows: Vec<AnyElement> = vec![header.into_any_element()];
        let shown: Vec<(usize, &Workflow)> = company
            .workflows
            .iter()
            .enumerate()
            .filter(|(_, workflow)| self.wf.filter.matches(workflow, company.workflow_runs.get(&workflow.id).and_then(|runs| runs.first())))
            .collect();
        if shown.is_empty() {
            rows.push(probed("wf-filter-empty", div().px_4().py_3().text_sm().text_color(theme.muted_foreground).child("No workflows here.")));
        }
        for (ix, item) in shown {
            let run = company.workflow_runs.get(&item.id).and_then(|runs| runs.first());
            let open = item.clone();
            let line = item.steps.iter().map(|step| step.title.as_str()).collect::<Vec<_>>().join(", ");
            let last = match run {
                _ if item.paused => "Paused by you".to_string(),
                Some(run) => last_run_text(run, item.steps.len(), now, run_cost(run, company)),
                None => "Never run".to_string(),
            };
            let last_color = run.map(|run| status_color(run.status, theme)).filter(|_| run.is_some_and(|run| run.status != Status::Done)).unwrap_or(theme.muted_foreground);
            let next = workflow_run::next(item, &local).unwrap_or_else(|| "—".into());
            let id = item.id.clone();
            // Stops the click here: the row's own click would open the workflow.
            let toggle = Switch::new(("wf-on", ix), !item.paused).on_toggle(cx.listener(move |this, on: &bool, _, cx| {
                cx.stop_propagation();
                this.wf_set_on(id.clone(), *on, cx);
            }));
            let status_id = item.id.clone();
            let missed = crate::shell::organisms::workflow_runs::missed_of(item, company).map(|(_, label)| {
                let id = item.id.clone();
                crate::shell::organisms::workflow_runs::missed_line(format!("wf-missed-{ix}"), &label, theme, cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.wf_run(id.clone(), window, cx);
                }))
            });
            rows.push(probed_wide(
                format!("wf-row-{ix}"),
                div()
                    .id(("wf-row", ix))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_4()
                    .px_4()
                    .py_3()
                    .cursor_pointer()
                    .hover(|this| this.bg(theme.accent))
                    .when(item.paused, |this| this.opacity(0.6))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(div().font_weight(FontWeight::MEDIUM).truncate().child(item.name.clone()))
                            .child(div().text_sm().text_color(theme.muted_foreground).truncate().child(if line.is_empty() { item.summary() } else { line }))
                            .children(missed),
                    )
                    .child(div().w(px(150.0)).flex_none().text_sm().text_color(theme.muted_foreground).child(item.when.runs_when()))
                    .child(div().w(px(STEPS_W)).flex_none().child(step_dots(item, run, company, theme, mono.clone())))
                    .child(probed(
                        format!("wf-last-{ix}"),
                        div()
                            .id(("wf-last", ix))
                            .w(px(200.0))
                            .flex_none()
                            .text_sm()
                            .text_color(if item.paused { theme.muted_foreground } else { last_color })
                            .line_clamp(2)
                            .when(run.is_some(), |this| this.hover(|this| this.underline()))
                            .child(last)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.wf.status = Some(status_id.clone());
                                cx.notify();
                            })),
                    ))
                    .child(div().w(px(120.0)).flex_none().whitespace_nowrap().text_xs().font_family(mono.clone()).text_color(theme.muted_foreground).child(next))
                    .child(div().w(px(44.0)).flex_none().child(probed(format!("wf-on-{ix}"), toggle)))
                    .on_click(cx.listener(move |this, _, window, cx| this.wf_open(open.clone(), window, cx))),
            ));
        }
        card(rows, theme)
    }

    /// The run status table: Workflow, Steps, Status, Progress; a row opens its latest run.
    fn wf_status_table(&self, company: &CompanyView, open: &Workflow, theme: &Theme, mono: SharedString, cx: &mut Context<Self>) -> AnyElement {
        let head = |text: &'static str, w: Option<f32>| {
            let cell = div().text_xs().font_family(mono.clone()).text_color(theme.muted_foreground).child(text);
            match w {
                Some(w) => cell.w(px(w)).flex_none(),
                None => cell.flex_1().min_w_0(),
            }
        };
        let header = div()
            .flex()
            .items_center()
            .gap_4()
            .px_4()
            .py_2()
            .child(head("Workflow", None))
            .child(head("Steps", Some(STEPS_W)))
            .child(head("Status", Some(96.0)))
            .child(head("Progress", Some(110.0)));
        let mut rows: Vec<AnyElement> = vec![header.into_any_element()];
        for (ix, item) in company.workflows.iter().enumerate() {
            let run = company.workflow_runs.get(&item.id).and_then(|runs| runs.first());
            let started = run.and_then(|run| secs(&run.started)).map(loomfox_core::time::local);
            let line = match &started {
                Some(at) => format!("{} · last run {}", item.when.runs_when(), at.hm),
                None => item.when.runs_when(),
            };
            let status = match run {
                Some(run) => {
                    crate::shell::molecules::task_state::glyph_badge(Glyph::of_run(run.status), status_word(run.status), format!("wf-list-{ix}"), theme, cx)
                },
                None => div().text_sm().text_color(theme.muted_foreground).child("Never run").into_any_element(),
            };
            let progress = match run {
                None => "—".to_string(),
                Some(run) if run.status == Status::WaitingYou => "Your review".to_string(),
                Some(run) if run.status == Status::Done => match (started.as_ref(), run.ended.as_deref().and_then(secs), secs(&run.started)) {
                    (Some(at), Some(end), Some(from)) => format!("{} · {}", month_day(&at.date), loomfox_core::time::short_age(end.saturating_sub(from).max(60))),
                    _ => "Done".to_string(),
                },
                Some(run) => format!("Step {} of {}", (run.step + 1).min(item.steps.len().max(1)), item.steps.len()),
            };
            let id = item.id.clone();
            let selected = item.id == open.id;
            rows.push(probed_wide(
                format!("wf-srow-{ix}"),
                div()
                    .id(("wf-srow", ix))
                    .flex()
                    .items_center()
                    .gap_4()
                    .px_4()
                    .py_3()
                    .cursor_pointer()
                    .when(selected, |this| this.bg(theme.accent))
                    .hover(|this| this.bg(theme.accent))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(div().font_weight(FontWeight::MEDIUM).truncate().child(item.name.clone()))
                            .child(div().text_sm().text_color(theme.muted_foreground).truncate().child(line)),
                    )
                    .child(div().w(px(STEPS_W)).flex_none().child(step_dots(item, run, company, theme, mono.clone())))
                    .child(div().w(px(96.0)).flex_none().flex().child(status))
                    .child(div().w(px(110.0)).flex_none().text_sm().text_color(theme.muted_foreground).truncate().child(progress))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.wf.status = Some(id.clone());
                        cx.notify();
                    })),
            ));
        }
        card(rows, theme)
    }

    /// The run status panel: workflow `open`'s latest run, its steps, and what it waits on.
    fn wf_run_panel(&self, company: &CompanyView, open: &Workflow, theme: &Theme, mono: SharedString, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let close = probed(
            "wf-status-close",
            div()
                .id("wf-status-close")
                .px_2()
                .text_color(theme.muted_foreground)
                .cursor_pointer()
                .hover(|this| this.text_color(theme.foreground))
                .child("×")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.wf.status = None;
                    cx.notify();
                })),
        );
        let runs = company.workflow_runs.get(&open.id).map(Vec::as_slice).unwrap_or_default();
        let title = div().flex().items_center().gap_2().child(div().flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD).truncate().child(open.name.clone())).child(close);
        let Some(run) = runs.first() else {
            return probed(
                "wf-run-panel",
                panel(theme).child(title).child(div().text_sm().text_color(theme.muted_foreground).child("No runs yet. Run it from its page, or wait for its schedule.")),
            );
        };
        let now = loomfox_core::time::now_secs();
        let number = workflow_run::number(runs, &run.id).unwrap_or(1);
        let started = secs(&run.started);
        let mut line = format!("Run {number}");
        if let Some(from) = started {
            line.push_str(&format!(" · started {}", loomfox_core::time::local(from).hm));
            if !run.status.finished() {
                line.push_str(&format!(" · {} so far", loomfox_core::time::age(from, now)));
            }
        }
        let states = workflow_run::step_states(run, open.steps.len());
        let done = states.iter().filter(|state| **state == StepState::Done).count();
        let total = open.steps.len().max(1);
        let progress = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_xs().font_family(mono.clone()).text_color(theme.muted_foreground).child(format!("{done} of {} steps done", open.steps.len())))
            .child(
                div()
                    .h(px(4.0))
                    .w_full()
                    .rounded_full()
                    .bg(theme.border)
                    .child(div().h_full().rounded_full().bg(status_color(run.status, theme)).w(gpui::relative(done as f32 / total as f32))),
            );
        let approval = run.approval.and_then(|n| company.home.approvals.iter().find(|item| item.n == n));
        let steps = self.wf_run_steps(company, open, run, approval, true, theme, mono.clone(), window, cx);
        let body = panel(theme)
            .child(title)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().text_sm().text_color(theme.muted_foreground).child(line))
                    .child(div().text_sm().text_color(status_color(run.status, theme)).child(status_word(run.status))),
            )
            .when(!run.reason.is_empty() && run.status != Status::WaitingYou, |this| this.child(div().text_sm().text_color(theme.muted_foreground).child(run.reason.clone())))
            .child(progress)
            .child(steps)
            .child(
                div()
                    .text_xs()
                    .font_family(mono)
                    .text_color(theme.muted_foreground)
                    .truncate()
                    .child(format!("workflows/{}/workflow.toml", open.id)),
            );
        probed_wide("wf-run-panel", body)
    }

    /// A run's steps, one row each: who, how it stands, what it cost; the one waiting on you
    /// carries its approval's summary and Approve / Send back / Open.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::shell) fn wf_run_steps(
        &self,
        company: &CompanyView,
        workflow: &Workflow,
        run: &Run,
        approval: Option<&Approval>,
        compact: bool,
        theme: &Theme,
        mono: SharedString,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now = loomfox_core::time::now_secs();
        let states = workflow_run::step_states(run, workflow.steps.len());
        let rows = workflow.steps.iter().zip(states.iter().copied()).enumerate().map(|(ix, (step, state))| {
            let taken = took(run, ix);
            let who = who_name(step, taken, company);
            let cost = step_cost(taken, company).filter(|cost| *cost > 0.0).map(usd);
            let mut meta = format!("{who} · {}", run_step_text(&states, ix, run, workflow, company, now));
            if let Some(cost) = &cost {
                meta.push_str(&format!(" · {cost}"));
            }
            let asks = matches!(state, StepState::WaitingYou | StepState::Paused);
            let ask = approval.filter(|item| asks && item.status == Decision::Pending).map(|item| {
                let n = item.n;
                div()
                    .mt_1()
                    .p_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(brand::apricot().opacity(0.4))
                    .bg(brand::apricot().opacity(0.06))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when(!item.summary.is_empty(), |this| this.child(div().text_sm().child(item.summary.clone())))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .child(probed(
                                "wf-approve",
                                Button::new("wf-approve", "Approve").size(ButtonSize::Sm).rounded_full().on_click(cx.listener(move |this, _, _, cx| {
                                    this.decide(n, Decision::Approved, None, cx);
                                })),
                            ))
                            .child(probed(
                                "wf-send-back",
                                Button::new("wf-send-back", "Send back")
                                    .variant(ButtonVariant::Outline)
                                    .size(ButtonSize::Sm)
                                    .rounded_full()
                                    .on_click(cx.listener(move |this, _, window, cx| this.open_changes(n, window, cx))),
                            ))
                            .child(probed(
                                "wf-open-approval",
                                Button::new("wf-open-approval", "Open")
                                    .variant(ButtonVariant::Ghost)
                                    .size(ButtonSize::Sm)
                                    .rounded_full()
                                    .on_click(cx.listener(move |this, _, _, cx| this.go(Page::Approval(n), cx))),
                            )),
                    )
            });
            let color = match state {
                StepState::Done => theme.muted_foreground,
                state => step_color(state, theme),
            };
            let stop = (state == StepState::Working).then(|| {
                let (workflow, run) = (workflow.id.clone(), run.id.clone());
                probed(
                    format!("wf-stop-{ix}"),
                    Button::new(("wf-stop", ix), "Stop")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Xs)
                        .on_click(cx.listener(move |this, _, _, cx| this.wf_stop_run(workflow.clone(), run.clone(), cx))),
                )
            });
            probed_wide(
                format!("wf-rstep-{ix}"),
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .py(px(if compact { 6.0 } else { 8.0 }))
                    .child(step_dot(ix + 1, state, theme, mono.clone()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(step.title.clone()))
                            .child(div().text_xs().text_color(color).child(meta))
                            .children(ask),
                    )
                    .children(stop),
            )
        });
        div().flex().flex_col().children(rows).into_any_element()
    }

    /// Start from a template: a card each, opening New workflow with Describe it filled in.
    fn wf_templates(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let lead = lead_of(company).map(|fox| fox.name.clone()).unwrap_or_else(|| "The lead".into());
        let cards = TEMPLATES.iter().enumerate().map(|(ix, template)| {
            let describe = template.describe.replace("{lead}", &lead);
            div().flex_1().min_w_0().child(probed_wide(
                format!("wf-template-{ix}"),
                div()
                    .id(("wf-template", ix))
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_4()
                    .rounded_lg()
                    .border_1()
                    .border_dashed()
                    .border_color(theme.border)
                    .cursor_pointer()
                    .hover(|this| this.border_color(brand::fox_orange()))
                    .child(div().font_weight(FontWeight::MEDIUM).child(template.name))
                    .child(div().text_sm().text_color(theme.muted_foreground).child(template.line.replace("{lead}", &lead)))
                    .on_click(cx.listener(move |this, _, window, cx| this.wf_from_template(describe.clone(), window, cx))),
            ))
        });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Start from a template"))
            .child(div().flex().gap_3().children(cards))
            .into_any_element()
    }

    /// New workflow, with Describe it filled in from a template (Generate drafts it).
    fn wf_from_template(&mut self, describe: String, window: &mut Window, cx: &mut Context<Self>) {
        self.new_workflow(window, cx);
        self.wf.describe.text.update(cx, |input, cx| input.set_text(&describe, window, cx));
    }

    /// The On switch: the workflow's schedule starts runs, or doesn't.
    fn wf_set_on(&mut self, id: String, on: bool, cx: &mut Context<Self>) {
        let Some(path) = self.current_company().map(|company| company.path.clone()) else { return };
        if let Err(why) = loomfox_core::workflow::set_paused(&path, &id, !on) {
            self.wf.run_note = Some(why);
        }
        if self.wf.draft.id == id {
            self.wf.draft.paused = !on;
        }
        self.reload(cx);
        cx.notify();
    }

    /// Opens a saved workflow's page, reading (not editing) it.
    pub(in crate::shell) fn wf_open(&mut self, workflow: Workflow, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_workflow(workflow, window, cx);
        self.wf.editing = false;
    }

    /// Opens workflow `id`'s page, or (`status`) Workflows with its latest run in the panel.
    #[cfg(feature = "screenshot")]
    pub(in crate::shell) fn show_workflow(&mut self, id: &str, status: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(workflow) = self.current_company().and_then(|company| company.workflows.iter().find(|workflow| workflow.id == id).cloned()) else {
            return;
        };
        if status {
            self.wf.status = Some(workflow.id);
            self.go(Page::Workflows, cx);
        } else {
            self.wf_open(workflow, window, cx);
        }
    }

    /// A saved workflow's header actions while it is read: On, Edit steps, Run now.
    pub(in crate::shell) fn wf_view_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let id = self.wf.draft.id.clone();
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .child(probed("wf-on", Switch::new("wf-on-detail", !self.wf.draft.paused).on_toggle(cx.listener(move |this, on: &bool, _, cx| this.wf_set_on(id.clone(), *on, cx)))))
                    .child(if self.wf.draft.paused { "Off" } else { "On" }),
            )
            .child(probed(
                "wf-edit-steps",
                Button::new("wf-edit-steps", "Edit steps").variant(ButtonVariant::Outline).size(ButtonSize::Sm).rounded_full().on_click(cx.listener(|this, _, _, cx| {
                    this.wf.editing = true;
                    cx.notify();
                })),
            ))
            .child(probed(
                "wf-run-now",
                Button::new("wf-run-now", "Run now").size(ButtonSize::Sm).rounded_full().on_click(cx.listener(|this, _, window, cx| this.wf_run_now(window, cx))),
            ))
            .into_any_element()
    }

    /// The chart bar's line while a saved workflow is read: its latest run, where it is.
    pub(in crate::shell) fn wf_run_label(&self, company: &CompanyView) -> String {
        let runs = company.workflow_runs.get(&self.wf.draft.id).map(Vec::as_slice).unwrap_or_default();
        let steps = self.wf.draft.steps.len();
        match runs.first() {
            None => "No runs yet".into(),
            Some(run) => {
                let number = workflow_run::number(runs, &run.id).unwrap_or(1);
                if run.status.finished() {
                    format!("Run #{number} · {}", status_word(run.status).to_lowercase())
                } else {
                    format!("Run #{number} · step {} of {steps}", (run.step + 1).min(steps.max(1)))
                }
            },
        }
    }

    /// The right side while a saved workflow is read: This run, Past runs, Settings.
    pub(in crate::shell) fn wf_view_cards(&self, company: &CompanyView, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        let draft = &self.wf.draft;
        let runs = company.workflow_runs.get(&draft.id).map(Vec::as_slice).unwrap_or_default();
        let now = loomfox_core::time::now_secs();
        let mut out = Vec::new();
        let this_run = match runs.first() {
            None => panel(theme).child(div().font_weight(FontWeight::SEMIBOLD).child("This run")).child(div().text_sm().text_color(theme.muted_foreground).child("No runs yet.")),
            Some(run) => {
                let number = workflow_run::number(runs, &run.id).unwrap_or(1);
                let started = secs(&run.started).map(|from| format!("started {}", loomfox_core::time::ago(from, now))).unwrap_or_default();
                let origin = match &run.slot {
                    Some(slot) => format!("From its schedule, {slot}"),
                    None => "Started by you".to_string(),
                };
                let approval = run.approval.and_then(|n| company.home.approvals.iter().find(|item| item.n == n));
                panel(theme)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child(format!("This run · #{number}")))
                            .child(div().text_xs().font_family(mono.clone()).text_color(theme.muted_foreground).child(started)),
                    )
                    .child(div().text_sm().text_color(theme.muted_foreground).child(origin))
                    .when(!run.reason.is_empty(), |this| this.child(div().text_sm().text_color(status_color(run.status, theme)).child(run.reason.clone())))
                    .child(self.wf_run_steps(company, draft, run, approval, true, theme, mono.clone(), window, cx))
            },
        };
        out.push(probed("wf-this-run", div().w_full().child(this_run)));
        if let Some(note) = &self.wf.run_note {
            out.push(probed("wf-run-note", div().text_sm().text_color(brand::apricot()).child(note.clone())));
        }
        if runs.len() > 1 {
            let rows = runs.iter().skip(1).take(if self.wf.all_runs { usize::MAX } else { PAST_RUNS }).map(|run| {
                let number = workflow_run::number(runs, &run.id).unwrap_or(0);
                let mut line = status_word(run.status).to_string();
                if let (Some(from), Some(to)) = (secs(&run.started), run.ended.as_deref().and_then(secs)) {
                    line.push_str(&format!(" · {}", loomfox_core::time::short_age(to.saturating_sub(from).max(60))));
                }
                if run.status == Status::Done {
                    if let Some(cost) = run_cost(run, company).filter(|cost| *cost > 0.0) {
                        line.push_str(&format!(" · {}", usd(cost)));
                    }
                } else if !run.reason.is_empty() {
                    line.push_str(&format!(" · {}", run.reason.trim_end_matches('.')));
                }
                let when = run.ended.as_deref().or(Some(run.started.as_str())).and_then(secs).map(|then| loomfox_core::time::ago(then, now)).unwrap_or_default();
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .py_1()
                    .child(div().w(px(36.0)).flex_none().text_sm().font_family(mono.clone()).text_color(theme.muted_foreground).child(format!("#{number}")))
                    .child(div().flex_1().min_w_0().text_sm().text_color(if run.status == Status::Done { theme.foreground } else { status_color(run.status, theme) }).child(line))
                    .child(div().flex_none().text_xs().font_family(mono.clone()).text_color(theme.muted_foreground).child(when))
            });
            // All lists every run here; Fewer goes back to the latest few.
            let all = (runs.len() - 1 > PAST_RUNS).then(|| {
                probed(
                    "wf-all-runs",
                    div()
                        .id("wf-all-runs")
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .cursor_pointer()
                        .hover(|this| this.text_color(theme.foreground))
                        .child(if self.wf.all_runs { "Fewer".to_string() } else { format!("All {} →", runs.len() - 1) })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.wf.all_runs = !this.wf.all_runs;
                            cx.notify();
                        })),
                )
            });
            let head = div().flex().items_center().child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child("Past runs")).children(all);
            out.push(probed("wf-past-runs", div().w_full().child(panel(theme).child(head).children(rows))));
        }
        let setting = |label: &str, value: String| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .text_sm()
                .child(div().flex_1().text_color(theme.muted_foreground).child(label.to_string()))
                .child(div().child(value))
        };
        let approves = draft.steps.iter().filter(|step| step.who == Who::You).map(|step| step.title.to_lowercase()).collect::<Vec<_>>();
        let works_in = [
            draft.works_in.project.as_ref().map(|id| company.projects.iter().find(|project| project.id == *id).map(|project| project.name.clone()).unwrap_or_else(|| id.clone())),
            draft.works_in.channel.as_ref().map(|channel| format!("#{channel}")),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        let settings = panel(theme)
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Settings"))
            .child(setting("Runs when", draft.when.runs_when()))
            .child(setting("Budget per run", format!("${}", crate::shell::pages::workflows::budget_text(draft.budget_per_run).if_empty("0"))))
            .child(setting("Your approval", if approves.is_empty() { "none".to_string() } else { approves.join(", ") }))
            .when(!works_in.is_empty(), |this| this.child(setting("Works in", works_in.join(" · "))));
        out.push(probed("wf-view-settings", div().w_full().child(settings)));
        out
    }

    /// The step list while a saved workflow is read: each step with its taker, the latest run's
    /// state and cost, and who it hands off to.
    pub(in crate::shell) fn wf_view_step_list(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        let draft = &self.wf.draft;
        let runs = company.workflow_runs.get(&draft.id).map(Vec::as_slice).unwrap_or_default();
        let run = runs.first().filter(|run| !run.status.finished()).or(runs.first());
        let states = match run {
            Some(run) => workflow_run::step_states(run, draft.steps.len()),
            None => vec![StepState::Queued; draft.steps.len()],
        };
        let now = loomfox_core::time::now_secs();
        let rows = draft.steps.iter().zip(states.iter().copied()).enumerate().map(|(ix, (step, state))| {
            let taken = run.and_then(|run| took(run, ix));
            let line = match run {
                Some(run) => run_step_text(&states, ix, run, draft, company, now),
                None => step_text(state, taken, &step.who, false, now),
            };
            let who = match &step.who {
                Who::You => format!("{} · you", self.user_label()),
                Who::Worker { id } => match company.profile(id) {
                    Some(fox) => match fox.role.as_deref().filter(|role| !role.is_empty()) {
                        Some(role) => format!("{} · {}", fox.name, role_label(role)),
                        None => fox.name.clone(),
                    },
                    None => id.clone(),
                },
                other => who_label(other, company),
            };
            let next = match draft.steps.get(ix + 1) {
                Some(next) => format!("→ {}", match &next.who {
                    Who::You => "you".to_string(),
                    other => who_label(other, company),
                }),
                None => "ends the run".to_string(),
            };
            let cost = step_cost(taken, company).filter(|cost| *cost > 0.0).map(usd).unwrap_or_else(|| "—".into());
            let color = step_color(state, theme);
            let on = matches!(state, StepState::Working | StepState::WaitingYou | StepState::Paused);
            let stop = run.filter(|_| state == StepState::Working).map(|run| {
                let (workflow, run) = (draft.id.clone(), run.id.clone());
                probed(
                    format!("wf-vstop-{ix}"),
                    Button::new(("wf-vstop", ix), "Stop")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Xs)
                        .on_click(cx.listener(move |this, _, _, cx| this.wf_stop_run(workflow.clone(), run.clone(), cx))),
                )
            });
            probed_wide(
                format!("wf-vstep-{ix}"),
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(div().pt(px(18.0)).child(step_number(ix + 1, on, 22.0, mono.clone())))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_3()
                            .p_3()
                            .rounded_lg()
                            .border_1()
                            .border_color(if on { brand::fox_orange() } else { theme.border })
                            .bg(brand::panel_raised())
                            .child(step_face(&step.who, taken, company, theme, 28.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(div().font_weight(FontWeight::MEDIUM).truncate().child(step.title.clone()))
                                    .child(div().text_xs().font_family(mono.clone()).text_color(theme.muted_foreground).truncate().child(who))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(state_glyph(state, theme))
                                            .child(div().min_w_0().text_sm().text_color(color).truncate().child(line)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .flex_col()
                                    .items_end()
                                    .gap_1()
                                    .child(div().text_sm().font_family(mono.clone()).text_color(theme.muted_foreground).child(cost))
                                    .child(div().text_xs().font_family(mono.clone()).text_color(theme.muted_foreground).child(next)),
                            )
                            .children(stop),
                    ),
            )
        });
        div()
            .id("wf-view-steps")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_4()
            .pb_4()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_sm().text_color(theme.muted_foreground).child("Steps run top to bottom. Each one hands off to the next when it reports back."))
            .children(rows)
            .into_any_element()
    }
}

trait IfEmpty {
    fn if_empty(self, other: &str) -> String;
}

impl IfEmpty for String {
    fn if_empty(self, other: &str) -> String {
        if self.is_empty() { other.to_string() } else { self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(status: Status, step: usize) -> Run {
        Run { status, step, started: "2026-12-07T09:00:00Z".into(), ..Run::default() }
    }

    #[test]
    fn filter_chips_pick_workflows_by_their_latest_run_and_switch() {
        let on = Workflow::default();
        let off = Workflow { paused: true, ..Workflow::default() };
        assert!(WfFilter::All.matches(&on, None));
        assert!(WfFilter::Working.matches(&on, Some(&run(Status::WaitingYou, 1))));
        assert!(!WfFilter::Working.matches(&on, Some(&run(Status::Done, 3))));
        assert!(WfFilter::Failed.matches(&on, Some(&run(Status::Failed, 0))));
        assert!(!WfFilter::Failed.matches(&on, None));
        assert!(WfFilter::Paused.matches(&off, None));
        assert!(!WfFilter::Paused.matches(&on, None));
    }

    #[test]
    fn the_next_step_is_the_queued_one_after_a_step_under_way() {
        use StepState::{Done, Failed, Queued, WaitingYou, Working};
        assert!(is_next(&[Done, Working, Queued, Queued], 2));
        assert!(!is_next(&[Done, Working, Queued, Queued], 3));
        assert!(is_next(&[WaitingYou, Queued], 1));
        assert!(!is_next(&[Failed, Queued], 1), "a failed run goes no further");
        assert!(!is_next(&[Queued, Queued], 0));
    }

    #[test]
    fn long_runs_fold_their_done_steps_and_show_the_next() {
        use StepState::{Done, Failed, Queued, Working};
        assert_eq!(pips(&[Done, Working, Queued]), vec![Pip::Step(0), Pip::Step(1), Pip::Step(2)]);
        assert_eq!(pips(&[Done, Working, Queued, Queued, Queued]), vec![Pip::Done(1), Pip::Step(1), Pip::Step(2), Pip::More(2)]);
        assert_eq!(pips(&[Queued; 5]), vec![Pip::Step(0), Pip::Step(1), Pip::More(3)]);
        assert_eq!(pips(&[Done; 6]), vec![Pip::Done(6)]);
        assert_eq!(pips(&[Done, Done, Done, Failed, Queued]), vec![Pip::Done(3), Pip::Step(3), Pip::Step(4)]);
        assert_eq!(pips(&[Done, Done, Done, Done, Working]), vec![Pip::Done(4), Pip::Step(4)]);
        assert!(pips(&[]).is_empty());
    }

    #[test]
    fn a_done_run_shows_its_day_short() {
        assert_eq!(month_day("2026-12-08"), "Dec 8");
        assert_eq!(month_day("2027-01-31"), "Jan 31");
        assert_eq!(month_day("someday"), "someday");
    }

    #[test]
    fn last_run_reads_as_the_list_shows_it() {
        let now = secs("2026-12-07T10:00:00Z").unwrap();
        assert_eq!(last_run_text(&run(Status::Running, 1), 5, now, None), "Working · step 2 of 5");
        let done = Run { ended: Some("2026-12-07T09:29:00Z".into()), ..run(Status::Done, 3) };
        assert_eq!(last_run_text(&done, 3, now, Some(0.4)), "Done 31m ago · $0.40");
        assert_eq!(last_run_text(&done, 3, now, None), "Done 31m ago");
        let failed = Run { ended: Some("2026-12-01T10:00:00Z".into()), reason: "Step 2: tests failed.".into(), ..run(Status::Failed, 1) };
        assert_eq!(last_run_text(&failed, 3, now, None), "Failed 6d ago · Step 2: tests failed");
    }

    #[test]
    fn a_step_says_how_long_it_took_or_has_waited() {
        let now = secs("2026-12-07T10:00:00Z").unwrap();
        let took = StepRun { started: "2026-12-07T09:00:00Z".into(), ended: Some("2026-12-07T09:06:00Z".into()), ..StepRun::default() };
        let worker = Who::Worker { id: "ren".into() };
        assert_eq!(step_text(StepState::Done, Some(&took), &worker, false, now), "Done in 6m");
        let on = StepRun { started: "2026-12-07T09:48:00Z".into(), ..StepRun::default() };
        assert_eq!(step_text(StepState::Working, Some(&on), &worker, false, now), "Working · 12m");
        assert_eq!(step_text(StepState::WaitingYou, Some(&on), &Who::You, false, now), "Needs you · waiting 12m");
        assert_eq!(step_text(StepState::Queued, None, &Who::You, false, now), "Queued · will land in Needs you");
        assert_eq!(step_text(StepState::Queued, None, &worker, false, now), "Queued");
        // A run stopped (or failed) before a step: that step is never reached.
        assert_eq!(step_text(StepState::Queued, None, &Who::You, true, now), "Not reached");
        assert_eq!(step_text(StepState::Queued, None, &worker, true, now), "Not reached");
    }
}
