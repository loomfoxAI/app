use std::{cell::OnceCell, rc::Rc, time::Duration};

use gpui::{
    anchored, deferred, div, point, prelude::*, px, Anchor, AnyElement, App, Bounds, BoxShadow,
    ElementId, FocusHandle, FontWeight, Hsla, Pixels, Point, SharedString, Size, Styled, Window,
};

use crate::theme::{ActiveTheme, OverlayHost, Theme};

/// Which side of the trigger the content opens on.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum Side {
    Top,
    #[default]
    Bottom,
    Left,
    Right,
}

/// How the content lines up with the trigger along that side.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum Align {
    Start,
    #[default]
    Center,
    End,
}

/// Gap between trigger and content, like shadcn's `sideOffset`.
const SIDE_OFFSET: Pixels = px(4.0);
/// Content never touches the window edge.
const WINDOW_MARGIN: Pixels = px(8.0);

/// The content's corner, the trigger corner it sits on, and the gap between them.
/// `anchored().attach(..)` flips both to the opposite side when the preferred one has no room.
pub fn placement(side: Side, align: Align) -> (Anchor, Anchor, Point<Pixels>) {
    placement_with(side, align, SIDE_OFFSET, px(0.0))
}

/// [`placement`] with shadcn's `sideOffset` (the gap from the trigger) and `alignOffset` (a
/// shift along the trigger's edge). Like Base UI, the align offset moves start- and
/// center-aligned content toward the end, and end-aligned content back toward the start.
pub fn placement_with(
    side: Side,
    align: Align,
    side_offset: Pixels,
    align_offset: Pixels,
) -> (Anchor, Anchor, Point<Pixels>) {
    use Anchor::*;
    let shift = if align == Align::End { -align_offset } else { align_offset };
    let (anchor, corner) = match (side, align) {
        (Side::Bottom, Align::Start) => (TopLeft, BottomLeft),
        (Side::Bottom, Align::Center) => (TopCenter, BottomCenter),
        (Side::Bottom, Align::End) => (TopRight, BottomRight),
        (Side::Top, Align::Start) => (BottomLeft, TopLeft),
        (Side::Top, Align::Center) => (BottomCenter, TopCenter),
        (Side::Top, Align::End) => (BottomRight, TopRight),
        (Side::Right, Align::Start) => (TopLeft, TopRight),
        (Side::Right, Align::Center) => (LeftCenter, RightCenter),
        (Side::Right, Align::End) => (BottomLeft, BottomRight),
        (Side::Left, Align::Start) => (TopRight, TopLeft),
        (Side::Left, Align::Center) => (RightCenter, LeftCenter),
        (Side::Left, Align::End) => (BottomRight, BottomLeft),
    };
    let offset = match side {
        Side::Bottom => point(shift, side_offset),
        Side::Top => point(shift, -side_offset),
        Side::Right => point(side_offset, shift),
        Side::Left => point(-side_offset, shift),
    };
    (anchor, corner, offset)
}

/// shadcn's floating-content chrome: `ring-1 ring-foreground/10` and `shadow-md`. A ring is a
/// spread-only shadow, so unlike a border it sits outside the box and takes no room from it.
pub fn content_shadow(theme: &Theme) -> Vec<BoxShadow> {
    vec![
        box_shadow(theme.foreground.opacity(0.1), 0.0, 0.0, 1.0),
        box_shadow(gpui::black().opacity(0.1), 4.0, 6.0, -1.0),
        box_shadow(gpui::black().opacity(0.1), 2.0, 4.0, -2.0),
    ]
}

/// `shadows` for content at `opacity`. GPUI fades each primitive on its own rather than the
/// content as one layer, so a shadow under a half-transparent fill would show through it as a
/// gray cast; fading the shadows faster than the fill keeps that from showing.
pub fn fade_shadow(mut shadows: Vec<BoxShadow>, opacity: f32) -> Vec<BoxShadow> {
    let opacity = opacity.clamp(0.0, 1.0);
    for shadow in &mut shadows {
        shadow.color = shadow.color.opacity(opacity * opacity);
    }
    shadows
}

