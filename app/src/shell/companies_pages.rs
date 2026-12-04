//! Companies mode's pages besides Home: the Needs you inbox, an approval's card (a hire's
//! card for a proposed worker, and either once decided), the Workers list, a worker's page
//! (Overview and Budget), the org chart with each worker's live task and a reporting-line
//! picker, Spend, Skills & connectors, and Workflows.

use std::collections::{BTreeMap, HashMap};

use gpui::{AnyElement, Context, Div, FontWeight, Window, div, prelude::*, px};
use loomfox_core::approval::{Approval, Kind, Status};
use loomfox_core::fox::GOD;
use loomfox_core::task::TaskStatus;

use super::companies::{
    InboxFilter, Page, WorkerState, card, dollars, error_line, heading, limit_usd, list_row, manager_name, month_name,
    needs, over_budget, page_scroll, plural, probed_wide, quiet, run_line, status_label, worker_state,
};
use super::foxes::fox_badge;
use super::onboarding::probed;
use super::{CODE_MODE, Shell};
use crate::brand;
use crate::data::{CompanyView, FoxView};
use crate::icons::{CHEVRON_DOWN, icon};
use crate::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::dropdown_menu::{DropdownMenu, MenuItem};
use crate::ui::popover::{Align, Side};
use crate::ui::progress::Progress;
use crate::ui::tabs::Tabs;

fn title(text: impl Into<String>) -> Div {
    div().text_xl().font_weight(FontWeight::SEMIBOLD).child(text.into())
}

fn field(label: &'static str, value: impl Into<String>, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(div().text_xs().text_color(theme.muted_foreground).child(label))
        .child(div().child(value.into()))
}

fn panel(theme: &Theme) -> Div {
    div().flex().flex_col().gap_4().p_5().rounded_lg().border_1().border_color(theme.border).bg(brand::panel_raised())
}

/// "pending" → "Waiting for you", in its color.
fn status_chip(status: Status, theme: &Theme) -> AnyElement {
    let color = match status {
        Status::Approved => brand::success(),
        Status::Declined => theme.destructive,
        Status::ChangesRequested | Status::Snoozed => brand::apricot(),
        Status::Pending => brand::fox_orange(),
    };
    div()
        .flex_none()
        .px_2()
        .py_0p5()
        .rounded_full()
        .text_xs()
        .border_1()
        .border_color(color.opacity(0.5))
        .text_color(color)
        .child(status.label())
        .into_any_element()
}

impl Shell {
    pub(super) fn inbox(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let now = loomfox_core::time::now_secs();
        let all = needs(company, now);
        let filter = self.co.inbox;
        let count = |f: InboxFilter| match f {
            InboxFilter::All => all.len(),
            InboxFilter::Decided => company.home.approvals.iter().filter(|item| item.status.decided()).count(),
            _ => all.iter().filter(|need| need.filter() == f).count(),
        };
        let tabs = InboxFilter::ALL
            .iter()
            .fold(
                Tabs::new("inbox-tabs", InboxFilter::ALL.iter().position(|f| *f == filter).unwrap_or(0)),
                |tabs, f| tabs.tab(format!("{} {}", f.label(), count(*f))),
            )
            .on_select(cx.listener(|this, ix: &usize, _, cx| {
                this.co.inbox = InboxFilter::ALL[*ix];
                cx.notify();
            }));
        let body = if filter == InboxFilter::Decided {
            let rows: Vec<AnyElement> = company
                .home
                .approvals
                .iter()
                .filter(|item| item.status.decided())
                .enumerate()
                .map(|(ix, item)| self.decided_row(ix, company, item, theme, cx))
                .collect();
            if rows.is_empty() { quiet("Nothing decided yet.", theme) } else { card(rows, theme) }
        } else {
            let rows: Vec<AnyElement> = all
                .iter()
                .filter(|need| filter == InboxFilter::All || need.filter() == filter)
                .enumerate()
                .map(|(ix, need)| self.need_row("inbox", ix, company, need, now, theme, cx))
                .collect();
            if rows.is_empty() { quiet("Inbox zero. Nothing waits on you.", theme) } else { card(rows, theme) }
        };
        page_scroll(
            "inbox-scroll",
            div()
                .flex()
                .flex_col()
                .gap_4()
                .max_w(px(960.0))
                .child(title("Needs you"))
                .when_some(self.co.error.clone(), |this, error| this.child(error_line(error, theme)))
                .child(probed("inbox-tabs", tabs))
                .child(body),
        )
    }

