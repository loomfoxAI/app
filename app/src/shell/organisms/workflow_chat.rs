//! Drafting a workflow by talking to the company's lead (Direct › the lead, or Draft a workflow
//! under a post that @-mentions it): the conversation, its quick replies, "<name> is drafting…"
//! or why it couldn't answer, and the draft panel beside it ("not saved yet · updates as you
//! talk", the steps a reply changed marked "just changed", Open in editor, Dry run, Create).
//! The conversation and draft live in [`loomfox_core::workflow_chat`].

use std::rc::Rc;

use gpui::{AnyElement, Context, FontWeight, SharedString, Window, div, prelude::*, px};
use loomfox_core::workflow::{self, Workflow};
use loomfox_core::workflow_chat::{self, Turn};

use crate::data::{CompanyView, FoxView};
use crate::shell::Shell;
use crate::shell::organisms::prompt_input::{PromptActions, PromptInput, prompt_input};
use crate::shell::organisms::workflow_chart::step_number;
use crate::shell::pages::onboarding::probed;
use crate::shell::pages::workflows::{panel, who_label};
use crate::tokens::brand;
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::scroll_area::ScrollArea;

/// The conversation with the lead, as shown.
pub(in crate::shell) struct DirectUi {
    /// Whose conversation is loaded (a worker id).
    pub fox: String,
    pub turns: Vec<Turn>,
    pub draft: Option<Workflow>,
    /// The steps the last reply changed.
    pub changed: Vec<usize>,
    /// "Morgan is drafting…" while a reply is on its way.
    pub busy: Option<String>,
    /// Why the last reply couldn't be read; Try again asks again.
    pub error: Option<String>,
    /// Bumped per call: a reply to an older one is dropped.
    pub run: u64,
    pub input: PromptInput,
    /// Create's outcome: the workflow it saved, or why not.
    pub created: Option<Result<String, String>>,
    /// The channel whose page shows the conversation at the side.
    pub side: Option<String>,
    /// The panel shows the dry run's card.
    pub dry: bool,
    /// Direct shows every worker's row, not only the first few.
    pub more: bool,
}

impl DirectUi {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        let input = PromptInput::new("What should happen, and when?", cx);
        cx.subscribe(&input.text, |_, _, _: &crate::ui::input::InputEvent, cx| cx.notify()).detach();
        Self {
            fox: String::new(),
            turns: Vec::new(),
            draft: None,
            changed: Vec::new(),
            busy: None,
            error: None,
            run: 0,
            input,
            created: None,
            side: None,
            dry: false,
            more: false,
        }
    }
}

/// The company's lead: its CEO, else the first hired worker who reports to you.
pub(in crate::shell) fn lead_of(company: &CompanyView) -> Option<&FoxView> {
    let hired = || company.profiles.iter().filter(|fox| !fox.pending);
    hired()
        .find(|fox| fox.role.as_deref().is_some_and(|role| role.eq_ignore_ascii_case("ceo")))
        .or_else(|| hired().find(|fox| fox.reports_to == loomfox_core::fox::GOD))
}

/// A role as people read it: the usual short titles ("ceo") in capitals, others as written.
pub(in crate::shell) fn role_label(role: &str) -> String {
    const SHORT: [&str; 7] = ["ceo", "cto", "cfo", "coo", "cmo", "cpo", "vp"];
    if SHORT.contains(&role.to_lowercase().as_str()) { role.to_uppercase() } else { role.to_string() }
}

/// Whether `post` asks the lead for something that reads like a workflow: it @-mentions the lead
/// and has a word like "every" or "workflow".
pub(in crate::shell) fn asks_for_a_workflow(company: &CompanyView, post: &loomfox_core::channel::Post) -> bool {
    let Some(lead) = lead_of(company) else { return false };
    post.by == loomfox_core::fox::GOD && post.mentions.contains(&lead.id) && workflow_chat::reads_like_a_workflow(&post.text)
}

impl Shell {
    /// Loads the conversation with `fox` (when it isn't the one shown).
    fn direct_load(&mut self, fox: &str) {
        let Some(path) = self.current_company().map(|company| company.path.clone()) else { return };
        if self.direct.fox != fox {
            self.direct.run += 1;
            self.direct.busy = None;
            self.direct.error = None;
            self.direct.changed.clear();
            self.direct.created = None;
            self.direct.dry = false;
        }
        self.direct.turns = workflow_chat::turns(&path, fox);
        self.direct.draft = workflow_chat::draft(&path, fox);
        self.direct.fox = fox.to_string();
    }