/// A drop shadow (or, with no offset or blur, a ring) in CSS's terms.
pub fn box_shadow(color: Hsla, offset_y: f32, blur: f32, spread: f32) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.0), px(offset_y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    }
}

/// Focuses `focus` once the deferred content is part of the dispatch tree, so it receives Escape.
/// Deferred elements are linked into the tree a frame late; Zed's popover menus wait two frames too.
pub fn focus_when_mounted(focus: FocusHandle, window: &Window) {
    window.on_next_frame(move |window, _| {
        window.on_next_frame(move |window, cx| window.focus(&focus, cx));
    });
}

/// Call from `on_open_change` when the trigger's focus handle is tracked around the whole
/// popover: if it closes with focus inside the content (Escape, or a press outside that focused
/// nothing), focus goes back to the trigger, as Radix does.
pub fn return_focus(open: bool, trigger: &FocusHandle, window: &mut Window, cx: &mut App) {
    if !open && trigger.contains_focused(window, cx) && !trigger.is_focused(window) {
        window.focus(trigger, cx);
    }
}

/// Starts an overlay's surface in the UI font. Deferred content keeps the text style of where
/// it sits in the tree, so a popover, menu, tooltip or dialog opened from code-font text would
/// otherwise draw in the code font too.
pub fn ui_font<E: Styled>(surface: E) -> E {
    surface.font_family(crate::tokens::fonts::SANS)
}

/// How far content travels in from its trigger as it opens, like shadcn's `slide-in-from-*-2`.
pub const SLIDE_IN: Pixels = px(8.0);
/// GPUI can't scale an element, so `zoom-in-95` / `zoom-out-95` are drawn as the content's
/// center moving this far toward the trigger it grows out of.
const ZOOM_SHIFT: Pixels = px(4.0);

/// CSS `cubic-bezier(x1, y1, x2, y2)` at time `t`.
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let sample = |a: f32, b: f32, s: f32| {
        let r = 1.0 - s;
        3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
    };
    let t = t.clamp(0.0, 1.0);
    let (mut lo, mut hi, mut s) = (0.0_f32, 1.0_f32, t);
    for _ in 0..24 {
        let x = sample(x1, x2, s);
        if (x - t).abs() < 1e-4 {
            break;
        }
        if x < t {
            lo = s;
        } else {
            hi = s;
        }
        s = (lo + hi) / 2.0;
    }
    sample(y1, y2, s)
}

/// CSS `ease`, the default timing of shadcn's `animate-in` / `animate-out`.
pub fn ease(t: f32) -> f32 {
    cubic_bezier(0.25, 0.1, 0.25, 1.0, t)
}

/// How long an overlay takes to animate in and out, and the curve it follows.
#[derive(Clone, Copy)]
pub struct Transition {
    /// How long the content takes to animate in.
    pub enter: Duration,
    /// How long the content takes to animate out; it stays mounted until it has.
    pub exit: Duration,
    /// The curve both follow.
    pub easing: fn(f32) -> f32,
}

impl Transition {
    /// shadcn's popover-style content: 150ms in and out with CSS `ease`.
    pub const POPOVER: Self = Self {
        enter: Duration::from_millis(150),
        exit: Duration::from_millis(150),
        easing: ease,
    };

    /// base-nova's popover and hover card content: `duration-100` in and out with CSS `ease`.
    pub const CONTENT: Self = Self {
        enter: Duration::from_millis(100),
        exit: Duration::from_millis(100),
        easing: ease,
    };
}

