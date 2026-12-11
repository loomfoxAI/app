//! The org chart: a top-down tree with You on top, each worker centered over the workers who
//! report to it, joined by thin lines, on a faint grid. A hire waiting for you hangs by a dashed
//! line; a worker with a broken reporting line stands apart with the fix one click away. Live
//! tasks hang under their worker as small cards. Each worker has a + below it on hover and a ⋯
//! menu, a manager's row ends in a dashed "Hire for …'s team" slot, and dropping one card on
//! another changes who it reports to. A wide chart scrolls; the zoom control scales it.

use std::collections::HashMap;

use gpui::{AnyElement, Context, Div, FontWeight, Hsla, SharedString, Window, canvas, div, img, prelude::*, px, rgb};
use loomfox_core::approval::{Kind, Status};
use loomfox_core::fox::{self, GOD};

use crate::shell::templates::companies::{Page, WorkerState, elapsed, error_line, worker_state};
use crate::shell::pages::onboarding::probed;
use crate::shell::organisms::org_side;
use crate::shell::{Shell, glyph_mark};
use crate::tokens::brand;
use crate::data::{CompanyView, FoxView, RunView};
use crate::tokens::icons::{ELLIPSIS, MINUS, PLUS, icon};
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::checkbox::Checkbox;
use crate::ui::dialog::Dialog;
use crate::ui::dropdown_menu::{DropdownMenu, MenuItem, Submenu};
use crate::ui::popover::{Align, Side};
use crate::ui::tooltip::Tooltip;

pub(in crate::shell) const NODE_W: f32 = 248.0;
/// A worker with a broken line: room for "No manager · can't take tasks".
const LOOSE_W: f32 = 290.0;
pub(in crate::shell) const NODE_H: f32 = 70.0;
pub(in crate::shell) const GAP_X: f32 = 40.0;
/// From the bottom of a row (and what hangs under it) to the top of the next.
const ROW_GAP: f32 = 72.0;
pub(in crate::shell) const LINE: f32 = 2.0;
const PAD: f32 = 32.0;
/// What hangs under a node starts this far below it.
const BELOW_GAP: f32 = 10.0;
const TASK_H: f32 = 52.0;
const TASK_GAP: f32 = 6.0;
const NOTE_H: f32 = 22.0;
/// Zoom never makes the chart smaller than this, or larger than `MAX_SCALE`.
const MIN_SCALE: f32 = 0.3;
const MAX_SCALE: f32 = 2.0;
const ZOOM_STEP: f32 = 0.1;
/// The + under a hovered card, with its dark ring.
const ADD: f32 = 26.0;
const ADD_RING: f32 = 4.0;
/// The grid behind the chart: a fine one, and a stronger line every fifth.
const GRID: f32 = 24.0;
const GRID_MAJOR: f32 = 120.0;
/// The ids of a manager's "Hire for …'s team" slots, after the worker's index.
const SLOT: &str = "\u{1}slot-";

pub(in crate::shell) fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

pub(in crate::shell) fn line_color() -> Hsla {
    hex(0x303032)
}

/// The dashed, broken-line brown of a hire waiting for you and a worker with no manager.
pub(in crate::shell) fn waiting_color() -> Hsla {
    hex(0x6a4430)
}

pub(in crate::shell) fn node_bg() -> Hsla {
    hex(0x161618)
}

fn cream() -> Hsla {
    hex(0xfff5df)
}

/// A node to place: who it reports to (`None`: You), or `loose` when its line is broken and
/// it stands apart with no line up.
#[derive(Clone, Debug)]
pub(in crate::shell) struct Item {
    pub id: String,
    pub parent: Option<String>,
    pub loose: bool,
    pub w: f32,
    /// How tall what hangs under it is (task cards, a note), 0 for nothing.
    pub below: f32,
    pub dashed: bool,
}

/// A line: a box `w` × `h` at (`x`, `y`), dashed or solid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::shell) struct Segment {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub dashed: bool,
}

#[derive(Debug, Default)]
pub(in crate::shell) struct Layout {
    /// You's top left (its width is [`NODE_W`]).
    pub you: (f32, f32),
    /// Each item's top left, by its index in the items.
    pub at: Vec<(f32, f32)>,
    pub segments: Vec<Segment>,
    pub width: f32,
    pub height: f32,
}

