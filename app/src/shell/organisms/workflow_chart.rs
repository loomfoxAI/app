//! The New workflow page's left side: the draft's steps on the org chart, or as a list.
//!
//! The chart is the org chart's tree ([`layout`]) with each worker's step numbers on its card;
//! workers with no step are dimmed ("not in this workflow"), or hidden when Show whole company
//! is off. Clicking a worker (or You) selects their step, or gives them a new one; "Add a step"
//! picks anyone. The list shows the steps in order, and either list reorders by dragging.

use gpui::{AnyElement, Context, Div, FontWeight, SharedString, Window, div, prelude::*, px};
use loomfox_core::fox::GOD;
use loomfox_core::workflow::Who;

use crate::data::CompanyView;
use crate::shell::Shell;
use crate::shell::atoms::glyphs::Glyph;
use crate::shell::organisms::org_side;
use crate::shell::pages::onboarding::probed;
use crate::shell::pages::org_chart::{GAP_X, Item, NODE_H, NODE_W, grid, hex, layout, line_color, node_bg, org_badge, waiting_color};
use crate::shell::pages::workflows::who_label;
use crate::tokens::brand;
use crate::tokens::icons::{MINUS, PLUS, ROTATE_CCW, icon};
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::checkbox::Checkbox;
use crate::ui::dropdown_menu::{DropdownMenu, MenuItem};
use crate::ui::popover::Align;

const MIN_SCALE: f32 = 0.3;
/// The least a chart is shrunk to fit when it opens: below this its cards can't be read.
const MIN_FIT: f32 = 0.8;
/// How far below its cards a hand-off along a row bows.
const SWING: f32 = 70.0;
/// A hand-off's arrowhead.
const ARROW: f32 = 7.0;

/// A card's place on the chart, unscaled: x, y, width, height.
type Rect = (f32, f32, f32, f32);
type Pt = (f32, f32);
const MAX_SCALE: f32 = 2.0;
const ZOOM_STEP: f32 = 0.1;
/// A step number's circle.
const BADGE: f32 = 20.0;

/// A step being dragged to a new place.
#[derive(Clone)]
pub(in crate::shell) struct StepDrag {
    pub ix: usize,
    pub title: String,
}

impl Render for StepDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_2()
            .rounded(px(8.0))
            .border_1()
            .border_color(brand::fox_orange())
            .bg(node_bg())
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(brand::cream())
            .child(format!("{} · {}", self.ix + 1, self.title))
    }
}

/// A bot being dragged from the chart onto a step (it does that step) or onto Add a step.
#[derive(Clone)]
pub(in crate::shell) struct BotDrag {
    pub id: String,
    pub name: String,
}

impl Render for BotDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_2()
            .rounded(px(8.0))
            .border_1()
            .border_color(brand::fox_orange())
            .bg(node_bg())
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(brand::cream())
            .child(self.name.clone())
    }
}

/// A step number in its circle; the selected step's is filled.
pub(in crate::shell) fn step_number(n: usize, selected: bool, size: f32, mono: SharedString) -> Div {
    div()
        .flex_none()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(brand::fox_orange())
        .bg(if selected { brand::fox_orange() } else { hex(0x2a1a10) })
        .font_family(mono)
        .text_size(px(size * 0.55))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(if selected { hex(0x1a1410) } else { brand::apricot() })
        .child(n.to_string())
}

