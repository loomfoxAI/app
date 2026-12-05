//! Guided empty states. A company with no workers gets "Set up {company}" on Home: hire a worker,
//! then give it a first task. The order follows Paperclip's first-run (name the company, create
//! the first agent, then hand it work); the progress marks come from the company's own state, and
//! hiding the card is remembered per company, as in Orca's setup checklist. Code mode's "Add a
//! project" and "Create your first task" follow Orca's empty main area. See
//! THIRD_PARTY_NOTICES.md.

use gpui::{AnyElement, Context, Div, FontWeight, Window, div, prelude::*, px};

use super::onboarding::probed;
use super::{CODE_MODE, Shell};
use crate::brand;
use crate::data::{CompanyView, FoxView};
use crate::icons::{CHECK, icon};
use crate::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};

/// How far a company is through setup: its first worker (not a pending hire), and whether any
/// worker has a task.
pub(super) struct Progress<'a> {
    pub worker: Option<&'a FoxView>,
    pub tasked: bool,
}

impl Progress<'_> {
    pub const STEPS: usize = 2;

    pub fn of(company: &CompanyView) -> Progress<'_> {
        Progress {
            worker: company.profiles.iter().find(|fox| !fox.pending),
            tasked: company.rows.iter().any(|row| row.task.is_some() && row.fox.is_some()),
        }
    }

    pub fn done(&self) -> usize {
        usize::from(self.worker.is_some()) + usize::from(self.tasked)
    }
}

impl Shell {
    /// Home for a company with no workers: the steps, each opening where it is done.
    pub(super) fn setup_panel(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let progress = Progress::of(company);
        let hire = probed(
            "setup-hire",
            Button::new("setup-hire", "Hire a worker")
                .on_click(cx.listener(|this, _, window, cx| this.open_new_fox(window, cx))),
        );
        let steps = vec![
            step(
                1,
                "Hire your first worker",
                "Give it a name, a role and the agent it works with. It reports to you.",
                progress.worker.is_some(),
                Some(hire),
                theme,
            ),
            step(
                2,
                "Give it a first task",
                "A task runs in one of your projects. Its progress shows here and in Code.",
                progress.tasked,
                None,
                theme,
            ),
        ];
        div()
            .id("setup-panel")
            .max_w(px(640.0))
            .flex()
            .flex_col()
            .gap_4()
            .p_6()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(brand::panel_raised())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(format!("Set up {}", company.name)))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(format!("{} has no workers yet. Hire one, then hand it work.", company.name)),
                    ),
            )
            .child(div().flex().flex_col().gap_3().children(steps))
            .into_any_element()
    }

    /// The slim card at the top of Home while setup isn't finished, unless hidden for this company.
    pub(super) fn first_task_card(
        &self,
        company: &CompanyView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let progress = Progress::of(company);
        let worker = progress.worker?;
        if progress.tasked || self.company_ui().setup_hidden {
            return None;
        }
        let id = worker.id.clone();
        let give = probed(
            "setup-first-task",
            Button::new("setup-first-task", format!("Give {} a task", worker.name))
                .size(ButtonSize::Sm)
                .on_click(cx.listener(move |this, _, window, cx| this.give_first_task(&id, window, cx))),
        );
        let hide = probed(
            "setup-hide",
            Button::new("setup-hide", "Hide")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .on_click(cx.listener(|this, _, _, cx| this.update_company_ui(|ui| ui.setup_hidden = true, cx))),
        );
        Some(
            div()
                .id("setup-card")
                .flex()
                .items_center()
                .gap_3()
                .px_4()
                .py_3()
                .rounded_lg()
                .border_1()
                .border_color(theme.border)
                .bg(brand::panel_raised())
                .child(mark(true, 1, theme))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .child(format!("{} is ready to work.", worker.name)),
                        )
                        .child(div().text_xs().text_color(theme.muted_foreground).child(format!(
                            "{} of {} done · Next: give it a first task.",
                            progress.done(),
                            Progress::STEPS
                        ))),
                )
                .child(give)
                .child(hide)
                .into_any_element(),
        )
    }

    /// New task with worker `fox` chosen, its agent, and Start now, in the first code project; with
    /// no code project yet, Code mode, where adding one comes first.
    pub(super) fn give_first_task(&mut self, fox: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else { return };
        let agent = company.profile(fox).map(|profile| profile.agent.clone()).unwrap_or_default();
        let Some(project) = company.code_projects().find(|(_, project)| !project.hidden).map(|(ix, _)| ix) else {
            self.mode = CODE_MODE;
            cx.notify();
            return;
        };
        self.open_new_task(project, window, cx);
        let installed = self.installed_agents().iter().any(|spec| spec.id == agent);
        let form = &mut self.tasks.new_task;
        form.fox = Some(fox.to_string());
        if installed {
            form.agent = Some(agent);
        }
        form.start = true;
        cx.notify();
    }
}

