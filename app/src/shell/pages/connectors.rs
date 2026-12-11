//! A company's Connectors & finance page in Companies mode: the connectors its bots can be given
//! (the company's own, and its globe's with a switch for this company), this month's tokens by
//! bot, what buyers would pay (`finance/pricing.toml`) and where it runs
//! (`finance/subscription/plan.toml`). Add MCP server opens the custom server form and the
//! built-in list ([`Shell::connector_parts`]).

use gpui::{AnyElement, Context, Div, FontWeight, Hsla, SharedString, div, prelude::*, px, relative};
use loomfox_core::finance::{self, RunsOn};
use loomfox_core::worker::{self, Connector};

use crate::data::CompanyView;
use crate::shell::Shell;
use crate::shell::pages::onboarding::probed;
use crate::shell::templates::companies::{month_name, page_scroll, plural, quiet};
use crate::tokens::brand;
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};

/// "18.4M", "118k", "950".
fn tokens(n: u64) -> String {
    if n >= 1_000_000 { format!("{:.1}M", n as f64 / 1_000_000.0) } else { crate::shell::pages::task_page::tokens(n) }
}

/// A price line: "2.5 credits / 1M tokens", or "Not set".
fn price_line(price: Option<f64>) -> String {
    match price {
        Some(n) => format!("{} {} / 1M tokens", finance::credits(n), if n == 1.0 { "credit" } else { "credits" }),
        None => "Not set".into(),
    }
}

/// A price typed in: empty clears it.
fn parse_price(text: &str) -> Result<Option<f64>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    text.parse::<f64>().map(Some).map_err(|_| format!("\"{text}\" isn't a number of credits."))
}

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

/// A label and its value, in two columns.
fn field(label: &'static str, value: impl IntoElement, theme: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .text_sm()
        .child(div().w(px(150.0)).flex_none().text_color(theme.muted_foreground).child(label))
        .child(div().flex_1().min_w_0().child(value))
}

