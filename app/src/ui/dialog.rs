use std::{cell::OnceCell, rc::Rc, time::Duration};

use gpui::{
    anchored, canvas, deferred, div, point, prelude::*, px, AnyElement, App, BoxShadow,
    DispatchPhase, ElementId, FocusHandle, FontWeight, Hsla, MouseButton, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, SharedString, Size, Window,
};

use crate::icons::{icon, X};
use crate::theme::ActiveTheme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};

type OpenChangeHandler = Rc<dyn Fn(&bool, &mut Window, &mut App) + 'static>;

/// CSS `cubic-bezier(x1, y1, x2, y2)` at time `t`.
pub(crate) fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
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
fn ease(t: f32) -> f32 {
    cubic_bezier(0.25, 0.1, 0.25, 1.0, t)
}

/// Tailwind's `ease-in-out`, which shadcn's sheet uses.
fn tailwind_ease_in_out(t: f32) -> f32 {
    cubic_bezier(0.4, 0.0, 0.2, 1.0, t)
}

/// The drawer panel's `ease-[cubic-bezier(0.22,1,0.36,1)]`.
pub(crate) fn drawer_ease(t: f32) -> f32 {
    cubic_bezier(0.22, 1.0, 0.36, 1.0, t)
}

/// The drawer backdrop's `ease-[cubic-bezier(0.32,0.72,0,1)]`.
fn drawer_scrim_ease(t: f32) -> f32 {
    cubic_bezier(0.32, 0.72, 0.0, 1.0, t)
}

/// How a [`Modal`]'s panel moves while it animates in and out.
#[derive(Clone, Copy)]
pub enum ModalMotion {
    /// Fades in while growing from 95%, like `fade-in-0 zoom-in-95`.
    Zoom,
    /// Fades in while moving this far in from its edge, like the sheet's `translate-x-[2.5rem]`.
    Shift(Pixels),
    /// Moves in from fully off screen without fading: the panel's own size plus this much.
    Slide(Pixels),
}

/// How a [`Modal`]'s panel and scrim animate in and out.
#[derive(Clone, Copy)]
pub struct ModalTransition {
    /// How long the panel takes to animate in.
    pub enter: Duration,
    /// How long the panel takes to animate out; the modal stays mounted until it has.
    pub exit: Duration,
    /// How long the scrim takes to fade in.
    pub scrim_enter: Duration,
    /// How long the scrim takes to fade out.
    pub scrim_exit: Duration,
    /// The panel's curve.
    pub easing: fn(f32) -> f32,
    /// The scrim's curve.
    pub scrim_easing: fn(f32) -> f32,
    pub motion: ModalMotion,
}

impl ModalTransition {
    /// shadcn's dialog: `fade-in-0 zoom-in-95` / `fade-out-0 zoom-out-95`, `duration-100`, for the
    /// panel and the backdrop alike.
    pub const DIALOG: Self = Self {
        enter: Duration::from_millis(100),
        exit: Duration::from_millis(100),
        scrim_enter: Duration::from_millis(100),
        scrim_exit: Duration::from_millis(100),
        easing: ease,
        scrim_easing: ease,
        motion: ModalMotion::Zoom,
    };
    /// shadcn's new-york-v4 dialog: the same fade and zoom over `duration-200`.
    pub const DIALOG_NEW_YORK: Self = Self {
        enter: Duration::from_millis(200),
        exit: Duration::from_millis(200),
        scrim_enter: Duration::from_millis(200),
        scrim_exit: Duration::from_millis(200),
        easing: ease,
        scrim_easing: ease,
        motion: ModalMotion::Zoom,
    };
    /// shadcn's sheet: fades and moves 2.5rem from its side over 200ms, the backdrop over 150ms,
    /// both `ease-in-out`.
    pub const SHEET: Self = Self {
        enter: Duration::from_millis(200),
        exit: Duration::from_millis(200),
        scrim_enter: Duration::from_millis(150),
        scrim_exit: Duration::from_millis(150),
        easing: tailwind_ease_in_out,
        scrim_easing: tailwind_ease_in_out,
        motion: ModalMotion::Shift(px(40.0)),
    };
    /// shadcn's (Base UI) drawer: slides its whole size plus 2px, 450ms in and 400ms out, with
    /// the backdrop on its own curve.
    pub const DRAWER: Self = Self {
        enter: Duration::from_millis(450),
        exit: Duration::from_millis(400),
        scrim_enter: Duration::from_millis(450),
        scrim_exit: Duration::from_millis(400),
        easing: drawer_ease,
        scrim_easing: drawer_scrim_ease,
        motion: ModalMotion::Slide(px(2.0)),
    };
}