    /// Whether the conversation shown is with the lead (who drafts a workflow), not another worker.
    pub(in crate::shell) fn direct_is_lead(&self) -> bool {
        self.current_company().and_then(lead_of).is_some_and(|lead| lead.id == self.direct.fox)
    }

    /// Direct › a worker: its page. The lead's drafts a workflow; anyone else's is a conversation.
    pub(in crate::shell) fn open_direct(&mut self, fox: String, cx: &mut Context<Self>) {
        self.direct_load(&fox);
        let hint = if self.direct_is_lead() {
            "What should happen, and when?".to_string()
        } else {
            let name = self.current_company().and_then(|company| company.profile(&fox)).map(|fox| fox.name.clone()).unwrap_or_default();
            format!("Message {name}")
        };
        self.direct.input.text.update(cx, |input, cx| input.set_placeholder(hint, cx));
        self.direct.side = None;
        self.go(crate::shell::templates::companies::Page::Direct(fox), cx);
    }

    /// Draft a workflow under a channel post: the conversation opens at the side of the channel,
    /// with the post (without the @-mention) as your message.
    pub(in crate::shell) fn draft_from_post(&mut self, channel: String, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lead) = self.current_company().and_then(lead_of).map(|fox| (fox.id.clone(), fox.name.clone())) else { return };
        self.direct_load(&lead.0);
        self.ch.thread = None;
        self.direct.side = Some(channel);
        let text = strip_mention(&text, &lead.0, &lead.1);
        self.direct_say(text, window, cx);
    }

    /// Send: your message, then the lead is asked.
    pub(in crate::shell) fn direct_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.direct.input.text.read(cx).text().to_string();
        if text.trim().is_empty() {
            return;
        }
        if self.direct_say(text, window, cx) {
            self.direct.input.text.update(cx, |input, cx| input.set_text("", window, cx));
        }
    }

    /// Writes `text` down as your message and asks the lead; false when it wasn't sent.
    fn direct_say(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.direct.busy.is_some() {
            return false;
        }
        let Some(company) = self.current_company() else { return false };
        match workflow_chat::say(&company.path, &self.direct.fox, &text) {
            Ok(turn) => {
                self.direct.turns.push(turn);
                self.direct_ask(window, cx);
                true
            },
            Err(error) => {
                self.direct.error = Some(error);
                cx.notify();
                false
            },
        }
    }

    /// Asks the lead about the conversation as it stands (Send, a quick reply, Try again).
    pub(in crate::shell) fn direct_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.direct.busy.is_some() {
            return;
        }
        if !self.direct_is_lead() {
            return self.direct_ask_worker(window, cx);
        }
        let Some(company) = self.current_company() else { return };
        let path = company.path.clone();
        let fox = self.direct.fox.clone();
        let started = company
            .profile(&fox)
            .ok_or_else(|| "they aren't in this company any more".to_string())
            .and_then(|lead| self.writer_for(&path, lead))
            .and_then(|writer| {
                let offer = self.wf_offer();
                let prompt = workflow_chat::prompt(&offer, &writer.who, &self.direct.turns, self.direct.draft.as_ref());
                Self::ask_as(writer, prompt, cx).map(|(who, task)| (who, task, offer))
            });
        let (who, task, offer) = match started {
            Ok(started) => started,
            Err(error) => {
                self.direct.error = Some(error);
                cx.notify();
                return;
            },
        };
        self.direct.run += 1;
        let run = self.direct.run;
        self.direct.busy = Some(format!("{who} is drafting…"));
        self.direct.error = None;
        self.direct.created = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let reply = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.direct.run != run || this.direct.fox != fox {
                    return;
                }
                this.direct.busy = None;
                let before = this.direct.draft.clone();
                let read = reply
                    .map_err(|error| error.lines().next().unwrap_or_default().chars().take(160).collect::<String>())
                    .and_then(|reply| workflow_chat::parse_reply(&reply, &offer))
                    .and_then(|reply| workflow_chat::answer(&path, &fox, &reply));
                match read {
                    Ok(turn) => {
                        this.direct.turns.push(turn);
                        this.direct.draft = workflow_chat::draft(&path, &fox);
                        if let Some(after) = &this.direct.draft
                            && before.as_ref() != Some(after)
                        {
                            this.direct.changed = workflow_chat::changed_steps(before.as_ref(), after);
                            this.direct.dry = false;
                        }
                    },
                    Err(why) => this.direct.error = Some(format!("{who} couldn't answer that: {}.", why.trim().trim_end_matches('.'))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A worker's answer (not the lead's): one no-tools call with its soul and instructions,
    /// read as plain text.
    fn direct_ask_worker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else { return };
        let (path, name) = (company.path.clone(), company.name.clone());
        let fox = self.direct.fox.clone();
        let started = company
            .profile(&fox)
            .ok_or_else(|| "they aren't in this company any more".to_string())
            .and_then(|worker| self.writer_for(&path, worker))
            .and_then(|writer| {
                let prompt = workflow_chat::chat_prompt(&name, &writer.who, &self.direct.turns);
                Self::ask_as(writer, prompt, cx)
            });
        let (who, task) = match started {
            Ok(started) => started,
            Err(error) => {
                self.direct.error = Some(error);
                cx.notify();
                return;
            },
        };
        self.direct.run += 1;
        let run = self.direct.run;
        self.direct.busy = Some(format!("{who} is writing…"));
        self.direct.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let reply = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.direct.run != run || this.direct.fox != fox {
                    return;
                }
                this.direct.busy = None;
                let read = reply
                    .map_err(|error| error.lines().next().unwrap_or_default().chars().take(160).collect::<String>())
                    .and_then(|reply| workflow_chat::answer_text(&path, &fox, &reply));
                match read {
                    Ok(turn) => this.direct.turns.push(turn),
                    Err(why) => this.direct.error = Some(format!("{who} couldn't answer that: {}.", why.trim().trim_end_matches('.'))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Open in editor: the draft on the New workflow page.
    fn direct_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(draft) = self.direct.draft.clone() {
            self.edit_workflow(draft, window, cx);
        }
    }

    /// Dry run: the draft to the lead, as on the New workflow page, its card in the panel.
    fn direct_dry_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.direct.draft.clone() else { return };
        self.wf.draft = draft;
        self.direct.dry = true;
        self.wf_dry_run(window, cx);
    }

    /// Create (Save, once created): the draft as a workflow. Its id goes back into the draft, so
    /// Create again saves the same workflow.
    fn direct_create(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.direct.draft.clone() else { return };
        let Some(view) = self.current_company() else { return };
        let path = view.path.clone();
        let Some(company) = loomfox_core::Company::open(&path) else { return };
        let saved = if draft.id.is_empty() { workflow::create(&company, &draft) } else { workflow::save(&company, &draft) };
        crate::shell::atoms::changes::mark("dm-created");
        self.direct.created = Some(match saved {
            Ok(saved) => {
                let _ = workflow_chat::save_draft(&path, &self.direct.fox, &saved);
                self.direct.draft = Some(saved.clone());
                if let Some(view) = self.companies.get_mut(self.company) {
                    view.workflows.retain(|other| other.id != saved.id);
                    view.workflows.push(saved.clone());
                    view.workflows.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
                }
                Ok(saved.id)
            },
            Err(error) => Err(error),
        });
        cx.notify();
    }

    /// Open (after Create): the saved workflow in the editor.
    fn direct_open_saved(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.current_company().and_then(|company| company.workflows.iter().find(|item| item.id == id).cloned());
        if let Some(saved) = saved {
            self.edit_workflow(saved, window, cx);
        }
    }

    /// For the click checks: `{fox|turns|draft steps|changed|busy|error|created}`.
    #[cfg(feature = "screenshot")]
    pub(in crate::shell) fn dm_state(&self) -> String {
        let dm = &self.direct;
        format!(
            "{}|turns:{}|draft:{}|changed:{}|busy:{}|err:{}|created:{}|side:{}",
            dm.fox,
            dm.turns.len(),
            dm.draft.as_ref().map(|draft| draft.steps.len().to_string()).unwrap_or_else(|| "none".into()),
            dm.changed.iter().map(usize::to_string).collect::<Vec<_>>().join("+"),
            dm.busy.is_some(),
            dm.error.is_some(),
            match &dm.created {
                None => "no".to_string(),
                Some(Ok(id)) => id.clone(),
                Some(Err(_)) => "failed".into(),
            },
            dm.side.as_deref().unwrap_or("none"),
        )
    }

    /// The conversation: the messages, quick replies under the lead's last one, what is going on,
    /// and the box to write in. `narrow` is the side panel on a channel page.
    pub(in crate::shell) fn direct_chat(&self, lead: &FoxView, narrow: bool, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        let dm = &self.direct;
        let last = dm.turns.len().saturating_sub(1);
        let rows: Vec<AnyElement> = dm
            .turns
            .iter()
            .enumerate()
            .map(|(ix, turn)| {
                let yours = turn.yours();
                let (face, name) = if yours {
                    (self.user_avatar(24.0, theme), self.user_label())
                } else {
                    (crate::shell::molecules::foxes::fox_avatar(&lead.name, lead.portrait.as_ref(), 24.0), lead.name.clone())
                };
                let chips = (!yours && ix == last && dm.busy.is_none() && !turn.questions.is_empty()).then(|| {
                    div().flex().flex_wrap().gap_2().pt_1().children(turn.questions.iter().enumerate().map(|(n, question)| {
                        let text = question.clone();
                        probed(
                            format!("dm-q-{n}"),
                            Button::new(("dm-q", n), question.clone()).variant(ButtonVariant::Outline).size(ButtonSize::Xs).on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.direct_say(text.clone(), window, cx);
                                },
                            )),
                        )
                    }))
                });
                probed(
                    format!("dm-turn-{ix}"),
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_start()
                        .gap_3()
                        .child(face)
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
                                        .items_baseline()
                                        .gap_2()
                                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(name))
                                        .when(turn.drafted, |this| {
                                            this.child(div().text_xs().font_family(mono.clone()).text_color(brand::apricot()).child("updated the draft"))
                                        }),
                                )
                                .child(div().w_full().min_w_0().text_sm().line_height(px(21.0)).child(turn.text.clone()))
                                .children(chips),
                        ),
                )
            })
            .collect();
        let body: Vec<AnyElement> = if rows.is_empty() {
            let hint = if self.direct_is_lead() {
                format!(
                    "Tell {} what should happen, and when. It asks what it needs and keeps a draft of the workflow beside the conversation.",
                    lead.name
                )
            } else {
                format!("Ask {} anything about their work. Each message gets one answer, with no tools: nothing runs here.", lead.name)
            };
            vec![div().text_sm().text_color(theme.muted_foreground).child(hint).into_any_element()]
        } else {
            rows
        };
        let status = match (&dm.busy, &dm.error) {
            (Some(busy), _) => Some(probed("dm-busy", div().text_sm().text_color(brand::apricot()).child(busy.clone()))),
            (None, Some(error)) => Some(probed(
                "dm-error",
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().text_sm().text_color(theme.destructive).child(error.clone()))
                    .child(probed(
                        "dm-retry",
                        Button::new("dm-retry", "Try again")
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(|this, _, window, cx| this.direct_ask(window, cx))),
                    )),
            )),
            _ => None,
        };
        let send = cx.entity().downgrade();
        let actions = PromptActions {
            attach: None,
            remove: Rc::new(|_, _, _| {}),
            send: Rc::new(move |window, cx| {
                let _ = send.update(cx, |this, cx| this.direct_send(window, cx));
            }),
        };
        let pad = if narrow { 3.0 } else { 6.0 };
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                ScrollArea::new("dm-scroll")
                    .flex_1()
                    .min_h_0()
                    .child(div().w_full().min_w_0().flex().flex_col().gap_4().px(px(pad * 4.0)).py_4().children(body)),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(pad * 4.0))
                    .pb_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(status)
                    // No "who answers" chip: the conversation is already with the lead.
                    .child(prompt_input("dm", &dm.input, None, dm.busy.is_some(), actions, theme, cx)),
            )
            .into_any_element()
    }

    /// The draft as it stands: not saved yet, its steps (those the last reply changed marked),
    /// and Open in editor, Dry run and Create.
    pub(in crate::shell) fn direct_draft_panel(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        let dm = &self.direct;
        let head = div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Draft"))
            .child(probed(
                "dm-draft-note",
                div().text_xs().font_family(mono.clone()).text_color(theme.muted_foreground).child(match &dm.draft {
                    Some(draft) if !draft.id.is_empty() => "saved · updates as you talk; Save again to keep them",
                    _ => "not saved yet · updates as you talk",
                }),
            ));
        let Some(draft) = &dm.draft else {
            return panel(theme)
                .w_full()
                .child(head)
                .child(div().text_sm().text_color(theme.muted_foreground).child("Nothing drafted yet. It appears here once there is enough to go on."))
                .into_any_element();
        };
        let steps = draft.steps.iter().enumerate().map(|(ix, step)| {
            let changed = dm.changed.contains(&ix);
            probed(
                format!("dm-step-{ix}"),
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .gap_3()
                    .p_1()
                    .rounded(px(6.0))
                    .border_1()
                    .when(changed, |this| this.border_dashed().border_color(brand::fox_orange()))
                    .when(!changed, |this| this.border_color(gpui::transparent_black()))
                    .child(step_number(ix + 1, false, 20.0, mono.clone()))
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
                                    .items_baseline()
                                    .gap_2()
                                    .child(div().flex_1().min_w_0().text_sm().font_weight(FontWeight::MEDIUM).child(step.title.clone()))
                                    .when(changed, |this| {
                                        this.child(probed(
                                            format!("dm-changed-{ix}"),
                                            div().flex_none().text_xs().font_family(mono.clone()).text_color(brand::fox_orange()).child("just changed"),
                                        ))
                                    }),
                            )
                            .child(div().w_full().text_xs().text_color(theme.muted_foreground).child(who_label(&step.who, company))),
                    ),
            )
        });
        let created = dm.created.clone().map(|created| match created {
            Ok(id) => probed(
                "dm-created",
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .child(crate::shell::atoms::changes::fade_in_after("dm-created", div().text_color(theme.muted_foreground).child("Saved to Workflows."), cx))
                    .child(probed(
                        "dm-open",
                        div()
                            .id("dm-open")
                            .cursor_pointer()
                            .text_color(brand::fox_orange())
                            .child("Open")
                            .on_click(cx.listener(move |this, _, window, cx| this.direct_open_saved(&id, window, cx))),
                    )),
            ),
            Err(why) => probed("dm-create-error", div().text_sm().text_color(theme.destructive).child(why)),
        });
        let busy = dm.busy.is_some();
        let actions = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(probed(
                "dm-edit",
                Button::new("dm-edit", "Open in editor")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, window, cx| this.direct_edit(window, cx))),
            ))
            .child(probed(
                "dm-dry",
                Button::new("dm-dry", "Dry run")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .disabled(busy || draft.steps.is_empty())
                    .on_click(cx.listener(|this, _, window, cx| this.direct_dry_run(window, cx))),
            ))
            .child(probed(
                "dm-create",
                Button::new("dm-create", if draft.id.is_empty() { "Create" } else { "Save" })
                    .size(ButtonSize::Sm)
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.direct_create(cx))),
            ));
        let card = panel(theme)
            .w_full()
            .child(head)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(if draft.name.is_empty() { "Untitled workflow".to_string() } else { draft.name.clone() }))
                    .child(div().text_xs().text_color(theme.muted_foreground).child(draft.when.label())),
            )
            .children(steps)
            .child(actions)
            .children(created);
        let dry = dm.dry.then(|| self.wf_dry_box(theme, cx)).flatten();
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(probed("dm-draft", card))
            .children(dry.map(|dry| div().w_full().min_w_0().child(dry)))
            .into_any_element()
    }
}

/// `text` without its leading @-mention of the lead (by id or name).
fn strip_mention(text: &str, id: &str, name: &str) -> String {
    let mut out = text.trim().to_string();
    for word in [format!("@{id}"), format!("@{name}")] {
        if out.to_lowercase().starts_with(&word.to_lowercase()) {
            out = out[word.len()..].trim_start_matches([',', ':', ' ']).to_string();
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_post_goes_without_its_mention() {
        assert_eq!(strip_mention("@morgan every Monday, send the numbers", "morgan", "Morgan"), "every Monday, send the numbers");
        assert_eq!(strip_mention("@Morgan: a weekly report", "morgan", "Morgan"), "a weekly report");
        assert_eq!(strip_mention("please @morgan set it up", "morgan", "Morgan"), "please @morgan set it up");
    }

    #[test]
    fn short_titles_read_in_capitals() {
        assert_eq!(role_label("ceo"), "CEO");
        assert_eq!(role_label("backend"), "backend");
    }
}
