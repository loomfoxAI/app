//! The org chart: a top-down tree with You on top, each worker centered over the workers who
//! report to it, joined by thin lines. A hire waiting for you hangs by a dashed line; a worker
//! with a broken reporting line stands apart with the fix one click away. Live tasks hang
//! under their worker as small cards. A wide chart scrolls, and Fit scales it into view.

use std::collections::HashMap;

use gpui::{AnyElement, Context, Div, FontWeight, Hsla, SharedString, div, img, prelude::*, px, rgb};
use loomfox_core::approval::{Kind, Status};
use loomfox_core::fox::GOD;

use super::companies::{Page, WorkerState, elapsed, error_line, plural, worker_state};
use super::foxes::you_avatar;
use super::onboarding::probed;
use super::{CODE_MODE, Shell};
use crate::brand;
use crate::data::{CompanyView, FoxView, RunView};
use crate::icons::{PLUS, icon};
use crate::theme::Theme;
use crate::ui::button::{Button, ButtonVariant};
use crate::ui::checkbox::Checkbox;
use crate::ui::dropdown_menu::{DropdownMenu, MenuItem};
use crate::ui::popover::{Align, Side};

const NODE_W: f32 = 216.0;
/// A worker with a broken line: room for "No manager · can't take tasks".
const LOOSE_W: f32 = 264.0;
const NODE_H: f32 = 70.0;
const GAP_X: f32 = 40.0;
/// From the bottom of a row (and what hangs under it) to the top of the next.
const ROW_GAP: f32 = 72.0;
const LINE: f32 = 2.0;
const PAD: f32 = 32.0;
/// What hangs under a node starts this far below it.
const BELOW_GAP: f32 = 10.0;
const TASK_H: f32 = 52.0;
const TASK_GAP: f32 = 6.0;
const NOTE_H: f32 = 22.0;
/// Fit never makes the chart smaller than this.
const MIN_SCALE: f32 = 0.3;

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

fn line_color() -> Hsla {
    hex(0x303032)
}

/// The dashed, broken-line brown of a hire waiting for you and a worker with no manager.
fn waiting_color() -> Hsla {
    hex(0x6a4430)
}

fn node_bg() -> Hsla {
    hex(0x161618)
}

fn cream() -> Hsla {
    hex(0xfff5df)
}