/// Time on GPUI's clock since the first call. GPUI doesn't export its `Instant`, so moments are
/// kept as offsets from one reading.
pub(crate) fn clock(cx: &App) -> Duration {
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

/// One eased 0..1 value heading toward open or closed. An interrupted run continues from
/// where it is instead of jumping.
#[derive(Clone, Copy, Default)]
pub(crate) struct Presence {
    open: bool,
    from: f32,
    since: Duration,
}

impl Presence {
    fn value(&self, now: Duration, duration: Duration, easing: fn(f32) -> f32) -> f32 {
        let target = if self.open { 1.0 } else { 0.0 };
        let span = (target - self.from).abs();
        let duration = duration.as_secs_f32() * span;
        if span == 0.0 || duration <= 0.0 {
            return target;
        }
        let t = (now.saturating_sub(self.since).as_secs_f32() / duration).min(1.0);
        self.from + (target - self.from) * easing(t)
    }

    /// Returns the value now and whether it is still moving.
    pub(crate) fn update(
        &mut self,
        open: bool,
        enter: Duration,
        exit: Duration,
        easing: fn(f32) -> f32,
        cx: &App,
    ) -> (f32, bool) {
        let now = clock(cx);
        let duration = |open| if open { enter } else { exit };
        if open != self.open {
            self.from = self.value(now, duration(self.open), easing);
            self.open = open;
            self.since = now;
        }
        if cx.reduce_motion() {
            self.from = if open { 1.0 } else { 0.0 };
        }
        let value = self.value(now, duration(open), easing);
        (value, value != if open { 1.0 } else { 0.0 })
    }
}

/// Where a [`Modal`] puts its panel inside the window.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum ModalPlacement {
    #[default]
    Center,
    Top,
    Bottom,
    Left,
    Right,
}

/// The modal layer shared by dialog, alert dialog, sheet and drawer: a scrim over the whole
/// window, a panel that takes keyboard focus, and Escape / outside-click dismissal.
/// The parent owns `open`; the layer only asks to close through `on_open_change(false)`.
#[derive(IntoElement)]
pub struct Modal {
    id: ElementId,
    open: bool,
    trigger: Option<AnyElement>,
    panel: Option<AnyElement>,
    placement: ModalPlacement,
    close_on_outside_click: bool,
    modal: bool,
    transition: Option<ModalTransition>,
    scrim_color: Hsla,
    initial_focus: Option<FocusHandle>,
    swipe: Option<(Vec<Pixels>, Pixels)>,
    on_open_change: Option<OpenChangeHandler>,
}

/// Base UI's drawer gesture constants (DrawerViewport / useSwipeDismiss).
const SWIPE_SLOP: f32 = 6.0;
const FAST_SWIPE_VELOCITY: f32 = 0.5;
const SNAP_VELOCITY_MULTIPLIER: f32 = 300.0;
const MAX_SNAP_VELOCITY: f32 = 4.0;
const MIN_VELOCITY_MS: f32 = 50.0;
const MIN_RELEASE_VELOCITY: f32 = 0.2;
const MAX_RELEASE_VELOCITY: f32 = 4.0;
const MIN_RELEASE_MS: f32 = 80.0;
const MAX_RELEASE_MS: f32 = 360.0;
const MIN_RELEASE_SCALE: f32 = 0.1;
/// Base UI's release-velocity sampling: the speed between the last two moves, over at least
/// 4ms, read at release only if the last move was within 80ms; moves under 1px don't count.
const MIN_SAMPLE_MS: f32 = 4.0;
const MAX_SAMPLE_AGE_MS: f32 = 80.0;
const MIN_SAMPLE_DISTANCE: f32 = 1.0;

/// Base UI's `--drawer-swipe-strength`: how much of the exit duration a swipe-dismiss takes.
/// The time to cover the remaining distance at the release speed, clamped to 80..360ms, maps
/// onto 0.1..1; a release slower than 0.2 px/ms keeps the full duration.
fn swipe_release_scale(remaining: Pixels, velocity: f32) -> f32 {
    if remaining <= px(0.0) || velocity <= MIN_RELEASE_VELOCITY {
        return 1.0;
    }
    let velocity = velocity.clamp(MIN_RELEASE_VELOCITY, MAX_RELEASE_VELOCITY);
    let ms = (remaining.as_f32() / velocity).clamp(MIN_RELEASE_MS, MAX_RELEASE_MS);
    MIN_RELEASE_SCALE + (ms - MIN_RELEASE_MS) / (MAX_RELEASE_MS - MIN_RELEASE_MS) * (1.0 - MIN_RELEASE_SCALE)
}

/// A press on a swipeable panel, which becomes a drag once it moves past the slop.
struct Drag {
    start: Point<Pixels>,
    /// The panel's offset when the press began.
    start_offset: Pixels,
    active: bool,
    /// When the press began, for the gesture's velocity.
    pressed_at: Duration,
    /// The last moving sample (offset, time) and the velocity into it, for the release speed.
    last_sample: Option<(f32, Duration)>,
    last_velocity: f32,
    /// Whether the previous sample was stationary; the first stationary move is skipped.
    stationary: bool,
}

