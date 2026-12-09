//! Waiting for a result (a generated worker, a workflow draft, a dry run): placeholders shaped
//! like what comes, with a slow shimmer, then the result fading in over where they were.
//!
//! Under Reduce Motion the placeholders hold still and the result is simply there.

use gpui::{AnimationExt, AnyElement, App, IntoElement, ParentElement, Styled, div, px, relative};

use crate::shell::atoms::changes::{self, paced};
use crate::tokens::brand;
use crate::ui::motion;

/// One loop of the shimmer, at most the lead's 1.2s: the confirmation hold.
const LOOP: std::time::Duration = changes::HOLD;

/// A placeholder: bars of `(width as a share of the column, height)`, `gap` px apart, pulsing
/// slowly (still under Reduce Motion). `key` names it, so its shimmer keeps going over redraws.
pub(crate) fn placeholder(key: &str, bars: &[(f32, f32)], gap: f32, cx: &App) -> AnyElement {
    let column = div().flex().flex_col().gap(px(gap)).children(
        bars.iter().map(|(width, height)| div().w(relative(*width)).h(px(*height)).rounded(px(4.0)).bg(brand::idle().opacity(0.3))),
    );
    if motion::reduced(cx) {
        return column.opacity(0.7).into_any_element();
    }
    column
        .with_animation(format!("placeholder-{key}"), gpui::Animation::new(paced(LOOP)).repeat(), |this, t| this.opacity(shimmer(t)))
        .into_any_element()
}

/// The shimmer's opacity `t` into a loop: up and back down once, never off.
fn shimmer(t: f32) -> f32 {
    0.55 + 0.4 * (std::f32::consts::PI * t).sin()
}

/// What shows for `key`: its placeholder while `busy`, its result after. When the wait ended
/// just now (`busy` went false) the result fades in where the placeholder was; any other time
/// it is simply there.
pub(crate) fn settled(key: &str, busy: bool, content: impl IntoElement, cx: &App) -> AnyElement {
    let change = changes::watch(&format!("waiting-{key}"), &busy);
    let length = paced(if motion::reduced(cx) { motion::REDUCED } else { motion::ENTER });
    let just = !busy && change.changed() && changes::recent::<bool>(&format!("waiting-{key}"), length);
    if !just {
        return content.into_any_element();
    }
    div()
        .child(content)
        .with_animation(format!("settled-{key}-{}", change.generation), gpui::Animation::new(length), |this, t| this.opacity(motion::ease_out(t)))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shimmer_rises_and_falls_without_going_out() {
        assert!((shimmer(0.0) - 0.55).abs() < 1e-6);
        assert!((shimmer(0.5) - 0.95).abs() < 1e-6);
        assert!((shimmer(1.0) - 0.55).abs() < 1e-3);
        assert!((0..=20).all(|i| shimmer(i as f32 / 20.0) > 0.55 - 1e-6));
    }
}
