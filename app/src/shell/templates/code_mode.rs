//! Code mode's frame: the top bar with the mode switcher, the company rail, the sidebar, the main
//! column and the right panel, and what a mode or an empty main area shows instead.

use std::path::PathBuf;

use gpui::{AnyElement, Context, Div, FontWeight, SharedString, Stateful, Window, div, prelude::*, px};
use loomfox_core::WorktreeKind;

use crate::data::WorktreeRow;
use crate::shell::organisms::terminal_view::Launch;
use crate::shell::{
    MODES, RAIL, RIGHT_PANEL, RIGHT_TABS, SIDEBAR, Shell, TOP_BAR, code_sidebar_subtitle, profile_target, status_color,
};
use crate::tabs::Tab;
use crate::tokens::brand;
use crate::tokens::icons::{CHEVRON_RIGHT, GIT_BRANCH, PLUS, SQUARE_TERMINAL, icon};
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::kbd::Kbd;
use crate::ui::scroll_area::ScrollArea;
use crate::ui::tabs::Tabs;
use crate::ui::tooltip::Tooltip;

/// Code mode's top bar, as its boards draw it (Companies' stays at [`TOP_BAR`]).
const CODE_TOP_BAR: f32 = 48.0;

pub(in crate::shell) fn empty_state(title: &str, line: &str, theme: &Theme) -> Div {
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .bg(theme.background)
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title.to_string()))
        .child(div().text_xs().text_color(theme.muted_foreground).child(line.to_string()))
}

// Top bar and modes.
impl Shell {
    /// Code's boards draw the new bar (segmented pill, wordmark, 48px); Companies' boards keep
    /// the plain one (tab-style modes, Search ⌘K, 44px).
    pub(in crate::shell) fn top_bar(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        if self.mode == crate::shell::CODE_MODE {
            return self.code_top_bar(theme, cx);
        }
        let switcher = MODES.iter().fold(Tabs::new("mode", self.mode), |tabs, mode| tabs.tab(*mode)).on_select(
            cx.listener(|this, ix: &usize, window, cx| this.set_mode(*ix, window, cx)),
        );
        div()
            .flex_none()
            .h(px(TOP_BAR))
            .flex()
            .items_center()
            .justify_center()
            .relative()
            .border_b_1()
            .border_color(theme.border)
            .bg(brand::panel())
            .child(crate::shell::pages::onboarding::probed("top-modes", switcher))
            .child(
                div()
                    .absolute()
                    .right(px(12.0))
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(
                        div()
                            .id("top-search")
                            .flex()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .hover(|this| this.text_color(theme.foreground))
                            .child("Search")
                            .child(Kbd::new("⌘K"))
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::app_menu::Search), cx)),
                    ),
            )
    }

    fn code_top_bar(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        // The mode switcher: a segmented pill, the current mode filled in fox orange.
        let modes = MODES.iter().enumerate().map(|(ix, mode)| {
            let on = ix == self.mode;
            div()
                .id(("mode", ix))
                .px(px(16.0))
                .py(px(5.0))
                .rounded(px(6.0))
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .when(on, |this| this.bg(brand::fox_orange()).text_color(gpui::rgb(0x1a1410)))
                .when(!on, |this| {
                    this.text_color(theme.muted_foreground).hover(|style| style.text_color(theme.foreground))
                })
                .on_click(cx.listener(move |this, _, window, cx| this.set_mode(ix, window, cx)))
                .child(*mode)
        });
        let switcher = div()
            .flex()
            .gap(px(2.0))
            .p(px(3.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(theme.border)
            .bg(gpui::rgb(0x161618))
            .children(modes);
        div()
            .flex_none()
            .h(px(CODE_TOP_BAR))
            .flex()
            .items_center()
            .justify_center()
            .relative()
            .border_b_1()
            .border_color(theme.border)
            .bg(brand::panel())
            .child(crate::shell::pages::onboarding::probed("top-modes", switcher))
            // The wordmark; ⌘K's search stays on its shortcut and in the menu.
            .child(
                div()
                    .absolute()
                    .right(px(16.0))
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.foreground)
                    .child("loomfox"),
            )
    }
}