impl Drag {
    /// Base UI's `recordDragSample`.
    fn record(&mut self, offset: f32, now: Duration) {
        if let Some((last, at)) = self.last_sample {
            if now <= at {
                return;
            }
            let stationary = (offset - last).abs() < MIN_SAMPLE_DISTANCE;
            let skip = stationary && !self.stationary;
            self.stationary = stationary;
            if skip {
                return;
            }
            let ms = (now.saturating_sub(at).as_secs_f32() * 1000.0).max(MIN_SAMPLE_MS);
            self.last_velocity = (offset - last) / ms;
        }
        self.last_sample = Some((offset, now));
    }

    /// The speed at release, toward the edge: from the last sample if it is recent, else zero.
    fn release_velocity(&self, offset: f32, now: Duration) -> f32 {
        let Some((last, at)) = self.last_sample else { return self.last_velocity };
        let age = now.saturating_sub(at).as_secs_f32() * 1000.0;
        if age > MAX_SAMPLE_AGE_MS {
            return 0.0;
        }
        let delta = offset - last;
        if delta.abs() >= MIN_SAMPLE_DISTANCE {
            delta / age.max(MIN_SAMPLE_MS)
        } else {
            self.last_velocity
        }
    }
}

/// The panel's offset easing toward a resting place after a release.
#[derive(Clone, Copy)]
struct Settle {
    from: Pixels,
    to: Pixels,
    since: Duration,
}

/// The focus handle has to live across frames: Escape only reaches the focused element's path.
/// The transitions keep the layer mounted while it animates out, and the panel's measured size
/// sets how far an edge panel slides.
struct ModalState {
    focus: FocusHandle,
    was_open: bool,
    panel: Presence,
    scrim: Presence,
    panel_size: Option<Size<Pixels>>,
    /// How far a swipeable panel sits from its open position, toward its edge.
    offset: Pixels,
    settle: Option<Settle>,
    drag: Option<Drag>,
    /// The resting snap point, an index into the swipe offsets.
    snap: usize,
    /// After a swipe-dismiss, the share of the exit duration the close takes.
    exit_scale: f32,
}

impl ModalState {
    /// The offset now, following a settle animation if one is running.
    fn offset_now(&self, now: Duration, transition: &ModalTransition) -> (Pixels, bool) {
        match self.settle {
            Some(settle) if self.drag.as_ref().is_none_or(|drag| !drag.active) => {
                let duration = transition.enter.as_secs_f32();
                let t = if duration > 0.0 {
                    (now.saturating_sub(settle.since).as_secs_f32() / duration).min(1.0)
                } else {
                    1.0
                };
                let value = settle.from + (settle.to - settle.from) * (transition.easing)(t);
                (value, t < 1.0)
            }
            _ => (self.offset, false),
        }
    }
}

impl Modal {
    pub fn new(id: impl Into<ElementId>, open: bool) -> Self {
        Self {
            id: id.into(),
            open,
            trigger: None,
            panel: None,
            placement: ModalPlacement::default(),
            close_on_outside_click: true,
            modal: true,
            transition: None,
            // shadcn's `bg-black/10` in both themes. Its `backdrop-blur-xs` has no GPUI
            // counterpart, so the page behind stays sharp.
            scrim_color: gpui::black().opacity(0.1),
            initial_focus: None,
            swipe: None,
            on_open_change: None,
        }
    }

    /// Clicking this element asks the parent to open the modal.
    pub fn trigger(mut self, trigger: impl IntoElement) -> Self {
        self.trigger = Some(trigger.into_any_element());
        self
    }

    pub fn panel(mut self, panel: impl IntoElement) -> Self {
        self.panel = Some(panel.into_any_element());
        self
    }