impl Shell {
    /// The left side: the view toggle, Show whole company, and the chart or the list.
    pub(in crate::shell) fn workflow_left(&self, company: &CompanyView, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        let reading = !self.wf.draft.id.is_empty() && !self.wf.editing;
        let toggle = |id: &'static str, label: &'static str, on: bool, list: bool, cx: &mut Context<Self>| {
            probed(
                id,
                div()
                    .id(id)
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .when(on, |this| this.bg(hex(0x2a2a2d)).text_color(theme.foreground))
                    .when(!on, |this| this.text_color(theme.muted_foreground).hover(|this| this.text_color(theme.foreground)))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.wf.list_view = list;
                        cx.notify();
                    })),
            )
        };
        let whole = probed(
            "wf-whole",
            Checkbox::new("wf-whole", self.wf.whole_company).label("Show whole company").on_toggle({
                let this = cx.entity().downgrade();
                move |on, _, cx| {
                    let on = *on;
                    let _ = this.update(cx, |this, cx| {
                        this.wf.whole_company = on;
                        cx.notify();
                    });
                }
            }),
        );
        let bar = div()
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .py_3()
            .child(
                div()
                    .flex()
                    .p(px(3.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(line_color())
                    .bg(node_bg())
                    .child(toggle("wf-view-chart", "Org chart", !self.wf.list_view, false, cx))
                    .child(toggle("wf-view-list", "Step list", self.wf.list_view, true, cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_family(mono.clone())
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .truncate()
                    .when(reading, |this| this.child(self.wf_run_label(company))),
            )
            .when(!self.wf.list_view, |this| this.child(div().flex_none().child(whole)))
            .when(!self.wf.list_view && !reading, |this| {
                // Back to the whole org chart, fitted and centred on the steps.
                this.child(probed(
                    "wf-reset-chart",
                    Button::new("wf-reset-chart", "Reset to org chart")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .rounded_full()
                        .leading(icon(ROTATE_CCW).size(px(14.0)).text_color(theme.foreground))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.wf.whole_company = true;
                            this.wf.fit.set(true);
                            cx.notify();
                        })),
                ))
            });
        let body = match (self.wf.list_view, reading) {
            (true, true) => self.wf_view_step_list(company, theme, cx),
            (true, false) => self.wf_step_list(company, theme, cx),
            (false, _) => self.wf_chart(company, theme, window, cx),
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .rounded_lg()
            .border_1()
            .border_color(line_color())
            .bg(hex(0x0b0b0c))
            .overflow_hidden()
            .child(bar)
            // While drafting, how to use the chart or the list, on its own line: the bar is full.
            .when(!reading, |this| {
                this.child(
                    div()
                        .px_4()
                        .pb(px(10.0))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .line_clamp(2)
                        .child(if self.wf.list_view { "Drag a step to reorder" } else { "Click a bot to add a step, or drag one onto a step" }),
                )
            })
            .child(body)
            .into_any_element()
    }

    fn wf_chart(&self, company: &CompanyView, theme: &Theme, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let draft = &self.wf.draft;
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        let taking: Vec<&str> = draft.workers();
        let hired: Vec<_> = company.profiles.iter().filter(|fox| !fox.pending).collect();
        let shown: Vec<_> = hired.iter().filter(|fox| self.wf.whole_company || taking.contains(&fox.id.as_str())).copied().collect();
        let visible = |id: &str| shown.iter().any(|fox| fox.id == id);
        // Who a shown worker hangs under: its manager, else the nearest one shown, else You.
        let parent_of = |id: &str| {
            let mut at = company.profile(id).map(|fox| fox.reports_to.clone()).unwrap_or_default();
            let mut seen = std::collections::HashSet::new();
            while at != GOD && !at.is_empty() && seen.insert(at.clone()) {
                if visible(&at) {
                    return Some(at);
                }
                at = company.profile(&at).map(|fox| fox.reports_to.clone()).unwrap_or_default();
            }
            None
        };
        let items: Vec<Item> = shown
            .iter()
            .map(|fox| Item { id: fox.id.clone(), parent: parent_of(&fox.id), loose: false, w: NODE_W, below: 0.0, dashed: false })
            .collect();
        let tree = layout(&items);
        // Where each step's taker sits on the chart (unscaled): You, or each worker it may go to.
        let you_rect = (tree.you.0, tree.you.1, NODE_W, NODE_H - 2.0);
        let rects_of = |who: &Who| -> Vec<Rect> {
            match who {
                Who::You => vec![you_rect],
                other => other
                    .workers()
                    .into_iter()
                    .filter_map(|id| shown.iter().position(|fox| fox.id == id))
                    .map(|ix| (tree.at[ix].0, tree.at[ix].1, NODE_W, NODE_H))
                    .collect(),
            }
        };
        let taker_rects: Vec<Vec<Rect>> = draft.steps.iter().map(|step| rects_of(&step.who)).collect();
        let handoffs: Vec<(Rect, Rect)> = taker_rects
            .windows(2)
            .flat_map(|pair| {
                pair[0].iter().flat_map(move |from| pair[1].iter().map(move |to| (*from, *to))).filter(|(from, to)| from != to).collect::<Vec<_>>()
            })
            .collect();
        // The box around everyone taking a step (You when nobody is), for opening centred on it.
        let focus = taker_rects.iter().flatten().fold(None, |acc: Option<Rect>, r| {
            Some(match acc {
                None => (r.0, r.1, r.0 + r.2, r.1 + r.3),
                Some(a) => (a.0.min(r.0), a.1.min(r.1), a.2.max(r.0 + r.2), a.3.max(r.1 + r.3)),
            })
        });
        let focus = focus.unwrap_or((you_rect.0, you_rect.1, you_rect.0 + you_rect.2, you_rect.1 + you_rect.3));
        let scale = self.wf.scale.get();
        let k = move |value: f32| px(value * scale);
        let (view_w, _) = self.wf.view.get();
        // Room below the tree for Add a step.
        let width = tree.width.max(NODE_W + 2.0 * GAP_X);
        let height = tree.height + NODE_H + 40.0;
        let offset = ((view_w - width * scale) / 2.0).max(0.0);
        let selected_who = self.wf.selected.and_then(|ix| draft.steps.get(ix)).map(|step| step.who.clone());
        let numbers = |is: &dyn Fn(&Who) -> bool| -> Vec<usize> {
            draft.steps.iter().enumerate().filter(|(_, step)| is(&step.who)).map(|(ix, _)| ix).collect()
        };
        // A saved workflow being read shows its latest run (the one still going, else the newest)
        // on the chart: each step's number coloured by how it stands, on the bot that took it.
        let reading = !draft.id.is_empty() && !self.wf.editing;
        let cells = reading.then(|| {
            let runs = company.workflow_runs.get(&draft.id).map(Vec::as_slice).unwrap_or_default();
            let run = runs.first().filter(|run| !run.status.finished()).or(runs.first());
            org_side::step_cells(draft, run, company, loomfox_core::time::now_secs())
        });
        // How step `ix` stands on the card of `fox` (None: You); a choice's other bots stay queued.
        let state_on = |ix: usize, fox: Option<&str>| -> Option<&org_side::StepCell> {
            cells.as_ref().and_then(|cells| cells.get(ix)).filter(|cell| cell.fox.as_deref() == fox && cell.glyph != Glyph::Queued)
        };
        let badges = |steps: &[usize], fox: Option<&str>, mono: SharedString| {
            let size = BADGE * scale.max(0.8);
            // Drawn after the card (not in it) on an opaque disc, so the card's border never crosses a number.
            div().absolute().left(k(12.0)).top(k(-10.0)).flex().gap(px(6.0)).children(steps.iter().map(|ix| match state_on(*ix, fox) {
                Some(cell) => div()
                    .flex_none()
                    .size(px(size))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(cell.glyph.color(theme))
                    .font_family(mono.clone())
                    .text_size(px(size * 0.55))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(hex(0x1a1410))
                    .child((ix + 1).to_string()),
                None => step_number(ix + 1, !reading && Some(*ix) == self.wf.selected, size, mono.clone()),
            }).map(|badge| div().flex_none().rounded_full().bg(hex(0x0b0b0c)).child(badge)))
        };
        // The card's line while a step of its is under way (or stopped there): that step's state.
        let live_line = |steps: &[usize], fox: Option<&str>| {
            steps.iter().rev().filter_map(|ix| state_on(*ix, fox)).find(|cell| cell.glyph != Glyph::Done).map(|cell| (cell.note.clone(), cell.glyph.color(theme)))
        };
        let titles = |steps: &[usize]| steps.iter().map(|ix| draft.steps[*ix].title.to_lowercase()).collect::<Vec<_>>().join(", ");

        let segments = tree.segments.iter().map(|segment| {
            div().absolute().left(k(segment.x)).top(k(segment.y)).w(k(segment.w)).h(k(segment.h)).bg(line_color())
        });

        // Hand-offs: a dashed curve from each step's taker to the next step's, as on the board.
        let lines = handoffs.clone();
        let handoff_layer = gpui::canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let at = |x: f32, y: f32| gpui::point(bounds.origin.x + px(x * scale), bounds.origin.y + px(y * scale));
                for (from, to) in &lines {
                    let (start, c1, c2, end) = handoff_curve(*from, *to);
                    let mut path = gpui::PathBuilder::stroke(px(2.0)).dash_array(&[px(5.0), px(5.0)]);
                    path.move_to(at(start.0, start.1));
                    path.cubic_bezier_to(at(end.0, end.1), at(c1.0, c1.1), at(c2.0, c2.1));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, brand::fox_orange());
                    }
                    // The arrowhead points along the curve's last stretch.
                    let (dx, dy) = (end.0 - c2.0, end.1 - c2.1);
                    let length = (dx * dx + dy * dy).sqrt().max(0.001);
                    let (ux, uy) = (dx / length, dy / length);
                    let tip = end;
                    let back = (tip.0 - ux * ARROW, tip.1 - uy * ARROW);
                    let wing = (-uy * ARROW * 0.6, ux * ARROW * 0.6);
                    let mut head = gpui::PathBuilder::fill();
                    head.add_polygon(
                        &[at(tip.0, tip.1), at(back.0 + wing.0, back.1 + wing.1), at(back.0 - wing.0, back.1 - wing.1)],
                        true,
                    );
                    if let Ok(head) = head.build() {
                        window.paint_path(head, brand::fox_orange());
                    }
                }
            },
        )
        .absolute()
        .left_0()
        .top_0()
        .size_full();

        // You: the approval steps.
        let you_steps = numbers(&|who| *who == Who::You);
        let you_selected = !reading && selected_who.as_ref() == Some(&Who::You);
        let you_live = live_line(&you_steps, None);
        let you_badges = badges(&you_steps, None, mono.clone());
        let you = div()
            .id("wf-you")
            .relative()
            .w(k(NODE_W))
            .h(k(NODE_H - 2.0))
            .flex()
            .items_center()
            .gap(k(10.0))
            .px(k(14.0))
            .rounded(k(10.0))
            .border_1()
            .border_color(if you_selected { brand::fox_orange() } else { line_color() })
            .bg(node_bg())
            .cursor_pointer()
            .hover(|this| this.bg(hex(0x1c1c1f)))
            .child(self.user_avatar(32.0 * scale, theme))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().text_size(k(14.0)).font_weight(FontWeight::SEMIBOLD).truncate().child(self.user_label()))
                    .child(div().font_family(mono.clone()).text_size(k(11.0)).text_color(you_live.as_ref().map(|(_, color)| *color).unwrap_or(theme.muted_foreground)).truncate().child(
                        match &you_live {
                            Some((note, _)) => format!("you · {}", note.to_lowercase()),
                            None if you_steps.is_empty() => "you · approves".to_string(),
                            None => format!("you · {}", titles(&you_steps)),
                        },
                    )),
            )

            .on_click(cx.listener(|this, _, window, cx| this.wf_pick(Who::You, window, cx)));

        let mut nodes: Vec<AnyElement> = Vec::new();
        for (ix, fox) in shown.iter().enumerate() {
            let (x, y) = tree.at[ix];
            let steps = numbers(&|who| who.workers().contains(&fox.id.as_str()));
            let taking = !steps.is_empty();
            let selected = !reading && selected_who.as_ref().is_some_and(|who| who.workers().contains(&fox.id.as_str()));
            let live = live_line(&steps, Some(fox.id.as_str()));
            let line = if let Some((note, _)) = &live {
                match fox.role.as_deref().filter(|role| !role.is_empty()) {
                    Some(role) => format!("{} · {}", crate::shell::organisms::workflow_chat::role_label(role), note.to_lowercase()),
                    None => note.to_lowercase(),
                }
            } else if taking {
                titles(&steps)
            } else {
                match fox.role.as_deref().filter(|role| !role.is_empty()) {
                    Some(role) => format!("{} · not in this workflow", crate::shell::organisms::workflow_chat::role_label(role)),
                    None => "not in this workflow".into(),
                }
            };
            let id = fox.id.clone();
            let editing = self.wf.editing;
            let bot = BotDrag { id: fox.id.clone(), name: fox.name.clone() };
            let node = div()
                .id(("wf-node", ix))
                .relative()
                .w(k(NODE_W))
                .h(k(NODE_H))
                .flex()
                .items_center()
                .gap(k(10.0))
                .px(k(14.0))
                .rounded(k(10.0))
                .border_1()
                .border_color(if selected { brand::fox_orange() } else if taking { line_color() } else { hex(0x242426) })
                .when(!taking, |this| this.border_dashed().opacity(0.5))
                .bg(node_bg())
                .cursor_pointer()
                .hover(|this| this.bg(hex(0x1c1c1f)))
                .child(org_badge(fox, scale))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(div().text_size(k(14.0)).font_weight(FontWeight::SEMIBOLD).truncate().child(fox.name.clone()))
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_size(k(11.0))
                                .text_color(match &live {
                                    Some((_, color)) => *color,
                                    None if taking => brand::apricot(),
                                    None => theme.muted_foreground,
                                })
                                .line_clamp(2)
                                .child(line),
                        ),
                )
                .when(editing, |this| this.on_drag(bot, |bot: &BotDrag, _, _, cx| cx.new(|_| bot.clone())))
                .on_click(cx.listener(move |this, _, window, cx| this.wf_pick(Who::Worker { id: id.clone() }, window, cx)));
            nodes.push(
                div()
                    .absolute()
                    .left(k(x))
                    .top(k(y))
                    .child(probed(format!("wf-node-{}", fox.id), node))
                    .when(taking, |this| this.child(badges(&steps, Some(fox.id.as_str()), mono.clone())))
                    .into_any_element(),
            );
        }

        // Add a step: anyone, or hire someone first.
        let mut add = DropdownMenu::new("wf-add-menu", self.wf.menu == Some("add"))
            .align(Align::Start)
            .width(px(220.0))
            .trigger(
                div()
                    .id("wf-add-drop")
                    .drag_over::<BotDrag>(|style, _, _, _| style.border_color(brand::fox_orange()).bg(hex(0x2a1a10)))
                    .on_drop(cx.listener(|this, bot: &BotDrag, window, cx| this.wf_add_step(Who::Worker { id: bot.id.clone() }, window, cx)))
                    .w(k(NODE_W))
                    .h(k(NODE_H - 10.0))
                    .flex()
                    .items_center()
                    .gap(k(10.0))
                    .px(k(14.0))
                    .rounded(k(10.0))
                    .border_1()
                    .border_dashed()
                    .border_color(waiting_color())
                    .bg(hex(0x120e0b))
                    .cursor_pointer()
                    .hover(|this| this.border_color(brand::fox_orange()))
                    .child(icon(PLUS).size(k(14.0)).text_color(brand::apricot()))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().text_size(k(14.0)).font_weight(FontWeight::SEMIBOLD).text_color(brand::fox_orange()).child("Add a step"))
                            .child(div().text_size(k(12.0)).text_color(theme.muted_foreground).child("Pick a bot or hire one")),
                    ),
            )
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.wf.menu = open.then_some("add");
                cx.notify();
            }))
            .label("Who does it");
        for fox in &hired {
            let id = fox.id.clone();
            add = add.item(
                MenuItem::new(fox.name.clone())
                    .on_select(cx.listener(move |this, _, window, cx| this.wf_add_step(Who::Worker { id: id.clone() }, window, cx))),
            );
        }
        add = add
            .item(MenuItem::new("You, to approve").on_select(cx.listener(|this, _, window, cx| this.wf_add_step(Who::You, window, cx))))
            .separator()
            .item(MenuItem::new("Hire a bot…").on_select(cx.listener(|this, _, window, cx| {
                this.wf.menu = None;
                this.open_hire(None, window, cx);
            })));
        let add_at = (tree.you.0, tree.height + 16.0);

        // One line high: an item that doesn't fit wraps out of sight whole, rather than being cut.
        let legend = div()
            .min_w_0()
            .h(px(32.0))
            .overflow_hidden()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_4()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(div().flex_none().h(px(32.0)).flex().items_center().gap_2().child(div().w(px(18.0)).h(px(1.0)).bg(line_color())).child("reports to"))
            .child(
                div()
                    .flex_none()
                    .h(px(32.0))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(22.0)).h(px(0.0)).border_t_2().border_dashed().border_color(brand::fox_orange()))
                    .child("will hand off"),
            )
            .child(div().flex_none().h(px(32.0)).flex().items_center().gap_2().child(step_number(3, false, 16.0, mono.clone())).child("step number"));

        let zoom = self.wf_zoom(width, height, theme, cx);
        let canvas = div().id("wf-canvas").size_full().overflow_scroll().track_scroll(&self.wf.canvas_scroll).child(
            div()
                .relative()
                .ml(px(offset))
                .mt(px(12.0))
                .w(k(width))
                .h(k(height))
                .children(segments)
                .child(handoff_layer)
                .child(
                    div()
                        .absolute()
                        .left(k(tree.you.0))
                        .top(k(tree.you.1))
                        .child(probed("wf-you", you))
                        .when(!you_steps.is_empty(), |this| this.child(you_badges)),
                )
                .children(nodes)
                .when(self.wf.editing || self.wf.draft.id.is_empty(), |this| this.child(div().absolute().left(k(add_at.0)).top(k(add_at.1)).child(probed("wf-add-step", add)))),
        );
        let (view, fit, zoom_to) = (self.wf.view.clone(), self.wf.fit.clone(), self.wf.scale.clone());
        let (centre, scroll) = (self.wf.centre.clone(), self.wf.canvas_scroll.clone());
        let focus_w = (focus.2 - focus.0) + 2.0 * GAP_X;
        let focus_h = (focus.3 - focus.1) + 2.0 * GAP_X;
        // The legend and the zoom controls sit in a strip under the chart, never over a card.
        let footer = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px(px(20.0))
            .py(px(10.0))
            .border_t_1()
            .border_color(line_color())
            .child(legend)
            .child(zoom);
        let chart = div()
            .flex_1()
            .min_h_0()
            .relative()
            .child(grid())
            .on_children_prepainted(move |bounds, window, _| {
                if let Some(bounds) = bounds.get(1) {
                    let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                    if view.get() != size {
                        view.set(size);
                        fit.set(true);
                        window.refresh();
                    }
                    // It opens at 100%, shrunk only as far as MIN_FIT to show everyone taking a
                    // step, then scrolled to centre them; the rest of the company is a scroll away.
                    if fit.get() && size.0 > 0.0 {
                        fit.set(false);
                        centre.set(true);
                        let scale = ((size.0 - 24.0) / focus_w).min((size.1 - 24.0) / focus_h).clamp(MIN_FIT, 1.0);
                        if (zoom_to.get() - scale).abs() > 0.001 {
                            zoom_to.set(scale);
                        }
                        window.refresh();
                    } else if centre.get() && size.0 > 0.0 {
                        centre.set(false);
                        let scale = zoom_to.get();
                        let mid = ((focus.0 + focus.2) / 2.0 * scale + offset, (focus.1 + focus.3) / 2.0 * scale + 12.0);
                        let x = (mid.0 - size.0 / 2.0).clamp(0.0, (width * scale + offset - size.0).max(0.0));
                        let y = (mid.1 - size.1 / 2.0).clamp(0.0, (height * scale + 24.0 - size.1).max(0.0));
                        scroll.set_offset(gpui::point(px(-x), px(-y)));
                        window.refresh();
                    }
                }
            })
            .child(canvas);
        div().flex_1().min_h_0().flex().flex_col().child(chart).child(footer).into_any_element()
    }

    /// − 100% + Fit, as on the org chart.
    fn wf_zoom(&self, width: f32, height: f32, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let scale = self.wf.scale.get();
        let part = |id: &'static str, content: AnyElement, first: bool| {
            div()
                .id(id)
                .h(px(32.0))
                .px(px(11.0))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.muted_foreground)
                .cursor_pointer()
                .hover(|this| this.bg(hex(0x232326)).text_color(theme.foreground))
                .when(!first, |this| this.border_l_1().border_color(line_color()))
                .child(content)
        };
        let set = |this: &mut Shell, scale: f32, cx: &mut Context<Shell>| {
            this.wf.scale.set(scale.clamp(MIN_SCALE, MAX_SCALE));
            cx.notify();
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .rounded(px(10.0))
            .border_1()
            .border_color(line_color())
            .bg(node_bg())
            .overflow_hidden()
            .child(probed(
                "wf-zoom-out",
                part("wf-zoom-out", icon(MINUS).size(px(14.0)).text_color(theme.muted_foreground).into_any_element(), true)
                    .on_click(cx.listener(move |this, _, _, cx| set(this, scale - ZOOM_STEP, cx))),
            ))
            .child(part("wf-zoom-reset", format!("{}%", (scale * 100.0).round() as u32).into_any_element(), false).on_click(cx.listener(
                move |this, _, _, cx| set(this, 1.0, cx),
            )))
            .child(probed(
                "wf-zoom-in",
                part("wf-zoom-in", icon(PLUS).size(px(14.0)).text_color(theme.muted_foreground).into_any_element(), false)
                    .on_click(cx.listener(move |this, _, _, cx| set(this, scale + ZOOM_STEP, cx))),
            ))
            .child(probed(
                "wf-fit",
                part("wf-fit", "Fit".into_any_element(), false).on_click(cx.listener(move |this, _, _, cx| {
                    let (view_w, view_h) = this.wf.view.get();
                    let fit = ((view_w - 24.0) / width).min((view_h - 24.0) / height).min(1.0);
                    set(this, fit, cx);
                })),
            ))
            .into_any_element()
    }

    /// The steps as a list, each with who does it and its rule; drag one to move it.
    fn wf_step_list(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let draft = &self.wf.draft;
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        if draft.steps.is_empty() {
            return div()
                .flex_1()
                .p_6()
                .child(probed("wf-list-empty", div().text_color(theme.muted_foreground).child("No steps yet. Describe the workflow, or add a step on the org chart.")))
                .into_any_element();
        }
        let rows = draft.steps.iter().enumerate().map(|(ix, step)| {
            let selected = self.wf.selected == Some(ix);
            let drag = StepDrag { ix, title: step.title.clone() };
            let then = if ix + 1 < draft.steps.len() { format!("then step {}", ix + 2) } else { "ends the run".to_string() };
            probed(
                format!("wf-lstep-{ix}"),
                div()
                    .id(("wf-lstep", ix))
                    .w_full()
                    .flex()
                    .items_start()
                    .gap_3()
                    .p_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(if selected { brand::fox_orange() } else { line_color() })
                    .bg(node_bg())
                    .cursor_pointer()
                    .hover(|this| this.bg(hex(0x1c1c1f)))
                    .on_drag(drag, |drag: &StepDrag, _, _, cx| cx.new(|_| drag.clone()))
                    .drag_over::<StepDrag>(|style, _, _, _| style.border_color(brand::fox_orange()))
                    .on_drop(cx.listener(move |this, drag: &StepDrag, window, cx| this.wf_move_step(drag.ix, ix, window, cx)))
                    .drag_over::<BotDrag>(|style, _, _, _| style.border_color(brand::fox_orange()))
                    .on_drop(cx.listener(move |this, bot: &BotDrag, window, cx| this.wf_drop_bot(ix, &bot.id, window, cx)))
                    .child(step_number(ix + 1, selected, 24.0, mono.clone()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(div().flex_1().font_weight(FontWeight::SEMIBOLD).truncate().child(step.title.clone()))
                                    .child(div().text_sm().text_color(brand::apricot()).child(who_label(&step.who, company))),
                            )
                            .when(!step.rule.trim().is_empty(), |this| {
                                this.child(div().text_sm().text_color(theme.muted_foreground).line_clamp(2).child(step.rule.clone()))
                            })
                            .child(div().font_family(mono.clone()).text_xs().text_color(theme.muted_foreground).child(then)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.wf_select(ix, window, cx))),
            )
        });
        div().id("wf-list").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap_2().px_4().pb_4().children(rows).into_any_element()
    }
}