/// A numbered step with its done mark, and its action while it is the next one.
fn step(n: usize, title: &str, line: &str, done: bool, action: Option<AnyElement>, theme: &Theme) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap_3()
        .child(mark(done, n, theme))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .when(done, |this| this.text_color(theme.muted_foreground))
                        .child(title.to_string()),
                )
                .child(div().text_sm().text_color(theme.muted_foreground).child(line.to_string()))
                .when_some(action.filter(|_| !done), |this, action| this.child(div().pt_2().child(action))),
        )
        .into_any_element()
}

/// A check in a filled circle when done, else the step's number in an outlined one.
fn mark(done: bool, n: usize, theme: &Theme) -> Div {
    let circle = div().flex_none().size(px(24.0)).flex().items_center().justify_center().rounded_full();
    if done {
        circle.bg(theme.primary).child(icon(CHECK).size(px(14.0)).text_color(theme.primary_foreground))
    } else {
        circle.border_1().border_color(theme.border).text_xs().text_color(theme.muted_foreground).child(n.to_string())
    }
}

impl Shell {
    /// An empty page's one line and its action, New worker.
    pub(super) fn hire_line(&self, place: &str, line: &str, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let id = format!("{place}-hire");
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(div().text_color(theme.muted_foreground).child(line.to_string()))
            .child(probed(
                id.clone(),
                Button::new(gpui::SharedString::from(id), "New worker")
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, window, cx| this.open_new_fox(window, cx))),
            ))
            .into_any_element()
    }
}

// Code mode.
impl Shell {
    /// A company with no projects: New project's choices right in the main area, so adding the
    /// first one is a single step.
    pub(super) fn add_first_project(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let company = self.company_view().map(|company| company.name.clone()).unwrap_or_default();
        let form = (!self.tasks.new_project.open).then(|| self.new_project_form(true, theme, cx));
        div().flex_1().min_h_0().flex().items_center().justify_center().bg(theme.background).child(
            div()
                .id("first-project")
                .w(px(560.0))
                .flex()
                .flex_col()
                .gap_4()
                .p_6()
                .rounded_lg()
                .border_1()
                .border_color(theme.border)
                .bg(brand::panel_raised())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("Add a project to get started"))
                        .child(div().text_sm().text_color(theme.muted_foreground).child(format!(
                            "Projects are where {company}'s tasks run: a repository to work on, or a plain folder."
                        ))),
                )
                .when_some(form, |this, (body, footer)| {
                    this.child(body).child(div().flex().justify_end().child(footer))
                }),
        )
    }

    /// The selected project when it has no tasks yet.
    fn taskless_project(&self) -> Option<usize> {
        let company = self.company_view()?;
        let row = self.selected_row()?;
        let project = row.project;
        (row.task.is_none() && !company.rows.iter().any(|row| row.project == project && row.task.is_some()))
            .then_some(project)
    }

    /// Above the tabs of a project with no tasks: how work starts, and New task.
    pub(super) fn first_task_banner(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let project = self.taskless_project()?;
        Some(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_3()
                .px_4()
                .py_2p5()
                .border_b_1()
                .border_color(theme.border)
                .bg(brand::panel_raised())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().text_sm().font_weight(FontWeight::MEDIUM).child("Create your first task"))
                        .child(div().text_xs().text_color(theme.muted_foreground).child(
                            "Describe the work and start an agent on it. Tasks start as yours; give one to a worker \
                             from ⋯ → Assign to.",
                        )),
                )
                .child(probed(
                    "first-task",
                    Button::new("first-task", "New task")
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(move |this, _, window, cx| this.open_new_task(project, window, cx))),
                ))
                .into_any_element(),
        )
    }
}