/// Time on GPUI's clock since the first call, for timing animations by hand. GPUI doesn't
/// export its `Instant`, so moments are kept as offsets from one reading.
pub fn animation_clock(cx: &App) -> Duration {
    type SinceEpoch = Box<dyn Fn(&App) -> Duration>;
    thread_local! {
        static SINCE_EPOCH: OnceCell<SinceEpoch> = const { OnceCell::new() };
    }
    SINCE_EPOCH.with(|cell| {
        let since = cell.get_or_init(|| {
            let epoch = cx.background_executor().now();
            Box::new(move |cx: &App| cx.background_executor().now().saturating_duration_since(epoch))
        });
        since(cx)
    })
}

/// An overlay's enter / exit transition, kept across frames (e.g. in keyed state) so content
/// stays mounted while it animates out, and picks up from where it is when interrupted.
#[derive(Clone, Copy, Default)]
pub struct Presence {
    open: bool,
    from: f32,
    since: Duration,
}

/// One frame of a [`Presence`].
#[derive(Clone, Copy)]
pub struct PresenceFrame {
    /// 0 fully hidden, 1 fully shown, eased.
    pub value: f32,
    /// Whether it is heading open (entering) rather than closed (exiting).
    pub opening: bool,
    /// Whether it is still moving; frames are requested until it settles.
    pub animating: bool,
}

impl PresenceFrame {
    /// Whether the content should be mounted this frame.
    pub fn visible(&self) -> bool {
        self.opening || self.animating
    }
}

impl Presence {
    fn value(&self, now: Duration, transition: Transition) -> f32 {
        let target = if self.open { 1.0 } else { 0.0 };
        let span = (target - self.from).abs();
        let duration = if self.open { transition.enter } else { transition.exit };
        // A transition interrupted part way only has the rest of the way to go.
        let duration = duration.as_secs_f32() * span;
        if span == 0.0 || duration <= 0.0 {
            return target;
        }
        let t = ((now.saturating_sub(self.since)).as_secs_f32() / duration).min(1.0);
        self.from + (target - self.from) * (transition.easing)(t)
    }

    /// Steers toward `open` and returns this frame's state, asking `window` for another frame
    /// while it moves. Honors [`App::reduce_motion`].
    pub fn update(&mut self, open: bool, transition: Transition, window: &Window, cx: &App) -> PresenceFrame {
        let now = animation_clock(cx);
        if open != self.open {
            self.from = self.value(now, transition);
            self.open = open;
            self.since = now;
        }
        if cx.reduce_motion() {
            self.from = if open { 1.0 } else { 0.0 };
        }
        let value = self.value(now, transition);
        let animating = value != if open { 1.0 } else { 0.0 };
        if animating {
            window.request_animation_frame();
        }
        PresenceFrame {
            value,
            opening: open,
            animating,
        }
    }
}

/// shadcn's popover-style motion: `fade-in-0 zoom-in-95 slide-in-from-<trigger side>-2` while
/// opening, `fade-out-0 zoom-out-95` while closing. `side` is where the content sits relative
/// to its trigger; `slide` is how far it travels in (use [`SLIDE_IN`], or `px(0.0)` for none).
pub fn animate_overlay<E: Styled>(element: E, side: Side, frame: PresenceFrame, slide: Pixels) -> E {
    let distance = if frame.opening { slide.max(ZOOM_SHIFT) } else { ZOOM_SHIFT } * (1.0 - frame.value);
    let element = element.opacity(frame.value.clamp(0.0, 1.0));
    match side {
        Side::Bottom => element.top(-distance),
        Side::Top => element.top(distance),
        Side::Right => element.left(-distance),
        Side::Left => element.left(distance),
    }
}

type OpenChangeHandler = Rc<dyn Fn(&bool, &mut Window, &mut App) + 'static>;

/// Floating content anchored to a trigger. The parent view owns `open`; clicking the trigger,
/// clicking outside, or pressing Escape asks it to change through `on_open_change`.
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    open: bool,
    trigger: Option<AnyElement>,
    children: Vec<AnyElement>,
    side: Side,
    align: Align,
    width: Pixels,
    padded: bool,
    full_width: bool,
    initial_focus: Option<FocusHandle>,
    on_open_change: Option<OpenChangeHandler>,
}