/// Places You and `items` as a tree, top-down, each node centered over the nodes under it.
/// Rows are shared by depth; a row is as tall as the tallest thing hanging under its nodes.
/// Loose workers (and anyone under them) go to the right of You's tree, one row down.
pub(in crate::shell) fn layout(items: &[Item]) -> Layout {
    let index: HashMap<&str, usize> = items.iter().enumerate().map(|(ix, item)| (item.id.as_str(), ix)).collect();
    // Children of You (key None) and of each item. An unknown manager makes a loose root.
    let mut children: HashMap<Option<usize>, Vec<usize>> = HashMap::new();
    let mut roots: Vec<usize> = Vec::new();
    for (ix, item) in items.iter().enumerate() {
        match (&item.parent, item.loose) {
            (_, true) => roots.push(ix),
            (None, false) => children.entry(None).or_default().push(ix),
            (Some(parent), false) => match index.get(parent.as_str()) {
                Some(&p) if p != ix => children.entry(Some(p)).or_default().push(ix),
                _ => roots.push(ix),
            },
        }
    }
    // Depths, top-down; anything not reached (a reporting loop) becomes a loose root.
    let mut depth: Vec<Option<usize>> = vec![None; items.len()];
    fn mark(
        node: Option<usize>,
        d: usize,
        children: &HashMap<Option<usize>, Vec<usize>>,
        depth: &mut Vec<Option<usize>>,
    ) {
        for &child in children.get(&node).into_iter().flatten() {
            if depth[child].is_none() {
                depth[child] = Some(d);
                mark(Some(child), d + 1, children, depth);
            }
        }
    }
    mark(None, 1, &children, &mut depth);
    for root in roots.clone() {
        if depth[root].is_none() {
            depth[root] = Some(1);
            mark(Some(root), 2, &children, &mut depth);
        }
    }
    for ix in 0..items.len() {
        if depth[ix].is_none() {
            roots.push(ix);
            depth[ix] = Some(1);
            mark(Some(ix), 2, &children, &mut depth);
        }
    }
    // Keep only tree edges (each node under the parent that reached it first).
    let kids = |node: Option<usize>, d: usize| -> Vec<usize> {
        children.get(&node).into_iter().flatten().copied().filter(|&child| depth[child] == Some(d + 1)).collect()
    };
    let rows = depth.iter().flatten().max().copied().unwrap_or(0) + 1;
    let mut below = vec![0.0f32; rows];
    for (ix, item) in items.iter().enumerate() {
        let d = depth[ix].unwrap_or(1);
        below[d] = below[d].max(item.below);
    }
    let mut top = vec![PAD; rows];
    for d in 1..rows {
        top[d] = top[d - 1] + NODE_H + below[d - 1] + ROW_GAP;
    }
    // Each subtree's width.
    fn span(
        node: Option<usize>,
        d: usize,
        items: &[Item],
        kids: &dyn Fn(Option<usize>, usize) -> Vec<usize>,
        memo: &mut HashMap<Option<usize>, f32>,
    ) -> f32 {
        let own = node.map(|ix| items[ix].w).unwrap_or(NODE_W);
        let under = kids(node, d);
        let total: f32 = under.iter().map(|&child| span(Some(child), d + 1, items, kids, memo)).sum::<f32>()
            + GAP_X * under.len().saturating_sub(1) as f32;
        let width = own.max(total);
        memo.insert(node, width);
        width
    }
    let mut spans: HashMap<Option<usize>, f32> = HashMap::new();
    let mut out = Layout { at: vec![(0.0, 0.0); items.len()], ..Default::default() };
    #[allow(clippy::too_many_arguments)]
    fn place(
        node: Option<usize>,
        d: usize,
        left: f32,
        items: &[Item],
        kids: &dyn Fn(Option<usize>, usize) -> Vec<usize>,
        spans: &HashMap<Option<usize>, f32>,
        top: &[f32],
        out: &mut Layout,
    ) {
        let width = spans[&node];
        let own = node.map(|ix| items[ix].w).unwrap_or(NODE_W);
        let mut x = left + (width - own) / 2.0;
        let put = |x: f32, out: &mut Layout| match node {
            Some(ix) => out.at[ix] = (x, top[d]),
            None => out.you = (x, top[d]),
        };
        put(x, out);
        let under = kids(node, d);
        if under.is_empty() {
            return;
        }
        let total: f32 = under.iter().map(|child| spans[&Some(*child)]).sum::<f32>() + GAP_X * (under.len() - 1) as f32;
        let mut at = left + (width - total) / 2.0;
        let mut centers = Vec::new();
        for &child in &under {
            place(Some(child), d + 1, at, items, kids, spans, top, out);
            centers.push((out.at[child].0 + items[child].w / 2.0, items[child].dashed));
            at += spans[&Some(child)] + GAP_X;
        }
        // Over the middle of its first and last report, staying inside its own span.
        if let (Some(first), Some(last)) = (centers.first(), centers.last()) {
            x = ((first.0 + last.0) / 2.0 - own / 2.0).clamp(left, left + width - own);
            put(x, out);
        }
        // Down from the manager, across a bus, down to each worker.
        let from = x + own / 2.0;
        let bottom = top[d] + NODE_H;
        let child_top = top[d + 1];
        let bus = child_top - ROW_GAP / 2.0;
        let straight = centers.len() == 1 && (centers[0].0 - from).abs() < 0.5;
        if straight {
            out.segments.push(Segment {
                x: from - LINE / 2.0,
                y: bottom,
                w: LINE,
                h: child_top - bottom,
                dashed: centers[0].1,
            });
            return;
        }
        out.segments.push(Segment { x: from - LINE / 2.0, y: bottom, w: LINE, h: bus - bottom, dashed: false });
        let low = centers.iter().map(|c| c.0).fold(from, f32::min);
        let high = centers.iter().map(|c| c.0).fold(from, f32::max);
        out.segments.push(Segment {
            x: low - LINE / 2.0,
            y: bus - LINE / 2.0,
            w: high - low + LINE,
            h: LINE,
            dashed: false,
        });
        for (center, dashed) in centers {
            out.segments.push(Segment { x: center - LINE / 2.0, y: bus, w: LINE, h: child_top - bus, dashed });
        }
    }
    let tree = span(None, 0, items, &kids, &mut spans);
    place(None, 0, PAD, items, &kids, &spans, &top, &mut out);
    let mut left = PAD + tree + GAP_X * 2.0;
    for &root in &roots {
        if depth[root] != Some(1) || spans.contains_key(&Some(root)) {
            continue;
        }
        let width = span(Some(root), 1, items, &kids, &mut spans);
        place(Some(root), 1, left, items, &kids, &spans, &top, &mut out);
        left += width + GAP_X * 2.0;
    }
    out.width = left - GAP_X * 2.0 + PAD;
    out.height = top[rows - 1] + NODE_H + below[rows - 1] + PAD;
    out
}