    pub fn placement(mut self, placement: ModalPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// Alert dialogs turn this off so a stray click can't dismiss a required decision.
    pub fn close_on_outside_click(mut self, close: bool) -> Self {
        self.close_on_outside_click = close;
        self
    }

    /// `false` drops the scrim so the page behind stays visible and clickable while the panel is
    /// open. A click outside the panel still closes it unless `close_on_outside_click(false)`.
    pub fn modal(mut self, modal: bool) -> Self {
        self.modal = modal;
        self
    }

    /// How the panel animates in and out. Defaults to [`ModalTransition::DIALOG`] for a
    /// centered panel (fade + zoom) and [`ModalTransition::SHEET`] for one on an edge (slide).
    /// Keep passing the panel while `open` is false so it can animate out.
    pub fn transition(mut self, transition: ModalTransition) -> Self {
        self.transition = Some(transition);
        self
    }

    /// The color dimming the page behind a modal panel; black at 10% by default.
    pub fn scrim_color(mut self, color: Hsla) -> Self {
        self.scrim_color = color;
        self
    }

    /// Focuses this handle, such as a form's first input, when the modal opens, instead of the
    /// panel itself.
    pub fn initial_focus(mut self, handle: FocusHandle) -> Self {
        self.initial_focus = Some(handle);
        self
    }

    /// Lets an edge panel be dragged toward its edge and dismissed by a swipe past half its size
    /// or a fast flick, springing back otherwise, as Base UI's drawer does. `snap_offsets` are
    /// resting places measured from the fully open position toward the edge (the first is
    /// where it opens); empty means only fully open. `inset` is any margin the panel keeps from
    /// the window on each side, which doesn't count toward its size.
    pub fn swipe_to_dismiss(mut self, snap_offsets: Vec<Pixels>, inset: Pixels) -> Self {
        self.swipe = Some((snap_offsets, inset));
        self
    }

    pub fn on_open_change(
        mut self,
        handler: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }
}

/// How far `position` has moved toward the panel's edge from `start`.
fn toward_edge(placement: ModalPlacement, start: Point<Pixels>, position: Point<Pixels>) -> (f32, f32) {
    let (dx, dy) = ((position.x - start.x).as_f32(), (position.y - start.y).as_f32());
    match placement {
        ModalPlacement::Bottom => (dy, dx),
        ModalPlacement::Top => (-dy, dx),
        ModalPlacement::Right => (dx, dy),
        _ => (-dx, dy),
    }
}

impl RenderOnce for Modal {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = self.open;
        let placement = self.placement;
        let transition = self.transition.unwrap_or(match placement {
            ModalPlacement::Center => ModalTransition::DIALOG,
            _ => ModalTransition::SHEET,
        });
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| ModalState {
            focus: cx.focus_handle(),
            was_open: false,
            panel: Presence::default(),
            scrim: Presence::default(),
            panel_size: None,
            offset: px(0.0),
            settle: None,
            drag: None,
            snap: 0,
            exit_scale: 1.0,
        });
        let swipe = self.swipe.clone();
        let (focus, just_opened, panel_t, scrim_t, mut animating, panel_size) = state.update(cx, |state, cx| {
            let just_opened = open && !state.was_open;
            state.was_open = open;
            if just_opened {
                // Each opening starts at the first snap point.
                state.snap = 0;
                state.drag = None;
                state.settle = None;
                state.exit_scale = 1.0;
                state.offset = swipe.as_ref().and_then(|(snaps, _)| snaps.first().copied()).unwrap_or(px(0.0));
            }
            let exit = transition.exit.mul_f32(state.exit_scale);
            let scrim_exit = transition.scrim_exit.mul_f32(state.exit_scale);
            let (panel_t, panel_moving) = state.panel.update(open, transition.enter, exit, transition.easing, cx);
            let (scrim_t, scrim_moving) =
                state.scrim.update(open, transition.scrim_enter, scrim_exit, transition.scrim_easing, cx);
            let animating = panel_moving || scrim_moving;
            (state.focus.clone(), just_opened, panel_t, scrim_t, animating, state.panel_size)
        });
        let (offset, settling) = state.read(cx).offset_now(clock(cx), &transition);
        animating |= settling;
        if animating && !cx.reduce_motion() {
            window.request_animation_frame();
        }
        if just_opened {
            // Deferred content joins the dispatch tree a frame late; Zed's modals wait two frames.
            let focus = self.initial_focus.clone().unwrap_or_else(|| focus.clone());
            window.on_next_frame(move |window, _| {
                window.on_next_frame(move |window, cx| window.focus(&focus, cx));
            });
        }

        let on_open_change = self.on_open_change;

        let trigger = self.trigger.map(|trigger| {
            let handler = on_open_change.clone();
            div()
                .id("modal-trigger")
                .when_some(handler, |this, handler| {
                    this.on_click(move |_, window, cx| handler(&true, window, cx))
                })
                .child(trigger)
        });