    fn decided_row(
        &self,
        ix: usize,
        company: &CompanyView,
        item: &Approval,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let who = company.profile(&item.requested_by).map(|fox| fox.name.clone()).unwrap_or(item.requested_by.clone());
        let portrait = company.profile(&item.requested_by).and_then(|fox| fox.portrait.clone());
        let when = item.decided_at.as_deref().and_then(|at| at.get(..10)).unwrap_or_default();
        let n = item.n;
        probed_wide(
            format!("inbox-decided-{ix}"),
            div()
                .id(("inbox-decided", ix))
                .w_full()
                .cursor_pointer()
                .hover(|this| this.bg(theme.accent))
                .child(
                    list_row(fox_badge(&who, portrait.as_ref(), 28.0), &item.title, &format!("{who} · {when}"), theme)
                        .child(status_chip(item.status, theme)),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.go(Page::Approval(n), cx))),
        )
    }

    /// An approval's card: what it is, what approving does, the risks, who asked and what it
    /// links to; a hire's adds the proposed worker. Decided cards show the decision instead of
    /// the buttons.
    pub(super) fn approval_page(
        &self,
        company: &CompanyView,
        n: u32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(item) = company.home.approvals.iter().find(|item| item.n == n) else {
            return page_scroll("approval-scroll", div().child(quiet("This approval is gone.", theme)));
        };
        let who = company.profile(&item.requested_by).map(|fox| fox.name.clone()).unwrap_or(item.requested_by.clone());
        let portrait = company.profile(&item.requested_by).and_then(|fox| fox.portrait.clone());
        let kind = match item.kind {
            Kind::Publish => "Publish",
            Kind::Hire => "Hire",
            Kind::Budget => "Budget",
            Kind::Decision => "Decision",
        };
        let mut asked = vec![format!("Asked by {who}"), format!("{kind} approval")];
        if let Some(created) = item.created.get(..10) {
            asked.push(created.to_string());
        }
        let mut links = Vec::new();
        if let Some(project) = &item.project {
            let name =
                company.projects.iter().find(|p| &p.id == project).map(|p| p.name.clone()).unwrap_or(project.clone());
            links.push(format!("Project: {name}"));
        }
        if let Some(task) = &item.task {
            links.push(format!("Task {task}"));
        }
        if let Some(channel) = &item.channel {
            links.push(format!("# {channel}"));
        }
        links.extend(item.files.iter().cloned());

        let mut details = panel(theme)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(fox_badge(&who, portrait.as_ref(), 32.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(item.title.clone()))
                            .child(div().text_xs().text_color(theme.muted_foreground).child(asked.join(" · "))),
                    )
                    .child(status_chip(item.status, theme)),
            )
            .when(!item.summary.is_empty(), |this| this.child(field("Summary", item.summary.clone(), theme)))
            .when(!item.on_approval.is_empty(), |this| {
                this.child(field("If you approve", item.on_approval.clone(), theme))
            })
            .when(!item.risks.is_empty(), |this| this.child(field("Risks", item.risks.clone(), theme)))
            .when_some(item.decide_by.as_deref().and_then(|by| by.get(..10)), |this, by| {
                this.child(field("Decide by", by.to_string(), theme))
            })
            .when(!links.is_empty(), |this| this.child(field("Links", links.join(" · "), theme)))
            .when(!item.body.trim().is_empty(), |this| this.child(field("Notes", item.body.trim().to_string(), theme)));

        if let Some(hire) = &item.hire {
            let manager = if hire.reports_to == GOD || hire.reports_to.is_empty() {
                "You".to_string()
            } else {
                company.profile(&hire.reports_to).map(|fox| fox.name.clone()).unwrap_or(hire.reports_to.clone())
            };
            let hired = company.profile(&hire.fox);
            details = details.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .pt_4()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(fox_badge(&hire.name, hired.and_then(|fox| fox.portrait.as_ref()), 40.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(div().font_weight(FontWeight::SEMIBOLD).child(hire.name.clone()))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(format!("{} · reports to {manager}", hire.role)),
                                    ),
                            ),
                    )
                    .when(!hire.why.is_empty(), |this| this.child(field("Why", hire.why.clone(), theme)))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_6()
                            .child(field("Skills", if hire.skills.is_empty() { "none".into() } else { hire.skills.join(", ") }, theme))
                            .child(field(
                                "Connectors",
                                if hire.connectors.is_empty() { "none".into() } else { hire.connectors.join(", ") },
                                theme,
                            ))
                            .child(field(
                                "Monthly budget",
                                hire.budget_usd.map(dollars).unwrap_or_else(|| "none".into()),
                                theme,
                            )),
                    )
                    .when(item.status == Status::Pending, |this| {
                        this.child(div().text_xs().text_color(theme.muted_foreground).child(format!(
                            "Until you approve, {} can't be given tasks or started. Declining moves its folder to the Trash.",
                            hire.name
                        )))
                    }),
            );
        }

        let actions = if item.status.decided() {
            let when = item.decided_at.as_deref().and_then(|at| at.get(..10)).unwrap_or_default();
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().child(format!("{} by you on {when}.", item.status.label())))
                .when_some(item.decision_note.clone(), |this, note| {
                    this.child(div().text_color(theme.muted_foreground).child(format!("Your note: {note}")))
                })
        } else {
            let approve = if item.kind == Kind::Hire { "Approve hire" } else { "Approve" };
            div()
                .flex()
                .gap_2()
                .on_children_prepainted(|bounds, _, _| crate::probe::record_all("card-action-", &bounds))
                .child(
                    Button::new("card-approve", approve)
                        .on_click(cx.listener(move |this, _, _, cx| this.decide(n, Status::Approved, None, cx))),
                )
                .child(
                    Button::new("card-changes", "Request changes")
                        .variant(ButtonVariant::Outline)
                        .on_click(cx.listener(move |this, _, window, cx| this.open_changes(n, window, cx))),
                )
                .child(
                    Button::new("card-decline", "Decline")
                        .variant(ButtonVariant::Ghost)
                        .on_click(cx.listener(move |this, _, _, cx| this.decide(n, Status::Declined, None, cx))),
                )
        };
        page_scroll(
            "approval-scroll",
            div()
                .flex()
                .flex_col()
                .gap_4()
                .max_w(px(820.0))
                .child(probed(
                    "card-back",
                    Button::new("card-back", "← Needs you")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Xs)
                        .on_click(cx.listener(|this, _, _, cx| this.go(Page::Inbox, cx))),
                ))
                .when_some(self.co.error.clone(), |this, error| this.child(error_line(error, theme)))
                .child(details)
                .child(actions),
        )
    }

    pub(super) fn workers_page(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let rows: Vec<AnyElement> = company
            .profiles
            .iter()
            .enumerate()
            .map(|(ix, fox)| {
                let state = worker_state(fox, &company.home);
                let spent = company.home.spend_by_fox.get(&fox.id).copied().unwrap_or(0.0);
                let money = match limit_usd(fox) {
                    Some(limit) => format!("{} of {}", dollars(spent), dollars(limit)),
                    None => dollars(spent),
                };
                let line = format!(
                    "{} · reports to {} · {money} this month",
                    fox.role.clone().unwrap_or_else(|| "no role".into()),
                    manager_name(company, fox)
                );
                let id = fox.id.clone();
                probed_wide(
                    format!("workers-row-{ix}"),
                    div()
                        .id(("workers-row", ix))
                        .cursor_pointer()
                        .hover(|this| this.bg(theme.accent))
                        .child(
                            list_row(fox_badge(&fox.name, fox.portrait.as_ref(), 32.0), &fox.name, &line, theme)
                                .child(status_label(state, theme)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.co.worker_tab = 0;
                            this.go(Page::Worker(id.clone()), cx)
                        })),
                )
            })
            .collect();
        page_scroll(
            "workers-scroll",
            div().flex().flex_col().gap_4().max_w(px(960.0)).child(title("Workers")).child(card(rows, theme)),
        )
    }

    /// A worker: who it is, what it does now, its tasks, skills and connectors (Overview), and
    /// its budget (Budget).
    pub(super) fn worker_page(
        &self,
        company: &CompanyView,
        id: &str,
        theme: &Theme,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(fox) = company.profile(id) else {
            return page_scroll("worker-scroll", div().child(quiet("This worker is gone.", theme)));
        };
        let now = loomfox_core::time::now_secs();
        let state = worker_state(fox, &company.home);
        let spent = company.home.spend_by_fox.get(&fox.id).copied().unwrap_or(0.0);
        let open_id = fox.id.clone();
        let header = div()
            .flex()
            .items_center()
            .gap_4()
            .child(fox_badge(&fox.name, fox.portrait.as_ref(), 56.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(title(fox.name.clone()))
                    .child(div().text_color(theme.muted_foreground).child(format!(
                        "{} · reports to {}",
                        fox.role.clone().unwrap_or_else(|| "no role".into()),
                        manager_name(company, fox)
                    )))
                    .child(status_label(state, theme)),
            )
            .child(probed(
                "worker-open-code",
                Button::new("worker-open-code", "Open its tasks").variant(ButtonVariant::Outline).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.mode = CODE_MODE;
                        this.select_worker(open_id.clone(), window, cx);
                        cx.notify();
                    }),
                ),
            ));
        let tabs = Tabs::new("worker-tabs", self.co.worker_tab).tab("Overview").tab("Budget").on_select(cx.listener(
            |this, ix: &usize, _, cx| {
                this.co.worker_tab = *ix;
                cx.notify();
            },
        ));
        let body = if self.co.worker_tab == 0 {
            let runs: Vec<AnyElement> = company
                .home
                .runs
                .iter()
                .filter(|run| run.fox.as_deref() == Some(&fox.id))
                .map(|run| {
                    let what = if run.needs_you { "asks you" } else { "working" };
                    list_row(
                        status_label(if run.needs_you { WorkerState::NeedsYou } else { WorkerState::Working }, theme),
                        &format!("{} · {what}", run.agent),
                        &run_line(run, now),
                        theme,
                    )
                    .into_any_element()
                })
                .collect();
            let tasks: Vec<AnyElement> = company
                .rows
                .iter()
                .filter(|row| row.fox.as_deref() == Some(&fox.id))
                .filter_map(|row| row.task.as_ref().map(|task| (row, task)))
                .filter(|(_, task)| task.status != TaskStatus::Done)
                .map(|(row, task)| {
                    let project = company.projects.get(row.project).map(|p| p.name.clone()).unwrap_or_default();
                    list_row(
                        div().into_any_element(),
                        &task.title,
                        &format!("{project} · {}", task.status.as_str()),
                        theme,
                    )
                    .into_any_element()
                })
                .collect();
            let skills: Vec<String> = fox.skills.iter().map(|(name, _)| name.clone()).collect();
            div()
                .flex()
                .flex_col()
                .gap_4()
                .child(heading("Now", None, None))
                .child(if runs.is_empty() { quiet("Not running.", theme) } else { card(runs, theme) })
                .child(heading("Tasks", Some(tasks.len()), None))
                .child(if tasks.is_empty() { quiet("No open tasks.", theme) } else { card(tasks, theme) })
                .child(
                    panel(theme)
                        .child(field(
                            "Skills",
                            if skills.is_empty() { "none".into() } else { skills.join(", ") },
                            theme,
                        ))
                        .child(field(
                            "Connectors",
                            if fox.connectors.is_empty() { "none".into() } else { fox.connectors.join(", ") },
                            theme,
                        )),
                )
        } else {
            self.budget_tab(fox, spent, &company.home.month, theme, cx)
        };
        page_scroll(
            "worker-scroll",
            div()
                .flex()
                .flex_col()
                .gap_5()
                .max_w(px(960.0))
                .child(probed(
                    "worker-back",
                    Button::new("worker-back", "← Workers")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Xs)
                        .on_click(cx.listener(|this, _, _, cx| this.go(Page::Workers, cx))),
                ))
                .child(header)
                .when_some(self.co.error.clone(), |this, error| this.child(error_line(error, theme)))
                .child(probed("worker-tabs", tabs))
                .child(body),
        )
    }

    fn budget_tab(&self, fox: &FoxView, spent: f64, month: &str, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let Some(budget) = fox.budget else {
            return div()
                .flex()
                .flex_col()
                .gap_2()
                .child(field("This month", format!("{} spent in {}", dollars(spent), month_name(month)), theme))
                .child(quiet(
                    &format!("No monthly budget. Set one with: loomfox worker set {} --monthly-usd 60", fox.id),
                    theme,
                ));
        };
        let limit = budget.limit as f64 / 100.0;
        let raise = loomfox_core::usage::suggested_raise(limit);
        let pct = budget.percent();
        let id = fox.id.clone();
        let paused = over_budget(fox) || fox.paused_reason.as_deref() == Some("budget");
        let line = if budget.over() {
            format!(
                "At its limit: {}.",
                if budget.hard_stop { "its agent sessions are paused" } else { "it keeps working (no hard stop)" }
            )
        } else if budget.warns() {
            format!("Past its {}% alert.", budget.soft_pct)
        } else {
            format!("Alerts at {}%.", budget.soft_pct)
        };
        panel(theme)
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .child(div().text_2xl().font_weight(FontWeight::SEMIBOLD).child(dollars(spent)))
                    .child(div().text_color(theme.muted_foreground).child(format!(
                        "of {} in {}",
                        dollars(limit),
                        month_name(month)
                    ))),
            )
            .child(Progress::new(pct.min(100) as f32))
            .child(
                div()
                    .text_sm()
                    .text_color(if budget.warns() { brand::fox_orange() } else { theme.muted_foreground })
                    .child(line),
            )
            .child(
                div()
                    .flex()
                    .gap_6()
                    .child(field("Monthly budget", dollars(limit), theme))
                    .child(field("Soft alert", format!("{}%", budget.soft_pct), theme))
                    .child(field(
                        "At the limit",
                        if budget.hard_stop { "pause its agents" } else { "keep working" },
                        theme,
                    )),
            )
            .child(probed(
                "budget-raise",
                Button::new(
                    "budget-raise",
                    if paused {
                        format!("Raise to {} and resume", dollars(raise))
                    } else {
                        format!("Raise to {}", dollars(raise))
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| this.raise_and_resume(&id, raise, cx))),
            ))
    }

    /// The org chart: You at the top, each worker under who it reports to, with its status, its
    /// live task and who it reports to (a picker).
    pub(super) fn org_page(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let ids: Vec<&str> = company.profiles.iter().map(|fox| fox.id.as_str()).collect();
        let mut children: BTreeMap<String, Vec<&FoxView>> = BTreeMap::new();
        for fox in &company.profiles {
            let parent = if ids.contains(&fox.reports_to.as_str()) && fox.reports_to != fox.id {
                fox.reports_to.clone()
            } else {
                GOD.to_string()
            };
            children.entry(parent).or_default().push(fox);
        }
        // Depth-first, guarding against cycles.
        let mut order: Vec<(usize, &FoxView)> = Vec::new();
        let mut seen: HashMap<&str, ()> = HashMap::new();
        fn walk<'a>(
            parent: &str,
            depth: usize,
            children: &'a BTreeMap<String, Vec<&'a FoxView>>,
            seen: &mut HashMap<&'a str, ()>,
            order: &mut Vec<(usize, &'a FoxView)>,
        ) {
            for fox in children.get(parent).into_iter().flatten() {
                if seen.insert(fox.id.as_str(), ()).is_some() {
                    continue;
                }
                order.push((depth, fox));
                walk(&fox.id, depth + 1, children, seen, order);
            }
        }
        walk(GOD, 1, &children, &mut seen, &mut order);
        // Workers in a reporting loop are left over: show them at the top level.
        for fox in &company.profiles {
            if !seen.contains_key(fox.id.as_str()) {
                order.push((1, fox));
            }
        }
        let now = loomfox_core::time::now_secs();
        let you = div()
            .flex()
            .items_center()
            .gap_3()
            .p_3()
            .w(px(360.0))
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(brand::panel_raised())
            .child(fox_badge("You", None, 32.0))
            .child(div().flex().flex_col().child(div().font_weight(FontWeight::SEMIBOLD).child("You")).child(
                div().text_xs().text_color(theme.muted_foreground).child(format!("{} · the board", company.name)),
            ));
        let nodes = order.iter().enumerate().map(|(ix, (depth, fox))| {
            let state = worker_state(fox, &company.home);
            let live = company
                .home
                .runs
                .iter()
                .find(|run| run.fox.as_deref() == Some(&fox.id))
                .map(|run| run_line(run, now))
                .unwrap_or_else(|| "no live task".into());
            let id = fox.id.clone();
            let node = div()
                .id(("org-node", ix))
                .flex()
                .items_center()
                .gap_3()
                .p_3()
                .w(px(520.0))
                .rounded_lg()
                .border_1()
                .when(fox.pending, |this| this.border_dashed())
                .border_color(if state == WorkerState::NoManager { brand::fox_orange() } else { theme.border })
                .bg(brand::panel_raised())
                .cursor_pointer()
                .child(fox_badge(&fox.name, fox.portrait.as_ref(), 32.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().font_weight(FontWeight::SEMIBOLD).child(fox.name.clone()))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(fox.role.clone().unwrap_or_default()),
                                ),
                        )
                        .child(status_label(state, theme))
                        .child(div().text_xs().text_color(theme.muted_foreground).truncate().child(live)),
                )
                .child(self.reports_picker(ix, company, fox, theme, cx))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.co.worker_tab = 0;
                    this.go(Page::Worker(id.clone()), cx)
                }));
            div()
                .flex()
                .items_center()
                .pl(px(28.0 * *depth as f32))
                .child(div().w(px(16.0)).h(px(1.0)).mr_2().bg(theme.border))
                .child(probed(format!("org-node-{ix}"), node))
        });
        let working = company
            .profiles
            .iter()
            .filter(|fox| matches!(worker_state(fox, &company.home), WorkerState::Working | WorkerState::NeedsYou))
            .count();
        page_scroll(
            "org-scroll",
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(title("Org chart"))
                .child(div().text_color(theme.muted_foreground).child(format!(
                    "{} · {working} working. A worker takes tasks only with a manager; you're everyone's top.",
                    plural(company.profiles.len(), "worker", "workers")
                )))
                .when_some(self.co.error.clone(), |this, error| this.child(error_line(error, theme)))
                .child(you)
                .children(nodes),
        )
    }

    /// "Reports to {name} ⌄": You, then every worker that isn't this one or under it.
    fn reports_picker(
        &self,
        ix: usize,
        company: &CompanyView,
        fox: &FoxView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.co.reports_menu.as_deref() == Some(fox.id.as_str());
        let trigger = probed(
            format!("org-reports-{ix}"),
            div()
                .id(("org-reports", ix))
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_md()
                .text_xs()
                .text_color(theme.muted_foreground)
                .hover(|this| this.bg(theme.accent).text_color(theme.foreground))
                .child(format!("Reports to {}", manager_name(company, fox)))
                .child(icon(CHEVRON_DOWN).size(px(12.0))),
        );
        // Workers under this one can't become its manager.
        let mut under: Vec<String> = vec![fox.id.clone()];
        loop {
            let more: Vec<String> = company
                .profiles
                .iter()
                .filter(|other| under.contains(&other.reports_to) && !under.contains(&other.id))
                .map(|other| other.id.clone())
                .collect();
            if more.is_empty() {
                break;
            }
            under.extend(more);
        }
        let id = fox.id.clone();
        let mut menu = DropdownMenu::new(("org-reports-menu", ix), open)
            .side(Side::Bottom)
            .align(Align::End)
            .width(px(220.0))
            .trigger(trigger)
            .on_open_change(cx.listener({
                let id = id.clone();
                move |this, open: &bool, _, cx| {
                    this.co.reports_menu = open.then(|| id.clone());
                    cx.notify();
                }
            }))
            .label("Reports to");
        let mut options: Vec<(String, String)> = vec![(GOD.to_string(), "You".to_string())];
        options.extend(
            company
                .profiles
                .iter()
                .filter(|other| !under.contains(&other.id) && !other.pending)
                .map(|other| (other.id.clone(), other.name.clone())),
        );
        for (to, name) in options {
            let current = fox.reports_to == to || (to == GOD && fox.reports_to.is_empty());
            let id = id.clone();
            menu = menu.item(MenuItem::new(name).checked(current).on_select(cx.listener(move |this, _, _, cx| {
                this.co.reports_menu = None;
                let Some(company) = this.current_company().map(|company| company.path.clone()) else { return };
                this.co.error = loomfox_core::fox::set_reports_to(&company, &id, &to).err();
                this.reload(cx);
                cx.notify();
            })));
        }
        div().on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(menu).into_any_element()
    }

    pub(super) fn spend_page(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let home = &company.home;
        let mut rows: Vec<(&FoxView, f64)> =
            company.profiles.iter().map(|fox| (fox, home.spend_by_fox.get(&fox.id).copied().unwrap_or(0.0))).collect();
        rows.sort_by(|a, b| b.1.total_cmp(&a.1));
        let rows: Vec<AnyElement> = rows
            .into_iter()
            .enumerate()
            .map(|(ix, (fox, spent))| {
                let (line, value) = match limit_usd(fox) {
                    Some(limit) => (
                        format!(
                            "{} of {} · {}%",
                            dollars(spent),
                            dollars(limit),
                            (spent / limit * 100.0).round() as u64
                        ),
                        (spent / limit * 100.0) as f32,
                    ),
                    None => (format!("{} · no budget", dollars(spent)), 0.0),
                };
                let id = fox.id.clone();
                probed_wide(
                    format!("spend-row-{ix}"),
                    div()
                        .id(("spend-row", ix))
                        .cursor_pointer()
                        .hover(|this| this.bg(theme.accent))
                        .child(
                            list_row(fox_badge(&fox.name, fox.portrait.as_ref(), 28.0), &fox.name, &line, theme)
                                .child(div().w(px(160.0)).child(Progress::new(value.min(100.0)))),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.co.worker_tab = 1;
                            this.go(Page::Worker(id.clone()), cx)
                        })),
                )
            })
            .collect();
        let total = match home.budget {
            Some(budget) => format!(
                "{} of the company's {} budget · {}%",
                dollars(home.spend),
                dollars(budget.monthly_usd),
                (home.spend / budget.monthly_usd * 100.0).round() as u64
            ),
            None => format!("{} · no company budget set", dollars(home.spend)),
        };
        page_scroll(
            "spend-scroll",
            div()
                .flex()
                .flex_col()
                .gap_4()
                .max_w(px(960.0))
                .child(title(format!("{} spend", month_name(&home.month))))
                .child(div().text_color(theme.muted_foreground).child(total))
                .child(card(rows, theme))
                .child(div().text_xs().text_color(theme.muted_foreground).child(
                    "API-equivalent dollars, from the workers' agent transcripts. Plan usage (your Claude or Codex \
                     subscription) is separate.",
                )),
        )
    }

    pub(super) fn skills_page(&self, company: &CompanyView, theme: &Theme) -> AnyElement {
        let skills: Vec<AnyElement> = company
            .skills
            .iter()
            .map(|skill| {
                let users: Vec<String> = company
                    .profiles
                    .iter()
                    .filter(|fox| fox.skills.iter().any(|(name, _)| name == &skill.name))
                    .map(|fox| fox.name.clone())
                    .collect();
                let line = if users.is_empty() { "no worker uses it".to_string() } else { users.join(", ") };
                list_row(div().into_any_element(), &skill.name, &line, theme).into_any_element()
            })
            .collect();
        let mut connectors: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for fox in &company.profiles {
            for connector in &fox.connectors {
                connectors.entry(connector.clone()).or_default().push(fox.name.clone());
            }
        }
        let connectors: Vec<AnyElement> = connectors
            .into_iter()
            .map(|(name, users)| list_row(div().into_any_element(), &name, &users.join(", "), theme).into_any_element())
            .collect();
        page_scroll(
            "skills-scroll",
            div()
                .flex()
                .flex_col()
                .gap_4()
                .max_w(px(960.0))
                .child(title("Skills & connectors"))
                .child(heading("Skills", Some(skills.len()), None))
                .child(if skills.is_empty() { quiet("No company skills yet.", theme) } else { card(skills, theme) })
                .child(heading("Connectors", Some(connectors.len()), None))
                .child(if connectors.is_empty() {
                    quiet("No worker uses a connector.", theme)
                } else {
                    card(connectors, theme)
                }),
        )
    }

    pub(super) fn workflows_page(&self, theme: &Theme) -> AnyElement {
        page_scroll(
            "workflows-scroll",
            div().flex().flex_col().gap_3().max_w(px(720.0)).child(title("Workflows")).child(quiet(
                "No workflows yet. A workflow runs workers on a schedule, such as a weekly report; Loomfox doesn't \
                 run them yet. Until then, give workers tasks from Code mode.",
                theme,
            )),
        )
    }
}
