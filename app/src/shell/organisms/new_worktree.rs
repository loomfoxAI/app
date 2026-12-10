//! New worktree: the project's "+" and New task open this composer. It follows Orca's
//! `NewWorkspaceComposerModal` and its sections (project, name and Create from, agent, note,
//! advanced, footer) (MIT, see THIRD_PARTY_NOTICES.md), with Assign to for Loomfox's workers.

use gpui::{
    AnyElement, Context, Focusable, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use crate::shell::Shell;
use crate::shell::molecules::foxes::fox_badge;
use crate::shell::organisms::menu::agent_mark;
use crate::shell::molecules::project_tile::project_tile;
use crate::tokens::brand;
use crate::tokens::icons::{CHEVRON_DOWN, CHEVRON_RIGHT, SQUARE_TERMINAL, icon};
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonVariant};
use crate::ui::checkbox::Checkbox;
use crate::ui::dialog::Dialog;
use crate::ui::dropdown_menu::{DropdownMenu, MenuItem};
use crate::ui::popover::{Align, Side};

/// Two words for a new worktree's name, picked from the clock: "quiet-otter".
pub(in crate::shell) fn random_name(seed: u64) -> String {
    const FIRST: [&str; 16] = [
        "quiet", "brisk", "amber", "lucky", "misty", "sunny", "gentle", "bold", "calm", "clever", "swift", "merry",
        "silver", "cosy", "early", "bright",
    ];
    const SECOND: [&str; 16] = [
        "otter", "heron", "maple", "comet", "river", "pebble", "willow", "badger", "lark", "cedar", "harbor", "meadow",
        "finch", "ember", "brook", "falcon",
    ];
    let mixed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
    format!("{}-{}", FIRST[(mixed >> 33) as usize % FIRST.len()], SECOND[(mixed >> 49) as usize % SECOND.len()])
}

/// A branch's last part from a worktree's name: lower case, words joined with `-`.
pub(in crate::shell) fn name_slug(name: &str) -> String {
    let slug = loomfox_core::fox::slug_or(name, "worktree");
    slug.chars().take(48).collect::<String>().trim_end_matches(['-', '_']).to_string()
}

impl Shell {
    /// Who a new worktree's branch is named after: the worker, else the user's first name.
    pub(in crate::shell) fn branch_owner(&self, fox: Option<&str>) -> String {
        match fox {
            Some(fox) => fox.to_string(),
            None => {
                let first = self.user_label().split_whitespace().next().unwrap_or_default().to_string();
                if self.user_named() { loomfox_core::fox::slug_or(&first, "me") } else { "me".into() }
            },
        }
    }

    /// The branch a new worktree gets: `{owner}/{slug}`.
    pub(in crate::shell) fn new_worktree_branch(&self, cx: &gpui::App) -> String {
        let form = &self.tasks.new_task;
        format!("{}/{}", self.branch_owner(form.fox.as_deref()), name_slug(form.title.read(cx).text().as_ref()))
    }