pub(in crate::shell) fn placeholder_mode(name: &str, theme: &Theme) -> Div {
    let line = "Publish and buy company snapshots. Coming after Companies mode.";
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child(format!("{name} mode")))
        .child(div().text_color(theme.muted_foreground).child(line))
}

// Company rail and worktree sidebar.
impl Shell {
    pub(in crate::shell) fn rail(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let buttons = self.companies.iter().enumerate().map(|(ix, company)| {
            let selected = ix == self.company;
            let button = div()
                .id(("company", ix))
                .size(px(40.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(10.0))
                .border_2()
                .border_color(if selected { brand::fox_orange() } else { gpui::transparent_black() })
                .cursor_pointer()
                .child(crate::shell::molecules::project_tile::company_tile(company, 32.0))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.select_company(ix, window, cx);
                    cx.notify();
                }));
            Tooltip::new(("company-tip", ix), company.name.clone()).trigger(button)
        }).collect::<Vec<_>>();
        div()
            .flex_none()
            .w(px(RAIL))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .py_3()
            .bg(theme.background)
            .border_r_1()
            .border_color(theme.border)
            .child(self.globe_button(theme, cx))
            .child(crate::shell::organisms::globes::rail_divider(theme))
            .when(!self.companies.is_empty(), |this| this.child(self.company_search_button(theme, cx)))
            // The tiles scroll when there are more than fit; the search and + stay put.
            .child(
                ScrollArea::new("rail-companies")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .scrollbar(false)
                    .child(div().w_full().flex().flex_col().items_center().gap_2().children(buttons)),
            )
            .child(
                Tooltip::new("add-company-tip", "New company").trigger(
                    Button::new("add-company", "")
                        .variant(ButtonVariant::Ghost)
                        .icon_only()
                        .leading(icon(PLUS).text_color(theme.muted_foreground))
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::app_menu::NewCompany), cx)),
                ),
            )
    }

    pub(in crate::shell) fn sidebar(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let Some(company) = self.current_company() else {
            return div();
        };
        let subtitle = code_sidebar_subtitle(company);

        // Workers first, then Projects (or the activity list in its place).
        let mut worktrees: Vec<AnyElement> = self.workers_section(theme, cx);
        if self.activity.showing {
            worktrees.push(self.activity_header(theme, cx));
            worktrees.extend(self.activity_body(theme, cx));
        } else {
            worktrees.push(self.projects_header(theme, cx));
            if !self.company_ui().projects_collapsed {
                worktrees.extend(self.worker_chip(theme, cx));
                let notify = self.company_ui().notify;
                if notify {
                    worktrees.extend(self.messages_group(theme, cx));
                }
                // Every project stays listed whatever the worker filter: several workers share one.
                let listed = self.listed_projects();
                if company.projects.is_empty() {
                    worktrees.push(
                        div()
                            .px_2()
                            .py_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_color(theme.foreground).child("No projects yet"))
                            .child(self.first_project_actions("sidebar", cx))
                            .into_any_element(),
                    );
                }
                // Groups first, each with its projects (unless folded), then the projects in none.
                let ui = self.company_ui();
                let shown_project = |this: &Self, worktrees: &mut Vec<AnyElement>, ix: usize, cx: &mut Context<Self>| {
                    let project = &company.projects[ix];
                    worktrees.push(this.project_header(ix, &project.name, project.repo.is_some(), theme, cx));
                    // Task list layout: the flat task list; Worktree cards: each worktree as a card with its agents.
                    worktrees.extend(if notify { this.project_rows(ix, theme, cx) } else { this.worktree_cards(ix, theme, cx) });
                };
                for (group_ix, group) in ui.groups.iter().enumerate() {
                    let members: Vec<usize> = listed
                        .iter()
                        .copied()
                        .filter(|ix| group.projects.contains(&company.projects[*ix].id))
                        .collect();
                    if members.is_empty() {
                        continue;
                    }
                    worktrees.push(self.group_heading(group_ix, &group.name, group.collapsed, theme, cx));
                    if !group.collapsed {
                        for ix in members {
                            shown_project(self, &mut worktrees, ix, cx);
                        }
                    }
                }
                for ix in listed.iter().copied().filter(|ix| ui.group_of(&company.projects[*ix].id).is_none()) {
                    shown_project(self, &mut worktrees, ix, cx);
                }
                worktrees.extend(self.hidden_projects(theme, cx));
            }
        }
        worktrees.push(div().h(px(4.0)).into_any_element());
        worktrees.push(self.profile_dialog(theme, cx));
        worktrees.push(self.skills_sheet_dialog(theme, cx));
        worktrees.push(self.new_worktree_dialog(theme, cx));
        worktrees.push(self.new_project_dialog(theme, cx));
        worktrees.push(self.merge_dialog(theme, cx));
        worktrees.push(self.discard_dialog(theme, cx));
        worktrees.push(self.rename_tab_dialog(cx));
        worktrees.push(self.answer_dialog(theme, cx));
        worktrees.push(self.command_dialog(theme, cx));
        worktrees.push(self.command_confirm_dialog(theme, cx));
        worktrees.push(self.remove_project_dialog(theme, cx));
        worktrees.push(self.assign_confirm_dialog(theme, cx));

        div()
            .flex_none()
            .w(px(SIDEBAR))
            .h_full()
            .flex()
            .flex_col()
            .bg(brand::panel())
            .border_r_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .pt_4()
                    .pb_3()
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_base().truncate().child(company.name.clone()))
                    .children(
                        subtitle.map(|line| div().text_xs().text_color(theme.muted_foreground).truncate().child(line)),
                    ),
            )
            .child(
                ScrollArea::new("sidebar-scroll")
                    .flex_1()
                    .min_h_0()
                    .child(div().flex().flex_col().gap_1().px_2().pb_3().children(worktrees)),
            )
    }

    pub(in crate::shell) fn worktree_row(&self, ix: usize, row: &WorktreeRow, theme: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let selected = self.selected.as_ref() == Some(&row.path);
        let status = self.worktree_status(&row.path, cx);
        let agent = self.worktree_agent(&row.path, cx);
        let main = row.kind == WorktreeKind::Main;
        let profile = row.fox.as_deref().and_then(|fox| self.current_company()?.profile(fox));
        let line = if main {
            format!("your shell · {} · {}", row.label, status.label())
        } else {
            let name = agent.as_ref().map(|(_, name)| name.as_str()).unwrap_or("shell");
            format!("{name} · {}", status.label())
        };
        // The git line: ahead/behind and changes, or why there is none.
        let (git_line, git_color) = if row.kind == WorktreeKind::NotGit {
            ("not a git folder".to_string(), brand::apricot())
        } else if !row.exists {
            ("folder missing".to_string(), brand::apricot())
        } else {
            match self.git.get(&row.path) {
                Some(status) => (status.summary(), theme.muted_foreground),
                None if self.hooks_off_on_old_git(row.project) => {
                    (loomfox_core::git::OLD_GIT_STATUS.to_string(), brand::apricot())
                },
                None => ("…".to_string(), theme.muted_foreground),
            }
        };
        let avatar = match &row.fox {
            None => div()
                .flex_none()
                .size(px(26.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.0))
                .bg(theme.secondary)
                .child(icon(SQUARE_TERMINAL).size(px(14.0)).text_color(theme.muted_foreground))
                .into_any_element(),
            Some(fox) => {
                crate::shell::molecules::foxes::fox_avatar(&crate::shell::molecules::foxes::display(profile, fox), profile.and_then(|p| p.portrait.as_ref()), 26.0)
            },
        };
        let name = row.fox.as_deref().map(|fox| crate::shell::molecules::foxes::display(profile, fox)).unwrap_or_else(|| self.user_label());
        let role = profile.and_then(|p| p.role.clone());
        let path = row.path.clone();
        let probe = format!("row-{}", row.fox.as_deref().unwrap_or("you"));
        div()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(bounds) = bounds.first() {
                    crate::probe::record(probe.clone(), *bounds);
                }
            })
            .id(("worktree", ix))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py(px(6.0))
            .rounded(px(6.0))
            .cursor_pointer()
            .border_1()
            .when(selected, |this| this.bg(brand::panel_raised()).border_color(theme.border))
            .when(!selected, |this| this.border_color(gpui::transparent_black()))
            .hover(|style| style.bg(brand::panel_raised()))
            .on_click(cx.listener(move |this, _, window, cx| this.select_worktree(Some(path.clone()), window, cx)))
            .child(profile_target(("row-avatar", ix), row.fox.clone(), avatar, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap_2()
                            .min_w_0()
                            .child(profile_target(
                                ("row-name", ix),
                                row.fox.clone(),
                                div()
                                    .flex_none()
                                    .font_weight(FontWeight::MEDIUM)
                                    .when(row.fox.is_some(), |this| {
                                        this.hover(|style| style.text_color(brand::apricot()))
                                    })
                                    .child(name)
                                    .into_any_element(),
                                cx,
                            ))
                            .when_some(role, |this, role| {
                                this.child(div().truncate().text_xs().text_color(theme.muted_foreground).child(role))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .when_some(agent.filter(|_| !main), |this, (id, name)| {
                                this.child(crate::shell::organisms::menu::agent_mark(&id, &name, 13.0))
                            })
                            .child(div().truncate().text_xs().text_color(theme.muted_foreground).child(line)),
                    )
                    .child(div().truncate().text_size(px(11.0)).text_color(git_color).child(git_line)),
            )
            .child(div().flex_none().size(px(8.0)).rounded_full().bg(status_color(status)))
    }
}