impl Shell {
    /// The org chart page: its header bar, the tree, and what the lines mean.
    pub(in crate::shell) fn org_page(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let now = loomfox_core::time::now_secs();
        let show_tasks = !self.co.org_hide_tasks;
        let runs = |fox: &FoxView| -> Vec<&RunView> {
            company.home.runs.iter().filter(|run| run.fox.as_deref() == Some(fox.id.as_str())).collect()
        };
        let mut items: Vec<Item> = company
            .profiles
            .iter()
            .map(|fox| {
                let state = worker_state(fox, &company.home);
                let tasks = if show_tasks { runs(fox).len() } else { 0 };
                let note = matches!(state, WorkerState::Pending | WorkerState::NoManager | WorkerState::OverBudget)
                    || fox.paused_reason.is_some();
                let below = if tasks > 0 {
                    BELOW_GAP + tasks as f32 * TASK_H + (tasks - 1) as f32 * TASK_GAP
                } else if note {
                    BELOW_GAP + NOTE_H
                } else {
                    0.0
                };
                let loose = state == WorkerState::NoManager;
                let parent = (fox.reports_to != GOD && !fox.reports_to.is_empty()).then(|| fox.reports_to.clone());
                Item {
                    id: fox.id.clone(),
                    parent,
                    loose,
                    w: if loose { LOOSE_W } else { NODE_W },
                    below,
                    dashed: fox.pending,
                }
            })
            .collect();
        // No workers: a dashed "Hire your first worker" node under You.
        let empty = items.is_empty();
        if empty {
            items.push(Item { id: String::new(), parent: None, loose: false, w: NODE_W, below: 0.0, dashed: true });
        }
        // A manager's row ends in a dashed slot to hire into its team.
        for (ix, fox) in company.profiles.iter().enumerate() {
            let manages = !fox.pending
                && worker_state(fox, &company.home) != WorkerState::NoManager
                && company.profiles.iter().any(|other| other.id != fox.id && other.reports_to == fox.id);
            if manages {
                items.push(Item {
                    id: format!("{SLOT}{ix}"),
                    parent: Some(fox.id.clone()),
                    loose: false,
                    w: NODE_W,
                    below: 0.0,
                    dashed: true,
                });
            }
        }
        let tree = layout(&items);
        let scale = self.co.org_fit.unwrap_or(1.0);
        let k = move |value: f32| px(value * scale);
        let (view_w, _) = self.co.org_view.get();
        let offset = ((view_w - tree.width * scale) / 2.0).max(0.0);
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        let selected = org_side::selected_worker(self.co.org_selected.as_deref(), company);
        let selected_id = selected.map(|fox| fox.id.clone());

        let segments = tree.segments.iter().map(|segment| {
            let line = div().absolute().left(k(segment.x)).top(k(segment.y));
            if segment.dashed {
                // A vertical dashed line: the left border of an empty box.
                line.w(px(0.0)).h(k(segment.h)).border_l(k(LINE)).border_dashed().border_color(waiting_color())
            } else {
                line.w(k(segment.w)).h(k(segment.h)).bg(line_color())
            }
        });

        let you = div()
            .absolute()
            .left(k(tree.you.0))
            .top(k(tree.you.1))
            .w(k(NODE_W))
            .h(k(NODE_H - 2.0))
            .flex()
            .items_center()
            .gap(k(10.0))
            .px(k(14.0))
            .rounded(k(10.0))
            .border_1()
            .border_color(line_color())
            .bg(node_bg())
            .child(self.user_avatar(32.0 * scale, theme))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().text_size(k(14.0)).font_weight(FontWeight::SEMIBOLD).truncate().child(self.user_label()))
                    .child(
                        div()
                            .font_family(mono.clone())
                            .text_size(k(11.0))
                            .text_color(theme.muted_foreground)
                            .child("GOD · approves"),
                    ),
            );

        let mut nodes: Vec<AnyElement> = Vec::new();
        let mut hanging: Vec<AnyElement> = Vec::new();
        for (ix, fox) in company.profiles.iter().enumerate() {
            let (x, y) = tree.at[ix];
            let item = &items[ix];
            let state = worker_state(fox, &company.home);
            // "role · status": the role gives way first, so the status always shows.
            let (role, status, status_color) = match state {
                WorkerState::Pending => (None, "Waiting for you".to_string(), brand::fox_orange()),
                WorkerState::NoManager => (None, "No manager · can't take tasks".to_string(), brand::apricot()),
                _ => (
                    fox.role.as_deref().filter(|role| !role.is_empty()).map(crate::shell::organisms::workflow_chat::role_label),
                    org_side::standing(fox, company).label().to_string(),
                    org_side::standing(fox, company).color(theme),
                ),
            };
            let working = matches!(state, WorkerState::Working | WorkerState::Browsing | WorkerState::NeedsYou);
            let dim = matches!(state, WorkerState::Paused | WorkerState::OverBudget);
            let border = match state {
                WorkerState::Pending | WorkerState::NoManager => waiting_color(),
                _ if working => brand::fox_orange(),
                _ => line_color(),
            };
            let id = fox.id.clone();
            let target = fox.id.clone();
            let hired = !fox.pending;
            let pending = fox.pending;
            let selected = selected_id.as_deref() == Some(fox.id.as_str());
            let standing = org_side::standing(fox, company);
            let node = div()
                .id(("org-node", ix))
                .w(k(item.w))
                .h(k(NODE_H))
                .flex()
                .items_center()
                .gap(k(10.0))
                .px(k(14.0))
                .rounded(k(10.0))
                .border_1()
                .border_color(border)
                .when(selected, |this| this.border_2().border_color(cream()))
                .when(fox.pending, |this| this.border_dashed())
                .bg(if fox.pending { hex(0x1a1410) } else { node_bg() })
                .when(dim, |this| this.opacity(0.8))
                .cursor_pointer()
                .hover(|this| this.bg(hex(0x1c1c1f)))
                .child(org_badge(fox, scale))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(k(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate()
                                .child(fox.name.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .min_w_0()
                                .font_family(mono.clone())
                                .text_size(k(11.0))
                                .items_center()
                                .gap(k(4.0))
                                .text_color(status_color)
                                .children(standing.glyph().filter(|_| hired).map(|glyph| {
                                    glyph_mark(glyph, 11.0 * scale, format!("org-node-glyph-{ix}"), theme, cx)
                                }))
                                .when_some(role, |this, role| {
                                    this.child(div().min_w_0().truncate().child(role))
                                        .child(div().flex_none().child(" · "))
                                })
                                .child(div().flex_none().child(status)),
                        ),
                )
                .when(hired, |this| this.child(self.org_menu(Some(ix), company, fox, scale, cx)))
                .when(hired, |this| {
                    let drag = OrgDrag { id: fox.id.clone(), name: fox.name.clone() };
                    this.on_drag(drag, |drag: &OrgDrag, _, _, cx| cx.new(|_| drag.clone()))
                        .drag_over::<OrgDrag>(|style, _, _, _| style.border_color(brand::fox_orange()).bg(hex(0x1c1c1f)))
                        .on_drop(cx.listener(move |this, drag: &OrgDrag, _, cx| this.drop_on(&drag.id, &target, cx)))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    // A hire waiting for you has no panel to show yet: its page says what's next.
                    if pending {
                        this.co.worker_tab = crate::shell::pages::bot_page::BotTab::Profile;
                        return this.go(Page::Worker(id.clone()), cx);
                    }
                    if this.co.org_selected.as_deref() != Some(id.as_str()) {
                        this.co.org_answer = None;
                        this.co.org_notice = None;
                    }
                    this.co.org_selected = Some(id.clone());
                    cx.notify();
                }));
            // On hover, a + under the card: hire someone who reports to this worker.
            let group: SharedString = format!("org-group-{ix}").into();
            let ring = ADD + ADD_RING * 2.0;
            let add = hired.then(|| {
                let under = fox.id.clone();
                let plus = div()
                    .id(("org-add", ix))
                    .size(k(ring))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border(k(ADD_RING))
                    .border_color(hex(0x0b0b0c))
                    .bg(hex(0xf6f5f4))
                    .cursor_pointer()
                    .active(|this| this.opacity(0.85))
                    .child(icon(PLUS).size(k(12.0)).text_color(hex(0x0b0b0c)))
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| this.hire_under(&under, window, cx)));
                div()
                    .absolute()
                    .left(k(item.w / 2.0 - ring / 2.0))
                    .top(k(NODE_H - ring / 2.0))
                    .invisible()
                    .group_hover(group.clone(), |this| this.visible())
                    .child(probed(
                        format!("org-add-{ix}"),
                        Tooltip::new(("org-add-tip", ix), format!("Hire someone who reports to {}", fox.name))
                            .side(Side::Bottom)
                            .trigger(plus),
                    ))
            });
            nodes.push(
                div()
                    .group(group)
                    .absolute()
                    .left(k(x))
                    .top(k(y))
                    .w(k(item.w))
                    .h(k(NODE_H + ring / 2.0))
                    .child(probed(format!("org-node-{ix}"), node))
                    .children(add)
                    .into_any_element(),
            );

            // What hangs under the node: its live tasks, else a note or the one-click fix.
            let below_top = y + NODE_H + BELOW_GAP;
            let tasks = if show_tasks { runs(fox) } else { Vec::new() };
            if !tasks.is_empty() {
                for (n, run) in tasks.into_iter().enumerate() {
                    let top = below_top + n as f32 * (TASK_H + TASK_GAP);
                    hanging.push(self.task_card(company, run, ix, n, (x, top, item.w), now, scale, &mono, theme, cx));
                }
            } else {
                let note = |text: String| {
                    div()
                        .absolute()
                        .left(k(x))
                        .top(k(below_top))
                        .w(k(item.w))
                        .flex()
                        .justify_center()
                        .font_family(mono.clone())
                        .text_size(k(12.0))
                        .text_color(theme.muted_foreground)
                        .child(text)
                        .into_any_element()
                };
                match state {
                    WorkerState::OverBudget => hanging.push(note("Stopped at budget".into())),
                    WorkerState::Paused => hanging.push(note("Paused".into())),
                    WorkerState::Pending => {
                        let hire = company.home.approvals.iter().find(|approval| {
                            approval.kind == Kind::Hire
                                && approval.status != Status::Approved
                                && approval.hire.as_ref().is_some_and(|hire| hire.fox == fox.id)
                        });
                        if let Some(n) = hire.map(|approval| approval.n) {
                            let link = div()
                                .id(("org-hire", ix))
                                .text_size(k(12.5))
                                .text_color(brand::apricot())
                                .cursor_pointer()
                                .hover(|this| this.text_color(brand::fox_orange()))
                                .child("Review hire request")
                                .on_click(cx.listener(move |this, _, _, cx| this.go(Page::Approval(n), cx)));
                            hanging.push(
                                div()
                                    .absolute()
                                    .left(k(x))
                                    .top(k(below_top))
                                    .w(k(item.w))
                                    .flex()
                                    .justify_center()
                                    .child(probed(format!("org-hire-{ix}"), link))
                                    .into_any_element(),
                            );
                        }
                    },
                    WorkerState::NoManager => {
                        let link = div()
                            .text_size(k(12.5))
                            .text_color(brand::apricot())
                            .cursor_pointer()
                            .hover(|this| this.text_color(brand::fox_orange()))
                            .child(format!("Choose who {} reports to", fox.name));
                        hanging.push(
                            div()
                                .absolute()
                                .left(k(x))
                                .top(k(below_top))
                                .w(k(item.w))
                                .flex()
                                .justify_center()
                                .child(self.reports_picker(ix, company, fox, link, cx))
                                .into_any_element(),
                        );
                    },
                    _ => {},
                }
            }
        }

        for (n, item) in items.iter().enumerate().skip(company.profiles.len()) {
            let Some(owner) = item.id.strip_prefix(SLOT).and_then(|ix| ix.parse::<usize>().ok()) else { continue };
            let Some(manager) = company.profiles.get(owner) else { continue };
            let (x, y) = tree.at[n];
            let under = manager.id.clone();
            let slot = div()
                .id(("org-slot", owner))
                .w(k(NODE_W))
                .h(k(NODE_H))
                .flex()
                .items_center()
                .gap(k(10.0))
                .px(k(14.0))
                .rounded(k(10.0))
                .border(k(1.5))
                .border_dashed()
                .border_color(waiting_color())
                .bg(brand::fox_orange().opacity(0.04))
                .text_color(brand::apricot())
                .cursor_pointer()
                .hover(|this| this.bg(brand::fox_orange().opacity(0.08)))
                .child(icon(PLUS).size(k(14.0)).text_color(brand::apricot()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(k(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .child(format!("Hire for {}’s team", manager.name)),
                        )
                        .child(
                            div()
                                .text_size(k(12.0))
                                .text_color(theme.muted_foreground)
                                .truncate()
                                .child(format!("Reports to {}", manager.name)),
                        ),
                )
                .on_click(cx.listener(move |this, _, window, cx| this.hire_under(&under, window, cx)));
            nodes.push(
                div().absolute().left(k(x)).top(k(y)).child(probed(format!("org-slot-{owner}"), slot)).into_any_element(),
            );
        }

        if empty {
            let (x, y) = tree.at[0];
            let hire = div()
                .id("org-hire-first")
                .w(k(NODE_W))
                .h(k(NODE_H))
                .flex()
                .items_center()
                .justify_center()
                .gap(k(8.0))
                .rounded(k(10.0))
                .border_1()
                .border_dashed()
                .border_color(waiting_color())
                .text_size(k(14.0))
                .text_color(brand::apricot())
                .cursor_pointer()
                .hover(|this| this.text_color(brand::fox_orange()).border_color(brand::fox_orange()))
                .child(icon(PLUS).size(k(14.0)).text_color(brand::apricot()))
                .child("Hire your first bot")
                .on_click(cx.listener(|this, _, window, cx| this.open_new_fox(window, cx)));
            nodes.push(div().absolute().left(k(x)).top(k(y)).child(probed("org-hire-first", hire)).into_any_element());
        }

        let canvas = div().id("org-canvas").size_full().overflow_scroll().track_scroll(&self.co.org_scroll).child(
            div()
                .relative()
                .ml(px(offset))
                .w(k(tree.width))
                .h(k(tree.height))
                .children(segments)
                .child(probed("org-you", you))
                .children(hanging)
                .children(nodes),
        );
        // The canvas's size, for centering and for Fit; drawn again when it changes.
        // A chart wider than the view opens scrolled to You.
        let view = self.co.org_view.clone();
        let (scroll, centered) = (self.co.org_scroll.clone(), self.co.org_centered.clone());
        let (wide, you_center) = (tree.width * scale, (tree.you.0 + NODE_W / 2.0) * scale);
        let canvas = div()
            .flex_1()
            .min_h_0()
            .relative()
            .bg(hex(0x0b0b0c))
            .child(grid())
            .on_children_prepainted(move |bounds, window, _| {
                // The first child is the grid, which fills the canvas too.
                if let Some(bounds) = bounds.get(1) {
                    let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                    if view.get() != size {
                        view.set(size);
                        window.refresh();
                    }
                    if centered.get() != wide && size.0 > 0.0 {
                        centered.set(wide);
                        let x = (you_center - size.0 / 2.0).clamp(0.0, (wide - size.0).max(0.0));
                        scroll.set_offset(gpui::point(px(-x), px(0.0)));
                        window.refresh();
                    }
                }
            })
            .child(canvas)
            .child(self.zoom_control(&tree, theme, cx));

        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(self.org_header(company, theme, cx))
            .when_some(self.co.error.clone(), |this, error| {
                this.child(div().px_8().pt_3().child(error_line(error, theme)))
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .when(!empty, |this| this.child(self.org_status_strip(company, theme, cx)))
                            .child(canvas)
                            .children(self.org_workflow_strip(company, theme, cx)),
                    )
                    .children(selected.map(|fox| self.org_panel(company, fox, theme, cx))),
            )
            .into_any_element()
    }

    /// "Org chart & workflows", the counts (workflows too), Show live tasks, Ask {CEO} to plan the team and Hire a
    /// worker.
    fn org_header(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let workers = company.profiles.iter().filter(|fox| !fox.pending).count();
        let working = company
            .profiles
            .iter()
            .filter(|fox| matches!(worker_state(fox, &company.home), WorkerState::Working | WorkerState::Browsing | WorkerState::NeedsYou))
            .count();
        let waiting = company.profiles.iter().filter(|fox| fox.pending).count();
        let summary = crate::shell::templates::companies::counts(&[
            (workers, "bot", "bots"),
            (working, "working", "working"),
            (waiting, "waiting for approval", "waiting for approval"),
            (company.workflows.len(), "workflow", "workflows"),
        ])
        .unwrap_or_default();
        let ceo = self.ceo().map(|(_, ceo)| (ceo.name.clone(), ceo.portrait.clone()));
        div()
            .flex_none()
            .h(px(72.0))
            .px_8()
            .flex()
            .items_center()
            .gap(px(14.0))
            .border_b_1()
            .border_color(line_color())
            .bg(brand::panel())
            .child(
                div()
                    .flex_none()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cream())
                    .child("Org chart & workflows"),
            )
            // The summary gives way (truncates) before the actions do.
            .child(div().flex_1().min_w_0().truncate().text_size(px(12.5)).text_color(theme.muted_foreground).child(summary))
            .child(probed(
                "org-tasks",
                Checkbox::new("org-tasks", !self.co.org_hide_tasks).label("Show live tasks").on_toggle(cx.listener(
                    |this, on: &bool, _, cx| {
                        this.co.org_hide_tasks = !*on;
                        cx.notify();
                    },
                )),
            ))
            .children(ceo.map(|(name, portrait)| {
                probed(
                    "org-ask-ceo",
                    div()
                        .id("org-ask-ceo")
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px(px(14.0))
                        .py(px(7.0))
                        .rounded_full()
                        .border_1()
                        .border_color(line_color())
                        .bg(node_bg())
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .cursor_pointer()
                        .hover(|this| this.border_color(theme.ring))
                        .child(crate::shell::molecules::foxes::fox_avatar(&name, portrait.as_ref(), 18.0))
                        .child(format!("Ask {name} to plan the team"))
                        .on_click(cx.listener(|this, _, window, cx| this.ask_ceo_to_plan(window, cx))),
                )
            }))
            .child(probed(
                "org-new-workflow",
                Button::new("org-new-workflow", "New workflow")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .rounded_full()
                    .on_click(cx.listener(|this, _, window, cx| this.new_workflow(window, cx))),
            ))
            .child(probed(
                "org-new-worker",
                crate::shell::pages::onboarding::pill_button(
                    "org-new-worker",
                    "Hire a bot".into(),
                    false,
                    cx.listener(|this, _, window, cx| this.open_new_fox(window, cx)),
                )
                .flex_none()
                .child(icon(PLUS).size(px(14.0)).text_color(hex(0x0b0b0c))),
            ))
    }

    /// −, the zoom as a percentage (back to 100%), + and Fit, over the chart's bottom right.
    fn zoom_control(&self, tree: &Layout, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let scale = self.co.org_fit.unwrap_or(1.0);
        let (width, height) = (tree.width, tree.height);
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
            let scale = scale.clamp(MIN_SCALE, MAX_SCALE);
            this.co.org_fit = ((scale - 1.0).abs() > 0.001).then_some(scale);
            cx.notify();
        };
        div()
            .absolute()
            .right(px(24.0))
            .bottom(px(20.0))
            .flex()
            .items_center()
            .rounded(px(10.0))
            .border_1()
            .border_color(line_color())
            .bg(node_bg())
            .overflow_hidden()
            .child(probed(
                "org-zoom-out",
                part("org-zoom-out", icon(MINUS).size(px(14.0)).text_color(theme.muted_foreground).into_any_element(), true)
                    .on_click(cx.listener(move |this, _, _, cx| set(this, scale - ZOOM_STEP, cx))),
            ))
            .child(probed(
                "org-zoom-reset",
                part("org-zoom-reset", format!("{}%", (scale * 100.0).round() as u32).into_any_element(), false)
                    .on_click(cx.listener(move |this, _, _, cx| set(this, 1.0, cx))),
            ))
            .child(probed(
                "org-zoom-in",
                part("org-zoom-in", icon(PLUS).size(px(14.0)).text_color(theme.muted_foreground).into_any_element(), false)
                    .on_click(cx.listener(move |this, _, _, cx| set(this, scale + ZOOM_STEP, cx))),
            ))
            .child(probed(
                "org-fit",
                part("org-fit", "Fit".into_any_element(), false).on_click(cx.listener(move |this, _, _, cx| {
                    let (view_w, view_h) = this.co.org_view.get();
                    let fit = (view_w / width).min(view_h / height).min(1.0);
                    set(this, fit, cx);
                })),
            ))
            .into_any_element()
    }

    /// A live task under its worker: what it works on, and "# channel · elapsed". Clicking it
    /// opens the task's page, or the channel (its project, in Code mode) for a session with no task.
    #[allow(clippy::too_many_arguments)]
    fn task_card(
        &self,
        company: &CompanyView,
        run: &RunView,
        ix: usize,
        n: usize,
        (x, y, w): (f32, f32, f32),
        now: u64,
        scale: f32,
        mono: &SharedString,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let k = move |value: f32| px(value * scale);
        let project = company.projects.iter().position(|project| project.id == run.project);
        let channel = project.map(|p| company.projects[p].name.clone()).unwrap_or_else(|| run.project.clone());
        let what = run.task.clone().or_else(|| run.detail.clone()).unwrap_or_else(|| channel.clone());
        let task = run.task_key.clone().map(|key| (run.project.clone(), key));
        let project_id = run.project.clone();
        let card = div()
            .id(SharedString::from(format!("org-task-{ix}-{n}")))
            .w(k(w))
            .h(k(TASK_H))
            .flex()
            .flex_col()
            .justify_center()
            .px(k(10.0))
            .rounded(k(8.0))
            .border_1()
            .border_color(line_color())
            .bg(brand::panel())
            .cursor_pointer()
            .hover(|this| this.border_color(brand::fox_orange()))
            .child(div().text_size(k(12.5)).truncate().child(what))
            .child(
                div()
                    .font_family(mono.clone())
                    .text_size(k(11.0))
                    .text_color(theme.muted_foreground)
                    .truncate()
                    .child(format!("# {channel} · {}", elapsed(run.started, now))),
            )
            .on_click(cx.listener(move |this, _, window, cx| match &task {
                Some((project, key)) => this.open_task_page(project, key, window, cx),
                // No task: the project's page, still in Companies.
                None => this.open_project_page(&project_id, cx),
            }));
        div().absolute().left(k(x)).top(k(y)).child(probed(format!("org-task-{ix}-{n}"), card)).into_any_element()
    }

    /// The reporting-line picker, opened from `trigger`: You, then every worker that isn't
    /// this one or under it.
    fn reports_picker(
        &self,
        ix: usize,
        company: &CompanyView,
        fox: &FoxView,
        trigger: Div,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.co.reports_menu.as_deref() == Some(fox.id.as_str());
        let trigger = probed(format!("org-reports-{ix}"), trigger.id(("org-reports", ix)));
        // Workers under this one can't become its manager.
        let mut under: Vec<String> = vec![fox.id.clone()];
        loop {
            let more: Vec<String> = company
                .profiles
                .iter()
                .filter(|other| under.contains(&other.reports_to) && !under.contains(&other.id))
                .map(|other| other.id.clone())
                .collect();
            if more.is_empty() {
                break;
            }
            under.extend(more);
        }
        let id = fox.id.clone();
        let mut menu = DropdownMenu::new(("org-reports-menu", ix), open)
            .side(Side::Bottom)
            .align(Align::Center)
            .width(px(220.0))
            .trigger(trigger)
            .on_open_change(cx.listener({
                let id = id.clone();
                move |this, open: &bool, _, cx| {
                    this.co.reports_menu = open.then(|| id.clone());
                    cx.notify();
                }
            }))
            .label(format!("{} reports to", fox.name));
        let mut options: Vec<(String, String)> = vec![(GOD.to_string(), "You".to_string())];
        options.extend(
            company
                .profiles
                .iter()
                .filter(|other| !under.contains(&other.id) && !other.pending && other.blocked.is_none())
                .map(|other| (other.id.clone(), other.name.clone())),
        );
        for (to, name) in options {
            let checked = fox.reports_to == to;
            let id = id.clone();
            menu = menu.item(MenuItem::new(name).checked(checked).on_select(cx.listener(move |this, _, _, cx| {
                this.co.reports_menu = None;
                let Some(company) = this.current_company().map(|company| company.path.clone()) else { return };
                this.co.error = loomfox_core::fox::set_reports_to(&company, &id, &to).err();
                this.reload(cx);
                cx.notify();
            })));
        }
        div().on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(menu).into_any_element()
    }
}

