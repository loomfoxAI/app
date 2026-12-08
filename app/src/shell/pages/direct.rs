//! Direct › the lead: your conversation with the company's lead about a workflow, the draft
//! beside it. The same conversation opens at the side of a channel from Draft a workflow.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};

use crate::data::CompanyView;
use crate::shell::Shell;
use crate::shell::organisms::workflow_chat::lead_of;
use crate::shell::pages::onboarding::probed;
use crate::shell::templates::companies::{Page, quiet};
use crate::tokens::brand;
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::scroll_area::ScrollArea;

impl Shell {
    /// The Direct section's row for the lead; none without a lead.
    pub(in crate::shell) fn direct_row(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let lead = lead_of(company)?;
        let selected = self.co.page == Page::Direct(lead.id.clone());
        let id = lead.id.clone();
        Some(probed(
            "co-direct-lead",
            div()
                .id("co-direct-lead")
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .when(selected, |this| this.bg(theme.accent).text_color(theme.accent_foreground))
                .hover(|this| this.bg(theme.accent))
                .child(crate::shell::molecules::foxes::fox_avatar(&lead.name, lead.portrait.as_ref(), 18.0))
                .child(div().truncate().child(lead.name.clone()))
                .child(div().text_xs().text_color(theme.muted_foreground).child("workflows"))
                .on_click(cx.listener(move |this, _, _, cx| this.open_direct(id.clone(), cx))),
        ))
    }

    /// The conversation's page: the chat, and the draft at the right.
    pub(in crate::shell) fn direct_page(&self, company: &CompanyView, fox: &str, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(lead) = lead_of(company).filter(|lead| lead.id == fox) else {
            return quiet("This conversation is gone: the company has no lead by that name.", theme);
        };
        let header = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_0p5()
            .px_6()
            .py_3()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(lead.name.clone()))
                    .child(div().text_color(theme.muted_foreground).child(format!("· {}", lead.role.clone().unwrap_or_else(|| "lead".into())))),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("Draft a workflow by talking it through. Each message is one call with no tools; nothing runs until you create it."),
            );
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.direct_chat(lead, false, theme, cx))
                    .child(
                        div()
                            .flex_none()
                            .w(px(380.0))
                            .h_full()
                            .border_l_1()
                            .border_color(theme.border)
                            .child(ScrollArea::new("dm-draft-scroll").h_full().child(div().p_4().child(self.direct_draft_panel(company, theme, cx)))),
                    ),
            )
            .into_any_element()
    }

    /// Draft a workflow at the side of a channel: the draft above, the conversation below.
    pub(in crate::shell) fn direct_side_panel(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let lead = lead_of(company).filter(|lead| lead.id == self.direct.fox)?;
        Some(probed(
            "dm-side",
            div()
                .flex_none()
                .w(px(400.0))
                .h_full()
                .flex()
                .flex_col()
                .border_l_1()
                .border_color(theme.border)
                .bg(brand::panel())
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_4()
                        .py_3()
                        .border_b_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .gap_2()
                                .child(div().font_weight(FontWeight::SEMIBOLD).child("Draft a workflow"))
                                .child(div().text_xs().text_color(theme.muted_foreground).child(format!("with {}", lead.name))),
                        )
                        .child(probed(
                            "dm-side-close",
                            Button::new("dm-side-close", "Close").variant(ButtonVariant::Ghost).size(ButtonSize::Xs).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.direct.side = None;
                                    cx.notify();
                                },
                            )),
                        )),
                )
                .child(
                    div()
                        .flex_none()
                        .max_h(px(420.0))
                        .child(ScrollArea::new("dm-side-draft").child(div().p_3().child(self.direct_draft_panel(company, theme, cx)))),
                )
                .child(self.direct_chat(lead, true, theme, cx)),
        ))
    }
}
