//! The sidebar's Workers section, above Projects: You, then every fox in the company, each with
//! what it is doing now (its agent, status and task), its Doing and Review counts and its
//! budget warning. Selecting a worker shows only its tasks under Projects (the view's `fox`
//! filter, `GOD` for You) and opens its latest task. Each worker has a menu: New task for it,
//! Edit profile, Skills & memory, Pause or Resume its agents, Copy id.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui::{AnyElement, ClipboardItem, Context, FontWeight, Hsla, Window, div, prelude::*, px};
use loomfox_agents::SessionStatus;
use loomfox_core::fox::GOD;
use loomfox_core::task::TaskStatus;
use loomfox_core::{Budget, WorktreeKind};

use crate::shell::molecules::foxes::fox_avatar;
use crate::shell::organisms::tasks::icon_button;
use crate::shell::Shell;
use crate::tokens::brand;
use crate::data::WorktreeRow;
use crate::tokens::icons::{CHEVRON_DOWN, ELLIPSIS, PLUS, SLIDERS_HORIZONTAL, TRIANGLE_ALERT, icon};
use crate::tabs::OpenTab;
use crate::shell::organisms::terminal_view::Launch;
use crate::tokens::theme::Theme;
use crate::ui::dropdown_menu::{DropdownMenu, MenuItem};
use crate::ui::popover::{Align, Side};
use crate::ui::tooltip::Tooltip;
use crate::ui_state::{ViewOptions, WorkerSort};

/// A task row being dragged onto a worker.
#[derive(Clone)]
pub(in crate::shell) struct DraggedTask {
    pub path: PathBuf,
    pub title: String,
}

impl Render for DraggedTask {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app: &gpui::App = cx;
        let theme = crate::tokens::theme::ActiveTheme::theme(app).clone();
        div()
            .px_2()
            .py_1()
            .max_w(px(240.0))
            .truncate()
            .rounded(px(6.0))
            .border_1()
            .border_color(brand::fox_orange())
            .bg(brand::panel_raised())
            .text_xs()
            .text_color(theme.foreground)
            .child(self.title.clone())
    }
}

#[derive(Default)]
pub(in crate::shell) struct WorkersUi {
    pub options_open: bool,
    /// The worker whose menu is open.
    pub menu: Option<String>,
    /// Foxes whose agents were paused from their menu.
    pub paused: HashSet<String>,
}

/// Id, name, role, portrait and budget.
type Person = (String, String, Option<String>, Option<PathBuf>, Option<Budget>);

/// One row of the section.
struct Worker {
    /// A fox id, or `GOD` for You.
    id: String,
    name: String,
    role: Option<String>,
    portrait: Option<PathBuf>,
    budget: Option<Budget>,
    status: SessionStatus,
    /// Its busiest row's task-state shape, shown before how busy it is.
    glyph: Option<crate::shell::atoms::glyphs::Glyph>,
    /// Something runs in one of its rows.
    active: bool,
    live: String,
    doing: usize,
    review: usize,
    /// Its rows in the list (for You: "1 worktree").
    worktrees: usize,
    /// Its rows with an agent working right now.
    running: usize,
    /// Its rows whose agent finished and waits to be looked at.
    done: usize,
    /// The exit code behind a failed status, when known.
    exit: Option<i32>,
}

/// Whether `row` is one of `worker`'s: a fox's tasks, or for You the tasks with no fox and the
/// project shells.
pub(in crate::shell) fn belongs_to(worker: &str, row: &WorktreeRow) -> bool {
    if worker == GOD { row.fox.is_none() } else { row.task.is_some() && row.fox.as_deref() == Some(worker) }
}

/// Whether the view's worker filter lets `row` through.
pub(in crate::shell) fn shown(view: &ViewOptions, row: &WorktreeRow) -> bool {
    view.fox.as_deref().is_none_or(|worker| belongs_to(worker, row))
}

fn rank(status: SessionStatus) -> u8 {
    match status {
        SessionStatus::NeedsYou => 0,
        SessionStatus::Failed => 1,
        SessionStatus::Working => 2,
        SessionStatus::Ready => 3,
        SessionStatus::Idle => 4,
    }
}