// The chart's actions: each card's ⋯ menu, hiring under a worker, and changing who a worker
// reports to or taking it out of the company.
impl Shell {
    /// A ⋯ menu for a bot: its page, role and title, Reports to ›, hiring under it, Pause or
    /// Resume, and Remove from the company. On the chart's card `ix` (Some), or on the side
    /// panel (None), each opening on its own.
    pub(in crate::shell) fn org_menu(&self, ix: Option<usize>, company: &CompanyView, fox: &FoxView, scale: f32, cx: &mut Context<Self>) -> AnyElement {
        let k = move |value: f32| px(value * scale);
        // The panel's menu is kept apart from the card's, so only the one clicked opens.
        let key = match ix {
            Some(_) => fox.id.clone(),
            None => format!("panel:{}", fox.id),
        };
        let open = self.co.org_menu.as_deref() == Some(key.as_str());
        let trigger = match ix {
            Some(ix) => probed(
                format!("org-more-{ix}"),
                div()
                    .id(("org-more", ix))
                    .flex_none()
                    .size(k(26.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(k(6.0))
                    .bg(hex(0x232326))
                    .cursor_pointer()
                    .hover(|this| this.bg(hex(0x2c2c30)))
                    .child(icon(ELLIPSIS).size(k(14.0)).text_color(brand::apricot())),
            ),
            None => probed(
                "org-panel-more",
                Button::new("org-panel-more", "")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .icon_only()
                    .leading(icon(ELLIPSIS).size(px(14.0)).text_color(cream())),
            ),
        };
        let name = fox.name.clone();
        let id = fox.id.clone();
        // You, then every worker that isn't this one or under it.
        let you = match self.user_label().as_str() {
            "You" => "You".to_string(),
            name => format!("{name} (you)"),
        };
        let mut managers: Vec<(String, String)> = vec![(GOD.to_string(), you)];
        managers.extend(
            company
                .profiles
                .iter()
                .filter(|other| !other.pending && other.blocked.is_none() && !reports_up_to(&company.profiles, &other.id, &fox.id))
                .map(|other| (other.id.clone(), other.name.clone())),
        );
        let manager = match crate::shell::templates::companies::manager_name(company, fox).as_str() {
            "You" => "you".to_string(),
            name => name.to_string(),
        };
        let mut reports = Submenu::new(format!("Reports to {manager}")).width(px(200.0));
        for (to, label) in managers {
            let checked = fox.reports_to == to;
            let id = id.clone();
            reports = reports.item(MenuItem::new(label).checked(checked).on_select(cx.listener(move |this, _, _, cx| {
                this.co.org_menu = None;
                this.set_manager(&id, &to, cx);
            })));
        }
        let paused = fox.paused_reason.is_some();
        let menu = DropdownMenu::new(("org-menu", ix.unwrap_or(usize::MAX)), open)
            .side(Side::Bottom)
            .align(if ix.is_some() { Align::Start } else { Align::End })
            .width(px(250.0))
            .trigger(trigger)
            .on_open_change(cx.listener(move |this, open: &bool, _, cx| {
                this.co.org_menu = open.then(|| key.clone());
                cx.notify();
            }))
            .item(MenuItem::new(format!("Open {name}’s page")).on_select(cx.listener({
                let id = id.clone();
                move |this, _, _, cx| {
                    this.co.org_menu = None;
                    this.co.worker_tab = crate::shell::pages::bot_page::BotTab::Profile;
                    this.go(Page::Worker(id.clone()), cx);
                }
            })))
            .item(MenuItem::new("Edit role and title").on_select(cx.listener({
                let id = id.clone();
                move |this, _, window, cx| {
                    this.co.org_menu = None;
                    this.open_profile(id.clone(), window, cx);
                }
            })))
            .submenu(reports)
            .item(MenuItem::new(format!("Hire someone who reports to {name}")).on_select(cx.listener({
                let id = id.clone();
                move |this, _, window, cx| {
                    this.co.org_menu = None;
                    this.hire_under(&id, window, cx);
                }
            })))
            .separator()
            .item(MenuItem::new(if paused { format!("Resume {name}") } else { format!("Pause {name}") }).on_select(
                cx.listener({
                    let id = id.clone();
                    move |this, _, _, cx| {
                        this.co.org_menu = None;
                        if paused { this.resume(&id, cx) } else { this.pause_worker(&id, cx) }
                    }
                }),
            ))
            .item(MenuItem::new(format!("Remove {name} from the company…")).destructive(true).on_select(cx.listener(
                move |this, _, _, cx| {
                    this.co.org_menu = None;
                    this.co.org_remove = Some((id.clone(), true));
                    cx.notify();
                },
            )));
        // The card opens the worker's page on a click; the menu keeps its clicks.
        div()
            .when(ix.is_some(), |this| this.ml_auto())
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(menu)
            .into_any_element()
    }

    /// Hire worker, reporting to `id`.
    pub(in crate::shell) fn hire_under(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_hire(Some(id.to_string()), window, cx);
    }

    /// `id` now reports to `to` ([`GOD`]: you). A line that would come back round is refused.
    fn set_manager(&mut self, id: &str, to: &str, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else { return };
        if let Some(refusal) = loop_refusal(company, id, to) {
            self.co.error = Some(refusal);
            cx.notify();
            return;
        }
        let path = company.path.clone();
        self.co.error = fox::set_reports_to(&path, id, to).err();
        self.reload(cx);
        cx.notify();
    }

    /// A card dropped on another: ask before `id` reports to `to`; refuse a circle.
    fn drop_on(&mut self, id: &str, to: &str, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else { return };
        if id == to || company.profile(id).is_some_and(|fox| fox.reports_to == to) {
            return;
        }
        match loop_refusal(company, id, to) {
            Some(refusal) => self.co.error = Some(refusal),
            None => {
                self.co.error = None;
                self.co.org_move = Some((id.to_string(), to.to_string()));
            },
        }
        cx.notify();
    }

    /// Pause {name}: its agent sessions stop until Resume.
    pub(in crate::shell) fn pause_worker(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(company) = self.current_company().map(|company| company.path.clone()) else { return };
        match fox::set_paused_reason(&company, id, Some("manual")) {
            Ok(()) => self.set_worker_paused(id, true, cx),
            Err(error) => self.co.error = Some(error),
        }
        self.reload(cx);
        cx.notify();
    }

    /// Takes worker `id` out of the company: its reports move up to its manager, its open tasks
    /// go back to that manager with their branches kept, its sessions end, and its folder goes to
    /// the company archive (`keep`) or the Trash.
    fn remove_worker(&mut self, id: &str, keep: bool, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else { return };
        let sessions: Vec<String> = company
            .home
            .runs
            .iter()
            .filter(|run| run.fox.as_deref() == Some(id))
            .map(|run| run.file.to_string_lossy().into_owned())
            .collect();
        let core = loomfox_core::Company {
            id: company.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
            name: company.name.clone(),
            path: company.path.clone(),
        };
        let trash = loomfox_core::project::trash_dir();
        match loomfox_core::org::remove(&core, id, keep, trash.as_deref()) {
            Ok(_) => {
                self.co.error = None;
                self.workers.paused.remove(id);
                end_sessions(sessions, cx);
            },
            Err(error) => self.co.error = Some(error),
        }
        self.reload(cx);
        cx.notify();
    }

    /// The org chart's confirmations: Remove {name} from the company?, and a drop's new manager.
    pub(in crate::shell) fn org_dialogs(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        div().child(self.remove_dialog(theme, cx)).child(self.move_dialog(theme, cx)).into_any_element()
    }

    fn remove_dialog(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let company = self.current_company();
        let target = self.co.org_remove.clone();
        let fox = target.as_ref().and_then(|(id, _)| company.and_then(|company| company.profile(id)));
        let keep = target.as_ref().is_some_and(|(_, keep)| *keep);
        let (name, body) = match (company, fox) {
            (Some(company), Some(fox)) => (fox.name.clone(), remove_words(company, fox)),
            _ => (String::new(), String::new()),
        };
        let footer = div()
            .flex()
            .gap_2()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("org-remove-footer-", &bounds))
            .child(Button::new("org-remove-cancel", "Cancel").variant(ButtonVariant::Ghost).on_click(cx.listener(
                |this, _, _, cx| {
                    this.co.org_remove = None;
                    cx.notify();
                },
            )))
            .child(Button::new("org-remove-confirm", format!("Remove {name}")).variant(ButtonVariant::Destructive).on_click(
                cx.listener(|this, _, _, cx| {
                    if let Some((id, keep)) = this.co.org_remove.take() {
                        this.remove_worker(&id, keep, cx);
                    }
                }),
            ));
        Dialog::new("org-remove", fox.is_some())
            .width(px(420.0))
            .title(format!("Remove {name} from the company?"))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if !*open {
                    this.co.org_remove = None;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().text_sm().line_height(gpui::relative(1.5)).text_color(theme.muted_foreground).child(body))
                    .child(probed(
                        "org-remove-keep",
                        Checkbox::new("org-remove-keep", keep)
                            .label(format!("Keep {name}’s skills and memory in the company archive"))
                            .on_toggle(cx.listener(|this, on: &bool, _, cx| {
                                if let Some((_, keep)) = this.co.org_remove.as_mut() {
                                    *keep = *on;
                                }
                                cx.notify();
                            })),
                    )),
            )
            .footer(footer)
            .into_any_element()
    }