// The first-run flow's worker and project steps.
impl Shell {
    /// "Hire your first worker": name, role and agent, in the company of step 1.
    pub(super) fn first_worker_body(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(company) = self.current_company() else {
            return made_list(Vec::new(), "Make a company first, on the first step.", theme);
        };
        if !company.profiles.is_empty() {
            let rows = company
                .profiles
                .iter()
                .map(|fox| match fox.role.as_deref().filter(|role| !role.is_empty()) {
                    Some(role) => format!("{} · {role}", fox.name),
                    None => fox.name.clone(),
                })
                .collect();
            return made_list(rows, "Give it a first task from Home when you're ready.", theme);
        }
        let form = &self.new_fox;
        let installed: Vec<_> = self.installed_agents().into_iter().filter(|spec| spec.id != "claude-teams").collect();
        let chips = installed.iter().map(|spec| {
            let id = spec.id.clone();
            let on = form.agent.as_deref() == Some(spec.id.as_str());
            let label = if spec.id == "claude" { format!("{} · Recommended", spec.name) } else { spec.name.clone() };
            probed(
                format!("setup-worker-agent-{}", spec.id),
                Button::new(gpui::SharedString::from(format!("setup-worker-agent-{}", spec.id)), label)
                    .variant(if on { ButtonVariant::Secondary } else { ButtonVariant::Outline })
                    .size(ButtonSize::Sm)
                    .when(on, |this| this.leading(icon(CHECK).size(px(13.0)).text_color(brand::apricot())))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.new_fox.agent = Some(id.clone());
                        cx.notify();
                    })),
            )
        });
        let chips: Vec<AnyElement> = chips.collect();
        // The others, each with Install (after its confirm sheet) and its docs.
        let missing: Vec<(String, String)> = self
            .agents
            .specs
            .iter()
            .filter(|spec| spec.builtin && spec.id != "claude-teams")
            .filter(|spec| !installed.iter().any(|found| found.id == spec.id))
            .map(|spec| (spec.id.clone(), spec.name.clone()))
            .collect();
        let docs: Vec<AnyElement> = missing
            .iter()
            .map(|(id, name)| {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_1()
                    .child(div().opacity(0.55).child(super::menu::agent_mark(id, name, 18.0)))
                    .child(div().flex_1().min_w_0().truncate().text_sm().child(name.clone()))
                    .child(self.install_control("worker", id, theme, cx))
                    .into_any_element()
            })
            .collect();
        let field = |label: &'static str, input: AnyElement| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_xs().text_color(theme.muted_foreground).child(label))
                .child(input)
        };
        let agent: AnyElement = if installed.is_empty() {
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child("No agent is installed yet. Install one, then hire; or do this later.")
                .into_any_element()
        } else {
            div().flex().flex_wrap().gap_2().children(chips).into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(field("Name", probed("setup-worker-name", form.name.clone())))
                    .child(field("Role (general if empty)", probed("setup-worker-role", form.role.clone()))),
            )
            .child(field("Agent", agent))
            .when(!docs.is_empty(), |this| {
                this.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_xs().text_color(theme.muted_foreground).child("Not installed"))
                        .child(
                            crate::ui::scroll_area::ScrollArea::new("setup-worker-missing")
                                .max_h(px(180.0))
                                .child(div().pr_3().flex().flex_col().children(docs)),
                        ),
                )
            })
            .child(div().text_xs().text_color(theme.muted_foreground).child(format!(
                "Reports to you, in {}. Skills, memory and a portrait can wait until later.",
                company.name
            )))
            .when_some(form.error.clone(), |this, error| {
                this.child(div().text_xs().text_color(theme.destructive).child(error))
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(probed(
                        "setup-hire-worker",
                        Button::new("setup-hire-worker", if form.busy { "Hiring…" } else { "Hire worker" })
                            .disabled(form.busy || installed.is_empty())
                            .on_click(cx.listener(|this, _, window, cx| {
                                // As in Paperclip, a worker with no role given is a general one.
                                if this.new_fox.role.read(cx).text().trim().is_empty() {
                                    this.new_fox.role.update(cx, |input, cx| input.set_text("general", window, cx));
                                }
                                this.create_new_fox(window, cx);
                            })),
                    ))
                    .child(later_button(cx)),
            )
            .into_any_element()
    }

    /// "Add your first project": New project's choices inline, an existing folder first.
    pub(super) fn first_project_body(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(company) = self.current_company() else {
            return made_list(Vec::new(), "Make a company first, on the first step.", theme);
        };
        if !company.projects.is_empty() {
            let rows = company.projects.iter().map(|project| project.name.clone()).collect();
            return made_list(rows, "Its tasks start as yours; give one to a worker from ⋯ → Assign to.", theme);
        }
        let (body, footer) = self.new_project_form(true, theme, cx);
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(body)
            .child(div().flex().gap_2().child(footer).child(later_button(cx)))
            .into_any_element()
    }
}

