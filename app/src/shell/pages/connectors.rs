//! A company's Connectors page in Companies mode: the MCP servers its bots can be given, with
//! Remove; the built-in list to add from; and a custom server. Tokens are on Spend. The
//! rows are the ones Settings › Connectors shows ([`Shell::connector_parts`]).

use gpui::{AnyElement, Context, Div, FontWeight, SharedString, div, prelude::*, px};

use crate::data::CompanyView;
use crate::shell::templates::companies::{count_badge, page_scroll, quiet};
use crate::shell::Shell;
use crate::tokens::brand;
use crate::tokens::theme::Theme;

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
                .child(added)
                .child(section("Add from the list", None, Some("The connectors list built into Loomfox, so it works offline. Each entry says whether it is verified or from the community."), theme).child(div().flex().flex_col().children(parts.listed)))
                .child(section("A custom MCP server", None, Some("A name, and a command to run or an https:// URL."), theme).child(parts.custom)),
        )
    }
}