    fn move_dialog(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let company = self.current_company();
        let names = self.co.org_move.as_ref().and_then(|(id, to)| {
            let company = company?;
            let fox = company.profile(id)?;
            let to = if to == GOD { "you".to_string() } else { company.profile(to)?.name.clone() };
            Some((fox.name.clone(), to, crate::shell::templates::companies::manager_name(company, fox)))
        });
        let (who, to, now) = names.clone().unwrap_or_default();
        let footer = div()
            .flex()
            .gap_2()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("org-move-footer-", &bounds))
            .child(Button::new("org-move-cancel", "Cancel").variant(ButtonVariant::Ghost).on_click(cx.listener(
                |this, _, _, cx| {
                    this.co.org_move = None;
                    cx.notify();
                },
            )))
            .child(Button::new("org-move-confirm", "Change manager").on_click(cx.listener(|this, _, _, cx| {
                if let Some((id, to)) = this.co.org_move.take() {
                    this.set_manager(&id, &to, cx);
                }
            })));
        Dialog::new("org-move", names.is_some())
            .width(px(400.0))
            .title(format!("Make {who} report to {to}?"))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if !*open {
                    this.co.org_move = None;
                    cx.notify();
                }
            }))
            .child(div().text_sm().text_color(theme.muted_foreground).child(format!(
                "{who} reports to {now} now. Anyone who reports to {who} moves with them."
            )))
            .footer(footer)
            .into_any_element()
    }
}