/// The file a card reads, in a small mono box.
fn file_chip(path: &'static str, mono: &SharedString, theme: &Theme) -> Div {
    div().flex().child(
        div()
            .px_2()
            .py_0p5()
            .rounded(px(6.0))
            .border_1()
            .border_color(theme.border)
            .bg(brand::panel())
            .text_xs()
            .font_family(mono.clone())
            .child(path),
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

impl Shell {
    pub(in crate::shell) fn company_connectors_page(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        let header = div()
            .flex()
            .items_center()
            .gap_3()
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("Connectors & finance"))
            .child(div().flex_1().min_w_0().truncate().text_xs().font_family(mono.clone()).text_color(theme.muted_foreground).child(company.name.clone()))
            .child(probed(
                "connectors-add-mcp",
                Button::new("connectors-add-mcp", if self.ws.mcp_open { "Close" } else { "Add MCP server" })
                    .variant(if self.ws.mcp_open { ButtonVariant::Ghost } else { ButtonVariant::Default })
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.ws.mcp_open = !this.ws.mcp_open;
                        this.ws.error = None;
                        this.ws.notice = None;
                        cx.notify();
                    })),
            ));

        let add_card = if self.ws.mcp_open {
            self.connector_parts(theme, cx).map(|parts| {
                card("Add MCP server", Some("A name, and a command to run or an https:// URL. Then give it to bots in their settings.".into()), None, theme)
                    .child(parts.custom)
                    .child(div().pt_1().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(theme.muted_foreground).child("FROM THE LIST"))
                    .child(div().flex().flex_col().children(parts.listed))
            })
        } else {
            None
        };

        let top = div()
            .flex()
            .items_start()
            .gap_4()
            .child(self.connectors_card(company, &mono, theme, cx).flex_1().min_w_0())
            .child(usage_card(company, &mono, theme).w(px(380.0)).flex_none());
        let bottom = div()
            .flex()
            .items_start()
            .gap_4()
            .child(self.pricing_card(company, &mono, theme, cx).flex_1().min_w_0())
            .child(hosting_card(company, &mono, theme).w(px(380.0)).flex_none());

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
                .child(top)
                .child(bottom),
        )
    }

    /// The company's own connectors, then its globe's: who has each, and for the globe's a switch
    /// for this company. Whether a server is signed in isn't something Loomfox can tell.
    fn connectors_card(&self, company: &CompanyView, mono: &SharedString, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let own = worker::connectors(&company.path);
        let globe: Vec<Connector> = worker::globe_of(&company.path)
            .map(|globe| worker::globe_connectors(&globe))
            .unwrap_or_default()
            .into_iter()
            .filter(|c| !own.iter().any(|o| o.id == c.id))
            .collect();
        let shared = worker::shared_on(&company.path);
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
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().text_sm().font_weight(FontWeight::MEDIUM).truncate().child(name.to_string()))
                        .child(div().text_xs().truncate().text_color(theme.muted_foreground).child(line)),
                )
                .child(div().flex().flex_none().items_center().gap_1().children(controls))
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
            let count = if has.is_empty() { pill("NO BOT", theme.muted_foreground, mono) } else { pill("GIVEN", brand::success(), mono) };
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
                .child(if on { pill("SWITCHED ON", brand::ready(), mono) } else { pill("OFF HERE", brand::fox_orange(), mono) })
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

    /// What buyers would pay: the two token prices (editable here) and the one-time packages.
    fn pricing_card(&self, company: &CompanyView, mono: &SharedString, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let pricing = finance::pricing(&company.path);
        let editing = self.ws.pricing_for.as_ref() == Some(&company.path);
        let control = probed(
            "pricing-edit",
            Button::new("pricing-edit", if editing { "Save" } else { "Edit" })
                .variant(if editing { ButtonVariant::Default } else { ButtonVariant::Ghost })
                .size(ButtonSize::Sm)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if editing {
                        this.save_prices(cx);
                    } else {
                        if let Some(Err(error)) = this.current_company().map(|c| finance::pricing_editable(&c.path)) {
                            this.ws.error = Some(error);
                            return cx.notify();
                        }
                        let pricing = this.current_company().map(|c| finance::pricing(&c.path)).unwrap_or_default();
                        let text = |n: Option<f64>| n.map(finance::credits).unwrap_or_default();
                        this.ws.price_in.update(cx, |input, cx| input.set_text(text(pricing.input_per_m), window, cx));
                        this.ws.price_out.update(cx, |input, cx| input.set_text(text(pricing.output_per_m), window, cx));
                        this.ws.pricing_for = this.current_company().map(|c| c.path.clone());
                        this.ws.error = None;
                        cx.notify();
                    }
                })),
        );
        let price = |label: &'static str, value: Option<f64>, input: &gpui::Entity<crate::ui::input::TextInput>, probe: &'static str| {
            if editing {
                field(
                    label,
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().w(px(120.0)).child(probed(probe, input.clone())))
                        .child(div().text_color(theme.muted_foreground).child("credits / 1M tokens")),
                    theme,
                )
            } else {
                field(label, price_line(value), theme)
            }
        };
        let packages = match pricing.packages.as_slice() {
            [] => "None".to_string(),
            list => plural(list.len(), "one-time package", "one-time packages"),
        };
        card("Pricing for buyers", None, Some(control), theme)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(price("Input", pricing.input_per_m, &self.ws.price_in, "pricing-input"))
                    .child(price("Output", pricing.output_per_m, &self.ws.price_out, "pricing-output"))
                    .child(field("Packages", packages, theme))
                    .children(pricing.packages.iter().map(|package| {
                        div()
                            .pl(px(162.0))
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("{} · {} credits{}", package.name, finance::credits(package.credits), if package.what.is_empty() { String::new() } else { format!(" · {}", package.what) }))
                    })),
            )
            .when(editing, |this| this.children(self.ws.error.clone().map(|error| div().text_xs().text_color(theme.destructive).child(error))))
            .child(file_chip(finance::PRICING, mono, theme))
    }

    /// Save on Pricing for buyers: both prices, an empty one cleared.
    fn save_prices(&mut self, cx: &mut Context<Self>) {
        // Only into the company the draft was loaded from.
        if self.ws.pricing_for.as_ref() != self.current_company().map(|c| &c.path) {
            self.ws.pricing_for = None;
            return cx.notify();
        }
        let read = |input: &gpui::Entity<crate::ui::input::TextInput>, cx: &Context<Self>| parse_price(&input.read(cx).text());
        let prices = read(&self.ws.price_in, cx).and_then(|input| Ok((input, read(&self.ws.price_out, cx)?)));
        self.ws_save("the prices", cx, move |co, _| {
            let (input, output) = prices?;
            finance::set_prices(co, input, output)
        });
        // Closed when saved, and when the file stopped parsing: Edit reloads it once it is fixed.
        let editable = self.current_company().is_some_and(|c| finance::pricing_editable(&c.path).is_ok());
        if self.ws.error.is_none() || !editable {
            self.ws.pricing_for = None;
        }
    }
}