        // Still up while animating out, so the docs page keeps its overlay until the end.
        let showing = open || animating;
        if showing && self.panel.is_some() {
            crate::theme::mark_overlay(cx);
        }
        let layer = self.panel.filter(|_| showing).map(|panel| {
            // The layer is sized to the window rather than `size_full`: it renders wherever the
            // modal sits in the tree, which is usually inside a smaller, padded container.
            let viewport = window.viewport_size();
            let close_outside = on_open_change.clone().filter(|_| self.close_on_outside_click);
            let escape = on_open_change.clone();

            let swipeable = swipe.is_some() && placement != ModalPlacement::Center;
            let press = state.clone();
            let panel = crate::ui::popover::ui_font(div())
                .occlude()
                .track_focus(&focus)
                .when(swipeable, |this| {
                    this.on_mouse_down(MouseButton::Left, move |event, _, cx| {
                        press.update(cx, |state, cx| {
                            let now = clock(cx);
                            let (offset, _) = state.offset_now(now, &transition);
                            state.drag = Some(Drag {
                                start: event.position,
                                start_offset: offset,
                                active: false,
                                pressed_at: now,
                                last_sample: None,
                                last_velocity: 0.0,
                                stationary: false,
                            });
                        });
                    })
                })
                .on_mouse_down_out(move |_, window, cx| {
                    if let Some(close) = &close_outside {
                        close(&false, window, cx);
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
                .child(panel);

            // Until the panel has been measured, slide by the whole window: it starts off
            // screen either way.
            let size = panel_size.unwrap_or(viewport);
            let swipe_inset = swipe.as_ref().map_or(px(0.0), |(_, inset)| *inset);
            let extent = match placement {
                ModalPlacement::Left | ModalPlacement::Right => size.width,
                _ => size.height,
            } - swipe_inset * 2.0;
            let rest = 1.0 - panel_t;
            let fade = !matches!(transition.motion, ModalMotion::Slide(_));
            let panel = panel.when(fade, |this| this.opacity(panel_t.clamp(0.0, 1.0)));
            let panel = match (transition.motion, placement) {
                // GPUI can't scale an element, so zoom-95 is drawn as the travel of the panel's
                // top edge (2.5% of its height) along with the fade.
                (ModalMotion::Zoom, _) | (_, ModalPlacement::Center) => {
                    panel.top(size.height * 0.025 * rest)
                }
                (ModalMotion::Shift(by), placement) | (ModalMotion::Slide(by), placement) => {
                    // A dragged or snapped panel slides from where it rests rather than from
                    // fully open.
                    let along = |extent: Pixels| match transition.motion {
                        ModalMotion::Slide(_) => offset + (extent + by - offset) * rest,
                        _ => by * rest,
                    };
                    match placement {
                        ModalPlacement::Top => panel.top(-along(size.height)),
                        ModalPlacement::Bottom => panel.top(along(size.height)),
                        ModalPlacement::Left => panel.left(-along(size.width)),
                        _ => panel.left(along(size.width)),
                    }
                }
            };

            // Base UI fades the backdrop with the swipe; with snap points it stays at least half
            // strength and follows the progress between the outermost snaps.
            let swipe_fade = match swipe.as_ref().map(|(snaps, _)| snaps) {
                Some(snaps) if snaps.len() > 1 => {
                    let lo = snaps.iter().copied().fold(px(f32::MAX), |a, b| a.min(b));
                    let hi = snaps.iter().copied().fold(px(0.0), |a, b| a.max(b));
                    let progress = if hi > lo { ((offset - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 };
                    (1.0 - progress).max(0.5)
                }
                Some(snaps) if snaps.len() == 1 => 0.5,
                Some(_) if extent > px(0.0) => (1.0 - (offset / extent)).clamp(0.0, 1.0),
                _ => 1.0,
            };
            let scrim_color = self.scrim_color;
            let scrim = self.modal.then(|| {
                div()
                    .id("modal-scrim")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(scrim_color)
                    .opacity((scrim_t * swipe_fade).clamp(0.0, 1.0))
            });

            // Moves and the release are followed anywhere in the window, not just over the panel.
            let gestures = swipe.filter(|_| swipeable).map(|(snaps, _)| {
                let state = state.clone();
                let dismiss = on_open_change.clone();
                canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        let moves = state.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble {
                                return;
                            }
                            // A release outside the window never reaches us, so a move without the
                            // button held ends the drag instead of resuming it later.
                            if event.pressed_button != Some(MouseButton::Left) {
                                let now = clock(cx);
                                let stale = moves.update(cx, |state, _| {
                                    let Some(drag) = state.drag.take() else { return false };
                                    if drag.active {
                                        // Return to where the drag began rather than guess the release.
                                        let from = state.offset;
                                        state.settle = Some(Settle { from, to: drag.start_offset, since: now });
                                        state.offset = drag.start_offset;
                                    }
                                    drag.active
                                });
                                if stale {
                                    window.refresh();
                                }
                                return;
                            }
                            let now = clock(cx);
                            let moved = moves.update(cx, |state, _| {
                                let Some(drag) = state.drag.as_mut() else { return false };
                                let (along, across) = toward_edge(placement, drag.start, event.position);
                                if !drag.active {
                                    if along.abs() < SWIPE_SLOP || along.abs() < across.abs() {
                                        return false;
                                    }
                                    drag.active = true;
                                    state.settle = None;
                                }
                                // Past fully open the panel resists, as Base UI's square-root damping.
                                let raw = drag.start_offset.as_f32() + along;
                                let value = if raw < 0.0 { -(-raw).sqrt() } else { raw };
                                state.offset = px(value);
                                drag.record(value, now);
                                true
                            });
                            if moved {
                                window.refresh();
                            }
                        });
                        let releases = state.clone();
                        let dismiss = dismiss.clone();
                        let snaps = snaps.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
                                return;
                            }
                            let now = clock(cx);
                            let close = releases.update(cx, |state, _| {
                                let Some(drag) = state.drag.take().filter(|drag| drag.active) else {
                                    return false;
                                };
                                // How quickly a dismissal closes follows Base UI: the speed of the
                                // last move (falling back to the gesture's) over the distance left.
                                let release = drag.release_velocity(state.offset.as_f32(), now);
                                let close = move |state: &mut ModalState, velocity: f32| {
                                    let speed = if release.abs() > 0.0 { release } else { velocity };
                                    state.exit_scale = swipe_release_scale(extent - state.offset, speed);
                                    true
                                };
                                // Base UI's gesture velocity: px per ms toward the edge from the press
                                // to the release, over at least 50ms. Measured against the live page, it
                                // decides both the fast-swipe dismissal and how quickly that closes.
                                let elapsed = now.saturating_sub(drag.pressed_at).as_secs_f32() * 1000.0;
                                let velocity = (state.offset - drag.start_offset).as_f32() / elapsed.max(MIN_VELOCITY_MS);
                                let offset = state.offset;
                                let settle_to = |state: &mut ModalState, to: Pixels| {
                                    state.settle = Some(Settle { from: offset, to, since: now });
                                    state.offset = to;
                                };
                                if snaps.is_empty() {
                                    if offset > px(0.0)
                                        && (velocity >= FAST_SWIPE_VELOCITY || offset > (extent * 0.5).max(px(10.0)))
                                    {
                                        return close(state, velocity);
                                    }
                                    settle_to(state, px(0.0));
                                    return false;
                                }
                                let dragged = offset - drag.start_offset;
                                if velocity >= FAST_SWIPE_VELOCITY && dragged > px(0.0) {
                                    return close(state, velocity);
                                }
                                let fling = if velocity.abs() >= FAST_SWIPE_VELOCITY {
                                    velocity.clamp(-MAX_SNAP_VELOCITY, MAX_SNAP_VELOCITY) * SNAP_VELOCITY_MULTIPLIER
                                } else {
                                    0.0
                                };
                                let target = (offset + px(fling)).clamp(px(0.0), extent);
                                let (index, nearest) = snaps
                                    .iter()
                                    .copied()
                                    .enumerate()
                                    .min_by(|a, b| (a.1 - target).abs().as_f32().total_cmp(&(b.1 - target).abs().as_f32()))
                                    .unwrap_or((0, px(0.0)));
                                if (target - extent).abs() < (target - nearest).abs() {
                                    return close(state, velocity);
                                }
                                state.snap = index;
                                settle_to(state, nearest);
                                false
                            });
                            if close {
                                if let Some(dismiss) = &dismiss {
                                    dismiss(&false, window, cx);
                                }
                            }
                            window.refresh();
                        });
                    },
                )
                .absolute()
                .size_0()
            });