/// Why `id` can't report to `to`, when `to` already reports (up the chart) to `id`.
pub(in crate::shell) fn loop_refusal(company: &CompanyView, id: &str, to: &str) -> Option<String> {
    if to == GOD || !reports_up_to(&company.profiles, to, id) {
        return None;
    }
    let name = |id: &str| company.profile(id).map(|fox| fox.name.clone()).unwrap_or_else(|| id.to_string());
    Some(if to == id {
        format!("{} can’t report to themselves.", name(id))
    } else {
        format!("{} reports to {}, so {} can’t report to {}.", name(to), name(id), name(id), name(to))
    })
}

/// What removing `fox` does, in a few sentences: where its tasks and reports go.
fn remove_words(company: &CompanyView, fox: &FoxView) -> String {
    let manager = crate::shell::templates::companies::manager_name(company, fox);
    let manager = if manager == "You" { "you".to_string() } else { manager };
    let name = &fox.name;
    let tasks = company
        .rows
        .iter()
        .filter(|row| {
            row.fox.as_deref() == Some(fox.id.as_str())
                && row.task.as_ref().is_some_and(|task| {
                    !matches!(task.status, loomfox_core::task::TaskStatus::Done | loomfox_core::task::TaskStatus::Discarded)
                })
        })
        .count();
    let mut words = format!("{name} stops working and leaves the chart.");
    match tasks {
        0 => {},
        1 => words.push_str(&format!(" {name}’s 1 open task is stopped and goes back to {manager}, with its branch kept.")),
        n => words.push_str(&format!(" {name}’s {n} open tasks are stopped and go back to {manager}, with their branches kept.")),
    }
    let reports: Vec<String> =
        company.profiles.iter().filter(|other| other.reports_to == fox.id).map(|other| other.name.clone()).collect();
    if !reports.is_empty() {
        words.push_str(&format!(" {} will report to {manager} instead.", crate::shell::templates::companies::and_list(&reports)));
    }
    words
}