impl Shell {
    fn has_tabs(&self, row: &WorktreeRow) -> bool {
        self.tab_sets.get(&row.path).is_some_and(|set| set.tabs().next().is_some())
    }

    /// The exit code of a failed tab in the row, when one is known.
    fn failed_exit_code(&self, row: &WorktreeRow, cx: &gpui::App) -> Option<i32> {
        self.tab_sets.get(&row.path)?.tabs().filter_map(OpenTab::terminal).find_map(|view| {
            let view = view.read(cx);
            (view.status() == SessionStatus::Failed).then(|| view.failed_exit_code()).flatten()
        })
    }

    /// Whether the user gave a name: their row reads "Alex (you)", else just "You".
    pub(in crate::shell) fn user_named(&self) -> bool {
        !self.projects.state.profile.name.trim().is_empty()
    }

    /// The label of the user's own row in Workers, for the click checks.
    #[cfg_attr(not(feature = "screenshot"), allow(dead_code))]
    pub(in crate::shell) fn you_row_label(&self) -> String {
        let name = self.user_label();
        if self.user_named() { format!("{name} (you)") } else { name }
    }

    /// What the Code sidebar's worker rows say under each name, for the click checks.
    #[cfg_attr(not(feature = "screenshot"), allow(dead_code))]
    pub(in crate::shell) fn worker_lines(&self, cx: &gpui::App) -> Vec<String> {
        self.workers(cx)
            .into_iter()
            .flat_map(|worker| {
                let summary = worker_summary(worker.id == GOD, worker.worktrees, worker.running, worker.review, worker.done);
                [Some(worker.live), summary]
            })
            .flatten()
            .filter(|line| !line.is_empty())
            .collect()
    }

