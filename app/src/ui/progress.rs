use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};

use gpui::{
    div, prelude::*, px, relative, Animation, AnimationExt, App, ElementId, FontWeight,
    SharedString, Window,
};

use crate::theme::ActiveTheme;
use crate::ui::popover::cubic_bezier;

/// shadcn's `transition-all`: 150ms on Tailwind's default curve, cubic-bezier(0.4, 0, 0.2, 1).
const FILL: Duration = Duration::from_millis(150);

/// Where an animated bar is heading and where its current run started.
struct Fill {
    from: f32,
    to: f32,
    /// Bumped on every new value so the animation restarts.
    run: usize,
    /// The width last drawn, so a value that changes mid-run starts from where the bar is.
    shown: Rc<Cell<f32>>,
}

/// A horizontal progress bar. `value` is a percentage from 0 to 100; anything outside is clamped.
#[derive(IntoElement)]
pub struct Progress {
    id: Option<ElementId>,
    value: f32,
    label: Option<SharedString>,
    show_value: bool,
}

impl Progress {
    pub fn new(value: f32) -> Self {
        Self {
            id: None,
            value,
            label: None,
            show_value: false,
        }
    }

    /// Animates the bar to each new value, like shadcn's `transition-all`, instead of
    /// redrawing it at the new width. The id keeps the animation's state between renders, so
    /// it must be unique among the bars on screen. Without one the bar snaps.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// A caption above the bar, at its left, such as "Upload progress".
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Shows the value as a whole percentage above the bar, at its right.
    pub fn show_value(mut self, show_value: bool) -> Self {
        self.show_value = show_value;
        self
    }
}

impl RenderOnce for Progress {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        // NaN would otherwise survive `clamp` and reach layout.
        let fraction = if self.value.is_nan() { 0.0 } else { (self.value / 100.0).clamp(0.0, 1.0) };

        // The track clips its indicator to its rounded ends in CSS, so the indicator shows a square
        // right edge until it is full. GPUI doesn't clip to rounded corners, so round the left
        // end here, and the right end only once the bar is full.
        let fill = div()
            .absolute()
            .left_0()
            .top_0()
            .bottom_0()
            .rounded_l_full()
            .when(fraction >= 1.0, |this| this.rounded_r_full())
            .bg(theme.primary);
        // A freshly mounted bar starts at its value, so it doesn't fill up on first paint.
        let fill = match self.id {
            Some(id) => {
                let key = ElementId::NamedChild(Arc::new(id.clone()), "fill".into());
                let state = window.use_keyed_state(key, cx, move |_, _| Fill {
                    from: fraction,
                    to: fraction,
                    run: 0,
                    shown: Rc::new(Cell::new(fraction)),
                });
                if state.read(cx).to != fraction {
                    state.update(cx, |fill, _| {
                        fill.from = fill.shown.get();
                        fill.to = fraction;
                        fill.run += 1;
                    });
                }
                let (from, to, run, shown) = {
                    let fill = state.read(cx);
                    (fill.from, fill.to, fill.run, fill.shown.clone())
                };
                fill.with_animation(
                    ElementId::NamedChild(Arc::new(id), format!("fill-{run}").into()),
                    Animation::new(FILL).with_easing(|t| cubic_bezier(0.4, 0.0, 0.2, 1.0, t)),
                    move |this, t| {
                        let width = from + (to - from) * t;
                        shown.set(width);
                        this.w(relative(width.clamp(0.0, 1.0)))
                    },
                )
                .into_any_element()
            }
            None => fill.w(relative(fraction)).into_any_element(),
        };

        // nova: a 4px `bg-muted` track.
        let bar = div()
            .relative()
            .w_full()
            .h(px(4.0))
            .rounded_full()
            .overflow_hidden()
            .bg(theme.muted)
            .child(fill);

        if self.label.is_none() && !self.show_value {
            return bar.into_any_element();
        }

        let percent = format!("{}%", (fraction * 100.0).round());
        // shadcn wraps the label, the value (`ml-auto`) and the full-width track with `gap-3`.
        div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .text_sm()
                    .line_height(px(20.0))
                    .when_some(self.label, |this, label| {
                        this.child(div().font_weight(FontWeight::MEDIUM).child(label))
                    })
                    .when(self.show_value, |this| {
                        this.child(div().ml_auto().text_color(theme.muted_foreground).child(percent))
                    }),
            )
            .child(bar)
            .into_any_element()
    }
}
