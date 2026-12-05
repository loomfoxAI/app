use std::sync::Arc;

use gpui::{
    div, prelude::*, px, Along, AnyElement, App, Axis, Bounds, ElementId, EmptyView,
    MouseButton, Pixels, Point, Refineable, ScrollHandle, StyleRefinement, Window,
};

use crate::theme::ActiveTheme;

/// Bar thickness, like shadcn's `w-2.5`.
const BAR: Pixels = px(10.0);
/// Gap between the bar's edges and its thumb, like shadcn's `p-px`.
const PAD: Pixels = px(1.0);
/// The bar's transparent 1px border on its inner side (`border-l` / `border-t`), which keeps
/// the thumb a pixel further from the content.
const INNER_BORDER: Pixels = px(1.0);
/// Radix keeps the thumb grabbable however long the content gets.
const MIN_THUMB: Pixels = px(18.0);

/// Which directions the area scrolls in.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum ScrollAxis {
    #[default]
    Vertical,
    Horizontal,
    Both,
}

impl ScrollAxis {
    fn has(self, axis: Axis) -> bool {
        match self {
            ScrollAxis::Vertical => axis == Axis::Vertical,
            ScrollAxis::Horizontal => axis == Axis::Horizontal,
            ScrollAxis::Both => true,
        }
    }
}

/// A scrolling region with thin overlay scrollbars in place of the platform ones. Like Base UI's
/// scroll area in shadcn's nova style, a bar shows whenever its axis overflows.
/// Size it like any div: `ScrollArea::new("tags").h(px(288.0)).w(px(192.0))`.
#[derive(IntoElement)]
pub struct ScrollArea {
    id: ElementId,
    axis: ScrollAxis,
    handle: Option<ScrollHandle>,
    scrollbar: bool,
    fill: bool,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

/// The scroll position is pointer state the app has no reason to own (Radix's ScrollArea is
/// uncontrolled too), and GPUI writes it into a `ScrollHandle` during layout, so the handle
/// lives here. The viewport and overflow are kept from the last frame because they are only
/// known after layout, and the thumb is drawn from them.
struct ScrollAreaState {
    handle: ScrollHandle,
    viewport: Bounds<Pixels>,
    max: Point<Pixels>,
    /// Where on the thumb the pointer went down, so the thumb doesn't jump under it.
    grab: Pixels,
}

/// Drag payload. `on_drag_move` fires for every listener of this type, so the id and axis
/// keep one bar's drag from moving another.
struct ThumbDrag(ElementId, Axis);

/// Thumb length and offset along the track, in pixels from the track's start.
fn thumb_geometry(viewport: Pixels, max: Pixels, offset: Pixels) -> (Pixels, Pixels) {
    let track = viewport - PAD * 2.0;
    let length = (track * (viewport / (viewport + max))).max(MIN_THUMB).min(track);
    let fraction = if max > px(0.0) { (-offset / max).clamp(0.0, 1.0) } else { 0.0 };
    (length, (track - length) * fraction)
}

impl ScrollArea {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            axis: ScrollAxis::default(),
            handle: None,
            scrollbar: true,
            fill: false,
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }

    pub fn axis(mut self, axis: ScrollAxis) -> Self {
        self.axis = axis;
        self
    }

    /// Whether the overlay scrollbars show. Without them the area still scrolls with the wheel
    /// and trackpad, like shadcn's `no-scrollbar` utility.
    pub fn scrollbar(mut self, scrollbar: bool) -> Self {
        self.scrollbar = scrollbar;
        self
    }

    /// Lays the content out as a column at least as tall as a vertical area, so a child can
    /// push itself to the bottom with `mt_auto()`, or grow with `flex_1()`.
    pub fn fill_height(mut self, fill: bool) -> Self {
        self.fill = fill;
        self
    }

    /// Scrolls with your own handle, so you can read the offset or call `scroll_to_bottom()`.
    /// Pass the same handle every frame: the area adopts it the first time it renders.
    pub fn track_scroll(mut self, handle: &ScrollHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }
}

impl Styled for ScrollArea {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for ScrollArea {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ScrollArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let own_handle = self.handle;
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| ScrollAreaState {
            handle: own_handle.unwrap_or_else(ScrollHandle::new),
            viewport: Bounds::default(),
            max: Point::default(),
            grab: px(0.0),
        });
        let (handle, viewport, max) = {
            let state = state.read(cx);
            (state.handle.clone(), state.viewport, state.max)
        };
        let offset = handle.offset();
        let child_id =
            |name: &str| ElementId::NamedChild(Arc::new(self.id.clone()), name.into());
        let thumb_color = cx.theme().border;
        let axis = self.axis;
        let both = axis == ScrollAxis::Both && max.x > px(0.0) && max.y > px(0.0);