    fn workers(&self, cx: &gpui::App) -> Vec<Worker> {
        let Some(company) = self.current_company() else { return Vec::new() };
        // The same rows Projects lists: without the work from before tasks when that is hidden.
        let hide_legacy = self.view_options().hide_legacy;
        let mut people: Vec<Person> = vec![(GOD.to_string(), self.user_label(), None, None, None)];
        people.extend(
            company
                .profiles
                .iter()
                .map(|fox| (fox.id.clone(), fox.name.clone(), fox.role.clone(), fox.portrait.clone(), fox.budget)),
        );
        people
            .into_iter()
            .map(|(id, name, role, portrait, budget)| {
                let rows: Vec<&WorktreeRow> = company
                    .rows
                    .iter()
                    .filter(|row| belongs_to(&id, row))
                    .filter(|row| !(hide_legacy && row.task.as_ref().is_some_and(|task| task.legacy)))
                    .collect();
                let count = |status: TaskStatus| {
                    rows.iter().filter(|row| row.task.as_ref().is_some_and(|task| task.status == status)).count()
                };
                let (doing, review, todo) =
                    (count(TaskStatus::Doing), count(TaskStatus::Review), count(TaskStatus::Todo));
                // The row it is busiest in: the most urgent status, then the latest task.
                // A task whose agent needs you or is at work counts without a tab: it stopped, its
                // program is gone, or the host runs it with no tab open.
                let at_work = |row: &WorktreeRow| {
                    self.has_tabs(row)
                        || self.task_run(&row.path).is_some_and(|run| {
                            run.needs_you || run.state.face(loomfox_core::time::now_secs()).tone == loomfox_core::task_state::Tone::Live
                        })
                };
                let lead = rows
                    .iter()
                    .filter(|row| at_work(row))
                    .map(|row| (*row, self.worktree_status(&row.path, cx)))
                    .min_by(|(a, a_status), (b, b_status)| {
                        let updated = |row: &WorktreeRow| row.task.as_ref().map(|task| task.updated.clone());
                        rank(*a_status).cmp(&rank(*b_status)).then_with(|| updated(b).cmp(&updated(a)))
                    });
                let paused = self.workers.paused.contains(&id);
                // Its busiest row's shape: a tab at work or asking, else that row's task state.
                let glyph = lead.and_then(|(row, status)| {
                    use crate::shell::atoms::glyphs::Glyph;
                    let tab = |wanted| self.has_tab_status(&row.path, wanted, cx);
                    match status {
                        SessionStatus::Working if tab(SessionStatus::Working) => Some(Glyph::Working),
                        SessionStatus::NeedsYou if tab(SessionStatus::NeedsYou) => Some(Glyph::NeedsYou),
                        _ => self.task_run(&row.path).map(|run| Glyph::of(&run.state)).or(match status {
                            SessionStatus::Working => Some(Glyph::Working),
                            SessionStatus::NeedsYou => Some(Glyph::NeedsYou),
                            SessionStatus::Failed => Some(Glyph::Failed),
                            _ => None,
                        }),
                    }
                });
                let (status, live) = match lead {
                    Some((row, status)) => {
                        let agent = self
                            .worktree_agent(&row.path, cx)
                            .map(|(_, name)| name)
                            .or_else(|| row.task.as_ref()?.agent.as_ref().map(|id| self.agent_label(id)))
                            .unwrap_or_else(|| "shell".into());
                        let what = match &row.task {
                            Some(task) => task.title.clone(),
                            None => company.projects.get(row.project).map(|p| p.name.clone()).unwrap_or_default(),
                        };
                        // An agent named only while one runs; a lone shell at its prompt is idle.
                        let line = match (paused, status) {
                            (true, _) => format!("{agent} · paused · {what}"),
                            (false, SessionStatus::Idle) => format!("idle · {what}"),
                            (false, status) => format!("{agent} · {} · {what}", status.label()),
                        };
                        (status, line)
                    },
                    None if doing + review + todo > 0 => (SessionStatus::Idle, "idle".to_string()),
                    // Nothing to do says nothing: no "no tasks" line.
                    None => (SessionStatus::Idle, String::new()),
                };
                let worktrees = rows.len();
                let count_status = |wanted: SessionStatus| {
                    rows.iter().filter(|row| at_work(row) && self.worktree_status(&row.path, cx) == wanted).count()
                };
                let (running, done) = (count_status(SessionStatus::Working), count_status(SessionStatus::Ready));
                let exit = lead
                    .filter(|(_, status)| *status == SessionStatus::Failed)
                    .and_then(|(row, _)| self.failed_exit_code(row, cx));
                Worker {
                    id,
                    name,
                    role,
                    portrait,
                    budget,
                    status,
                    glyph,
                    active: lead.is_some(),
                    live,
                    doing,
                    review,
                    worktrees,
                    running,
                    done,
                    exit,
                }
            })
            .collect()
    }

    /// "Workers ⌄", its rows, and nothing more when folded.
    pub(in crate::shell) fn workers_section(&self, theme: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ui = self.company_ui();
        let mut out = vec![self.workers_header(ui.workers_collapsed, theme, cx)];
        if ui.workers_collapsed {
            return out;
        }
        let mut workers = self.workers(cx);
        let you = workers.remove(0);
        if !ui.workers.show_idle {
            workers.retain(|worker| worker.active || worker.doing + worker.review > 0);
        }
        match ui.workers.sort {
            WorkerSort::Name => workers.sort_by_key(|worker| worker.name.to_lowercase()),
            WorkerSort::Status => workers.sort_by(|a, b| {
                rank(a.status)
                    .cmp(&rank(b.status))
                    .then(b.active.cmp(&a.active))
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            }),
        }
        // The worker whose work is open: a click on a worker opens its latest task.
        let selected = self.selected_row();
        for (ix, worker) in std::iter::once(you).chain(workers).enumerate() {
            let picked = selected.is_some_and(|row| belongs_to(&worker.id, row));
            out.push(self.worker_row(ix, &worker, picked, ui.workers.show_budget, theme, cx));
        }
        out
    }

