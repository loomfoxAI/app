//! A company's Connectors page in Companies mode: the MCP servers its bots can be given, with
//! Remove; this month's tokens by bot; the built-in list to add from; and a custom server. The
//! rows are the ones Settings › Connectors shows ([`Shell::connector_parts`]).

use gpui::{AnyElement, Context, Div, FontWeight, SharedString, div, prelude::*, px};

use crate::data::CompanyView;
use crate::shell::molecules::foxes::fox_badge;
use crate::shell::templates::companies::{count_badge, month_name, page_scroll, quiet};
use crate::shell::Shell;
use crate::tokens::brand;
use crate::tokens::theme::Theme;

/// "18.4M", "118k", "950".
fn tokens(n: u64) -> String {
    if n >= 1_000_000 { format!("{:.1}M", n as f64 / 1_000_000.0) } else { crate::shell::pages::task_page::tokens(n) }
}

/// A bordered card: its title (and a count) over its body.
fn section(title: &'static str, count: Option<usize>, line: Option<&'static str>, theme: &Theme) -> Div {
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
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title)
                .children(count.filter(|n| *n > 0).map(count_badge)),
        )
        .children(line.map(|line| div().text_sm().text_color(theme.muted_foreground).child(line)))
}

impl Shell {
    pub(in crate::shell) fn company_connectors_page(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        let Some(parts) = self.connector_parts(theme, cx) else { return div().into_any_element() };
        let added = section(
            "In this company",
            Some(parts.added.len()),
            Some("No key is kept in a folder: a local server reads its keys from your shell, and a server that signs in does it through the agent."),
            theme,
        )
        .child(if parts.added.is_empty() {
            quiet("No connectors yet. Add one from the list below, then give it to bots in their settings.", theme)
        } else {
            div().flex().flex_col().children(parts.added).into_any_element()
        });

        let mut by_fox: Vec<(&Option<String>, u64)> = company.home.tokens_by_fox.iter().map(|(fox, n)| (fox, *n)).filter(|(_, n)| *n > 0).collect();
        by_fox.sort_by_key(|a| std::cmp::Reverse(a.1));
        let total: u64 = by_fox.iter().map(|(_, n)| n).sum();
        let usage = section("Usage this month", None, Some("Model tokens, from the bots' session transcripts"), theme)
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .child(div().text_size(px(26.0)).font_weight(FontWeight::SEMIBOLD).text_color(brand::cream()).child(tokens(total)))
                    .child(div().text_color(theme.muted_foreground).child(format!("tokens in {}", month_name(&company.home.month)))),
            )
            .children(by_fox.into_iter().map(|(fox, n)| {
                let (name, portrait) = match fox.as_deref() {
                    Some(id) => company.profile(id).map(|fox| (fox.name.clone(), fox.portrait.clone())).unwrap_or_else(|| (id.to_string(), None)),
                    None => ("You".to_string(), None),
                };
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(fox_badge(&name, portrait.as_ref(), 18.0))
                    .child(div().flex_1().min_w_0().truncate().child(name))
                    .child(div().flex_none().text_xs().font_family(mono.clone()).text_color(theme.muted_foreground).child(tokens(n)))
            }))
            .when(total == 0, |this| this.child(quiet("No tokens yet this month.", theme)));

        page_scroll(
            "connectors-scroll",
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
                        .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child("Connectors"))
                        .child(div().text_xs().font_family(mono.clone()).text_color(theme.muted_foreground).child(company.name.clone())),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_start()
                        .gap_4()
                        .child(added.flex_1().min_w(px(420.0)))
                        .child(usage.w(px(300.0)).flex_none()),
                )
                .child(section("Add from the list", None, Some("The connectors list built into Loomfox, so it works offline. Each entry says whether it is verified or from the community."), theme).child(div().flex().flex_col().children(parts.listed)))
                .child(section("A custom MCP server", None, Some("A name, and a command to run or an https:// URL."), theme).child(parts.custom)),
        )
    }
}
