//! Companies mode's pages besides Home: the Needs you inbox, an approval's card (a hire's
//! card for a proposed worker, and either once decided), the Workers list, a worker's page
//! (Overview and Budget), the org chart with each worker's live task and a reporting-line
//! picker, Spend, Skills, and Workflows.

use gpui::{AnyElement, Context, Div, FontWeight, Window, div, prelude::*, px};
use loomfox_core::approval::{Approval, Kind, Status};
use loomfox_core::fox::GOD;
use loomfox_core::task::TaskStatus;

use crate::shell::templates::companies::{
    InboxFilter, Page, card, dollars, error_line, heading, limit_usd, list_row, manager_name, mark_label, month_name,
    over_budget, page_scroll, probed_wide, quiet, run_line, status_label, worker_state,
};
use crate::shell::molecules::foxes::{fox_badge, you_avatar};
use crate::shell::pages::onboarding::probed;
use crate::shell::Shell;
use crate::tokens::brand;
use crate::data::{CompanyView, FoxView};
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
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
    pub(in crate::shell) fn inbox(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let now = loomfox_core::time::now_secs();
        let all = self.all_needs(company, now, cx);
        let filter = self.co.inbox;
        let count = |f: InboxFilter| match f {
            InboxFilter::All => all.len(),
            InboxFilter::Decided => company.home.approvals.iter().filter(|item| item.status.decided()).count(),
            InboxFilter::Messages => company.home.mail.len(),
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
        let body = if filter == InboxFilter::Messages {
            self.messages(company, theme)
        } else if filter == InboxFilter::Decided {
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
            let rows: Vec<(String, AnyElement)> = all
                .iter()
                .filter(|need| filter == InboxFilter::All || need.filter() == filter)
                .enumerate()
                .map(|(ix, need)| (need.key(), self.need_row("inbox", ix, company, need, now, theme, cx)))
                .collect();
            if rows.is_empty() && company.profiles.is_empty() {
                self.hire_line("inbox", "Nothing needs you yet", "Your bots ask here when they need you: approvals, questions, reviews.", theme, cx)
            } else if rows.is_empty() {
                quiet("Inbox zero. Nothing waits on you.", theme)
            } else {
                // By filter too: switching tabs never plays as rows coming and going.
                crate::shell::templates::companies::motion_card(&format!("inbox-{}-{filter:?}", company.path.display()), rows, theme, cx)
            }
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
                .children(self.other_globes_waiting(theme, cx))
                .child(probed("inbox-tabs", tabs))
                .child(body),
        )
    }

    /// Mail to you, read and unread, and the task chats' lines, newest first: what workers and
    /// you have said, in one place. Unread mail is marked; answering it is in Needs you.
    fn messages(&self, company: &CompanyView, theme: &Theme) -> AnyElement {
        use crate::shell::templates::companies::{first_line, mail_about, mail_sender};
        let name_of = |id: &str| {
            if id == GOD { "You".to_string() } else { company.profile(id).map(|fox| fox.name.clone()).unwrap_or_else(|| id.to_string()) }
        };
        // (when, who, where, what, unread)
        let mut lines: Vec<(String, String, String, String, bool)> = Vec::new();
        for (mail, unread) in company.home.mail.iter().map(|mail| (mail, true)).chain(company.home.read_mail.iter().map(|mail| (mail, false))) {
            let place = match &mail.task {
                Some(task) => format!("to you · {task}"),
                None => "to you".to_string(),
            };
            lines.push((mail.at.clone(), mail_sender(mail), place, mail_about(mail), unread));
        }
        for chat in &company.home.chats {
            lines.push((chat.at.clone(), name_of(&chat.by), format!("{} · {}", chat.project, chat.task), first_line(&chat.text), false));
        }
        lines.sort_by(|a, b| b.0.cmp(&a.0));
        if lines.is_empty() {
            return quiet("No messages yet. What bots send you, and what's said on tasks, shows here.", theme);
        }
        let rows: Vec<AnyElement> = lines
            .into_iter()
            .enumerate()
            .map(|(ix, (at, who, place, what, unread))| {
                let when = at.get(..16).map(|at| at.replace('T', " ")).unwrap_or_default();
                probed_wide(
                    format!("inbox-message-{ix}"),
                    list_row(fox_badge(&who, None, 28.0), &what, &format!("{who} · {place} · {when}"), theme)
                        .when(unread, |this| {
                            this.child(div().flex_none().size(px(8.0)).rounded_full().bg(brand::fox_orange()))
                        })
                        .w_full(),
                )
            })
            .collect();
        card(rows, theme)
    }

    /// Settles run `n`'s memory clash: its version, or the one there now.
    fn settle_memory(&mut self, n: u32, take_run: bool, cx: &mut Context<Self>) {
        let Some(company) = self.current_company().map(|company| company.path.clone()) else { return };
        let result = loomfox_core::Company::open(&company)
            .and_then(|view| loomfox_core::dispatch::get(&view, n))
            .ok_or_else(|| format!("Run #{n} is gone."))
            .and_then(|mut run| loomfox_core::dispatch::resolve_conflict(&company, &mut run, take_run));
        self.co.error = result.err();
        self.reload(cx);
        cx.notify();
    }

    fn decided_row(
        &self,
        ix: usize,
        company: &CompanyView,
        item: &Approval,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let who = loomfox_core::approval::requester_words(&item.requested_by)
            .or_else(|| company.profile(&item.requested_by).map(|fox| fox.name.clone()))
            .unwrap_or(item.requested_by.clone());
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
                        // Who decided: always you.
                        .child(you_avatar(18.0, theme))
                        .child(status_chip(item.status, theme)),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.go(Page::Approval(n), cx))),
        )
    }

    /// An approval's card: what it is, what approving does, the risks, who asked and what it
    /// links to; a hire's adds the proposed worker. Decided cards show the decision instead of
    /// the buttons.
    pub(in crate::shell) fn approval_page(
        &self,
        company: &CompanyView,
        n: u32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(item) = company.home.approvals.iter().find(|item| item.n == n) else {
            return page_scroll("approval-scroll", div().child(quiet("This approval is gone.", theme)));
        };
        let who = loomfox_core::approval::requester_words(&item.requested_by)
            .or_else(|| company.profile(&item.requested_by).map(|fox| fox.name.clone()))
            .unwrap_or(item.requested_by.clone());
        let portrait = company.profile(&item.requested_by).and_then(|fox| fox.portrait.clone());
        let kind = match item.kind {
            Kind::Publish => "Publish",
            Kind::Hire => "Hire",
            Kind::Budget => "Budget",
            Kind::Decision => "Decision",
            Kind::Browser => "Browser",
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
            .when_some(item.browser.as_ref(), |this, step| {
                this.when(!step.detail.is_empty(), |this| this.child(field("Step", step.detail.clone(), theme)))
                    .when(!step.url.is_empty(), |this| this.child(field("Page", step.url.clone(), theme)))
            })
            .when(!item.summary.is_empty(), |this| this.child(field("Summary", item.summary.clone(), theme)))
            .when(!item.on_approval.is_empty(), |this| {
                this.child(field("If you approve", item.on_approval.clone(), theme))
            })
            .when(!item.risks.is_empty(), |this| this.child(field("Risks", item.risks.clone(), theme)))
            .when_some(item.decide_by.as_deref().and_then(loomfox_core::time::parse_rfc3339), |this, by| {
                let word = crate::shell::organisms::home_work::day_word(by, loomfox_core::time::now_secs());
                let mut chars = word.chars();
                let word = chars.next().map(|first| first.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default();
                this.child(field("Decide by", word, theme))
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
                                            .child(format!("{} · reports to {manager}", crate::shell::organisms::workflow_chat::role_label(&hire.role))),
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
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(you_avatar(20.0, theme))
                        .child(format!("{} by you on {when}.", item.status.label())),
                )
                .when_some(item.decision_note.clone(), |this, note| {
                    this.child(div().text_color(theme.muted_foreground).child(format!("Your note: {note}")))
                })
        } else if item.kind == Kind::Browser {
            div()
                .flex()
                .gap_2()
                .on_children_prepainted(|bounds, _, _| crate::probe::record_all("card-action-", &bounds))
                .child(
                    Button::new(
                        "card-approve",
                        if item.browser.as_ref().is_some_and(|step| step.action == "signin") { "I signed in" } else { "Allow once" },
                    )
                        .on_click(cx.listener(move |this, _, _, cx| this.decide(n, Status::Approved, None, cx))),
                )
                .child(
                    Button::new("card-take-over", "Take over")
                        .variant(ButtonVariant::Outline)
                        .on_click(cx.listener(move |this, _, window, cx| this.take_over_browser(n, window, cx))),
                )
                .child(
                    Button::new("card-decline", "Deny")
                        .variant(ButtonVariant::Ghost)
                        .on_click(cx.listener(move |this, _, _, cx| this.decide(n, Status::Declined, None, cx))),
                )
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
                    Button::new("card-changes", if item.workflow.is_some() { "Send back" } else { "Request changes" })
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
                .children(self.review_line(item, theme, cx))
                .child(actions),
        )
    }

    pub(in crate::shell) fn workers_page(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let rows: Vec<(String, AnyElement)> = company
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
                    fox.role.as_deref().map(crate::shell::organisms::workflow_chat::role_label).unwrap_or_else(|| "no role".into()),
                    manager_name(company, fox)
                );
                let id = fox.id.clone();
                let row = probed_wide(
                    format!("workers-row-{ix}"),
                    div()
                        .id(("workers-row", ix))
                        .cursor_pointer()
                        .hover(|this| this.bg(theme.accent))
                        .child(
                            list_row(fox_badge(&fox.name, fox.portrait.as_ref(), 32.0), &fox.name, &line, theme)
                                .child(status_label(state, format!("workers-{ix}"), theme, cx)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.co.worker_tab = 0;
                            this.go(Page::Worker(id.clone()), cx)
                        })),
                );
                (fox.id.clone(), row)
            })
            .collect();
        page_scroll(
            "workers-scroll",
            div().flex().flex_col().gap_4().max_w(px(960.0)).child(title("Bots")).child(if rows.is_empty() {
                self.hire_line("workers", "No bots yet", "Hire a bot to take tasks with the agent you choose. It reports to you.", theme, cx)
            } else {
                // A worker just hired comes in; the rest stay.
                crate::shell::templates::companies::motion_card(&format!("workers-{}", company.path.display()), rows, theme, cx)
            }),
        )
    }

    /// A worker: who it is, what it does now, its tasks, skills and connectors (Overview), and
    /// its budget (Budget).
    pub(in crate::shell) fn worker_page(
        &self,
        company: &CompanyView,
        id: &str,
        theme: &Theme,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(fox) = company.profile(id) else {
            return page_scroll("worker-scroll", div().child(quiet("This bot is gone.", theme)));
        };
        let now = loomfox_core::time::now_secs();
        let state = worker_state(fox, &company.home);
        let spent = company.home.spend_by_fox.get(&fox.id).copied().unwrap_or(0.0);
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
                        fox.role.as_deref().map(crate::shell::organisms::workflow_chat::role_label).unwrap_or_else(|| "no role".into()),
                        manager_name(company, fox)
                    )))
                    .child(status_label(state, format!("profile-{}", fox.id), theme, cx)),
            );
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
                .enumerate()
                .map(|(n, run)| {
                    // Where its task stands, from the one mapping: the spinner while it works.
                    let face = run.state.face(now);
                    let live = face.tone == loomfox_core::task_state::Tone::Live;
                    let word = face.badge.map(|badge| badge.word()).unwrap_or(if live { "working" } else { "no update" });
                    let glyph = crate::shell::atoms::glyphs::Glyph::of(&run.state);
                    list_row(
                        mark_label(Some(glyph), glyph.color(theme), word, format!("profile-run-{n}"), theme, cx),
                        &format!("{} · {}", run.agent, face.label),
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
            // Memory changes from its runs that clash with another run's: you pick a side.
            let clashes: Vec<AnyElement> = company
                .home
                .conflicts
                .iter()
                .filter(|run| run.worker.as_deref() == Some(&fox.id))
                .enumerate()
                .map(|(ix, run)| {
                    let n = run.n;
                    let pick = |id: &'static str, label: &'static str, n: u32, take_run: bool, cx: &mut Context<Self>| {
                        probed(
                            format!("{id}-{ix}"),
                            Button::new((id, ix), label).variant(ButtonVariant::Outline).size(ButtonSize::Xs).on_click(
                                cx.listener(move |this, _, _, cx| this.settle_memory(n, take_run, cx)),
                            ),
                        )
                    };
                    list_row(
                        div().into_any_element(),
                        &format!("Run #{} changed the same lines as another run", run.n),
                        "Use this run's version of the memory, or keep the one there now.",
                        theme,
                    )
                    .child(pick("worker-merge-run", "Use this run's", n, true, cx))
                    .child(pick("worker-merge-keep", "Keep current", n, false, cx))
                    .into_any_element()
                })
                .collect();
            let clash_count = clashes.len();
            let soul = loomfox_core::worker::settings(&company.path, &fox.id).map(|s| s.soul).unwrap_or_default();
            let soul_id = fox.id.clone();
            let open = move |name: &'static str, label: &'static str, then: u8, cx: &mut Context<Self>| {
                let id = soul_id.clone();
                probed(
                    name,
                    Button::new(name, label).variant(if then == 2 { ButtonVariant::Ghost } else { ButtonVariant::Outline }).size(ButtonSize::Xs).on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.open_worker_settings(id.clone(), window, cx);
                            match then {
                                1 => {
                                    this.ws.soul_open = true;
                                    let name = this.current_company().and_then(|c| c.profile(&id)).map(|f| f.name.clone()).unwrap_or_default();
                                    this.ws.soul.update(cx, |input, cx| input.set_text(format!("# {name}\n\n"), window, cx));
                                },
                                2 => this.ws_generate_soul(window, cx),
                                _ => {},
                            }
                            cx.notify();
                        }),
                    ),
                )
                .into_any_element()
            };
            // The soul as it reads to the agent (hints dropped), without the "# {name}" the page
            // header already shows.
            let soul = {
                let text = loomfox_core::worker::soul_text(&soul);
                let mut lines = text.lines();
                match lines.next() {
                    Some(first) if first.trim().trim_start_matches('#').trim().eq_ignore_ascii_case(&fox.name)
                        && first.trim_start().starts_with("# ") =>
                    {
                        lines.collect::<Vec<_>>().join("\n").trim().to_string()
                    },
                    _ => text,
                }
            };
            let soul_section = if soul.trim().is_empty() {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(heading("Soul", None, None))
                    .child(
                        panel(theme).child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().flex_1().text_color(theme.muted_foreground).child("No soul yet"))
                                .child(open("worker-soul-write", "Write one", 1, cx))
                                .child(open("worker-soul-generate", "Generate", 2, cx)),
                        ),
                    )
            } else {
                let blocks = crate::shell::organisms::markdown::render_text(&soul, "worker-soul", cx);
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(heading("Soul", None, Some(open("worker-soul-edit", "Edit", 0, cx))))
                    .child(panel(theme).child(
                        probed("worker-soul-text", div().flex().flex_col().gap_2().text_sm().children(blocks)),
                    ))
            };
            div()
                .flex()
                .flex_col()
                .gap_4()
                .when(clash_count > 0, |this| {
                    this.child(heading("Edits to merge", Some(clash_count), None))
                    .child(card(clashes, theme))
                })
                .child(heading("Now", None, None))
                .child(if runs.is_empty() { quiet("Not running.", theme) } else { card(runs, theme) })
                .child(heading("Tasks", Some(tasks.len()), None))
                .child(if tasks.is_empty() { quiet("No open tasks.", theme) } else { card(tasks, theme) })
                .child(soul_section)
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
                    Button::new("worker-back", "← Bots")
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
                if budget.hard_stop { "its sessions are paused" } else { "it keeps working (no hard stop)" }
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
                        if budget.hard_stop { "pause its sessions" } else { "keep working" },
                        theme,
                    )),
            )
            .child(div().flex().child(probed(
                "budget-raise",
                crate::shell::pages::onboarding::chalk_button(
                    "budget-raise",
                    if paused {
                        format!("Raise to {} and resume", dollars(raise))
                    } else {
                        format!("Raise to {}", dollars(raise))
                    },
                    cx.listener(move |this, _, _, cx| this.raise_and_resume(&id, raise, cx)),
                ),
            )))
    }

    pub(in crate::shell) fn spend_page(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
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
                .child(if rows.is_empty() {
                    self.hire_line(
                        "spend",
                        "No spend yet",
                        "A bot's spend and budget show here once it runs.",
                        theme,
                        cx,
                    )
                } else {
                    card(rows, theme)
                })
                .child(div().text_xs().text_color(theme.muted_foreground).child(
                    "API-equivalent dollars, from the bots' session transcripts. Plan usage (your Claude or Codex \
                     subscription) is separate.",
                )),
        )
    }

    pub(in crate::shell) fn skills_page(&self, company: &CompanyView, theme: &Theme) -> AnyElement {
        // Loomfox's own first: every worker has them, through the consent in Settings › Setup.
        let bundled = loomfox_core::agent_skill::SKILLS
            .iter()
            .map(|skill| list_row(div().into_any_element(), skill.name, "installed by Loomfox · every bot", theme).into_any_element());
        let skills: Vec<AnyElement> = bundled
            .chain(company.skills.iter().filter(|skill| !loomfox_core::agent_skill::is_bundled(&skill.name)).map(|skill| {
                let users: Vec<String> = company
                    .profiles
                    .iter()
                    .filter(|fox| fox.skills.iter().any(|(name, _)| name == &skill.name))
                    .map(|fox| fox.name.clone())
                    .collect();
                let line = if users.is_empty() { "no bot uses it".to_string() } else { users.join(", ") };
                list_row(div().into_any_element(), &skill.name, &line, theme).into_any_element()
            }))
            .collect();
        page_scroll(
            "skills-scroll",
            div()
                .flex()
                .flex_col()
                .gap_4()
                .max_w(px(960.0))
                .child(title("Skills"))
                .child(card(skills, theme)),
        )
    }
}