    fn workers_header(&self, collapsed: bool, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let fold = div().flex_1().min_w_0().child(
            Tooltip::new("workers-fold-tip", if collapsed { "Expand Bots" } else { "Collapse Bots" }).trigger(
                div()
                    .on_children_prepainted(|bounds, _, _| {
                        if let Some(bounds) = bounds.first() {
                            crate::probe::record("hdr-workers-fold", *bounds);
                        }
                    })
                    .child(
                        div()
                            .id("workers-fold")
                            .group("workers-fold")
                            .h(px(32.0))
                            .flex()
                            .items_center()
                            .gap_1()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.update_company_ui(|ui| ui.workers_collapsed = !ui.workers_collapsed, cx)
                            }))
                            .child(
                                div()
                                    .pl_2()
                                    .truncate()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.muted_foreground)
                                    .child("Bots"),
                            )
                            .child(
                                div()
                                    .size(px(20.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(6.0))
                                    .group_hover("workers-fold", |style| style.bg(brand::panel_raised()))
                                    .child(icon(CHEVRON_DOWN).size(px(14.0)).text_color(theme.muted_foreground).when(
                                        collapsed,
                                        |icon| {
                                            icon.with_transformation(gpui::Transformation::rotate(gpui::radians(
                                                -std::f32::consts::FRAC_PI_2,
                                            )))
                                        },
                                    )),
                            ),
                    ),
            ),
        );
        let options = self.worker_options_menu(theme, cx);
        let new_fox = div()
            .id("workers-new-fox")
            .on_click(cx.listener(|this, _, window, cx| this.open_new_fox(window, cx)))
            .child(icon_button("workers-new-fox-button", "hdr-workers-new".into(), PLUS, "Hire bot".into(), theme));
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .h(px(32.0))
            .child(fold)
            .child(div().flex().flex_none().items_center().gap_1().child(options).child(new_fox))
            .into_any_element()
    }

    fn worker_options_menu(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let options = self.company_ui().workers;
        let trigger = icon_button(
            "workers-options-button",
            "hdr-workers-options".into(),
            SLIDERS_HORIZONTAL,
            "Bot options".into(),
            theme,
        );
        let mut menu = DropdownMenu::new("worker-options", self.workers.options_open)
            .side(Side::Bottom)
            .align(Align::End)
            .width(px(220.0))
            .trigger(trigger)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.workers.options_open = *open;
                cx.notify();
            }))
            .item(MenuItem::new("Show idle bots").checked(options.show_idle).on_select(cx.listener(
                |this, _, _, cx| this.update_company_ui(|ui| ui.workers.show_idle = !ui.workers.show_idle, cx),
            )))
            .separator()
            .label("Sort by");
        for (sort, label) in [(WorkerSort::Status, "Status"), (WorkerSort::Name, "Name")] {
            menu = menu.item(MenuItem::new(label).radio(options.sort == sort).on_select(
                cx.listener(move |this, _, _, cx| this.update_company_ui(move |ui| ui.workers.sort = sort, cx)),
            ));
        }
        menu.separator()
            .item(MenuItem::new("Show budget").checked(options.show_budget).on_select(cx.listener(|this, _, _, cx| {
                this.update_company_ui(|ui| ui.workers.show_budget = !ui.workers.show_budget, cx)
            })))
            .into_any_element()
    }

    fn worker_row(
        &self,
        ix: usize,
        worker: &Worker,
        picked: bool,
        show_budget: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let you = worker.id == GOD;
        let needs = worker.status.needs_attention();
        let avatar =
            if you { self.user_avatar(24.0, theme) } else { fox_avatar(&worker.name, worker.portrait.as_ref(), 24.0) };
        let budget = worker.budget.filter(|budget| show_budget || budget.warns()).map(|budget| {
            let warn = budget.warns();
            let color: Hsla = if warn { brand::apricot() } else { theme.muted_foreground };
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(3.0))
                .text_size(px(11.0))
                .text_color(color)
                .when(warn, |this| this.child(icon(TRIANGLE_ALERT).size(px(11.0)).text_color(color)))
                .child(format!("budget {}%", budget.percent()))
        });
        // One line under the name: what's wrong when it needs you, else how busy it is.
        let summary = if needs {
            Some(worker_alert(worker.status, worker.exit))
        } else {
            worker_summary(you, worker.worktrees, worker.running, worker.review, worker.done)
        };
        let summary_color = if needs || worker.running > 0 { brand::apricot() } else { theme.muted_foreground };
        let id = worker.id.clone();
        let probe = format!("worker-{}", if you { "you" } else { worker.id.as_str() });
        let group = format!("worker-{ix}");
        let menu_id = worker.id.clone();
        div()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(bounds) = bounds.first() {
                    crate::probe::record(probe.clone(), *bounds);
                }
            })
            .child(
                div()
                    .id(("worker", ix))
                    .group(group.clone())
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px_2()
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .border_1()
                    .when(picked, |this| this.bg(brand::panel_raised()).border_color(theme.border))
                    .when(!picked && needs, |this| this.border_color(brand::fox_orange()))
                    .when(!picked && !needs, |this| this.border_color(gpui::transparent_black()))
                    .hover(|style| style.bg(brand::panel_raised()))
                    .on_click({
                        let id = id.clone();
                        cx.listener(move |this, _, window, cx| this.select_worker(id.clone(), window, cx))
                    })
                    .drag_over::<DraggedTask>(|style, _, _, _| style.border_color(brand::fox_orange()))
                    .on_drop(cx.listener(move |this, task: &DraggedTask, window, cx| {
                        let fox = (id != GOD).then(|| id.clone());
                        this.task_action(task.path.clone(), window, cx, move |project, item| {
                            loomfox_core::task::assign(project, item, fox.as_deref())
                        });
                    }))
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(move |this, _: &gpui::MouseDownEvent, _, cx| {
                            this.workers.menu = Some(menu_id.clone());
                            cx.notify();
                        }),
                    )
                    .child(avatar)
                    // One line: the name (and "(you)" or its role), then how busy it is.
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .flex()
                            .items_baseline()
                            .gap_1()
                            // The role gives way first; the name only when it can't fit beside "(you)"
                            // and the status.
                            .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(worker.name.clone()))
                            .when(you && self.user_named(), |this| {
                                this.child(div().flex_none().text_color(theme.muted_foreground).child("(you)"))
                            })
                            .when_some(worker.role.as_deref().map(crate::shell::organisms::workflow_chat::role_label), |this, role| {
                                this.child(
                                    div()
                                        .min_w_0()
                                        .flex_shrink(1000.0)
                                        .truncate()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(role),
                                )
                            }),
                    )
                    .children(budget)
                    .children(summary.map(|line| {
                        // Its busiest row's shape before how busy it is.
                        let glyph = if self.workers.paused.contains(&worker.id) { None } else { worker.glyph };
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .font_family(self.mono.clone())
                            .text_size(px(11.0))
                            .text_color(summary_color)
                            .when_some(glyph, |this, glyph| {
                                this.child(crate::shell::pages::onboarding::probed(
                                    format!("worker-glyph-{}-{}", if you { "you" } else { worker.id.as_str() }, glyph.name()),
                                    crate::shell::glyph_mark(glyph, 14.0, format!("worker-{ix}"), theme, cx),
                                ))
                            })
                            .child(line)
                    }))
                    // The status says how it is, so no dot: the menu button shows over the
                    // status on hover instead of taking room.
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .right(px(4.0))
                            .flex()
                            .items_center()
                            .on_children_prepainted({
                                let probe = format!("worker-menu-{}", if you { "you" } else { worker.id.as_str() });
                                move |bounds, _, _| {
                                    if let Some(bounds) = bounds.first() {
                                        crate::probe::record(probe.clone(), *bounds);
                                    }
                                }
                            })
                            .child(self.worker_menu(ix, worker, &group, theme, cx)),
                    ),
            )
            .into_any_element()
    }

    fn worker_menu(
        &self,
        ix: usize,
        worker: &Worker,
        group: &str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.workers.menu.as_deref() == Some(worker.id.as_str());
        let trigger = div().child(
            div()
                .id(("worker-menu-trigger", ix))
                .size(px(22.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.0))
                .cursor_pointer()
                .bg(brand::panel_raised())
                .hover(|style| style.bg(brand::panel()))
                .when(!open, |this| this.invisible().group_hover(group.to_string(), |s| s.visible()))
                // Opens here, on the press, so the row underneath is not selected.
                .on_mouse_down(gpui::MouseButton::Left, {
                    let id = worker.id.clone();
                    cx.listener(move |this, _: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.workers.menu =
                            if this.workers.menu.as_ref() == Some(&id) { None } else { Some(id.clone()) };
                        cx.notify();
                    })
                })
                .child(icon(ELLIPSIS).size(px(14.0)).text_color(theme.muted_foreground)),
        );
        let id = worker.id.clone();
        let close = |this: &mut Shell| this.workers.menu = None;
        let mut menu = DropdownMenu::new(("worker-menu", ix), open)
            .side(Side::Bottom)
            .align(Align::End)
            .width(px(220.0))
            .trigger(trigger)
            .on_open_change(cx.listener({
                let id = id.clone();
                move |this, open: &bool, _, cx| {
                    // Closing one menu never closes another that just opened.
                    if *open {
                        this.workers.menu = Some(id.clone());
                    } else if this.workers.menu.as_ref() == Some(&id) {
                        this.workers.menu = None;
                    }
                    cx.notify();
                }
            }));
        if id == GOD {
            return menu
                .item(MenuItem::new("New task for me").on_select(cx.listener(move |this, _, window, cx| {
                    close(this);
                    this.new_task_for(None, window, cx);
                })))
                .item(MenuItem::new("Open a shell").on_select(cx.listener(move |this, _, window, cx| {
                    close(this);
                    this.open_your_shell(window, cx);
                })))
                .item(MenuItem::new("Your profile and settings…").on_select(cx.listener(move |this, _, window, cx| {
                    close(this);
                    this.open_settings_section(crate::shell::pages::settings_page::SettingsSection::You, window, cx);
                })))
                .into_any_element();
        }
        let paused = self.workers.paused.contains(&id);
        let name = worker.name.clone();
        menu = menu
            .item(MenuItem::new(format!("New task for {name}")).on_select(cx.listener({
                let id = id.clone();
                move |this, _, window, cx| {
                    close(this);
                    this.new_task_for(Some(id.clone()), window, cx);
                }
            })))
            .item(MenuItem::new("Manage bot…").on_select(cx.listener({
                let id = id.clone();
                move |this, _, window, cx| {
                    close(this);
                    this.open_worker_settings(id.clone(), window, cx);
                }
            })))
            .item(MenuItem::new("Edit profile…").on_select(cx.listener({
                let id = id.clone();
                move |this, _, window, cx| {
                    close(this);
                    this.open_profile(id.clone(), window, cx);
                }
            })))
            .item(MenuItem::new("Skills & memory").on_select(cx.listener({
                let id = id.clone();
                move |this, _, window, cx| {
                    close(this);
                    this.open_skills_sheet(id.clone(), window, cx);
                }
            })))
            .separator()
            .item(MenuItem::new(if paused { "Resume all sessions" } else { "Pause all sessions" }).on_select(
                cx.listener({
                    let id = id.clone();
                    move |this, _, _, cx| {
                        close(this);
                        this.set_worker_paused(&id, !paused, cx);
                    }
                }),
            ))
            .item(MenuItem::new("Copy id").on_select(cx.listener(move |this, _, _, cx| {
                close(this);
                cx.write_to_clipboard(ClipboardItem::new_string(id.clone()));
            })));
        menu.into_any_element()
    }

    /// "Showing ren's tasks ×" at the top of Projects while View options picks one worker.
    pub(in crate::shell) fn worker_chip(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let worker = self.view_options().fox?;
        let label = if worker == GOD {
            "Showing your tasks".to_string()
        } else {
            let name = self.current_company().map(|c| c.fox_name(&worker)).unwrap_or(worker);
            format!("Showing {name}'s tasks")
        };
        Some(
            div()
                .px_2()
                .pb_1()
                .flex()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .pl_2()
                        .pr_1()
                        .h(px(22.0))
                        .rounded_full()
                        .text_xs()
                        .bg(brand::panel_raised())
                        .border_1()
                        .border_color(theme.border)
                        .child(div().child(label))
                        .child(
                            div()
                                .on_children_prepainted(|bounds, _, _| {
                                    if let Some(bounds) = bounds.first() {
                                        crate::probe::record("worker-chip-clear", *bounds);
                                    }
                                })
                                .child(
                                    div()
                                        .id("worker-chip-clear")
                                        .size(px(16.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_full()
                                        .cursor_pointer()
                                        .text_color(theme.muted_foreground)
                                        .hover(|style| style.bg(brand::panel()).text_color(theme.foreground))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.update_company_ui(|ui| ui.view.fox = None, cx)
                                        }))
                                        .child("×"),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    // Actions.

    /// Opens a worker's latest task (for You, your shell). Projects are shared, so this never
    /// narrows them: several workers work in the same project.
    pub(in crate::shell) fn select_worker(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.update_company_ui(|ui| ui.projects_collapsed = false, cx);
        let Some(company) = self.current_company() else { return };
        let latest = company
            .rows
            .iter()
            .filter(|row| belongs_to(&id, row))
            .filter_map(|row| row.task.as_ref().map(|task| (row, task)))
            // Open work first, then where something runs, then the latest.
            .max_by_key(|(row, task)| {
                let open = !matches!(task.status, TaskStatus::Done | TaskStatus::Discarded);
                (open, self.has_tabs(row), task.updated.clone())
            })
            .map(|(row, _)| row.path.clone());
        let target = latest.or_else(|| (id == GOD).then(|| self.your_shell_row()).flatten());
        if let Some(path) = target {
            self.select_worktree(Some(path), window, cx);
        }
    }

    /// The project shell (You's row) in the selected row's project, else the first one.
    fn your_shell_row(&self) -> Option<PathBuf> {
        let company = self.current_company()?;
        let project = self.new_task_project();
        let mains = || company.rows.iter().filter(|row| row.task.is_none() && row.kind == WorktreeKind::Main);
        mains().find(|row| Some(row.project) == project).or_else(|| mains().next()).map(|row| row.path.clone())
    }

    pub(in crate::shell) fn new_task_for(&mut self, fox: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        match self.new_task_project() {
            Some(project) => {
                self.open_new_task(project, window, cx);
                self.assign_new_worktree(fox, cx);
            },
            None => self.open_new_project(window, cx),
        }
    }

    pub(in crate::shell) fn open_your_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.your_shell_row() else { return };
        self.select_worktree(Some(path), window, cx);
        self.new_tab(Launch::Shell, window, cx);
    }

    /// Stops (or continues) every agent running in the fox's task rows.
    pub(in crate::shell) fn set_worker_paused(&mut self, id: &str, paused: bool, cx: &mut Context<Self>) {
        let rows: Vec<PathBuf> =
            self.rows().iter().filter(|row| belongs_to(id, row)).map(|row| row.path.clone()).collect();
        for path in rows {
            let Some(set) = self.tab_sets.get(&path) else { continue };
            for tab in set.tabs().filter_map(OpenTab::terminal) {
                let view = tab.read(cx);
                if matches!(view.launch(), Launch::Agent(_)) {
                    view.set_paused(paused);
                }
            }
        }
        if paused {
            self.workers.paused.insert(id.to_string());
        } else {
            self.workers.paused.remove(id);
        }
        cx.notify();
    }
}

/// What a worker row says when it needs you: "needs you", or "failed", with the exit code when
/// one is known ("failed · exit 1").
pub(in crate::shell) fn worker_alert(status: SessionStatus, exit: Option<i32>) -> String {
    match (status, exit) {
        (SessionStatus::Failed, Some(code)) => format!("failed · exit {code}"),
        (status, _) => status.label().to_string(),
    }
}

/// What a worker row says after the name: for You how many worktrees are yours, for a worker
/// "N running" (agents working now), "N in review" and "N done" (finished, not looked at yet),
/// or "idle". Never a zero count.
pub(in crate::shell) fn worker_summary(
    you: bool,
    worktrees: usize,
    running: usize,
    review: usize,
    done: usize,
) -> Option<String> {
    if you {
        let plural = if worktrees == 1 { "" } else { "s" };
        return (worktrees > 0).then(|| format!("{worktrees} worktree{plural}"));
    }
    let parts: Vec<String> = [(running, "running"), (review, "in review"), (done, "done")]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, label)| format!("{n} {label}"))
        .collect();
    Some(if parts.is_empty() { "idle".to_string() } else { parts.join(" · ") })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use loomfox_core::WorktreeKind;
    use loomfox_core::fox::GOD;

    use loomfox_agents::SessionStatus;

    use super::{belongs_to, shown, worker_alert, worker_summary};

    #[test]
    fn worker_rows_leave_out_zero_counts() {
        assert_eq!(worker_summary(false, 0, 0, 0, 0).as_deref(), Some("idle"));
        assert_eq!(worker_summary(false, 2, 2, 0, 0).as_deref(), Some("2 running"), "two bots working");
        assert_eq!(worker_summary(false, 4, 1, 3, 0).as_deref(), Some("1 running · 3 in review"));
        assert_eq!(worker_summary(false, 1, 0, 0, 1).as_deref(), Some("1 done"), "finished, not idle");
        assert_eq!(worker_summary(false, 3, 1, 0, 2).as_deref(), Some("1 running · 2 done"));
        assert_eq!(worker_summary(true, 1, 0, 0, 0).as_deref(), Some("1 worktree"));
        assert_eq!(worker_summary(true, 3, 1, 0, 1).as_deref(), Some("3 worktrees"));
        assert_eq!(worker_summary(true, 0, 0, 0, 0), None);
    }

    #[test]
    fn a_failed_worker_says_its_exit_code_when_known() {
        assert_eq!(worker_alert(SessionStatus::Failed, Some(1)), "failed · exit 1");
        assert_eq!(worker_alert(SessionStatus::Failed, None), "failed");
        assert_eq!(worker_alert(SessionStatus::NeedsYou, None), "needs you");
    }
    use crate::data::{TaskRow, WorktreeRow};
    use crate::ui_state::ViewOptions;

    fn row(fox: Option<&str>, task: bool) -> WorktreeRow {
        WorktreeRow {
            project: 0,
            kind: if task { WorktreeKind::Linked } else { WorktreeKind::Main },
            fox: fox.map(str::to_string),
            label: "main".into(),
            path: PathBuf::from("/l/booking/repo"),
            exists: true,
            task: task.then(|| TaskRow {
                key: "1".into(),
                n: Some(1),
                id: None,
                goal: None,
                parent: None,
                deps: Vec::new(),
                blocked: None,
                title: "Fix the booking calendar's time zones".into(),
                body: String::new(),
                status: Default::default(),
                agent: None,
                base: None,
                branch: None,
                ahead: None,
                legacy: false,
                updated: String::new(),
                pr: None,
                merges_on_github: false,
                archived: false,
            }),
        }
    }

    #[test]
    fn a_worker_owns_its_tasks_and_you_own_the_rest() {
        let (shell, unassigned, ren) = (row(None, false), row(None, true), row(Some("ren"), true));
        assert!(belongs_to(GOD, &shell) && belongs_to(GOD, &unassigned) && !belongs_to(GOD, &ren));
        assert!(belongs_to("ren", &ren) && !belongs_to("ren", &shell) && !belongs_to("kit", &ren));
        let mut view = ViewOptions::default();
        assert!([&shell, &unassigned, &ren].iter().all(|row| shown(&view, row)));
        view.fox = Some("ren".into());
        assert_eq!([&shell, &unassigned, &ren].map(|row| shown(&view, row)), [false, false, true]);
    }
}

