//! A company's Connectors page in Companies mode: the connectors its bots can be given (the
//! company's own, and its globe's with a switch for this company). Model tokens are on Spend; a
//! service's own usage (credits, quota) isn't recorded anywhere yet, so it isn't shown. Add MCP
//! server opens the custom server form and the built-in list ([`Shell::connector_parts`]).
//!
//! The files are read off the UI thread ([`Shell::load_connectors`]) when the page opens and on
//! every refresh while it is shown (which also follows each change made here); the page draws
//! what was read last.

use std::path::PathBuf;

use gpui::{AnyElement, Context, Div, FontWeight, Hsla, SharedString, div, prelude::*, px};
use loomfox_core::worker::{self, Connector};

use crate::data::CompanyView;
use crate::shell::Shell;
use crate::shell::pages::onboarding::probed;
use crate::shell::templates::companies::{page_scroll, quiet};
use crate::tokens::brand;
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};

/// A bordered card: its title (and a line under it), an optional control on the right.
fn card(title: &'static str, line: Option<String>, control: Option<AnyElement>, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(brand::panel_raised())
        .child(
            div()
                .flex()
                .items_start()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .children(line.map(|line| div().text_xs().text_color(theme.muted_foreground).child(line))),
                )
                .children(control),
        )
}

/// A small upper-case status pill.
fn pill(text: &'static str, color: Hsla, mono: &SharedString) -> Div {
    div()
        .flex_none()
        .px_2()
        .py_0p5()
        .rounded_full()
        .border_1()
        .border_color(color.opacity(0.5))
        .bg(color.opacity(0.1))
        .text_color(color)
        .text_size(px(10.0))
        .font_family(mono.clone())
        .child(text)
}

/// A change to one connector of a company, by id.
type ConnectorChange = fn(&std::path::Path, &str) -> Result<(), String>;

/// A connector's two letters: its capitals ("GitHub": GH), else its first two ("Notion": NO).
fn letters(name: &str) -> String {
    let capitals: String = name.chars().filter(|c| c.is_uppercase()).take(2).collect();
    if capitals.chars().count() == 2 { capitals } else { name.chars().filter(|c| c.is_alphanumeric()).take(2).collect::<String>().to_uppercase() }
}

fn tile(name: &str, mono: &SharedString, theme: &Theme) -> Div {
    div()
        .flex_none()
        .w(px(28.0))
        .text_xs()
        .font_family(mono.clone())
        .text_color(brand::apricot())
        .child(letters(name))
        .when(name.is_empty(), |this| this.text_color(theme.muted_foreground))
}

/// What the page shows of one company, read off the UI thread.
pub(in crate::shell) struct ConnectorsData {
    pub company: PathBuf,
    /// The company's own connectors.
    pub own: Vec<Connector>,
    /// Its globe's, less the ones the company has of its own.
    pub globe: Vec<Connector>,
    /// The globe's connectors switched on for this company, by id.
    pub shared: Vec<String>,
}

impl ConnectorsData {
    fn read(company: PathBuf) -> Self {
        let own = worker::connectors(&company);
        let globe = worker::globe_of(&company)
            .map(|globe| worker::globe_connectors(&globe))
            .unwrap_or_default()
            .into_iter()
            .filter(|c| !own.iter().any(|o| o.id == c.id))
            .collect();
        ConnectorsData {
            shared: worker::shared_on(&company),
            own,
            globe,
            company,
        }
    }
}

impl Shell {
    /// Reads the current company's connectors off the UI thread; kept
    /// only if that company is still the one shown.
    pub(in crate::shell) fn load_connectors(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.current_company().map(|company| company.path.clone()) else { return };
        let read = cx.background_spawn({
            let path = path.clone();
            async move { ConnectorsData::read(path) }
        });
        cx.spawn(async move |this, cx| {
            let data = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.current_company().is_some_and(|company| company.path == path) {
                    this.co.connectors = Some(data);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::shell) fn company_connectors_page(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        let header = div()
            .flex()
            .items_center()
            .gap_3()
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("Connectors"))
            .child(div().flex_1().min_w_0().truncate().text_xs().font_family(mono.clone()).text_color(theme.muted_foreground).child(company.name.clone()))
            .child(probed(
                "connectors-add-mcp",
                // The board's white pill; Close while the form is open.
                crate::shell::pages::onboarding::pill_button(
                    "connectors-add-mcp",
                    if self.ws.mcp_open { "Close".into() } else { "Add MCP server".into() },
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.ws.mcp_open = !this.ws.mcp_open;
                        this.ws.error = None;
                        this.ws.notice = None;
                        cx.notify();
                    }),
                ),
            ));

        let add_card = if self.ws.mcp_open {
            self.connector_parts(theme, cx).map(|parts| {
                card("Add MCP server", Some("A name, and a command to run or an https:// URL. Then give it to bots in their settings.".into()), None, theme)
                    .child(parts.custom)
                    // The catalog's servers, under the custom one.
                    .child(div().mt_2().pt_2().border_t_1().border_color(theme.border).flex().flex_col().children(parts.listed))
            })
        } else {
            None
        };

        let data = self.co.connectors.as_ref().filter(|data| data.company == company.path);
        let list = match data {
            Some(data) => self.connectors_card(company, data, &mono, theme, cx).into_any_element(),
            None => quiet("Loading…", theme),
        };

        page_scroll(
            "connectors-scroll",
            div()
                .flex()
                .flex_col()
                .gap_4()
                .child(header)
                .children(add_card)
                .when(!self.ws.mcp_open, |this| {
                    this.children(self.ws.error.clone().map(|error| div().text_xs().text_color(theme.destructive).child(error)))
                })
                .child(list),
        )
    }

