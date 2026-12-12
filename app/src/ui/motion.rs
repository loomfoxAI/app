//! One motion vocabulary for the app.
//!
//! - `ENTER` (220ms) on ease-out `cubic-bezier(0.23, 1, 0.32, 1)`: things that arrive (wizard
//!   steps, illustrations, dialogs, menus). Never ease-in on an entrance.
//! - `EXIT`: 0.7× of `ENTER`, leaving the way it came in.
//! - `PRESS` (120ms): presses and row hover.
//! - `SPRING`: critically damped (`c = 2√(k·m)`), for ticks and anything that follows a target
//!   (hover lift, progress marks); it keeps its velocity when the target changes.
//!
//! How often a thing happens decides how much it moves: mode and tab switches, typing and
//! scrolling stay instant; presses and hover stay under 150ms; dialogs, menus and banners get the
//! standard motion; onboarding and checklist completion a little more.
//!
//! Reduce Motion (System Settings › Accessibility › Display) turns spatial motion into a 120ms
//! fade: [`reduced`] says when, and [`enter`] gives the animation to use.
//!
//! GPUI can't scale an element. A "scale" here is drawn as a change of the element's own size
//! inside a box that keeps its place (see the illustrations), as popover.rs does for zoom-95.

use std::sync::OnceLock;
use std::time::Duration;

use gpui::{Animation, App, SpringConfig};

use super::popover::cubic_bezier;

pub const ENTER: Duration = Duration::from_millis(220);
pub const EXIT: Duration = Duration::from_millis(154);
pub const PRESS: Duration = Duration::from_millis(120);
/// What spatial motion becomes under Reduce Motion: a fade this long.
pub const REDUCED: Duration = Duration::from_millis(120);
/// How far a step slides in, along the way the user went (Continue: from the right).
pub const STEP_SLIDE: f32 = 12.0;
/// How far a card lifts on hover.
pub const LIFT: f32 = 2.0;

/// Critically damped: ω₀ = 30 rad/s, settles in about 150ms without overshoot.
pub const SPRING: SpringConfig = SpringConfig::new(900.0, 60.0, 1.0);

/// `cubic-bezier(0.23, 1, 0.32, 1)`, the entrance curve.
pub fn ease_out(t: f32) -> f32 {
    cubic_bezier(0.23, 1.0, 0.32, 1.0, t)
}

/// Whether to keep things still: GPUI's own flag, or the system's Reduce Motion. Screenshot
/// builds read `LOOMFOX_REDUCE_MOTION` only, so shots don't depend on the Mac they run on.
pub fn reduced(cx: &App) -> bool {
    cx.reduce_motion() || system_reduce_motion()
}

/// Reads the system setting off the UI thread, once, so the first frame never waits on it.
pub fn prime() {
    std::thread::spawn(system_reduce_motion);
}

fn system_reduce_motion() -> bool {
    static REDUCE: OnceLock<bool> = OnceLock::new();
    *REDUCE.get_or_init(|| {
        if let Some(value) = std::env::var_os("LOOMFOX_REDUCE_MOTION") {
            return value == "1";
        }
        if cfg!(test) || cfg!(feature = "screenshot") {
            return false;
        }
        // NSWorkspace.accessibilityDisplayShouldReduceMotion reads this preference.
        loomfox_core::platform::command("/usr/bin/defaults")
            .args(["read", "com.apple.universalaccess", "reduceMotion"])
            .output()
            .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).trim() == "1")
    })
}

/// The entrance animation: `ENTER` on [`ease_out`], or the plain `REDUCED` fade.
pub fn enter(cx: &App) -> Animation {
    if reduced(cx) { Animation::new(REDUCED) } else { Animation::new(ENTER).with_easing(ease_out) }
}

/// How far something that slides `distance` in is from its place at `t` (0 → 1); none under
/// Reduce Motion.
pub fn slide(distance: f32, t: f32, reduced: bool) -> f32 {
    if reduced { 0.0 } else { distance * (1.0 - t) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entrance_curve_eases_out() {
        assert_eq!(ease_out(0.0), 0.0);
        assert!((ease_out(1.0) - 1.0).abs() < 1e-3);
        // Ease-out: well past half way at the midpoint, never ease-in.
        assert!(ease_out(0.5) > 0.8);
        assert_eq!(EXIT.as_millis(), ENTER.as_millis() * 7 / 10);
        let (_, zeta) = SPRING.canonical();
        assert!((zeta - 1.0).abs() < 1e-3, "critically damped");
        assert_eq!(slide(12.0, 0.0, true), 0.0);
        assert_eq!(slide(12.0, 1.0, false), 0.0);
    }
}
