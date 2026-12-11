//! New worktree: a project's "+" and its New worktree row open this composer: the bot (or you),
//! the task, the branch it gets (`{bot}/{task}`), the agent, and what will run.

use gpui::{
    AnyElement, Context, Focusable, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use crate::shell::Shell;
use crate::shell::molecules::foxes::fox_badge;
use crate::shell::organisms::menu::agent_mark;
use crate::tokens::brand;
use crate::tokens::icons::{GIT_BRANCH, SQUARE_TERMINAL, icon};
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonVariant};
use crate::ui::dialog::Dialog;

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

    /// The New worktree composer: who works in it, the task, the branch it gets, the agent, and
    /// what will run.
    pub(in crate::shell) fn new_worktree_dialog(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(company) = self.company_view() else { return div().into_any_element() };
        let form = &self.tasks.new_task;
        let Some(project) = company.projects.get(form.project) else { return div().into_any_element() };
        let code = project.repo.is_some();
        let label = |text: &'static str| div().text_sm().text_color(theme.muted_foreground).child(text);
        let section = |label: gpui::Div, body: AnyElement| div().flex().flex_col().gap(px(8.0)).child(label).child(body);
        let chip = |id: SharedString, on: bool, lead: AnyElement, text: String| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(8.0))
                .pl(px(10.0))
                .pr(px(12.0))
                .h(px(38.0))
                .rounded(px(9.0))
                .border_1()
                .cursor_pointer()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .border_color(if on { brand::fox_orange() } else { theme.border })
                .when(on, |this| this.bg(brand::fox_orange().opacity(0.08)))
                .hover(|style| style.bg(brand::panel_raised()))
                .child(lead)
                .child(text)
        };

        // Bot: the company's bots who can take work, then you.
        let mut people: Vec<AnyElement> = Vec::new();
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
        people.push(
            chip("nt-who-you".into(), form.fox.is_none(), self.user_avatar(20.0, theme), "You".into())
                .on_click(cx.listener(|this, _, _, cx| this.pick_new_worktree_assignee(None, cx)))
                .into_any_element(),
        );
        let bots = div()
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("nt-who-", &bounds))
            .children(people);

        // The branch it gets: `{bot}/{task}`.
        let branch = self.new_worktree_branch(cx);
        let (owner, slug) = branch.split_once('/').map(|(a, b)| (format!("{a}/"), b.to_string())).unwrap_or_default();
        let branch_box = div()
            .h(px(40.0))
            .px(px(12.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(px(9.0))
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .child(gpui::StyledText::new(format!("{owner}{slug}")).with_highlights(
                        [(0..owner.len(), gpui::HighlightStyle { color: Some(theme.muted_foreground), ..Default::default() })],
                    )),
            )
            .child(icon(GIT_BRANCH).size(px(14.0)).text_color(theme.muted_foreground));

        // Agent: an agent found on this Mac, or a blank terminal (only for you).
        let mut agents: Vec<AnyElement> = Vec::new();
        for spec in self.installed_agents() {
            let id = spec.id.clone();
            agents.push(
                chip(
                    SharedString::from(format!("nt-agent-{}", spec.id)),
                    form.agent.as_deref() == Some(spec.id.as_str()),
                    agent_mark(&spec.id, &spec.name, 16.0).into_any_element(),
                    spec.name.clone(),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tasks.new_task.agent = Some(id.clone());
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        if form.fox.is_none() {
            agents.push(
                chip(
                    "nt-agent-none".into(),
                    form.agent.is_none(),
                    icon(SQUARE_TERMINAL).size(px(14.0)).text_color(theme.muted_foreground).into_any_element(),
                    "Blank terminal".into(),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tasks.new_task.agent = None;
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        let agent = div()
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("nt-agent-", &bounds))
            .children(agents);

        // What Create and start runs: the worktree, then the agent as the bot.
        let folder = format!("work/…-{}", name_slug(form.title.read(cx).text().as_ref()));
        let agent_name = form
            .agent
            .as_deref()
            .map(|id| self.installed_agents().into_iter().find(|spec| spec.id == id).map(|spec| spec.name.clone()).unwrap_or_else(|| id.to_string()));
        let then = match (agent_name, &form.fox) {
            (Some(agent), Some(fox)) => Some(format!("{agent} as {}", company.fox_name(fox))),
            (Some(agent), None) => Some(agent),
            (None, _) => None,
        };
        let mono = self.mono.clone();
        let will_run = div()
            .px(px(14.0))
            .py(px(12.0))
            .rounded(px(9.0))
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .font_family(mono)
            .text_size(px(12.5))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .flex()
                    .gap(px(14.0))
                    .child(div().flex_none().w(px(64.0)).whitespace_nowrap().text_color(theme.muted_foreground).child("will run"))
                    .child(div().min_w_0().child(if code {
                        format!("git worktree add {folder} -b {branch}")
                    } else {
                        format!("mkdir {folder}")
                    })),
            )
            .children(then.map(|then| {
                div()
                    .flex()
                    .gap(px(14.0))
                    .child(div().flex_none().w(px(64.0)).whitespace_nowrap().text_color(theme.muted_foreground).child("then"))
                    .child(div().min_w_0().child(then))
            }));

        let body = div()
            .flex()
            .flex_col()
            .gap(px(18.0))
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("nt-section-", &bounds))
            .child(section(label("Bot"), bots.into_any_element()))
            .child(section(label("Task"), crate::shell::pages::onboarding::probed("nt-name-field", form.title.clone().into_any_element())))
            .when(code, |this| this.child(section(label("Branch"), crate::shell::templates::companies::probed_wide("nt-branch", branch_box))))
            .child(section(label("Agent"), agent.into_any_element()))
            .child(will_run)
            .when_some(form.error.clone(), |this, error| this.child(crate::shell::organisms::tasks::error_box(error, theme)));

        let footer = div()
            .w_full()
            .flex()
            .items_center()
            .justify_end()
            .gap_2()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("nt-footer-", &bounds))
            .child(Button::new("nt-cancel", "Cancel").variant(ButtonVariant::Outline).on_click(cx.listener(|this, _, _, cx| {
                this.tasks.new_task.open = false;
                cx.notify();
            })))
            .child({
                let busy = form.busy;
                let this = cx.entity().downgrade();
                let label = if busy { "Creating…".to_string() } else if form.agent.is_some() { "Create and start".into() } else { "Create".into() };
                crate::shell::pages::onboarding::pill_button("nt-create", label, false, move |_, window, cx| {
                    if !busy {
                        let _ = this.update(cx, |this, cx| this.create_task(window, cx));
                    }
                })
                .when(busy, |this| this.opacity(0.6).cursor_default())
            });
        Dialog::new("new-task", form.open)
            .width(px(560.0))
            .initial_focus(form.title.read(cx).focus_handle(cx))
            .title(format!("New worktree in {}", project.name))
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