// Main column: header, session tabs, terminal.
impl Shell {
    /// Add project: what to do first in a company with no projects; opens the add-project menu.
    pub(in crate::shell) fn first_project_actions(&self, place: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let probe = format!("{place}-add-project");
        div()
            .flex()
            .pt_1()
            .child(crate::shell::pages::onboarding::probed(
                probe.clone(),
                Button::new(SharedString::from(probe), "Add project")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.projects.add_open = true;
                        cx.notify();
                    })),
            ))
            .into_any_element()
    }

    pub(in crate::shell) fn main(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        if self.company_view().is_some_and(|company| company.projects.is_empty()) {
            return div().flex_1().min_w_0().h_full().flex().flex_col().child(self.add_first_project(theme, cx));
        }
        let Some(row) = self.selected_row() else {
            return div().flex_1().min_w_0().h_full().flex().flex_col().child(empty_state(
                "No code projects yet",
                "Give a project a repo/ folder (a git repository) to work on it here.",
                theme,
            ));
        };
        let row = row.clone();
        let header = self.worktree_header(&row, theme, cx);

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .when_some(self.co.launch_refused.clone(), |this, refusal| {
                this.child(
                    div()
                        .px_3()
                        .py_1p5()
                        .text_sm()
                        .text_color(brand::apricot())
                        .border_b_1()
                        .border_color(theme.border)
                        .child(refusal),
                )
            })
            .children(self.first_task_banner(theme, cx))
            .child(div().flex_1().min_h_0().flex().child(self.panes_view(theme, cx)))
    }

    pub(in crate::shell) fn new_tab(&mut self, launch: Launch, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menu(cx);
        if let Some(path) = self.selected.clone() {
            let fox = self.selected_row().and_then(|row| row.fox.clone());
            self.open_tab(&path, launch, fox, cx);
        }
        self.focus_active(window, cx);
        cx.notify();
    }
}