            let measure = state.clone();
            let layout = div()
                .relative()
                .flex()
                .w(viewport.width)
                .h(viewport.height)
                .on_children_prepainted(move |bounds, _, cx| {
                    // The panel is the last child, after the scrim.
                    let size = bounds.last().map(|bounds| bounds.size);
                    measure.update(cx, |state, _| state.panel_size = size);
                });
            let layout = match placement {
                ModalPlacement::Center => layout.items_center().justify_center().p_4(),
                ModalPlacement::Top => layout.flex_col().justify_start(),
                ModalPlacement::Bottom => layout.flex_col().justify_end(),
                ModalPlacement::Left => layout.justify_start(),
                ModalPlacement::Right => layout.justify_end(),
            };

            deferred(
                anchored()
                    .position(point(px(0.0), px(0.0)))
                    .child(layout.children(gestures).children(scrim).child(panel)),
            )
            .with_priority(2)
        });

        div().id(self.id).children(trigger).children(layer)
    }
}

/// The ghost "×" button (`icon-sm`) in a modal's top-right corner, 12px in from it as on a
/// sheet. See [`close_button_at`] for another inset.
pub fn close_button(
    id: impl Into<ElementId>,
    handler: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    close_button_at(id, px(12.0), handler, cx)
}

/// The modal close button, `inset` in from the top-right corner (a dialog uses 8px).
pub fn close_button_at(
    id: impl Into<ElementId>,
    inset: Pixels,
    handler: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    div().absolute().top(inset).right(inset).child(
        Button::new(id, "")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .icon_only()
            .leading(icon(X).text_color(theme.foreground))
            .on_click(move |_, window, cx| handler(window, cx)),
    )
}

