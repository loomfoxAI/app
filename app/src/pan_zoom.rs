//! Pan and zoom for the image viewer, after Orca's (`pan-zoom-view.ts`, `image-viewer-zoom.ts`;
//! MIT, see THIRD_PARTY_NOTICES.md). Zoom is relative to the fit: 1 shows the whole image, at
//! most its natural size, inside 16px of padding. Sizes and points are in pixels; `center` is
//! the image point (in its own pixels) shown at the middle of the viewport.

pub const STEP: f32 = 1.25;
const MIN: f32 = 0.25;
const MAX: f32 = 8.0;
const PADDING: f32 = 16.0;
const MAX_WHEEL: f32 = 100.0;
const WHEEL_SENSITIVITY: f32 = 150.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub zoom: f32,
    pub center: (f32, f32),
}

impl View {
    /// The whole image, centered.
    pub fn fitted(content: (f32, f32)) -> Self {
        Self { zoom: 1.0, center: (content.0 / 2.0, content.1 / 2.0) }
    }
}

/// The scale at which the image fits the viewport, never above its natural size.
pub fn fit_scale(content: (f32, f32), viewport: (f32, f32)) -> f32 {
    let (width, height) = (viewport.0 - PADDING * 2.0, viewport.1 - PADDING * 2.0);
    if content.0 <= 0.0 || content.1 <= 0.0 || width <= 0.0 || height <= 0.0 {
        return 1.0;
    }
    (width / content.0).min(height / content.1).min(1.0)
}

/// Zoom kept between a quarter and eight times the fit, widened so natural size is reachable.
pub fn clamp_zoom(zoom: f32, fit: f32) -> f32 {
    zoom.clamp(MIN.min(1.0 / fit), MAX.max(1.0 / fit))
}

/// The zoom factor for a pinch (or Ctrl+wheel) of `delta_y` pixels.
pub fn pinch_factor(delta_y: f32) -> f32 {
    if delta_y == 0.0 { 1.0 } else { (-delta_y.clamp(-MAX_WHEEL, MAX_WHEEL) / WHEEL_SENSITIVITY).exp() }
}

/// Moves the image by `delta` viewport pixels, keeping its center point on the image.
pub fn pan(view: View, delta: (f32, f32), scale: f32, content: (f32, f32)) -> View {
    let x = (view.center.0 - delta.0 / scale).clamp(0.0, content.0);
    let y = (view.center.1 - delta.1 / scale).clamp(0.0, content.1);
    View { zoom: view.zoom, center: (x, y) }
}

/// Zooms to `next` keeping the image point under `anchor` (viewport pixels from its top left)
/// where it is.
pub fn zoom_at(view: View, next: f32, anchor: (f32, f32), viewport: (f32, f32), fit: f32, content: (f32, f32)) -> View {
    let zoom = clamp_zoom(next, fit);
    let from = (anchor.0 - viewport.0 / 2.0, anchor.1 - viewport.1 / 2.0);
    let (scale, next_scale) = (fit * view.zoom, fit * zoom);
    let x = view.center.0 + from.0 / scale - from.0 / next_scale;
    let y = view.center.1 + from.1 / scale - from.1 / next_scale;
    View { zoom, center: (x.clamp(0.0, content.0), y.clamp(0.0, content.1)) }
}

/// "812 B", "245.3 KB", "1.2 MB", as Orca's footer.
pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if n < 1024 {
        return format!("{n} B");
    }
    let mut value = n as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_without_upscaling_and_clamps_relative_to_the_fit() {
        assert_eq!(fit_scale((1440.0, 900.0), (752.0, 532.0)), 0.5);
        assert_eq!(fit_scale((100.0, 50.0), (800.0, 600.0)), 1.0);
        assert_eq!(clamp_zoom(20.0, 0.5), 8.0);
        assert_eq!(clamp_zoom(0.01, 0.5), 0.25);
        // Fitted at a tenth, natural size (zoom 10) is still reachable.
        assert_eq!(clamp_zoom(20.0, 0.1), 10.0);
        // Past 100px a wheel step zooms no further.
        assert_eq!(pinch_factor(-150.0), pinch_factor(-100.0));
        assert!(pinch_factor(-100.0) > 1.0);
        assert_eq!(pinch_factor(0.0), 1.0);
        assert!((pinch_factor(500.0) - (-100.0f32 / 150.0).exp()).abs() < 1e-6);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_cursor() {
        let (content, viewport, fit) = ((1440.0, 900.0), (752.0, 532.0), 0.5);
        let view = View::fitted(content);
        // The cursor 100px right of the middle is over image x = 720 + 100 / 0.5 = 920.
        let zoomed = zoom_at(view, 2.0, (476.0, 266.0), viewport, fit, content);
        assert_eq!(zoomed.zoom, 2.0);
        assert_eq!(zoomed.center.0 + 100.0 / (fit * 2.0), 920.0);
        assert_eq!(zoomed.center.1, 450.0);
    }

    #[test]
    fn panning_stays_on_the_image() {
        let view = View::fitted((1440.0, 900.0));
        assert_eq!(pan(view, (100.0, 0.0), 0.5, (1440.0, 900.0)).center, (520.0, 450.0));
        assert_eq!(pan(view, (-5000.0, 5000.0), 0.5, (1440.0, 900.0)).center, (1440.0, 0.0));
    }

    #[test]
    fn sizes_read_like_the_footer() {
        assert_eq!([bytes(812), bytes(251_187), bytes(1_258_291)], ["812 B", "245.3 KB", "1.2 MB"]);
    }
}