/// A hand-off's curve from card `from` to card `to` (x, y, w, h, unscaled): start, two
/// control points, end. Down the chart it leaves the side facing the next card and drops onto
/// its top, as on the board; back up it rises from the card's top into the next one's bottom, so
/// it never leaves the chart; along a row it bows below from side to side.
fn handoff_curve(from: Rect, to: Rect) -> (Pt, Pt, Pt, Pt) {
    let (fx, fy, fw, fh) = from;
    let (tx, ty, tw, th) = to;
    let (from_mid, to_mid) = (fx + fw / 2.0, tx + tw / 2.0);
    if ty >= fy + fh {
        let start = if to_mid < from_mid { (fx, fy + fh / 2.0) } else if to_mid > from_mid { (fx + fw, fy + fh / 2.0) } else { (from_mid, fy + fh) };
        let end = (to_mid, ty);
        let c1 = (start.0 + (end.0 - start.0) * 0.85, start.1);
        let c2 = (end.0, start.1 + (end.1 - start.1) * 0.4);
        return (start, c1, c2, end);
    }
    if fy >= ty + th {
        let start = (from_mid, fy);
        let end = (to_mid, ty + th);
        let rise = (start.1 - end.1) / 2.0;
        return (start, (start.0, start.1 - rise), (end.0, end.1 + rise), end);
    }
    let right = to_mid > from_mid;
    let start = if right { (fx + fw, fy + fh / 2.0) } else { (fx, fy + fh / 2.0) };
    let end = if right { (tx, ty + th / 2.0) } else { (tx + tw, ty + th / 2.0) };
    let below = fy.max(ty) + fh.max(th) / 2.0 + SWING;
    (start, (start.0, below), (end.0, below), end)
}