    /// The company's own connectors, then its globe's: who has each, and for the globe's a switch
    /// for this company. Whether a server is signed in isn't something Loomfox can tell.
    fn connectors_card(&self, company: &CompanyView, data: &ConnectorsData, mono: &SharedString, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let (own, globe, shared) = (&data.own, &data.globe, &data.shared);
        let users = |id: &str| -> Vec<String> {
            company.profiles.iter().filter(|p| p.connectors.iter().any(|c| c == id)).map(|p| p.name.clone()).collect()
        };
        let line = |from: &str, users: Vec<String>| {
            if users.is_empty() { format!("{from} · no bot has it") } else { format!("{from} · {}", users.join(", ")) }
        };
        let row = |name: &str, line: String, controls: Vec<AnyElement>| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .py_2()
                .rounded(px(8.0))
                .border_1()
                .border_color(theme.border)
                .bg(brand::panel())
                .child(tile(name, mono, theme))
                // Name, where it comes from and who has it, then its state, on one line.
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_none().text_sm().font_weight(FontWeight::SEMIBOLD).child(name.to_string()))
                        .child(div().min_w_0().truncate().text_sm().text_color(theme.muted_foreground).child(line))
                        .child(div().flex().flex_none().items_center().gap_1().children(controls)),
                )
                .into_any_element()
        };
        // A Share or Remove button: runs `change` on this connector's id.
        let ghost = |probe: String, label: &'static str, id: String, change: ConnectorChange, cx: &mut Context<Self>| {
            probed(
                probe.clone(),
                Button::new(SharedString::from(probe), label).variant(ButtonVariant::Ghost).size(ButtonSize::Sm).on_click(cx.listener(
                    move |this, _, _, cx| {
                        let id = id.clone();
                        this.ws_save("the connectors", cx, move |co, _| change(co, &id));
                    },
                )),
            )
        };

        let mut rows = Vec::new();
        for (ix, connector) in own.iter().enumerate() {
            let has = users(&connector.id);
            let count = if has.is_empty() { pill("no bot", theme.muted_foreground, mono) } else { pill("given", brand::success(), mono) };
            let controls = vec![
                count.into_any_element(),
                ghost(format!("connectors-share-{ix}"), "Share", connector.id.clone(), worker::share_with_globe, cx),
                ghost(format!("connectors-remove-{ix}"), "Remove", connector.id.clone(), worker::remove_connector, cx),
            ];
            rows.push(row(&connector.name, line("This company", has), controls));
        }
        for (ix, connector) in globe.iter().enumerate() {
            let on = shared.contains(&connector.id);
            let id = connector.id.clone();
            let toggle = div()
                .id(("connectors-shared", ix))
                .cursor_pointer()
                .child(if on { pill("switched on", brand::ready(), mono) } else { pill("off here", brand::fox_orange(), mono) })
                .on_click(cx.listener(move |this, _, _, cx| {
                    let id = id.clone();
                    this.ws_save("the connectors", cx, move |co, _| worker::set_shared(co, &id, !on));
                }));
            let from = if on { line("Shared from your globe", users(&connector.id)) } else { "Shared from your globe".to_string() };
            rows.push(row(&connector.name, from, vec![probed(format!("connectors-shared-{ix}"), toggle)]));
        }
        card("Connectors", Some("Keys stay in your shell or the agent's sign-in, never in a folder.".into()), None, theme).child(if rows.is_empty() {
            quiet("No connectors yet. Add MCP server adds one; your globe's connectors show here too.", theme)
        } else {
            div().flex().flex_col().gap_2().children(rows).into_any_element()
        })
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connector_tile_shows_two_letters() {
        assert_eq!(letters("GitHub"), "GH");
        assert_eq!(letters("Notion"), "NO");
    }
}