/// new-york-v4's dialog close: a plain 16px "×" 16px in from the corner, at 70% opacity until
/// hovered, with `rounded-xs` corners. For a modal panel of your own, such as a block's.
pub fn close_button_new_york(
    id: impl Into<ElementId>,
    handler: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .id(id.into())
        .absolute()
        .top_4()
        .right_4()
        .flex()
        .rounded(px(2.0))
        .opacity(0.7)
        .hover(|style| style.opacity(1.0))
        .cursor_pointer()
        .child(icon(X).text_color(theme.foreground))
        .on_click(move |_, window, cx| handler(window, cx))
}

/// nova's `ring-1 ring-foreground/10`: a spread-only shadow, painted under the opaque panel.
pub(crate) fn panel_ring(cx: &App) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: cx.theme().foreground.opacity(0.1),
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(0.0),
        spread_radius: px(1.0),
        inset: false,
    }]
}

/// The muted band that closes a dialog or alert dialog: `bg-muted/50`, a top border and the
/// panel's bottom corners.
pub(crate) fn footer_band(cx: &App) -> gpui::Div {
    let theme = cx.theme();
    div()
        .flex()
        .gap_2()
        .p_4()
        .border_t_1()
        .border_color(theme.border)
        .bg(theme.muted.opacity(0.5))
        .rounded_b(theme.radius_xl())
}

/// How a [`Dialog`] looks.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum DialogStyle {
    /// shadcn's default (nova) dialog: 16px padding, 14px corners and a muted footer band.
    #[default]
    Nova,
    /// shadcn's Rhea dialog: 24px padding and gaps, 24px corners, a large shadow, a pill close
    /// button, a plain footer row and a darker backdrop.
    Rhea,
    /// shadcn's new-york-v4 dialog: a bordered 512px panel with `shadow-lg`, 8px corners
    /// (`rounded-lg`), 24px padding, 16px gaps, an 18px semibold title, the plain 70% "×", a
    /// black/50 backdrop and 200ms animations.
    NewYork,
}

/// A centered window over a dimmed page. The parent owns `open`.
#[derive(IntoElement)]
pub struct Dialog {
    id: ElementId,
    open: bool,
    trigger: Option<AnyElement>,
    title: Option<SharedString>,
    description: Option<SharedString>,
    children: Vec<AnyElement>,
    footer: Option<AnyElement>,
    footer_at_start: bool,
    width: Option<Pixels>,
    style: DialogStyle,
    initial_focus: Option<FocusHandle>,
    show_close_button: bool,
    on_open_change: Option<OpenChangeHandler>,
}

impl Dialog {
    pub fn new(id: impl Into<ElementId>, open: bool) -> Self {
        Self {
            id: id.into(),
            open,
            trigger: None,
            title: None,
            description: None,
            children: Vec::new(),
            footer: None,
            footer_at_start: false,
            width: None,
            style: DialogStyle::default(),
            initial_focus: None,
            show_close_button: true,
            on_open_change: None,
        }
    }

    /// Clicking this element asks the parent to open the dialog.
    pub fn trigger(mut self, trigger: impl IntoElement) -> Self {
        self.trigger = Some(trigger.into_any_element());
        self
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Actions in a muted band along the bottom, aligned to its end.
    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }

    /// Aligns the footer's actions to its start instead, like `sm:justify-start`.
    pub fn footer_at_start(mut self, at_start: bool) -> Self {
        self.footer_at_start = at_start;
        self
    }

    /// The panel's width: 384px (`sm:max-w-sm`) by default, 448px (`sm:max-w-md`) for Rhea.
    pub fn width(mut self, width: impl Into<Pixels>) -> Self {
        self.width = Some(width.into());
        self
    }

    pub fn style(mut self, style: DialogStyle) -> Self {
        self.style = style;
        self
    }

    /// Focuses this handle, such as a form's first input, when the dialog opens, as shadcn's
    /// dialog focuses its first field.
    pub fn initial_focus(mut self, handle: FocusHandle) -> Self {
        self.initial_focus = Some(handle);
        self
    }