// The worktree header: the bot's face, the task (or the bot), its branch, project and tabs;
// Review changes and Bot profile on the right.
impl Shell {
    pub(in crate::shell) fn worktree_header(&self, row: &WorktreeRow, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let company = self.current_company();
        let profile = row.fox.as_deref().and_then(|fox| company?.profile(fox));
        let project = self.project_of(row).map(|project| project.name.clone()).unwrap_or_default();
        let tabs = self.tab_sets.get(&row.path).map_or(0, |set| set.tabs().count());
        let name = row.fox.as_deref().map(|fox| crate::shell::molecules::foxes::display(profile, fox)).unwrap_or_else(|| self.user_label());
        let portrait = profile.and_then(|p| p.portrait.as_ref());
        let face = match &row.fox {
            Some(_) => crate::shell::molecules::foxes::fox_avatar(&name, portrait, 32.0),
            None => self.user_avatar(32.0, theme),
        };
        let task = row.task.as_ref();
        let title = task.map(|task| task.title.clone()).unwrap_or_else(|| name.clone());
        // Under the title: the branch for a task (or your checkout), else the bot's role.
        let branch = task.and_then(|task| task.branch.clone()).or_else(|| row.fox.is_none().then(|| row.label.clone()));
        let role = profile.and_then(|p| p.role.clone()).filter(|role| !role.is_empty());
        let mut rest: Vec<String> = Vec::new();
        if branch.is_none() && row.fox.is_some() {
            rest.push(role.map(|role| format!("{role} bot")).unwrap_or_else(|| "bot".into()));
        }
        if !project.is_empty() {
            rest.push(project);
        }
        rest.push(format!("{tabs} tab{}", if tabs == 1 { "" } else { "s" }));
        let rest = rest.join(" · ");
        let (_, missing) = self.cwd(row);
        let detail = missing.map(str::to_string);
        let meta = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .min_w_0()
            .text_xs()
            .text_color(theme.muted_foreground)
            .when_some(branch.clone(), |this, branch| {
                this.child(icon(GIT_BRANCH).size(px(13.0)).text_color(theme.muted_foreground)).child(
                    div().flex_none().font_family(self.mono.clone()).text_color(theme.foreground).child(branch),
                )
            })
            .child(div().truncate().child(if branch.is_some() { format!("· {rest}") } else { rest }));
        let path = row.path.clone();
        let reviewable = row.exists && row.kind != WorktreeKind::NotGit && row.kind != WorktreeKind::Main;
        let review = reviewable.then(|| {
            let path = path.clone();
            header_pill("wt-review", theme)
                .child("Review changes")
                .on_click(cx.listener(move |this, _, window, cx| this.review_changes(path.clone(), window, cx)))
        });
        // The bot's own skills and memories, on the way to its profile.
        let carries = profile.map(|p| {
            use crate::shell::molecules::foxes::plural;
            format!("{} · {}", plural(p.skills.len(), "skill", "skills"), plural(p.memories.len(), "memory", "memories"))
        });
        let profile_button = row.fox.clone().map(|fox| {
            let tip = match &carries {
                Some(carries) => format!("{name}'s bot profile: {carries}"),
                None => format!("{name}'s bot profile"),
            };
            let button = header_pill("wt-bot-profile", theme)
                .gap(px(7.0))
                .child(crate::shell::molecules::foxes::fox_badge(&name, portrait, 16.0))
                .child("Bot profile")
                .child(icon(CHEVRON_RIGHT).size(px(14.0)).text_color(theme.muted_foreground))
                .on_click(cx.listener(move |this, _, window, cx| this.open_profile(fox.clone(), window, cx)));
            Tooltip::new("wt-bot-profile-tip", tip).trigger(button)
        });
        div()
            .flex_none()
            .flex()
            .flex_col()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px(px(22.0))
                    .py(px(14.0))
                    .on_children_prepainted(|bounds, _, _| crate::probe::record_all("wt-head-", &bounds))
                    .child(profile_target("wt-face", row.fox.clone(), face, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(brand::done())
                                    .child(title),
                            )
                            .child(meta),
                    )
                    .when_some(detail, |this, note| {
                        this.child(div().flex_none().text_xs().text_color(brand::apricot()).child(note))
                    })
                    .child(div().flex_none().flex().gap_2().children(review).children(profile_button)),
            )
            .when_some(self.tasks.error.clone(), |this, error| {
                this.child(div().px(px(22.0)).pb_2().child(crate::shell::organisms::tasks::error_box(error, theme)))
            })
    }
}