/// GPUI only knows where the trigger is after layout, so its bounds from the last frame are kept
/// to attach the content. The focus handle has to outlive a frame for Escape to reach the content.
struct PopoverState {
    trigger_bounds: Option<Bounds<Pixels>>,
    focus: FocusHandle,
    was_open: bool,
    presence: Presence,
    /// Whether the content was mounted last frame.
    visible: bool,
    /// The window size and time when the content last opened, while it waits for a host to
    /// grow the frame.
    opened: Option<(Size<Pixels>, Duration)>,
}

/// How long opening content waits for a host to grow the frame before showing anyway.
const HOST_WAIT: Duration = Duration::from_millis(150);

impl Popover {
    pub fn new(id: impl Into<ElementId>, open: bool) -> Self {
        Self {
            id: id.into(),
            open,
            trigger: None,
            children: Vec::new(),
            side: Side::default(),
            align: Align::default(),
            width: px(288.0),
            padded: true,
            full_width: false,
            initial_focus: None,
            on_open_change: None,
        }
    }

    /// The element that toggles the popover when clicked.
    pub fn trigger(mut self, trigger: impl IntoElement) -> Self {
        self.trigger = Some(trigger.into_any_element());
        self
    }

    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }

    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    pub fn width(mut self, width: impl Into<Pixels>) -> Self {
        self.width = width.into();
        self
    }

    /// Stretches the trigger to the popover's full width, for a trigger that should fill its
    /// row, such as a switcher in a sidebar.
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    /// Focuses this element, such as the first input of a form, when the popover opens, as
    /// Base UI focuses the first tabbable element. Without it the content itself takes focus.
    pub fn initial_focus(mut self, handle: FocusHandle) -> Self {
        self.initial_focus = Some(handle);
        self
    }

    /// Menus draw their own row padding, so they turn off the content's padding and the 10px
    /// gap it puts between children.
    pub fn padded(mut self, padded: bool) -> Self {
        self.padded = padded;
        self
    }

    /// Receives the *next* open value.
    pub fn on_open_change(
        mut self,
        handler: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for Popover {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = self.open;
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| PopoverState {
            trigger_bounds: None,
            focus: cx.focus_handle(),
            was_open: false,
            presence: Presence::default(),
            visible: false,
            opened: None,
        });
        let (trigger_bounds, focus, just_opened, frame, marked) = state.update(cx, |state, cx| {
            let just_opened = open && !state.was_open;
            state.was_open = open;

            // As with the hover card: a host that shows the view in a smaller frame, like the
            // docs previews, grows the frame to the page while an overlay is up. Placed before
            // that, the content would flip away from the small frame's edge and then jump back,
            // so opening content waits, unplaced, until the window has grown (or briefly, in
            // case it never does).
            let hosted = cx.has_global::<OverlayHost>();
            let now = animation_clock(cx);
            let viewport = window.viewport_size();
            if !open {
                state.opened = None;
            } else if state.opened.is_none() && !state.visible {
                state.opened = Some((viewport, now));
            }
            let waiting = open
                && hosted
                && state.opened.is_some_and(|(size, at)| size == viewport && now.saturating_sub(at) < HOST_WAIT);
            if !waiting {
                state.opened = None;
            } else {
                window.request_animation_frame();
            }

            let frame = state.presence.update(open && !waiting, Transition::CONTENT, window, cx);
            state.visible = frame.visible();
            // Counts as an overlay while waiting too, since that is what grows the frame.
            let marked = state.trigger_bounds.is_some() && (frame.visible() || waiting);
            (state.trigger_bounds, state.focus.clone(), just_opened, frame, marked)
        });
        if marked {
            crate::theme::mark_overlay(cx);
        }
        if just_opened {
            focus_when_mounted(self.initial_focus.clone().unwrap_or_else(|| focus.clone()), window);
        }

        let theme = cx.theme();
        let on_open_change = self.on_open_change;

        let trigger = self.trigger.map(|trigger| {
            let handler = on_open_change.clone();
            div()
                .id("popover-trigger")
                .when(self.full_width, |this| this.flex_1().min_w_0())
                .when_some(handler, |this, handler| {
                    this.on_click(move |_, window, cx| handler(&!open, window, cx))
                })
                .child(trigger)
        });

        let side = self.side;
        let content = trigger_bounds.filter(|_| frame.visible()).map(|bounds| {
            let (anchor, corner, offset) = placement(self.side, self.align);
            let close = on_open_change.clone();
            let escape = on_open_change.clone();
            // Content animating out no longer blocks the page or answers to the pointer.
            let panel = ui_font(div())
                .when(open, |this| this.occlude())
                .track_focus(&focus)
                .w(self.width)
                .rounded(theme.radius_lg())
                .bg(theme.card)
                .text_color(theme.card_foreground)
                .text_sm()
                .shadow(fade_shadow(content_shadow(theme), frame.value))
                .when(self.padded, |this| {
                    this.flex().flex_col().gap(px(10.0)).p(px(10.0)).line_height(px(20.0))
                })
                // Mousedown on the trigger is left to its click handler, or it would close
                // here and reopen on mouseup.
                .when(open, |this| {
                    this.on_mouse_down_out(move |event, window, cx| {
                        if !bounds.contains(&event.position) {
                            if let Some(close) = &close {
                                close(&false, window, cx);
                            }
                        }
                    })
                    .on_key_down(move |event, window, cx| {
                        if event.keystroke.key == "escape" {
                            if let Some(escape) = &escape {
                                escape(&false, window, cx);
                            }
                            cx.stop_propagation();
                        }
                    })
                })
                .children(self.children);
            let panel = animate_overlay(panel, side, frame, SLIDE_IN);
            deferred(
                anchored()
                    .attach(bounds, corner)
                    .anchor(anchor)
                    .offset(offset)
                    .snap_to_window_with_margin(WINDOW_MARGIN)
                    .child(panel),
            )
            .with_priority(1)
        });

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
            .children(trigger)
            .children(content)
    }
}