        let bar = |scroll_axis: Axis| {
            let overflow = max.along(scroll_axis);
            if !self.scrollbar || !axis.has(scroll_axis) || overflow <= px(0.0) {
                return None;
            }
            let (length, start) =
                thumb_geometry(viewport.size.along(scroll_axis), overflow, offset.along(scroll_axis));
            let id = self.id.clone();
            let drag_id = self.id.clone();
            let down_state = state.clone();
            let move_state = state.clone();
            let thumb_start = viewport.origin.along(scroll_axis) + PAD + start;

            let thumb = div()
                .id(match scroll_axis {
                    Axis::Vertical => "scroll-thumb-y",
                    Axis::Horizontal => "scroll-thumb-x",
                })
                .absolute()
                .rounded_full()
                .bg(thumb_color)
                .map(|this| match scroll_axis {
                    Axis::Vertical => {
                        this.left(INNER_BORDER + PAD).right(PAD).top(PAD + start).h(length)
                    }
                    Axis::Horizontal => {
                        this.top(INNER_BORDER + PAD).bottom(PAD).left(PAD + start).w(length)
                    }
                })
                .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                    let grab = event.position.along(scroll_axis) - thumb_start;
                    down_state.update(cx, |state, _| state.grab = grab);
                })
                .on_drag(ThumbDrag(drag_id, scroll_axis), |_, _, _, cx| cx.new(|_| EmptyView));

            Some(
                div()
                    .absolute()
                    .map(|this| match scroll_axis {
                        // When both bars show, each stops short of the shared corner.
                        Axis::Vertical => this
                            .top_0()
                            .right_0()
                            .w(BAR)
                            .when(both, |this| this.bottom(BAR))
                            .when(!both, |this| this.bottom_0()),
                        Axis::Horizontal => this
                            .left_0()
                            .bottom_0()
                            .h(BAR)
                            .when(both, |this| this.right(BAR))
                            .when(!both, |this| this.right_0()),
                    })
                    .on_drag_move::<ThumbDrag>(move |event, _, cx| {
                        let ThumbDrag(drag_id, drag_axis) = event.drag(cx);
                        if *drag_id != id || *drag_axis != scroll_axis {
                            return;
                        }
                        move_state.update(cx, |state, cx| {
                            let size = state.viewport.size.along(scroll_axis);
                            let overflow = state.max.along(scroll_axis);
                            let (length, _) = thumb_geometry(size, overflow, px(0.0));
                            let travel = size - PAD * 2.0 - length;
                            let along = event.event.position.along(scroll_axis)
                                - event.bounds.origin.along(scroll_axis)
                                - PAD
                                - state.grab;
                            let fraction = if travel > px(0.0) {
                                (along / travel).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            let current = state.handle.offset();
                            let next = current.apply_along(scroll_axis, |_| -(overflow * fraction));
                            if next != current {
                                state.handle.set_offset(next);
                                cx.notify();
                            }
                        });
                    })
                    .child(thumb),
            )
        };
        let vertical = bar(Axis::Vertical);
        let horizontal = bar(Axis::Horizontal);

        let mut viewport_div = div()
            .id(self.id.clone())
            .size_full()
            .track_scroll(&handle)
            .flex()
            .map(|this| match axis {
                ScrollAxis::Vertical => this.flex_col().overflow_y_scroll(),
                ScrollAxis::Horizontal => this.overflow_x_scroll(),
                ScrollAxis::Both => this.items_start().overflow_scroll(),
            })
            // A non-shrinking wrapper takes its content's natural size along the scrolling
            // axes, which is what GPUI measures the overflow from (Radix wraps content too).
            .child(
                div()
                    .flex_none()
                    .when(self.fill && axis == ScrollAxis::Vertical, |this| this.flex().flex_col().min_h_full())
                    .children(self.children),
            );

        // `size_full` is a share of the root, which has no definite height when it is only
        // capped (`max_h`): the viewport would take its content's height and the root crop it,
        // with nothing to scroll. The same cap on the viewport makes it stop there and scroll.
        viewport_div.style().max_size = self.style.max_size.clone();

        let mut root = div().relative().overflow_hidden();
        root.style().refine(&self.style);
        root.on_children_prepainted(move |bounds, _, cx| {
            state.update(cx, |state, cx| {
                let viewport = bounds.first().copied().unwrap_or_default();
                let max = state.handle.max_offset();
                if state.viewport != viewport || state.max != max {
                    state.viewport = viewport;
                    state.max = max;
                    cx.notify();
                }
            });
        })
        .id(child_id("root"))
        .child(viewport_div)
        .children(vertical)
        .children(horizontal)
    }
}
