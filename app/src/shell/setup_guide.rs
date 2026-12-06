//! Guided empty states. A company with no workers gets "Set up {company}" on Home: hire a worker,
//! then give it a first task. The order follows Paperclip's first-run (name the company, create
//! the first agent, then hand it work); the progress marks come from the company's own state, and
//! hiding the card is remembered per company, as in Orca's setup checklist. Code mode's "Add a
//! project" and "Create your first task" follow Orca's empty main area. See
//! THIRD_PARTY_NOTICES.md.

use gpui::{
    AnimationExt, AnyElement, App, Context, Div, FontWeight, Hsla, Interpolate, ObjectFit, SpringAnimation, SpringPlayback, Window,
    div, img, prelude::*, px,
};

use super::illustrations::Art;
use super::onboarding::probed;
use super::{CODE_MODE, Shell};
use crate::brand;
use crate::data::{CompanyView, FoxView};
use crate::icons::{CHECK, icon};
use crate::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::motion;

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
    /// Home for a company with no workers: the small illustration, the progress marks, and the
    /// steps, each opening where it is done.
    pub(super) fn setup_panel(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let progress = Progress::of(company);
        let hire = probed(
            "setup-hire",
            Button::new("setup-hire", "Hire worker")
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
                cx,
            ),
            step(
                2,
                "Give it a first task",
                "A task runs in one of your projects. Its progress shows here and in Code.",
                progress.tasked,
                None,
                theme,
                cx,
            ),
        ];
        div()
            .id("setup-panel")
            .max_w(px(720.0))
            .flex()
            .gap_6()
            .p_6()
            .rounded(px(12.0))
            .border_1()
            .border_color(theme.border)
            .bg(brand::panel_raised())
            .child(super::illustrations::panel(Art::Empty, 160.0, 160.0, None, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(marks(progress.done(), Progress::STEPS, theme))
                            .child(
                                div().text_lg().font_weight(FontWeight::SEMIBOLD).child(format!("Set up {}", company.name)),
                            )
                            .child(div().text_sm().text_color(theme.muted_foreground).child(format!(
                                "{} has no workers yet. Hire one, then hand it work.",
                                company.name
                            ))),
                    )
                    .child(div().flex().flex_col().gap_4().children(steps)),
            )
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
                .child(mark(true, 1, theme, cx))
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
fn step(
    n: usize,
    title: &str,
    line: &str,
    done: bool,
    action: Option<AnyElement>,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap_3()
        .child(mark(done, n, theme, cx))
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

/// The step's number in an outlined circle; done, a filled one whose tick springs in (the check
/// spring of the setup flow).
fn mark(done: bool, n: usize, theme: &Theme, cx: &mut Context<Shell>) -> AnyElement {
    let playback = if motion::reduced(cx) { SpringPlayback::Completed } else { SpringPlayback::Running };
    let (fill, border, number) = (brand::fox_orange(), theme.border, theme.muted_foreground);
    div()
        .flex_none()
        .size(px(24.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .text_xs()
        .with_spring(
            ("setup-mark", n),
            SpringAnimation::new(motion::SPRING).to(done).playback(playback),
            move |this, phase| {
                let t = phase.interpolate_clamped(0.0, 1.0);
                let this = this.border_color(Hsla::interpolate(border, fill, t)).bg(fill.opacity(t));
                if t > 0.01 {
                    this.child(icon(CHECK).size(px(14.0 * t)).text_color(brand::ink()))
                } else {
                    this.text_color(number).child(n.to_string())
                }
            },
        )
        .into_any_element()
}

/// The setup flow's progress marks, small: one per step, done ones orange.
fn marks(done: usize, of: usize, theme: &Theme) -> Div {
    div().flex().items_center().gap(px(6.0)).children((0..of).map(|ix| {
        div()
            .h(px(4.0))
            .w(px(if ix == done { 24.0 } else { 14.0 }))
            .rounded_full()
            .bg(if ix < done { brand::fox_orange() } else if ix == done { brand::apricot() } else { theme.border })
    }))
}

/// An empty page's guided state: the small illustration, a headline, one line, one action.
pub(super) fn guided_empty(art_size: f32, headline: &str, line: &str, action: AnyElement, theme: &Theme, cx: &App) -> Div {
    div()
        .w_full()
        .py_8()
        .flex()
        .flex_col()
        .items_center()
        .gap_4()
        .child(super::illustrations::panel(Art::Empty, art_size, art_size * 2.0 / 3.0, None, cx))
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(headline.to_string()))
                .child(div().max_w(px(420.0)).text_center().text_sm().text_color(theme.muted_foreground).child(line.to_string())),
        )
        .child(action)
}

impl Shell {
    /// An empty page with no workers yet: its guided state, with Hire a worker.
    pub(super) fn hire_line(
        &self,
        place: &str,
        headline: &str,
        line: &str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = format!("{place}-hire");
        let hire = probed(
            id.clone(),
            Button::new(gpui::SharedString::from(id), "Hire worker")
                .on_click(cx.listener(|this, _, window, cx| this.open_new_fox(window, cx))),
        );
        guided_empty(240.0, headline, line, hire, theme, cx).into_any_element()
    }
}

// Code mode.
impl Shell {
    /// A company with no projects: the add-project menu's three actions as tiles.
    pub(super) fn add_first_project(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        type Pick = fn(&mut Shell, &mut Window, &mut Context<Shell>);
        let tiles: [(&'static str, &'static [u8], &'static str, &'static str, Pick); 3] = [
            ("first-project-browse", crate::icons::FOLDER_OPEN, "Browse folder", "Any folder on this Mac, with or without git.", |this, window, cx| {
                this.browse_for_project(window, cx)
            }),
            ("first-project-clone", crate::icons::GLOBE, "Clone from URL", "Paste a git link and Loomfox copies it here.", |this, window, cx| {
                this.open_clone_project(window, cx)
            }),
            ("first-project-new", crate::icons::PLUS, "Create new project", "An empty project in your Loomfox folder.", |this, window, cx| {
                this.open_new_project(window, cx)
            }),
        ];
        let tiles = tiles.into_iter().map(|(id, glyph, title, line, pick)| {
            probed(
                id,
                div()
                    .id(id)
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .rounded(px(10.0))
                    .border_1()
                    .border_color(theme.border)
                    .bg(brand::panel_raised())
                    .cursor_pointer()
                    .hover(|style| style.border_color(theme.ring))
                    .on_click(cx.listener(move |this, _, window, cx| pick(this, window, cx)))
                    .child(
                        div()
                            .flex_none()
                            .size(px(36.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(8.0))
                            .bg(theme.accent)
                            .child(crate::icons::icon(glyph).size(px(18.0)).text_color(theme.foreground)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().font_weight(FontWeight::MEDIUM).child(title))
                            .child(div().text_sm().text_color(theme.muted_foreground).child(line)),
                    ),
            )
        });
        div().flex_1().min_h_0().flex().items_center().justify_center().bg(theme.background).child(
            div()
                .id("first-project")
                .w(px(460.0))
                .flex()
                .flex_col()
                .items_center()
                .gap_6()
                .child(super::illustrations::panel(Art::Empty, 220.0, 220.0, None, cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_1()
                        .child(div().text_size(px(22.0)).font_weight(FontWeight::SEMIBOLD).child("Open your first project"))
                        .child(div().text_color(theme.muted_foreground).child("Agents run in tabs right next to your code.")),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .on_children_prepainted(|bounds, _, _| crate::probe::record_all("first-project-tile-", &bounds))
                        .children(tiles),
                ),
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

// Hiring, shared by the flow's Hire step and the Hire worker dialog.
impl Shell {
    /// The agents a worker can be hired with: the installed ones (Claude Code is recommended).
    pub(super) fn hire_agents(&self) -> Vec<loomfox_agents::catalog::AgentSpec> {
        self.installed_agents().into_iter().filter(|spec| spec.id != "claude-teams").collect()
    }

    /// The sample portraits in a row, each a click away, the chosen one ringed; `upload` adds
    /// Upload… for a picture of one's own.
    pub(super) fn worker_portraits(
        &self,
        probe: &'static str,
        size: f32,
        upload: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = match self.new_fox.portrait.choice {
            super::portraits::Choice::Sample(ix) => Some(ix),
            _ => None,
        };
        let prefix = format!("{probe}-");
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .on_children_prepainted(move |bounds, _, _| crate::probe::record_all(&prefix, &bounds))
                    .children((0..super::portraits::SAMPLES.len()).map(|ix| {
                        let on = selected == Some(ix);
                        div()
                            .id((probe, ix))
                            .flex_none()
                            .size(px(size))
                            .p(px(2.0))
                            .rounded_full()
                            .border_2()
                            .border_color(if on { brand::fox_orange() } else { gpui::transparent_black() })
                            .cursor_pointer()
                            .hover(|style| style.border_color(if on { brand::fox_orange() } else { theme.border }))
                            .child(
                                img(super::portraits::sample_image(ix))
                                    .size_full()
                                    .rounded_full()
                                    .object_fit(ObjectFit::Cover),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.new_fox.portrait.choice = super::portraits::Choice::Sample(ix);
                                this.new_fox.portrait.error = None;
                                cx.notify();
                            }))
                    })),
            )
            .when(upload, |this| {
                // A picture of one's own shows in the ring's place once picked.
                let own = !matches!(self.new_fox.portrait.choice, super::portraits::Choice::Sample(_));
                this.when(own, |this| {
                    this.child(
                        div()
                            .flex_none()
                            .size(px(size))
                            .rounded_full()
                            .overflow_hidden()
                            .border_2()
                            .border_color(brand::fox_orange())
                            .child(self.new_fox.portrait.preview(size)),
                    )
                })
                .child(
                    Button::new(gpui::SharedString::from(format!("{probe}-upload")), "Upload…")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.upload_portrait(|this| &mut this.new_fox.portrait, window, cx)
                        })),
                )
            })
            .into_any_element()
    }

    /// The installed agents as chips with their logos; the chosen one is ringed.
    pub(super) fn worker_agent_chips(&self, probe: &str, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let installed = self.hire_agents();
        if installed.is_empty() {
            return div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child("Install an agent first: Claude Code is the one to start with.")
                .into_any_element();
        }
        let chips = installed.iter().map(|spec| {
            let id = spec.id.clone();
            let on = self.new_fox.agent.as_deref() == Some(spec.id.as_str());
            let name = format!("{probe}-{}", spec.id);
            probed(
                name.clone(),
                div()
                    .id(gpui::SharedString::from(name))
                    .h(px(36.0))
                    .pl(px(8.0))
                    .pr_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(if on { brand::fox_orange() } else { theme.border })
                    .bg(if on { brand::fox_orange().opacity(0.1) } else { brand::panel_raised() })
                    .cursor_pointer()
                    .hover(|style| style.bg(brand::panel()))
                    .child(super::menu::agent_mark(&spec.id, &spec.name, 20.0))
                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(spec.name.clone()))
                    .when(spec.id == "claude", |this| {
                        this.child(div().text_xs().text_color(theme.muted_foreground).child("Recommended"))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.new_fox.agent = Some(id.clone());
                        cx.notify();
                    })),
            )
        });
        div().flex().flex_wrap().gap_2().children(chips).into_any_element()
    }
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

