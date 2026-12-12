use std::cell::Cell;
use std::time::{Duration, Instant};

use gpui::{
    anchored, canvas, deferred, div, point, prelude::*, px, AnyElement, App, Bounds, ElementId,
    FontWeight, Hsla, PathBuilder, Pixels, Point, SharedString, Window,
};

use crate::theme::ActiveTheme;
use crate::ui::popover::{animate_overlay, placement, Align, Presence, Side, Transition, SLIDE_IN};

/// How long the pointer rests on a trigger before its label shows (Radix's `delayDuration` is
/// 700ms; a little quicker suits an app full of icon buttons).
const OPEN_DELAY: Duration = Duration::from_millis(450);
/// Moving from one trigger to the next within this long shows the next label at once, so
/// running along a row of icons doesn't wait at each one (Radix's `skipDelayDuration`).
const SKIP_DELAY: Duration = Duration::from_millis(300);

thread_local! {
    /// When a label last closed because the pointer left its trigger.
    static LAST_CLOSED: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// A short label shown next to its trigger while the pointer rests on it. A press hides it
/// until the pointer leaves, so it never sits over what the click opened.
///
/// GPUI's built-in `.tooltip()` places the label at the cursor; this one sits on a fixed side of
/// the trigger like shadcn's.
#[derive(IntoElement)]
pub struct Tooltip {
    id: ElementId,
    text: SharedString,
    trigger: Option<AnyElement>,
    side: Side,
    shortcut: Option<SharedString>,
}

/// Hover is pointer state the app has no reason to own (shadcn leaves tooltips uncontrolled
/// too), and the trigger's bounds are only known after layout, so both live here.
#[derive(Default)]
struct TooltipState {
    hovered: bool,
    /// Shown: the pointer rested long enough, or came straight from another label.
    open: bool,
    /// Pressed since the pointer came in: hidden until it leaves.
    dismissed: bool,
    /// Counts entries, so the open timer of an earlier one does nothing.
    entry: u64,
    trigger_bounds: Option<Bounds<Pixels>>,
    /// Keeps the label up while it fades out.
    presence: Presence,
}

impl Tooltip {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            trigger: None,
            side: Side::Top,
            shortcut: None,
        }
    }

    /// The element that shows the tooltip on hover.
    pub fn trigger(mut self, trigger: impl IntoElement) -> Self {
        self.trigger = Some(trigger.into_any_element());
        self
    }

    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }

    /// A keyboard shortcut shown after the text, one key cap per space-separated key: `"⌘S"`
    /// is one cap, `"Ctrl P"` two.
    pub fn shortcut(mut self, keys: impl Into<SharedString>) -> Self {
        self.shortcut = Some(keys.into());
        self
    }
}

impl RenderOnce for Tooltip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| TooltipState::default());
        let (trigger_bounds, frame) = state.update(cx, |state, cx| {
            let frame = state.presence.update(state.open && !state.dismissed, Transition::POPOVER, window, cx);
            (state.trigger_bounds, frame)
        });
        let theme = cx.theme();
        let (fill, text) = (theme.foreground, theme.background);
        // shadcn's tooltip kbd: `bg-background/20`, `/10` in dark mode.
        let key_fill = text.opacity(if theme.background.l > 0.5 { 0.2 } else { 0.1 });
        let key_radius = theme.radius_sm();

        let side = self.side;
        let label = trigger_bounds.filter(|_| frame.visible()).map(|bounds| {
            let (anchor, corner, offset) = placement(self.side, Align::Center);
            let has_shortcut = self.shortcut.is_some();
            deferred(
                anchored()
                    .attach(bounds, corner)
                    .anchor(anchor)
                    .offset(offset)
                    .snap_to_window_with_margin(px(8.0))
                    .child(animate_overlay(
                        crate::ui::popover::ui_font(div())
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .max_w(px(320.0))
                            .pl_3()
                            .pr(if has_shortcut { px(6.0) } else { px(12.0) })
                            .py(px(6.0))
                            .rounded(theme.radius_md())
                            .bg(fill)
                            .text_color(text)
                            .text_xs()
                            .line_height(px(16.0))
                            // Long text wraps inside the 320px cap rather than running past it.
                            .child(div().min_w_0().child(self.text))
                            .when_some(self.shortcut, |this, keys| {
                                // One cap per space-separated key, like shadcn's `KbdGroup` of `Kbd`s.
                                let caps = keys.split_whitespace().map(|key| {
                                    div()
                                        .flex()
                                        .flex_none()
                                        .items_center()
                                        .justify_center()
                                        .h(px(20.0))
                                        .min_w(px(20.0))
                                        .px_1()
                                        .rounded(key_radius)
                                        .bg(key_fill)
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(SharedString::from(key.to_string()))
                                });
                                this.child(div().flex().flex_none().items_center().gap_1().children(caps))
                            })
                            .child(arrow(bounds, fill)),
                        side,
                        frame,
                        SLIDE_IN,
                    )),
            )
            .with_priority(3)
        });

        let hover_state = state.clone();
        let press_state = state.clone();
        let trigger = div()
            .id("tooltip-trigger")
            .on_hover(move |hovered, _, cx| {
                hover_state.update(cx, |state, cx| {
                    state.hovered = *hovered;
                    if *hovered {
                        state.entry += 1;
                        let quick = LAST_CLOSED.get().is_some_and(|at| at.elapsed() < SKIP_DELAY);
                        if quick {
                            state.open = true;
                        } else {
                            let entry = state.entry;
                            cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(OPEN_DELAY).await;
                                let _ = this.update(cx, |state, cx| {
                                    if state.hovered && state.entry == entry {
                                        state.open = true;
                                        cx.notify();
                                    }
                                });
                            })
                            .detach();
                        }
                    } else {
                        if state.open && !state.dismissed {
                            LAST_CLOSED.set(Some(Instant::now()));
                        }
                        state.open = false;
                        state.dismissed = false;
                    }
                    cx.notify();
                });
            })
            // Seen before the trigger's own handler, which may stop the event going further.
            .capture_any_mouse_down(move |_, _, cx| {
                press_state.update(cx, |state, cx| {
                    state.dismissed = true;
                    state.open = false;
                    cx.notify();
                });
                // The next label waits its delay again.
                LAST_CLOSED.set(None);
            })
            .children(self.trigger);

        div()
            .flex()
            .on_children_prepainted(move |bounds, _, cx| {
                state.update(cx, |state, cx| {
                    let first = bounds.first().copied();
                    if state.trigger_bounds != first {
                        state.trigger_bounds = first;
                        cx.notify();
                    }
                });
            })
            .id(self.id)
            .child(trigger)
            .children(label)
    }
}

