//! Finding a company in the rail: the search button under the globe, and its popover listing the
//! active globe's companies by name, for globes with more companies than the rail shows.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, Anchor, Bounds, Context, Entity, Focusable, FontWeight, KeyDownEvent, MouseDownEvent, Pixels, Window, anchored,
    deferred, div, point, prelude::*, px,
};

use crate::app_menu;
use crate::shell::{Shell, code_sidebar_subtitle};
use crate::tokens::brand;
use crate::tokens::icons::{SEARCH, icon};
use crate::tokens::theme::Theme;
use crate::ui::input::TextInput;
use crate::ui::tooltip::Tooltip;

/// The search popover.
pub(in crate::shell) struct CompanySearch {
    pub open: bool,
    /// The highlighted row among the matches.
    pub highlight: usize,
    pub input: Entity<TextInput>,
    /// The rail button's bounds, so clicking it toggles instead of closing and reopening.
    pub trigger: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl CompanySearch {
    pub fn new(input: Entity<TextInput>) -> Self {
        Self { open: false, highlight: 0, input, trigger: Rc::default() }
    }
}

const WIDTH: f32 = 360.0;

/// The places in `names` of those containing `query`, ignoring case; every one for an empty query.
/// The row lit as the field changes: the current company while every company is listed, else
/// the first match.
pub(in crate::shell) fn first_row(query: &str, current: usize) -> usize {
    if query.trim().is_empty() { current } else { 0 }
}

pub(in crate::shell) fn matching<'a>(names: impl IntoIterator<Item = &'a str>, query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    names
        .into_iter()
        .enumerate()
        .filter(|(_, name)| name.to_lowercase().contains(&query))
        .map(|(ix, _)| ix)
        .collect()
}

impl Shell {
    fn company_query(&self, cx: &gpui::App) -> String {
        self.company_search.input.read(cx).text().to_string()
    }

    fn company_matches(&self, cx: &gpui::App) -> Vec<usize> {
        matching(self.companies.iter().map(|company| company.name.as_str()), &self.company_query(cx))
    }

    /// Opens the popover with an empty, focused field (View › Find Company…).
    pub(in crate::shell) fn open_company_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.companies.is_empty() {
            return;
        }
        self.globe_menu.open = false;
        self.company_find.open = false;
        self.company_search.open = true;
        self.company_search.highlight = first_row("", self.company);
        let globe = self.active_globe().map(|globe| globe.name.clone()).unwrap_or_else(|| "this globe".into());
        self.company_search.input.update(cx, |input, cx| {
            input.set_placeholder(format!("Find a company in {globe}"), cx);
            input.set_text("", window, cx);
        });
        let handle = self.company_search.input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    pub(in crate::shell) fn close_company_search(&mut self, cx: &mut Context<Self>) {
        self.company_search.open = false;
        self.refocus = true;
        cx.notify();
    }

    fn pick_company(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.close_company_search(cx);
        self.select_company(ix, window, cx);
        cx.notify();
    }