/// The title and description at the top of a popover, like shadcn's `PopoverHeader`.
#[derive(IntoElement, Default)]
pub struct PopoverHeader {
    children: Vec<AnyElement>,
}

impl PopoverHeader {
    pub fn new() -> Self {
        Self::default()
    }
}

impl ParentElement for PopoverHeader {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for PopoverHeader {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        div().flex().flex_col().gap_0p5().text_sm().children(self.children)
    }
}

/// A popover's heading, in medium weight.
#[derive(IntoElement)]
pub struct PopoverTitle {
    text: SharedString,
}

impl PopoverTitle {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self { text: text.into() }
    }
}

impl RenderOnce for PopoverTitle {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        div().font_weight(FontWeight::MEDIUM).child(self.text)
    }
}

/// Supporting text under a popover's title, in the muted color.
#[derive(IntoElement)]
pub struct PopoverDescription {
    text: SharedString,
}

impl PopoverDescription {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self { text: text.into() }
    }
}

impl RenderOnce for PopoverDescription {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        div().text_color(cx.theme().muted_foreground).child(self.text)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Styled, div};

    #[test]
    fn overlays_start_in_the_ui_font() {
        // Even under a parent set in the code font (the status bar once was).
        let mut surface = super::ui_font(div().font_family("JetBrains Mono"));
        let family = surface.text_style().font_family.clone();
        assert_eq!(family.as_deref(), Some(crate::tokens::fonts::SANS));
        // Every overlay root goes through it.
        for (name, source) in [
            ("popover", include_str!("popover.rs")),
            ("dropdown_menu", include_str!("dropdown_menu.rs")),
            ("tooltip", include_str!("tooltip.rs")),
            ("dialog", include_str!("dialog.rs")),
        ] {
            assert!(source.contains(concat!("ui_font", "(div())")), "{name} draws an overlay without ui_font");
        }
    }
}