/// The header's outlined pill button, after the boards' `.btn`.
fn header_pill(id: &'static str, theme: &Theme) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .h(px(36.0))
        .px(px(14.0))
        .rounded_full()
        .border_1()
        .border_color(theme.border)
        .text_size(px(13.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.foreground)
        .cursor_pointer()
        .hover(|style| style.bg(brand::panel_raised()))
}

// Right panel: Files, Agents, Source control, Checks.
impl Shell {
    pub(in crate::shell) fn right_panel(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let tabs = RIGHT_TABS
            .iter()
            .enumerate()
            .map(|(ix, (glyph, label))| {
                let selected = ix == self.right_tab;
                Tooltip::new(("right-tab-tip", ix), *label).trigger(
                    Button::new(("right-tab", ix), "")
                        .variant(if selected { ButtonVariant::Secondary } else { ButtonVariant::Ghost })
                        .size(ButtonSize::Sm)
                        .icon_only()
                        .leading(icon(glyph).size(px(15.0)).text_color(if selected {
                            brand::fox_orange()
                        } else {
                            theme.muted_foreground
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.right_tab = ix;
                            cx.notify();
                        })),
                )
            })
            .collect::<Vec<_>>();
        let title = RIGHT_TABS[self.right_tab].1;
        let content = if self.right_tab == 0 {
            self.files(theme, cx).into_any_element()
        } else {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1()
                .p_6()
                .text_color(theme.muted_foreground)
                .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.foreground).child(title))
                .child(div().text_xs().child("Not built yet."))
                .into_any_element()
        };
        div()
            .flex_none()
            .w(px(RIGHT_PANEL))
            .h_full()
            .flex()
            .flex_col()
            .bg(brand::panel())
            .border_l_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_none()
                    .h(px(40.0))
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .children(tabs)
                    .child(div().flex_1())
                    .child(div().text_xs().text_color(theme.muted_foreground).pr_1().child(title)),
            )
            .child(content)
    }

    pub(in crate::shell) fn files(&self, _theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let company = self.current_company().map(|company| company.path.clone());
        let code = self.selected_row().filter(|row| row.exists).map(|row| row.path.clone());
        let active = self.active_tab().and_then(|tab| match &tab.tab {
            Tab::Viewer(view) => Some(view.read(cx).path().to_path_buf()),
            Tab::Markdown(view) => Some(view.read(cx).path().to_path_buf()),
            _ => None,
        });
        let known = self.current_company().map_or_else(Default::default, |company| {
            let mut repos: Vec<PathBuf> = company.rows.iter().map(|row| row.path.clone()).collect();
            let mains: Vec<PathBuf> = company.projects.iter().filter_map(|project| project.repo.clone()).collect();
            repos.extend(mains.iter().cloned());
            crate::shell::organisms::files_panel::Known { repos, managed: mains }
        });
        self.files.update(cx, |files, cx| files.sync(company, code, active, known, cx));
        let old_git = self.selected_row().is_some_and(|row| self.hooks_off_on_old_git(row.project));
        div()
            .size_full()
            .flex()
            .flex_col()
            .when(old_git, |this| {
                this.child(
                    div()
                        .flex_none()
                        .px_3()
                        .py_2()
                        .text_xs()
                        .text_color(brand::apricot())
                        .child(format!("{}.", loomfox_core::git::OLD_GIT_STATUS)),
                )
            })
            .child(div().flex_1().min_h_0().child(self.files.clone()))
            .into_any_element()
    }

    /// The project's repository isn't trusted and the installed git is too old to run there.
    pub(in crate::shell) fn hooks_off_on_old_git(&self, project: usize) -> bool {
        self.current_company().and_then(|company| company.projects.get(project)).is_some_and(|p| p.hooks_off)
            && loomfox_core::git::too_old_for_untrusted()
    }

    pub(in crate::shell) fn footer(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        self.token_footer(theme, cx)
    }
}