    fn company_search_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let matches = self.company_matches(cx);
        let count = matches.len().max(1);
        let highlight = &mut self.company_search.highlight;
        match event.keystroke.key.as_str() {
            "down" => *highlight = (*highlight + 1) % count,
            "up" => *highlight = (*highlight + count - 1) % count,
            "enter" => {
                if let Some(&ix) = matches.get(*highlight) {
                    self.pick_company(ix, window, cx);
                }
            },
            "escape" => self.close_company_search(cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// The rail's search button, with the popover anchored beside it.
    pub(in crate::shell) fn company_search_button(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let trigger = self.company_search.trigger.clone();
        let open = self.company_search.open;
        let button = div()
            .id("company-search")
            .size(px(38.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(9.0))
            .bg(brand::panel())
            .border_1()
            .border_color(if open { brand::fox_orange() } else { theme.border })
            .hover(|style| style.bg(theme.accent))
            .cursor_pointer()
            .child(icon(SEARCH).size(px(16.0)).text_color(theme.muted_foreground))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.company_search.open {
                    this.close_company_search(cx);
                } else {
                    this.open_company_search(window, cx);
                }
            }));
        let tip = format!("Find a company ({})", app_menu::shortcut_text(app_menu::FIND_COMPANY_KEYS));
        div()
            .flex_none()
            .relative()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(bounds) = bounds.first() {
                    crate::probe::record("company-search", *bounds);
                }
                trigger.set(bounds.first().copied());
            })
            .child(Tooltip::new("company-search-tip", tip).trigger(button))
            .when(open, |this| {
                this.child(
                    div().absolute().top_0().left_0().child(
                        deferred(
                            anchored()
                                .anchor(Anchor::TopLeft)
                                .offset(point(px(48.0), px(0.0)))
                                .snap_to_window_with_margin(px(8.0))
                                .child(self.company_search_popover(theme, cx)),
                        )
                        .with_priority(3),
                    ),
                )
            })
            .into_any_element()
    }

    fn company_search_popover(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let trigger = self.company_search.trigger.clone();
        let query = self.company_query(cx);
        let matches = self.company_matches(cx);
        let total = self.companies.len();
        let plural = |n: usize| if n == 1 { "company" } else { "companies" };
        let count = if query.trim().is_empty() {
            format!("{total} {}", plural(total))
        } else {
            format!("{} of {total} {}", matches.len(), plural(total))
        };
        let globe = self.active_globe().map(|globe| globe.name.clone()).unwrap_or_else(|| "this globe".into());
        let highlight = self.company_search.highlight.min(matches.len().saturating_sub(1));
        let current = self.company;
        let rows: Vec<AnyElement> = matches
            .iter()
            .enumerate()
            .map(|(row, &ix)| {
                let company = &self.companies[ix];
                let lit = row == highlight;
                // Each mode's own count line: bots in Companies, code projects and agents in Code.
                let meta = if self.mode == crate::shell::COMPANIES_MODE {
                    crate::shell::templates::companies::companies_subtitle(company)
                } else {
                    code_sidebar_subtitle(company)
                };
                let meta = meta.unwrap_or_else(|| "No bots yet".into());
                div()
                    .id(("company-find-row", row))
                    .mx_1()
                    .px_2()
                    .py(px(6.0))
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .when(lit, |this| this.bg(theme.accent))
                    .hover(|style| style.bg(theme.accent))
                    .child(crate::shell::molecules::project_tile::company_tile(company, 30.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(company.name.clone()))
                            .child(div().truncate().text_xs().text_color(theme.muted_foreground).child(meta)),
                    )
                    // ↵ on the highlighted row; the company you're in says it's open.
                    .children(company_find_hint(lit, ix == current).map(|hint| div().flex_none().text_xs().text_color(theme.muted_foreground).child(hint)))
                    .on_click(cx.listener(move |this, _, window, cx| this.pick_company(ix, window, cx)))
                    .into_any_element()
            })
            .collect();
        let list = if rows.is_empty() {
            div()
                .px_3()
                .py_3()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(format!("No company in {globe} matches “{}”.", query.trim()))
                .into_any_element()
        } else {
            div()
                .id("company-find-list")
                .max_h(px(360.0))
                .overflow_y_scroll()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .on_children_prepainted(|bounds, _, _| crate::probe::record_all("company-find-row-", &bounds))
                        .children(rows),
                )
                .into_any_element()
        };
        let panel = div()
            .occlude()
            .w(px(WIDTH))
            .py_1()
            .flex()
            .flex_col()
            .rounded(px(10.0))
            .border_1()
            .border_color(theme.border)
            .bg(brand::panel_raised())
            .shadow_lg()
            .child(
                div().px_2().pt_1().pb_2().child(
                    div()
                        .h(px(34.0))
                        .px_3()
                        .flex()
                        .items_center()
                        .gap_2()
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(brand::fox_orange())
                        .bg(brand::panel())
                        .child(icon(SEARCH).size(px(14.0)).text_color(theme.muted_foreground))
                        .child(div().flex_1().min_w_0().child(self.company_search.input.clone()))
                        .child(div().flex_none().text_xs().text_color(theme.muted_foreground).child("esc")),
                ),
            )
            .child(
                div()
                    .px_3()
                    .pb_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(count),
            )
            .child(list)
            .child(div().my_1().h(px(1.0)).bg(theme.border))
            .child(
                div()
                    .px_3()
                    .pt_1()
                    .pb_2()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("Searches the companies in this globe by name. ↑↓ to move, ↵ to open."),
            );
        div()
            .on_mouse_down_out(cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                if trigger.get().is_some_and(|bounds| bounds.contains(&event.position)) {
                    return;
                }
                this.close_company_search(cx);
            }))
            .capture_key_down(cx.listener(Self::company_search_key))
            .child(panel)
            .into_any_element()
    }
}

/// The right-hand word on a Find a company row: ↵ where Enter goes, else "open" on the company
/// you're already in.
fn company_find_hint(highlighted: bool, current: bool) -> Option<&'static str> {
    if highlighted {
        Some("↵")
    } else if current {
        Some("open")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_company_you_are_in_says_open_unless_it_is_highlighted() {
        assert_eq!(super::company_find_hint(true, true), Some("↵"));
        assert_eq!(super::company_find_hint(false, true), Some("open"));
        assert_eq!(super::company_find_hint(true, false), Some("↵"));
        assert_eq!(super::company_find_hint(false, false), None);
    }

    #[test]
    fn the_current_company_is_lit_until_something_is_typed() {
        assert_eq!(super::first_row("", 3), 3);
        assert_eq!(super::first_row("  ", 3), 3);
        assert_eq!(super::first_row("kit", 3), 0);
    }

    #[test]
    fn a_query_keeps_the_names_containing_it_whatever_the_case() {
        let names = ["Kitsune Studio", "Lantern Labs", "Atlas", "Den"];
        assert_eq!(super::matching(names, ""), [0, 1, 2, 3]);
        assert_eq!(super::matching(names, "la"), [1, 2]);
        assert_eq!(super::matching(names, " LAB "), [1]);
        assert!(super::matching(names, "zzz").is_empty());
    }
}