/// "Do this later": on to the next step; the guided states in the app pick it up.
fn later_button(cx: &mut Context<Shell>) -> AnyElement {
    probed(
        "setup-step-later",
        Button::new("setup-step-later", "Do this later")
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|this, _, window, cx| this.setup_continue(window, cx))),
    )
}

/// What a finished step made, one checked line each, and a line after.
fn made_list(rows: Vec<String>, after: &str, theme: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .children(rows.into_iter().map(|row| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(icon(CHECK).size(px(15.0)).text_color(brand::success()))
                .child(div().font_weight(FontWeight::MEDIUM).child(row))
        }))
        .child(div().pt_1().text_sm().text_color(theme.muted_foreground).child(after.to_string()))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::Progress;
    use crate::data::{CompanyView, FoxView, TaskRow, WorktreeRow};

    #[test]
    fn setup_progress_follows_the_company() {
        let mut company = CompanyView::default();
        assert_eq!((Progress::of(&company).worker.is_none(), Progress::of(&company).done()), (true, 0));
        // A hire waiting for approval isn't a worker yet.
        company.profiles.push(FoxView { id: "morgan".into(), pending: true, ..FoxView::default() });
        assert_eq!(Progress::of(&company).done(), 0);
        company.profiles[0].pending = false;
        assert_eq!(Progress::of(&company).done(), 1);
        let task = TaskRow {
            key: "1".into(),
            n: Some(1),
            title: "Build the weekly revenue report".into(),
            body: String::new(),
            status: Default::default(),
            agent: None,
            base: None,
            branch: None,
            ahead: None,
            legacy: false,
            updated: String::new(),
        };
        company.rows.push(WorktreeRow {
            project: 0,
            kind: loomfox_core::WorktreeKind::Linked,
            fox: Some("morgan".into()),
            label: String::new(),
            path: Default::default(),
            exists: true,
            task: Some(task),
        });
        assert!(Progress::of(&company).tasked);
        assert_eq!(Progress::of(&company).done(), Progress::STEPS);
    }
}