/// This month's model tokens, by bot.
fn usage_card(company: &CompanyView, mono: &SharedString, theme: &Theme) -> Div {
    let mut by_fox: Vec<(&Option<String>, u64)> = company.home.tokens_by_fox.iter().map(|(fox, n)| (fox, *n)).filter(|(_, n)| *n > 0).collect();
    by_fox.sort_by_key(|a| std::cmp::Reverse(a.1));
    let total: u64 = by_fox.iter().map(|(_, n)| n).sum();
    let names: Vec<(String, u64)> = by_fox
        .into_iter()
        .map(|(fox, n)| {
            let name = match fox.as_deref() {
                Some(id) => company.profile(id).map(|fox| fox.name.clone()).unwrap_or_else(|| id.to_string()),
                None => "You".to_string(),
            };
            (name, n)
        })
        .collect();
    // One segment per bot, each a share of the month's total.
    let bar = div().flex().h(px(4.0)).w_full().rounded_full().overflow_hidden().bg(theme.border).children(names.iter().enumerate().map(|(ix, (_, n))| {
        div().h_full().w(relative(*n as f32 / total.max(1) as f32)).bg(brand::fox_orange().opacity(1.0 - ix as f32 * 0.18).max_opacity())
    }));
    card("Usage this month", Some("Model tokens, from the bots' session transcripts".into()), None, theme)
        .child(
            div()
                .flex()
                .items_baseline()
                .gap_2()
                .child(div().text_size(px(26.0)).font_weight(FontWeight::SEMIBOLD).text_color(brand::cream()).child(tokens(total)))
                .child(div().text_sm().text_color(theme.muted_foreground).child(format!("tokens in {}", month_name(&company.home.month)))),
        )
        .when(total > 0, |this| this.child(bar))
        .child(div().flex().flex_col().gap_1().children(names.into_iter().map(|(name, n)| {
            div()
                .flex()
                .items_center()
                .text_sm()
                .child(div().w(px(150.0)).flex_none().truncate().text_color(theme.muted_foreground).child(name))
                .child(div().flex_1().font_family(mono.clone()).child(tokens(n)))
        })))
        .when(total == 0, |this| this.child(quiet("No tokens yet this month.", theme)))
}

/// Where the company runs, from its plan file.
fn hosting_card(company: &CompanyView, mono: &SharedString, theme: &Theme) -> Div {
    let hosting = finance::hosting(&company.path);
    let plan = match (hosting.plan.as_str(), hosting.billing.as_str()) {
        ("", _) => "None".to_string(),
        (plan, "") => plan.to_string(),
        (plan, billing) => format!("{plan} · {billing}"),
    };
    card("Hosting", None, None, theme)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(field("Runs on", if hosting.runs_on == RunsOn::Loomfox { "Loomfox servers" } else { "This Mac" }, theme))
                .child(field("Plan", plan, theme)),
        )
        .child(file_chip(finance::PLAN, mono, theme))
}

trait MaxOpacity {
    fn max_opacity(self) -> Self;
}

impl MaxOpacity for Hsla {
    /// Keeps a faded segment visible.
    fn max_opacity(mut self) -> Self {
        self.a = self.a.max(0.25);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices_read_back_and_an_empty_one_clears() {
        assert_eq!(parse_price(" 2.5 "), Ok(Some(2.5)));
        assert_eq!(parse_price(""), Ok(None));
        assert!(parse_price("cheap").is_err());
        assert_eq!(price_line(Some(1.0)), "1 credit / 1M tokens");
        assert_eq!(price_line(Some(2.5)), "2.5 credits / 1M tokens");
        assert_eq!(price_line(None), "Not set");
        assert_eq!(letters("GitHub"), "GH");
        assert_eq!(letters("Notion"), "NO");
    }
}
