//! Where the Loomfox window opens: the first time, filling the screen's visible area (the green
//! button's zoom, not full screen); after that, as it was last left, unless that place no longer
//! fits a connected display.

use gpui::{Bounds, Pixels, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};

/// The window as it was last left, kept in `ui.json`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedWindow {
    /// Zoomed to fill the screen (or full screen, which reopens zoomed).
    pub maximized: bool,
    /// Its frame, or for a zoomed window the frame it returns to, in screen points.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl SavedWindow {
    pub fn from_bounds(bounds: WindowBounds) -> Self {
        let (maximized, frame) = match bounds {
            WindowBounds::Windowed(frame) => (false, frame),
            WindowBounds::Maximized(frame) | WindowBounds::Fullscreen(frame) => (true, frame),
        };
        SavedWindow {
            maximized,
            x: f32::from(frame.origin.x),
            y: f32::from(frame.origin.y),
            width: f32::from(frame.size.width),
            height: f32::from(frame.size.height),
        }
    }

    fn frame(&self) -> Bounds<Pixels> {
        Bounds { origin: point(px(self.x), px(self.y)), size: size(px(self.width), px(self.height)) }
    }
}

/// How far a saved frame may hang past a display's edge and still count as on it.
const SLACK: f32 = 2.0;

/// How the window opens. `displays` are the connected displays' full bounds; `visible` is the
/// main display's area without the menu bar and Dock. A saved place that fits no display (its
/// monitor was unplugged, say), or none at all, opens zoomed to `visible`.
pub fn opening_bounds(saved: Option<SavedWindow>, displays: &[Bounds<Pixels>], visible: Bounds<Pixels>) -> WindowBounds {
    let fits = |saved: &SavedWindow| {
        let frame = saved.frame();
        saved.width > 0.0
            && saved.height > 0.0
            && displays.iter().any(|display| {
                let (d_x, d_y) = (f32::from(display.origin.x), f32::from(display.origin.y));
                let (d_w, d_h) = (f32::from(display.size.width), f32::from(display.size.height));
                f32::from(frame.origin.x) >= d_x - SLACK
                    && f32::from(frame.origin.y) >= d_y - SLACK
                    && saved.x + saved.width <= d_x + d_w + SLACK
                    && saved.y + saved.height <= d_y + d_h + SLACK
            })
    };
    match saved.filter(fits) {
        Some(saved) if saved.maximized => WindowBounds::Maximized(saved.frame()),
        Some(saved) => WindowBounds::Windowed(saved.frame()),
        None => WindowBounds::Maximized(visible),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds { origin: point(px(x), px(y)), size: size(px(w), px(h)) }
    }

    fn saved(maximized: bool, x: f32, y: f32, width: f32, height: f32) -> SavedWindow {
        SavedWindow { maximized, x, y, width, height }
    }

    const MAIN: (f32, f32, f32, f32) = (0.0, 0.0, 1512.0, 982.0);

    fn main_display() -> Bounds<Pixels> {
        rect(MAIN.0, MAIN.1, MAIN.2, MAIN.3)
    }

    fn visible() -> Bounds<Pixels> {
        rect(0.0, 38.0, 1512.0, 870.0)
    }

    #[test]
    fn nothing_saved_opens_zoomed_to_the_visible_area() {
        assert_eq!(opening_bounds(None, &[main_display()], visible()), WindowBounds::Maximized(visible()));
    }

    #[test]
    fn a_saved_place_on_a_display_is_restored() {
        let windowed = saved(false, 100.0, 80.0, 1200.0, 760.0);
        assert_eq!(
            opening_bounds(Some(windowed), &[main_display()], visible()),
            WindowBounds::Windowed(rect(100.0, 80.0, 1200.0, 760.0))
        );
        let zoomed = saved(true, 100.0, 80.0, 1200.0, 760.0);
        assert_eq!(
            opening_bounds(Some(zoomed), &[main_display()], visible()),
            WindowBounds::Maximized(rect(100.0, 80.0, 1200.0, 760.0))
        );
    }

    #[test]
    fn a_place_on_an_unplugged_display_opens_zoomed_instead() {
        // Left on a second monitor to the right, which is gone now.
        let off_screen = saved(false, 1700.0, 100.0, 1400.0, 900.0);
        assert_eq!(opening_bounds(Some(off_screen), &[main_display()], visible()), WindowBounds::Maximized(visible()));
        // With that monitor still connected, it goes back there.
        let second = rect(1512.0, 0.0, 2560.0, 1440.0);
        assert_eq!(
            opening_bounds(Some(off_screen), &[main_display(), second], visible()),
            WindowBounds::Windowed(rect(1700.0, 100.0, 1400.0, 900.0))
        );
        // Bigger than any display, or empty: zoomed.
        let too_big = saved(false, 0.0, 0.0, 3000.0, 2000.0);
        assert_eq!(opening_bounds(Some(too_big), &[main_display()], visible()), WindowBounds::Maximized(visible()));
        let empty = saved(false, 10.0, 10.0, 0.0, 0.0);
        assert_eq!(opening_bounds(Some(empty), &[main_display()], visible()), WindowBounds::Maximized(visible()));
    }

    #[test]
    fn saving_keeps_the_state_and_the_frame() {
        let frame = rect(20.0, 40.0, 1300.0, 800.0);
        assert_eq!(SavedWindow::from_bounds(WindowBounds::Windowed(frame)), saved(false, 20.0, 40.0, 1300.0, 800.0));
        assert_eq!(SavedWindow::from_bounds(WindowBounds::Fullscreen(frame)), saved(true, 20.0, 40.0, 1300.0, 800.0));
    }
}