/// A node to place: who it reports to (`None`: You), or `loose` when its line is broken and
/// it stands apart with no line up.
#[derive(Clone, Debug)]
pub(super) struct Item {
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
pub(super) struct Segment {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub dashed: bool,
}

#[derive(Debug, Default)]
pub(super) struct Layout {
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
pub(super) fn layout(items: &[Item]) -> Layout {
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
    pub(super) fn org_page(&self, company: &CompanyView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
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
        let tree = layout(&items);
        let scale = self.co.org_fit.unwrap_or(1.0);
        let k = move |value: f32| px(value * scale);
        let (view_w, _) = self.co.org_view.get();
        let offset = ((view_w - tree.width * scale) / 2.0).max(0.0);
        let mono: SharedString = crate::fonts::mono(cx);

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
            .child(you_avatar(32.0 * scale, theme))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().text_size(k(14.0)).font_weight(FontWeight::SEMIBOLD).child("You"))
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
                _ => {
                    let color = if matches!(state, WorkerState::Working | WorkerState::NeedsYou) {
                        brand::fox_orange()
                    } else {
                        brand::apricot()
                    };
                    (fox.role.clone().filter(|role| !role.is_empty()), state.label().to_string(), color)
                },
            };
            let working = matches!(state, WorkerState::Working | WorkerState::NeedsYou);
            let dim = matches!(state, WorkerState::Paused | WorkerState::OverBudget);
            let border = match state {
                WorkerState::Pending | WorkerState::NoManager => waiting_color(),
                _ if working => brand::fox_orange(),
                _ => line_color(),
            };
            let id = fox.id.clone();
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
                                .text_color(status_color)
                                .when_some(role, |this, role| {
                                    this.child(div().min_w_0().truncate().child(role))
                                        .child(div().flex_none().child(" · "))
                                })
                                .child(div().flex_none().child(status)),
                        ),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.co.worker_tab = 0;
                    this.go(Page::Worker(id.clone()), cx)
                }));
            nodes.push(
                div().absolute().left(k(x)).top(k(y)).child(probed(format!("org-node-{ix}"), node)).into_any_element(),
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
                .child("Hire your first worker")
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
            .on_children_prepainted(move |bounds, window, _| {
                if let Some(bounds) = bounds.first() {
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
            .child(canvas);

        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(self.org_header(company, &tree, theme, cx))
            .when_some(self.co.error.clone(), |this, error| {
                this.child(div().px_8().pt_3().child(error_line(error, theme)))
            })
            .child(canvas)
            .child(org_footer(theme))
            .into_any_element()
    }

    /// "{Company} · Org chart", the counts, Show live tasks, Fit and New worker.
    fn org_header(&self, company: &CompanyView, tree: &Layout, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let workers = company.profiles.iter().filter(|fox| !fox.pending).count();
        let working = company
            .profiles
            .iter()
            .filter(|fox| matches!(worker_state(fox, &company.home), WorkerState::Working | WorkerState::NeedsYou))
            .count();
        let waiting = company.profiles.iter().filter(|fox| fox.pending).count();
        let mut summary = format!("{} · {working} working", plural(workers, "worker", "workers"));
        if company.profiles.is_empty() {
            summary = "No workers yet. Hire one to build your org chart.".into();
        }
        if waiting > 0 {
            summary.push_str(&format!(" · {waiting} waiting for approval"));
        }
        let (width, height) = (tree.width, tree.height);
        let fitted = self.co.org_fit.is_some();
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
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cream())
                    .child(format!("{} · Org chart", company.name)),
            )
            .child(div().text_size(px(12.5)).text_color(theme.muted_foreground).child(summary))
            .child(div().flex_1())
            .child(probed(
                "org-tasks",
                Checkbox::new("org-tasks", !self.co.org_hide_tasks).label("Show live tasks").on_toggle(cx.listener(
                    |this, on: &bool, _, cx| {
                        this.co.org_hide_tasks = !*on;
                        cx.notify();
                    },
                )),
            ))
            .child(probed(
                "org-fit",
                Button::new("org-fit", if fitted { "Actual size" } else { "Fit" })
                    .variant(ButtonVariant::Outline)
                    .rounded_full()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.co.org_fit = match this.co.org_fit {
                            Some(_) => None,
                            None => {
                                let (view_w, view_h) = this.co.org_view.get();
                                let fit = (view_w / width).min(view_h / height).clamp(MIN_SCALE, 1.0);
                                (fit < 1.0).then_some(fit)
                            },
                        };
                        cx.notify();
                    })),
            ))
            .child(probed(
                "org-new-worker",
                Button::new("org-new-worker", "New worker")
                    .rounded_full()
                    .on_click(cx.listener(|this, _, window, cx| this.open_new_fox(window, cx))),
            ))
    }

    /// A live task under its worker: what it works on, and "# channel · elapsed". Clicking it
    /// opens the channel (its project, in Code mode).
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
        let main = project.and_then(|p| {
            company.rows.iter().find(|row| row.project == p && row.task.is_none()).map(|row| row.path.clone())
        });
        let what = run.task.clone().or_else(|| run.detail.clone()).unwrap_or_else(|| channel.clone());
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
            .on_click(cx.listener(move |this, _, window, cx| {
                this.mode = CODE_MODE;
                if let Some(path) = main.clone() {
                    this.select_worktree(Some(path), window, cx);
                }
                cx.notify();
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

/// A worker's face on the chart: its portrait, else its initial on cream (dashed while it
/// waits for your approval).
fn org_badge(fox: &FoxView, scale: f32) -> AnyElement {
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

/// What the chart's lines mean, along the bottom.
fn org_footer(theme: &Theme) -> Div {
    let card = |lead: &'static str, rest: &'static str| {
        div()
            .flex_1()
            .min_w_0()
            .px_4()
            .py(px(14.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(line_color())
            .bg(node_bg())
            .text_size(px(13.0))
            .line_height(gpui::relative(1.5))
            .child(gpui::StyledText::new(format!("{lead} {rest}")).with_highlights([(
                0..lead.len(),
                gpui::HighlightStyle {
                    color: Some(cream()),
                    font_weight: Some(FontWeight::BOLD),
                    ..Default::default()
                },
            )]))
            .text_color(theme.muted_foreground)
    };
    div()
        .flex_none()
        .flex()
        .gap_4()
        .px_8()
        .pt_3()
        .pb(px(28.0))
        .child(card("You sit on top.", "Approvals climb the chart to you; nothing above you can approve for you."))
        .child(card(
            "Live tasks hang under the worker.",
            "Orange outline means working now; click a task to open its channel.",
        ))
        .child(card(
            "Broken lines are blocking.",
            "A worker with no manager can't be given tasks until you fix it, and the fix is one click away.",
        ))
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
