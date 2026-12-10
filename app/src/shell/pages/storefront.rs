//! A company's Storefront in Companies mode. Loomfox Market isn't open yet and the app has no
//! packages, orders or releases to show, so the page says so in each card and lists only what
//! the company has: its goal, and the workflows, bots and skills a release would carry. No
//! button here publishes or opens Market; switching modes is the top bar's job.

use gpui::{AnyElement, Context, Div, FontWeight, SharedString, div, prelude::*, px};
use loomfox_core::Level;

use crate::data::CompanyView;
use crate::shell::templates::companies::{page_scroll, plural, quiet};
use crate::shell::Shell;
use crate::tokens::brand;
use crate::tokens::theme::Theme;

fn card(title: &'static str, line: &'static str, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .px_4()
        .py_3()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(brand::panel_raised())
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
        .child(div().text_sm().text_color(theme.muted_foreground).child(line))
}

fn chip(text: &'static str, theme: &Theme) -> Div {
    div()
        .flex_none()
        .px_2()
        .py(px(2.0))
        .rounded_full()
        .border_1()
        .border_color(theme.border)
        .text_xs()
        .text_color(theme.muted_foreground)
        .child(text)
}

impl Shell {
    pub(in crate::shell) fn storefront_page(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        let goal = company.home.goals.iter().find(|goal| !goal.done).map(|goal| goal.title.clone());
        let skills = company.skills.iter().filter(|skill| skill.level == Level::Company).count();

        let packages = card("One-time packages", "A fixed price, paid once, delivered after you sign off.", theme)
            .child(quiet("No packages yet.", theme));
        let workflows: Vec<AnyElement> = company
            .workflows
            .iter()
            .map(|workflow| {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_1()
                    .child(div().flex_1().min_w_0().truncate().child(workflow.name.clone()))
                    .child(chip("not listed", theme))
                    .into_any_element()
            })
            .collect();
        let usage = card("By usage", "Ongoing work: a buyer would run a workflow in their own copy, paying for the tokens it uses.", theme)
            .child(if workflows.is_empty() { quiet("No workflows yet.", theme) } else { div().flex().flex_col().children(workflows).into_any_element() });
        let orders = card("Orders", "Each order would run in the buyer's own copy.", theme).child(quiet("No orders yet.", theme));
        let carried = format!(
            "{} · {} · {}",
            plural(company.workflows.len(), "workflow", "workflows"),
            plural(company.profiles.len(), "bot", "bots"),
            plural(skills, "skill", "skills"),
        );
        let releases = card(
            "Releases",
            "Nothing is published yet. Publishing would copy the company's workflows, bots, skills and memories. Projects, sessions, spend and keys stay with you.",
            theme,
        )
        .child(div().text_sm().child(format!("A release now would carry {carried}.")));

        page_scroll(
            "storefront-scroll",
            div()
                .flex()
                .flex_col()
                .gap_4()
                .max_w(px(960.0))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap_3()
                        .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child("Storefront"))
                        .child(div().text_xs().font_family(mono).text_color(theme.muted_foreground).child("Not published yet")),
                )
                .child(div().text_color(theme.muted_foreground).child(match &goal {
                    Some(goal) => format!("{} · {goal}", company.name),
                    None => company.name.clone(),
                }))
                .child(div().text_sm().text_color(theme.muted_foreground).child(
                    "Loomfox Market isn't open yet, so nothing here is for sale. This page shows what the company would offer.",
                ))
                .child(div().flex().flex_wrap().items_start().gap_4().child(packages.flex_1().min_w(px(360.0))).child(usage.flex_1().min_w(px(360.0))))
                .child(orders)
                .child(releases),
        )
    }
}