/// Ends the session host's sessions for these session files, off the UI thread. A session that
/// already ended is fine.
fn end_sessions(files: Vec<String>, cx: &mut Context<Shell>) {
    let Some(host) = crate::host::shared() else { return };
    if files.is_empty() {
        return;
    }
    cx.background_executor()
        .spawn(async move {
            let Ok(sessions) = host.list() else { return };
            for info in sessions {
                let file = info.meta.get("session").and_then(|v| v.as_str()).map(str::to_string);
                if info.exited.is_none() && file.is_some_and(|file| files.contains(&file)) {
                    let _ = host.kill_session(info.id);
                }
            }
        })
        .detach();
}

/// A worker's face on the chart: its portrait, else its initial on cream (dashed while it
/// waits for your approval).
pub(in crate::shell) fn org_badge(fox: &FoxView, scale: f32) -> AnyElement {
    let size = px(32.0 * scale);
    let radius = px(6.0 * scale);
    if let Some(portrait) = &fox.portrait {
        return img(portrait.clone()).flex_none().size(size).rounded(radius).into_any_element();
    }
    let initial: String = fox.name.chars().take(1).collect::<String>().to_uppercase();
    let badge = div()
        .flex_none()
        .size(size)
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius)
        .text_size(px(14.0 * scale))
        .font_weight(FontWeight::SEMIBOLD);
    if fox.pending {
        badge.border_1().border_dashed().border_color(waiting_color()).text_color(brand::apricot())
    } else {
        badge.bg(cream()).text_color(hex(0x1a1410))
    }
    .child(initial)
    .into_any_element()
}