    /// The New worktree composer.
    pub(in crate::shell) fn new_worktree_dialog(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(company) = self.company_view() else { return div().into_any_element() };
        let form = &self.tasks.new_task;
        let Some(project) = company.projects.get(form.project) else { return div().into_any_element() };
        let worker = form.fox.as_deref().map(|fox| company.fox_name(fox));
        let code = project.repo.is_some();
        let section_label = |text: String, optional: bool| {
            div()
                .flex()
                .items_baseline()
                .gap_1()
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(text))
                .when(optional, |this| this.child(div().text_xs().text_color(theme.muted_foreground).child("optional")))
        };
        let section = |label: AnyElement, body: AnyElement| div().flex().flex_col().gap_2().child(label).child(body);
        let chip = |id: SharedString, on: bool, lead: AnyElement, text: String| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(7.0))
                .pl(px(6.0))
                .pr(px(11.0))
                .py(px(5.0))
                .rounded_full()
                .border_1()
                .cursor_pointer()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .border_color(if on { brand::fox_orange() } else { theme.border })
                .when(on, |this| this.bg(brand::panel_raised()))
                .hover(|style| style.bg(brand::panel_raised()))
                .child(lead)
                .child(text)
        };
        let select_trigger = |id: &'static str, lead: Option<AnyElement>, text: String, mono: bool| {
            div()
                .id(id)
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                // As tall as the Name field beside it, so the two rows' hints start level.
                .h(px(32.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .cursor_pointer()
                .children(lead)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .when(mono, |this| this.font_family(self.mono.clone()).text_size(px(13.0)))
                        .child(text),
                )
                .child(icon(CHEVRON_DOWN).size(px(14.0)).text_color(theme.muted_foreground))
        };

        // Project.
        let mut projects = DropdownMenu::new("nt-project", form.project_open)
            .full_width(true)
            .side(Side::Bottom)
            .align(Align::Start)
            .width(px(320.0))
            .trigger(select_trigger(
                "nt-project-trigger",
                Some(project_tile(project, 20.0)),
                project.name.clone(),
                false,
            ))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.tasks.new_task.project_open = *open;
                cx.notify();
            }));
        for (ix, other) in company.projects.iter().enumerate().filter(|(_, other)| !other.hidden) {
            projects = projects.item(MenuItem::new(other.name.clone()).radio(ix == form.project).on_select(
                cx.listener(move |this, _, window, cx| {
                    this.tasks.new_task.project_open = false;
                    this.pick_new_worktree_project(ix, window, cx);
                }),
            ));
        }

        // Name, and the branch to make it from.
        let branch = self.new_worktree_branch(cx);
        let name = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(section_label("Name".into(), false))
            .child(crate::shell::pages::onboarding::probed("nt-name-field", form.title.clone().into_any_element()))
            .when(code, |this| {
                this.child(
                    div()
                        .font_family(self.mono.clone())
                        .text_size(px(11.5))
                        .text_color(theme.muted_foreground)
                        .child(format!("branch {branch}")),
                )
            });
        let base_label = form.base.clone().unwrap_or_else(|| "HEAD".into());
        let mut bases = DropdownMenu::new("nt-base", form.base_open)
            .full_width(true)
            .side(Side::Bottom)
            .align(Align::Start)
            .width(px(240.0))
            .trigger(crate::shell::pages::onboarding::probed(
                "nt-base-trigger",
                select_trigger("nt-base-trigger", None, base_label, true),
            ))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.tasks.new_task.base_open = *open;
                cx.notify();
            }));
        for name in &form.branches {
            let pick = name.clone();
            bases = bases.item(MenuItem::new(name.clone()).radio(form.base.as_deref() == Some(name.as_str())).on_select(
                cx.listener(move |this, _, _, cx| {
                    this.tasks.new_task.base = Some(pick.clone());
                    this.tasks.new_task.base_open = false;
                    cx.notify();
                }),
            ));
        }
        let checked_out = form.base.is_some() && form.base == form.current;
        let create_from = div()
            .w(px(190.0))
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .child(section_label("Create from".into(), false))
            .child(bases)
            .when(checked_out, |this| {
                this.child(div().text_size(px(11.5)).text_color(theme.muted_foreground).child("checked out now"))
            });
        let names = div().flex().gap_3().child(name).when(code && !form.branches.is_empty(), |this| this.child(create_from));

        // Assign to: you, or a worker who can take tasks.
        let mut people = vec![
            chip(
                "nt-who-you".into(),
                form.fox.is_none(),
                self.user_avatar(20.0, theme),
                "You".into(),
            )
            .on_click(cx.listener(|this, _, _, cx| this.pick_new_worktree_assignee(None, cx)))
            .into_any_element(),
        ];
        for fox in company.foxes.iter().filter(|fox| company.profile(fox).is_none_or(|p| p.blocked.is_none())) {
            let profile = company.profile(fox);
            let id = fox.clone();
            people.push(
                chip(
                    SharedString::from(format!("nt-who-{fox}")),
                    form.fox.as_deref() == Some(fox.as_str()),
                    fox_badge(&company.fox_name(fox), profile.and_then(|p| p.portrait.as_ref()), 20.0),
                    company.fox_name(fox),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.pick_new_worktree_assignee(Some(id.clone()), cx)))
                .into_any_element(),
            );
        }
        let assign = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("nt-who-", &bounds))
            .children(people);

        // Agent: a blank terminal (only for you), or an agent found on this Mac.
        let mut agents: Vec<AnyElement> = Vec::new();
        if form.fox.is_none() {
            agents.push(
                chip(
                    "nt-agent-none".into(),
                    form.agent.is_none(),
                    div()
                        .size(px(20.0))
                        .rounded(px(5.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(brand::panel_raised())
                        .child(icon(SQUARE_TERMINAL).size(px(12.0)).text_color(theme.muted_foreground))
                        .into_any_element(),
                    "Blank terminal".into(),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tasks.new_task.agent = None;
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        for spec in self.installed_agents() {
            let id = spec.id.clone();
            agents.push(
                chip(
                    SharedString::from(format!("nt-agent-{}", spec.id)),
                    form.agent.as_deref() == Some(spec.id.as_str()),
                    agent_mark(&spec.id, &spec.name, 20.0).into_any_element(),
                    spec.name.clone(),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tasks.new_task.agent = Some(id.clone());
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        let agent = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("nt-agent-", &bounds))
            .children(agents);

        // Note, or the task for the worker.
        let note_label = match &worker {
            Some(name) => section_label(format!("Task for {name}"), false),
            None => section_label("Note".into(), true),
        };

        // Advanced: a sparse checkout, and where the folder goes.
        let folder = project.path.join("work").join(format!("…-{}", name_slug(form.title.read(cx).text().as_ref())));
        let advanced = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(crate::shell::pages::onboarding::probed(
                "nt-advanced",
                div()
                    .id("nt-advanced")
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.tasks.new_task.advanced = !this.tasks.new_task.advanced;
                        cx.notify();
                    }))
                    .child(
                        icon(if form.advanced { CHEVRON_DOWN } else { CHEVRON_RIGHT })
                            .size(px(12.0))
                            .text_color(theme.muted_foreground),
                    )
                    .child("Advanced"),
            ))
            .when(form.advanced, |this| {
                this.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .px(px(14.0))
                        .py_3()
                        .rounded(px(10.0))
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.background)
                        .when(code, |this| {
                            this.child(crate::shell::pages::onboarding::probed(
                                "nt-sparse",
                                Checkbox::new("nt-sparse", form.sparse).label("Sparse checkout").description(
                                    "Only the folders you list, for a big repository.",
                                ).on_toggle({
                                    let this = cx.entity().downgrade();
                                    move |on, _, cx| {
                                        let on = *on;
                                        let _ = this.update(cx, |this, cx| {
                                            this.tasks.new_task.sparse = on;
                                            cx.notify();
                                        });
                                    }
                                }),
                            ))
                            .when(form.sparse, |this| {
                                this.child(crate::shell::pages::onboarding::probed("nt-folders", form.folders.clone().into_any_element()))
                            })
                        })
                        .child(
                            div()
                                .font_family(self.mono.clone())
                                .text_size(px(11.5))
                                .text_color(theme.muted_foreground)
                                .truncate()
                                .child(format!("Folder: {}", crate::shell::display_path(&folder))),
                        ),
                )
            });

        // From a worker's "New task for {name}": the worker, its agent and a name for the
        // worktree are settled already (the agent names the branch's work), so only the project
        // and the task are asked.
        let compact = form.for_worker && worker.is_some();
        let body = div()
            .flex()
            .flex_col()
            .gap_4()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("nt-section-", &bounds))
            .child(section(section_label("Project".into(), false).into_any_element(), projects.into_any_element()))
            .when(!compact, |this| {
                this.child(names)
                    .child(section(section_label("Assign to".into(), false).into_any_element(), assign.into_any_element()))
                    .child(section(section_label("Agent".into(), true).into_any_element(), agent.into_any_element()))
            })
            .child(section(note_label.into_any_element(), form.body.clone().into_any_element()))
            .when(!compact, |this| this.child(advanced))
            .when_some(form.error.clone(), |this, error| this.child(crate::shell::organisms::tasks::error_box(error, theme)));

        let cta = if worker.is_some() { "Create and start task" } else { "Create worktree" };
        let footer = div()
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div().mr_auto().child(crate::shell::pages::onboarding::probed(
                    "nt-more",
                    Checkbox::new("nt-more", form.more).label("Create more").on_toggle({
                        let this = cx.entity().downgrade();
                        move |on, _, cx| {
                            let on = *on;
                            let _ = this.update(cx, |this, cx| {
                                this.tasks.new_task.more = on;
                                cx.notify();
                            });
                        }
                    }),
                )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .on_children_prepainted(|bounds, _, _| crate::probe::record_all("nt-footer-", &bounds))
                    .child(Button::new("nt-cancel", "Cancel").variant(ButtonVariant::Ghost).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.tasks.new_task.open = false;
                            cx.notify();
                        },
                    )))
                    .child({
                        let busy = form.busy;
                        let this = cx.entity().downgrade();
                        let label = if busy { "Creating…".to_string() } else { cta.to_string() };
                        crate::shell::pages::onboarding::pill_button("nt-create", label, !busy, move |_, window, cx| {
                            if !busy {
                                let _ = this.update(cx, |this, cx| this.create_task(window, cx));
                            }
                        })
                        .when(busy, |this| this.opacity(0.6).cursor_default())
                    }),
            );
        let (title, focus) = match &worker {
            Some(name) if compact => (format!("New task for {name}"), form.body.read(cx).focus_handle(cx)),
            _ => ("New worktree".to_string(), form.title.read(cx).focus_handle(cx)),
        };
        Dialog::new("new-task", form.open)
            .width(px(if compact { 520.0 } else { 600.0 }))
            .initial_focus(focus)
            .title(title)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if !*open {
                    this.tasks.new_task.open = false;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .id("nt-body")
                    .track_focus(&form.focus)
                    // Before the fields see it: ⌘↵ creates from any of them.
                    .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "enter" && event.keystroke.modifiers.platform {
                            cx.stop_propagation();
                            this.create_task(window, cx);
                        }
                    }))
                    .child(body),
            )
            .footer(footer)
            .into_any_element()
    }

    /// Opens the composer for `fox` from outside it ("New task for {name}" in a worker's menu):
    /// the worker starts its own agent, and the dialog asks only for the project and the task.
    /// None is a task for you, with the whole composer.
    pub(in crate::shell) fn assign_new_worktree(&mut self, fox: Option<String>, cx: &mut Context<Self>) {
        let installed = self.installed_agents();
        let own = fox
            .as_deref()
            .and_then(|fox| self.company_view()?.profile(fox).map(|profile| profile.agent.clone()))
            .filter(|agent| installed.iter().any(|spec| spec.id == *agent));
        let for_worker = fox.is_some();
        self.pick_new_worktree_assignee(fox, cx);
        let form = &mut self.tasks.new_task;
        form.for_worker = for_worker;
        if let Some(agent) = own {
            form.agent = Some(agent);
        }
    }

    /// Assign to: the agent stays unless it was a blank terminal, which only you can have.
    fn pick_new_worktree_assignee(&mut self, fox: Option<String>, cx: &mut Context<Self>) {
        let placeholder = if fox.is_some() {
            "What needs doing, and how to tell it's done."
        } else {
            "What this worktree is for. The agent gets it as its first message."
        };
        self.tasks.new_task.body.update(cx, |input, cx| input.set_placeholder(placeholder, cx));
        let fallback = self
            .agents
            .default_agent()
            .map(|spec| spec.id)
            .or_else(|| self.installed_agents().first().map(|spec| spec.id.clone()));
        let form = &mut self.tasks.new_task;
        form.fox = fox;
        if form.fox.is_some() && form.agent.is_none() {
            form.agent = fallback;
        }
        cx.notify();
    }

    /// Project: another project, with its branches.
    pub(in crate::shell) fn pick_new_worktree_project(&mut self, ix: usize, _window: &mut Window, cx: &mut Context<Self>) {
        let repo = self.company_view().and_then(|company| company.projects.get(ix)).and_then(|p| p.repo.clone());
        let form = &mut self.tasks.new_task;
        form.project = ix;
        form.current = repo.as_deref().and_then(loomfox_core::git::current_branch);
        // Yours first, then origin's (fetched again when the worktree is made).
        form.branches = repo
            .as_deref()
            .map(|repo| [loomfox_core::git::local_branches(repo), loomfox_core::git::remote_branches(repo)].concat())
            .unwrap_or_default();
        form.base = repo
            .as_deref()
            .and_then(loomfox_core::git::default_base)
            .or_else(|| form.current.clone())
            .or_else(|| form.branches.first().cloned());
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_two_words_and_slug_into_a_branch() {
        let name = random_name(42);
        assert_eq!(name.split('-').count(), 2, "{name}");
        assert_eq!(name_slug("Fix the Booking calendar"), "fix-the-booking-calendar");
        assert_eq!(name_slug(""), "worktree");
    }
}