/// Half the diagonal of shadcn's `size-2.5` arrow, a 10px square turned 45°.
const ARROW_REACH: f32 = 7.07;
/// The arrow's `rounded-[2px]` corners.
const ARROW_CORNER: f32 = 2.0;

/// The tooltip's arrow, pointing at the middle of the trigger. It is painted over the whole
/// label so it can find which side the label ended up on, after any flip or nudge toward the
/// window, from where the two sit.
fn arrow(trigger: Bounds<Pixels>, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |label, _, window, _| {
            let trigger_center = trigger.center();
            // The square's center sits 2px inside the label's edge above or below the trigger
            // and 1px inside beside it (shadcn's `-bottom-2.5`, `top-1` and `-left-1` / `-right-1`
            // with `translate-y-[calc(-50%-2px)]`); it slides along the edge to face the trigger,
            // stopping short of the rounded corners.
            let along_x = trigger_center.x.max(label.left() + px(10.0)).min(label.right() - px(10.0));
            let along_y = trigger_center.y.max(label.top() + px(10.0)).min(label.bottom() - px(10.0));
            // While it slides in, the label overlaps the trigger by up to the 8px slide, so it
            // counts as above or below only when it overlaps the trigger's width by more.
            let above_or_below = label.left() < trigger.right() - SLIDE_IN && label.right() > trigger.left() + SLIDE_IN;
            let center = if above_or_below && label.center().y < trigger_center.y {
                point(along_x, label.bottom() - px(2.0))
            } else if above_or_below {
                point(along_x, label.top() + px(2.0))
            } else if label.center().x < trigger_center.x {
                point(label.right() - px(1.0), along_y)
            } else {
                point(label.left() + px(1.0), along_y)
            };
            if let Some(path) = diamond(center) {
                window.paint_path(path, color);
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A square turned 45° around `center`, with rounded corners.
fn diamond(center: Point<Pixels>) -> Option<gpui::Path> {
    let reach = px(ARROW_REACH);
    let corners = [
        point(center.x, center.y - reach),
        point(center.x + reach, center.y),
        point(center.x, center.y + reach),
        point(center.x - reach, center.y),
    ];
    // Each edge runs at 45°, so stepping `ARROW_CORNER` along it moves this far on each axis.
    let step = ARROW_CORNER / std::f32::consts::SQRT_2;
    let toward = |from: Point<Pixels>, to: Point<Pixels>| {
        let dx = if to.x > from.x { step } else if to.x < from.x { -step } else { 0.0 };
        let dy = if to.y > from.y { step } else if to.y < from.y { -step } else { 0.0 };
        point(from.x + px(dx), from.y + px(dy))
    };
    let mut path = PathBuilder::fill();
    for ix in 0..4 {
        let corner = corners[ix];
        let before = toward(corner, corners[(ix + 3) % 4]);
        let after = toward(corner, corners[(ix + 1) % 4]);
        if ix == 0 {
            path.move_to(before);
        } else {
            path.line_to(before);
        }
        path.curve_to(after, corner);
    }
    path.close();
    path.build().ok()
}