    /// `false` hides the "×" in the top-right corner; the dialog then closes through Escape, an
    /// outside click, or a button of your own.
    pub fn show_close_button(mut self, show: bool) -> Self {
        self.show_close_button = show;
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

impl ParentElement for Dialog {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Dialog {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let rhea = self.style == DialogStyle::Rhea;
        let new_york = self.style == DialogStyle::NewYork;
        let dark = theme.background.l < 0.5;
        let has_header = self.title.is_some() || self.description.is_some();
        let on_open_change = self.on_open_change;
        let footer_at_start = self.footer_at_start;
        let width = self.width.unwrap_or(px(match self.style {
            DialogStyle::Nova => 384.0,
            DialogStyle::Rhea => 448.0,
            DialogStyle::NewYork => 512.0,
        }));
        let align = move |this: gpui::Div| if footer_at_start { this.justify_start() } else { this.justify_end() };

        let shadows = if rhea {
            // `ring-foreground/5` (10% in dark mode) and `shadow-xl`.
            let mut shadows = vec![BoxShadow {
                color: theme.foreground.opacity(if dark { 0.1 } else { 0.05 }),
                offset: point(px(0.0), px(0.0)),
                blur_radius: px(0.0),
                spread_radius: px(1.0),
                inset: false,
            }];
            shadows.extend([(20.0, 25.0, -5.0), (8.0, 10.0, -6.0)].map(|(y, blur, spread)| BoxShadow {
                color: gpui::black().opacity(0.1),
                offset: point(px(0.0), px(y)),
                blur_radius: px(blur),
                spread_radius: px(spread),
                inset: false,
            }));
            shadows
        } else if new_york {
            // `shadow-lg`.
            [(10.0, 15.0, -3.0), (4.0, 6.0, -4.0)]
                .map(|(y, blur, spread)| BoxShadow {
                    color: gpui::black().opacity(0.1),
                    offset: point(px(0.0), px(y)),
                    blur_radius: px(blur),
                    spread_radius: px(spread),
                    inset: false,
                })
                .to_vec()
        } else {
            panel_ring(cx)
        };

        let header = has_header.then(|| {
            div()
                .flex()
                .flex_col()
                .gap(if rhea { px(6.0) } else { px(8.0) })
                .when_some(self.title, |this, title| {
                    this.child(if new_york {
                        div().text_lg().line_height(px(18.0)).font_weight(FontWeight::SEMIBOLD).child(title)
                    } else {
                        div().text_base().line_height(px(16.0)).font_weight(FontWeight::MEDIUM).child(title)
                    })
                })
                .when_some(self.description, |this, description| {
                    this.child(
                        div()
                            .text_sm()
                            .line_height(px(20.0))
                            .text_color(theme.muted_foreground)
                            .child(description),
                    )
                })
        });

        let close = on_open_change.clone();
        let close_handler = move |window: &mut Window, cx: &mut App| {
            if let Some(close) = &close {
                close(&false, window, cx);
            }
        };
        let panel = div()
            .relative()
            .flex()
            .flex_col()
            .w(width)
            .bg(if new_york { theme.background } else { theme.card })
            .text_color(theme.foreground)
            .text_sm()
            .shadow(shadows)
            .map(|this| {
                if new_york {
                    this.rounded(theme.radius_lg())
                        .border_1()
                        .border_color(theme.border)
                        .p_6()
                        .gap_4()
                        .children(header)
                        .children(self.children)
                        .when_some(self.footer, |this, footer| {
                            this.child(align(div().flex().gap_2()).child(footer))
                        })
                } else if rhea {
                    // Rhea: everything in one padded column, the footer a plain row.
                    this.rounded(theme.radius_4xl().min(px(24.0)))
                        .p_6()
                        .gap_6()
                        .children(header)
                        .children(self.children)
                        .when_some(self.footer, |this, footer| {
                            this.child(align(div().flex().gap_2()).child(footer))
                        })
                } else {
                    this.rounded(theme.radius_xl())
                        .child(div().flex().flex_col().gap_4().p_4().children(header).children(self.children))
                        .when_some(self.footer, |this, footer| {
                            this.child(align(footer_band(cx)).child(footer))
                        })
                }
            })
            .when(self.show_close_button, |this| {
                if new_york {
                    this.child(close_button_new_york("dialog-close", close_handler, cx))
                } else if rhea {
                    // `top-4 right-4 bg-secondary` on a pill.
                    this.child(
                        div().absolute().top_4().right_4().child(
                            Button::new("dialog-close", "")
                                .variant(ButtonVariant::Secondary)
                                .size(ButtonSize::Sm)
                                .icon_only()
                                .rounded_full()
                                .leading(icon(X).text_color(theme.secondary_foreground))
                                .on_click(move |_, window, cx| close_handler(window, cx)),
                        ),
                    )
                } else {
                    this.child(close_button_at("dialog-close", px(8.0), close_handler, cx))
                }
            });

        Modal::new(self.id, self.open)
            .when(rhea, |this| this.scrim_color(gpui::black().opacity(0.3)))
            .when(new_york, |this| {
                this.scrim_color(gpui::black().opacity(0.5)).transition(ModalTransition::DIALOG_NEW_YORK)
            })
            .when_some(self.initial_focus, |this, focus| this.initial_focus(focus))
            .when_some(self.trigger, |this, trigger| this.trigger(trigger))
            .when_some(on_open_change, |this, handler| {
                this.on_open_change(move |open, window, cx| handler(open, window, cx))
            })
            .panel(panel)
    }
}