/// The faint grid behind the chart: a line every [`GRID`], a stronger one every [`GRID_MAJOR`].
pub(in crate::shell) fn grid() -> AnyElement {
    canvas(
        |_, _, _| (),
        |bounds, _, window, _| {
            let (minor, major) = (hex(0x18181a), hex(0x202023));
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let origin = bounds.origin;
            let mut line = |x: f32, y: f32, lw: f32, lh: f32, color: Hsla| {
                let at = gpui::point(origin.x + px(x), origin.y + px(y));
                window.paint_quad(gpui::fill(gpui::Bounds::new(at, gpui::size(px(lw), px(lh))), color));
            };
            let mut x = 0.0;
            while x < w {
                let major_line = (x % GRID_MAJOR).abs() < 0.5;
                line(x, 0.0, 1.0, h, if major_line { major } else { minor });
                x += GRID;
            }
            let mut y = 0.0;
            while y < h {
                let major_line = (y % GRID_MAJOR).abs() < 0.5;
                line(0.0, y, w, 1.0, if major_line { major } else { minor });
                y += GRID;
            }
        },
    )
    .absolute()
    .size_full()
    .into_any_element()
}

/// A worker card being dragged onto another, to change who it reports to.
#[derive(Clone)]
pub(in crate::shell) struct OrgDrag {
    id: String,
    name: String,
}

impl Render for OrgDrag {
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
            .text_color(cream())
            .child(self.name.clone())
    }
}

/// Whether `to` is `id` or reports, up the chart, to `id`.
pub(in crate::shell) fn reports_up_to(profiles: &[FoxView], to: &str, id: &str) -> bool {
    let mut at = to.to_string();
    let mut seen = std::collections::HashSet::new();
    while at != GOD && !at.is_empty() && seen.insert(at.clone()) {
        if at == id {
            return true;
        }
        match profiles.iter().find(|fox| fox.id == at) {
            Some(fox) => at = fox.reports_to.clone(),
            None => break,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, parent: Option<&str>) -> Item {
        Item { id: id.into(), parent: parent.map(Into::into), loose: false, w: NODE_W, below: 0.0, dashed: false }
    }

    fn center(layout: &Layout, ix: usize, items: &[Item]) -> f32 {
        layout.at[ix].0 + items[ix].w / 2.0
    }

    #[test]
    fn managers_sit_centered_over_their_reports_a_row_up() {
        let items = vec![
            item("reed", None),
            item("piper", Some("reed")),
            item("ash", Some("reed")),
            item("wren", Some("piper")),
            item("scout", Some("piper")),
        ];
        let tree = layout(&items);
        // You over Reed, Reed over Piper and Ash, Piper over Wren and Scout.
        assert_eq!(tree.you.0 + NODE_W / 2.0, center(&tree, 0, &items));
        assert_eq!(center(&tree, 0, &items), (center(&tree, 1, &items) + center(&tree, 2, &items)) / 2.0);
        assert_eq!(center(&tree, 1, &items), (center(&tree, 3, &items) + center(&tree, 4, &items)) / 2.0);
        assert!(tree.at[0].1 > tree.you.1 && tree.at[1].1 > tree.at[0].1 && tree.at[3].1 > tree.at[1].1);
        assert_eq!(tree.at[1].1, tree.at[2].1);
        // Siblings never overlap: nodes keep their width.
        assert!(tree.at[3].0 + NODE_W + GAP_X <= tree.at[4].0 + 0.01);
        assert!(tree.at[1].0 + NODE_W < tree.at[2].0);
    }

    #[test]
    fn a_waiting_hire_hangs_by_a_dashed_line_and_a_loose_worker_by_none() {
        let mut hire = item("yuki", Some("mika"));
        hire.dashed = true;
        let mut fern = item("fern", None);
        fern.loose = true;
        fern.w = LOOSE_W;
        let items = vec![item("mika", None), hire, fern];
        let tree = layout(&items);
        let dashed: Vec<&Segment> = tree.segments.iter().filter(|segment| segment.dashed).collect();
        assert_eq!(dashed.len(), 1);
        assert_eq!(dashed[0].y + dashed[0].h, tree.at[1].1);
        // Fern stands to the right of You's tree, with no line reaching it.
        assert!(tree.at[2].0 > tree.at[0].0 + NODE_W);
        let fern_center = center(&tree, 2, &items);
        assert!(!tree.segments.iter().any(|s| s.x <= fern_center && fern_center <= s.x + s.w.max(LINE)));
        assert!(tree.width >= tree.at[2].0 + LOOSE_W);
    }

    #[test]
    fn rows_make_room_for_what_hangs_under_them() {
        let mut busy = item("ren", None);
        busy.below = 120.0;
        let items = vec![busy, item("sora", Some("ren"))];
        let tree = layout(&items);
        assert!(tree.at[1].1 >= tree.at[0].1 + NODE_H + 120.0 + ROW_GAP - 0.01);
        assert!(tree.height >= tree.at[1].1 + NODE_H);
    }

    #[test]
    fn a_reporting_loop_still_shows_everyone_once() {
        let items = vec![item("a", Some("b")), item("b", Some("a")), item("c", None)];
        let tree = layout(&items);
        let mut xs: Vec<(i64, i64)> = tree.at.iter().map(|(x, y)| (*x as i64, *y as i64)).collect();
        xs.sort();
        xs.dedup();
        assert_eq!(xs.len(), 3);
    }
}