// Home with a CEO: its message and your reply, then the team it proposes.
impl Shell {
    /// The hires the CEO asked for that wait on you, each with its worker.
    pub(super) fn ceo_proposal<'a>(
        &self,
        company: &'a CompanyView,
    ) -> Vec<(&'a loomfox_core::approval::Approval, Option<&'a FoxView>)> {
        let Some((_, ceo)) = self.ceo() else { return Vec::new() };
        let now = loomfox_core::time::now_secs();
        let mut items: Vec<_> = company
            .home
            .approvals
            .iter()
            .filter(|item| {
                item.kind == loomfox_core::approval::Kind::Hire && item.waiting(now) && item.requested_by == ceo.id
            })
            .map(|item| {
                let fox = item.hire.as_ref().and_then(|hire| company.profiles.iter().find(|fox| fox.id == hire.fox));
                (item, fox)
            })
            .collect();
        items.sort_by_key(|(item, _)| item.n);
        items
    }

    /// "Good morning, Alex." and what the CEO is doing.
    pub(super) fn home_greeting(&self, company: &CompanyView, proposed: usize, theme: &Theme) -> Div {
        let name = self.ceo().map(|(_, fox)| fox.name.clone()).unwrap_or_default();
        let first = self.projects.state.profile.name.split_whitespace().next().map(str::to_string);
        let line = if proposed > 0 {
            format!("{name} read your brief and proposed a team.")
        } else if self.ceo_brief().is_some() {
            format!("{name} has your brief and is putting a team together.")
        } else {
            format!("{name} is waiting to hear what {} should do.", company.name)
        };
        let hello = match first {
            Some(first) => format!("{}, {first}.", part_of_day()),
            None => format!("{}.", part_of_day()),
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().font_family(crate::fonts::headline()).text_size(px(32.0)).line_height(px(36.0)).child(hello))
            .child(div().text_color(theme.muted_foreground).child(line))
    }

    /// The CEO's card on Home, while it has no team: asking what to build, holding the brief, or
    /// proposing hires. None without a CEO, or once the company has other workers.
    pub(super) fn ceo_card(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (_, ceo) = self.ceo()?;
        let proposal = self.ceo_proposal(company);
        let others = company.profiles.iter().any(|fox| fox.id != ceo.id && !fox.pending);
        if others && proposal.is_empty() {
            return None;
        }
        let first = self.projects.state.profile.name.split_whitespace().next().map(str::to_string);
        let brief = self.ceo_brief();
        let says = match (&brief, proposal.is_empty()) {
            (_, false) => format!(
                "I read your brief. Here’s who I’d start with: {}. Tick the ones you want and I’ll get them going.",
                plural_people(proposal.len())
            ),
            (Some(_), true) => "Thanks. I’ll come back with a plan and the people we need.".to_string(),
            (None, true) => format!(
                "Hi{}. What are we building? Tell me in a sentence or two, and I’ll come back with a plan and the people we need.",
                first.map(|first| format!(" {first}")).unwrap_or_default()
            ),
        };
        let message = div()
            .flex()
            .gap_3()
            .child(super::foxes::fox_avatar(&ceo.name, ceo.portrait.as_ref(), 40.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(ceo.name.clone()))
                            .child(div().text_xs().text_color(brand::apricot()).child(ceo.role.clone().unwrap_or_default())),
                    )
                    .child(div().text_color(theme.foreground).child(says)),
            );
        let reply_open = brief.is_none() || self.co.ceo_reply;
        let send_label = format!("Send to {}", ceo.name);
        let reply = reply_open.then(|| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child(format!("Reply to {}", ceo.name)),
                )
                .child(probed("home-ceo-reply", self.onboarding.brief.clone()))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div().text_sm().text_color(theme.muted_foreground).child("Nobody is hired until you approve."),
                        )
                        .child(probed(
                            "home-ceo-send",
                            super::onboarding::pill_button(
                                "home-ceo-send",
                                send_label.clone(),
                                false,
                                cx.listener(|this, _, window, cx| this.reply_to_ceo(window, cx)),
                            ),
                        )),
                )
        });
        let brief_block = (brief.is_some() && proposal.is_empty() && !self.co.ceo_reply).then(|| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .pl_3()
                .border_l_2()
                .border_color(theme.border)
                .child(div().text_xs().text_color(theme.muted_foreground).child(format!("Your brief is with {}", ceo.name)))
                .child(div().text_sm().child(brief.clone().unwrap_or_default()))
                .child(div().ml(px(-8.0)).child(probed(
                    "home-ceo-edit",
                    Button::new("home-ceo-edit", "Edit")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Xs)
                        .on_click(cx.listener(|this, _, _, cx| this.edit_ceo_brief(cx))),
                )))
        });
        let hires = (!proposal.is_empty()).then(|| {
            let rows = proposal.iter().map(|(item, fox)| {
                let n = item.n;
                let on = !self.co.ceo_off.contains(&n);
                let (name, role) = match (fox, &item.hire) {
                    (Some(fox), _) => (fox.name.clone(), fox.role.clone().unwrap_or_default()),
                    (None, Some(hire)) => (hire.name.clone(), hire.role.clone()),
                    (None, None) => (item.title.clone(), String::new()),
                };
                let face = super::foxes::fox_avatar(&name, fox.and_then(|fox| fox.portrait.as_ref()), 32.0);
                div()
                    .id(("home-ceo-hire", n as usize))
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .rounded(px(8.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.accent))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.co.ceo_off.remove(&n) {
                            this.co.ceo_off.insert(n);
                        }
                        cx.notify();
                    }))
                    .child(crate::ui::checkbox::Checkbox::new(("home-ceo-hire-check", n as usize), on))
                    .child(face)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .items_center()
                                    .child(div().font_weight(FontWeight::MEDIUM).child(name))
                                    .child(div().text_xs().text_color(theme.muted_foreground).child(role)),
                            )
                            .child(div().truncate().text_sm().text_color(theme.muted_foreground).child(item.summary.clone())),
                    )
                    .into_any_element()
            });
            let rows: Vec<AnyElement> = rows.collect();
            let chosen = proposal.iter().filter(|(item, _)| !self.co.ceo_off.contains(&item.n)).count();
            let approve = match chosen {
                0 => None,
                1 => Some("Approve 1 hire".to_string()),
                n => Some(format!("Approve {n} hires")),
            };
            div()
                .flex()
                .flex_col()
                .gap_1()
                .on_children_prepainted(|bounds, _, _| crate::probe::record_all("home-ceo-hire-", &bounds))
                .children(rows)
                .child(
                    div()
                        .pt_2()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap_2()
                        .when(!self.co.ceo_reply, |this| {
                            this.child(probed(
                                "home-ceo-reply-open",
                                Button::new("home-ceo-reply-open", format!("Reply to {}", ceo.name))
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.co.ceo_reply = true;
                                        cx.notify();
                                    })),
                            ))
                        })
                        .children(approve.map(|label| {
                            probed(
                                "home-ceo-approve",
                                super::onboarding::pill_button(
                                    "home-ceo-approve",
                                    label,
                                    false,
                                    cx.listener(|this, _, _, cx| this.approve_ceo_hires(cx)),
                                ),
                            )
                        })),
                )
        });
        Some(
            div()
                .id("home-ceo")
                .max_w(px(720.0))
                .flex()
                .flex_col()
                .gap_4()
                .p_5()
                .rounded(px(12.0))
                .border_1()
                .border_color(theme.border)
                .bg(brand::panel_raised())
                .child(message)
                .children(brief_block)
                .children(hires)
                .children(reply)
                .into_any_element(),
        )
    }

    /// Send on Home: the reply becomes the CEO's brief (added to it once there is one).
    fn reply_to_ceo(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let text = self.onboarding.brief.read(cx).text().trim().to_string();
        if text.is_empty() {
            return;
        }
        let earlier = if self.co.ceo_reply { None } else { self.ceo_brief() };
        if let Some(earlier) = earlier.filter(|earlier| !text.contains(earlier.as_str())) {
            let both = format!("{earlier}\n\n{text}");
            self.onboarding.brief.update(cx, |input, cx| input.prefill(both, cx));
        }
        if self.send_brief(cx) {
            self.onboarding.brief.update(cx, |input, cx| input.prefill("", cx));
            self.co.ceo_reply = false;
            self.co.error = None;
        } else {
            self.co.error = self.onboarding.message.take().map(|(_, error)| error);
        }
        cx.notify();
    }

    /// Edit on Home: the brief back in the reply box.
    fn edit_ceo_brief(&mut self, cx: &mut Context<Self>) {
        let brief = self.ceo_brief().unwrap_or_default();
        self.onboarding.brief.update(cx, |input, cx| input.prefill(brief, cx));
        self.co.ceo_reply = true;
        cx.notify();
    }

    /// "Approve N hires": approves each ticked one; the others stay waiting in Needs you.
    fn approve_ceo_hires(&mut self, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else { return };
        let chosen: Vec<u32> = self
            .ceo_proposal(company)
            .iter()
            .map(|(item, _)| item.n)
            .filter(|n| !self.co.ceo_off.contains(n))
            .collect();
        for n in chosen {
            self.decide(n, loomfox_core::approval::Status::Approved, None, cx);
            if self.co.error.is_some() {
                break;
            }
        }
        self.co.ceo_off.clear();
    }
}

/// "Good morning", "Good afternoon" or "Good evening", by this Mac's clock.
fn part_of_day() -> &'static str {
    let hour = local_hour();
    match hour {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        _ => "Good evening",
    }
}

/// The hour on this Mac's clock; `LOOMFOX_HOUR` in checks, so shots don't change with the time.
fn local_hour() -> u32 {
    if let Some(hour) = std::env::var("LOOMFOX_HOUR").ok().and_then(|hour| hour.parse().ok()) {
        return hour;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as libc::time_t)
        .unwrap_or_default();
    // SAFETY: localtime_r writes only into `tm`, which outlives the call; `now` is a valid time_t.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&now, &mut tm).is_null() };
    if ok { tm.tm_hour as u32 } else { 9 }
}

/// "one person", "three people".
fn plural_people(count: usize) -> String {
    const WORDS: [&str; 10] = ["no one", "one person", "two people", "three", "four", "five", "six", "seven", "eight", "nine"];
    match count {
        0..=2 => WORDS[count].to_string(),
        3..=9 => format!("{} people", WORDS[count]),
        n => format!("{n} people"),
    }
}
