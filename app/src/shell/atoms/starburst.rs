//! The GOD's picture: the starburst (`assets/god.svg`, from the landing page), tinted per globe by
//! turning the hue of every colour in it. Hue 0 is the starburst as drawn, in amber. A picture of
//! the user's own still wins (see `foxes::you_avatar`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use gpui::{AnyElement, Image, ImageFormat, ObjectFit, Styled, StyledImage, img, prelude::*, px};

const GOD_SVG: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/god.svg"));

thread_local! {
    /// One image per hue, made the first time that hue is drawn.
    static IMAGES: RefCell<HashMap<u16, Arc<Image>>> = RefCell::default();
}

/// The starburst at `hue` degrees, `size` points square with the avatars' rounded corners.
pub fn starburst(hue: u16, size: f32) -> AnyElement {
    let hue = hue % 360;
    let image = IMAGES.with(|images| {
        images
            .borrow_mut()
            .entry(hue)
            .or_insert_with(|| Arc::new(Image::from_bytes(ImageFormat::Svg, svg_for_hue(hue).into_bytes())))
            .clone()
    });
    img(image).flex_none().size(px(size)).rounded(px(size * 0.1875)).object_fit(ObjectFit::Cover).into_any_element()
}

/// The SVG's text with every `#rgb` and `#rrggbb` colour turned `hue` degrees round the wheel
/// (greys and white stay as they are).
pub fn svg_for_hue(hue: u16) -> String {
    if hue.is_multiple_of(360) {
        return GOD_SVG.to_string();
    }
    let bytes = GOD_SVG.as_bytes();
    let mut out = String::with_capacity(GOD_SVG.len());
    let mut at = 0;
    while let Some(found) = GOD_SVG[at..].find('#') {
        let start = at + found;
        out.push_str(&GOD_SVG[at..start]);
        let digits = bytes[start + 1..].iter().take_while(|byte| byte.is_ascii_hexdigit()).count();
        // `url(#bg)` and the like are names, not colours.
        let ends = bytes.get(start + 1 + digits).is_none_or(|byte| !byte.is_ascii_alphanumeric());
        match (digits, ends) {
            (3 | 6, true) => {
                let hex = &GOD_SVG[start + 1..start + 1 + digits];
                out.push_str(&rotate(hex, f32::from(hue)));
                at = start + 1 + digits;
            },
            _ => {
                out.push('#');
                at = start + 1;
            },
        }
    }
    out.push_str(&GOD_SVG[at..]);
    out
}

/// `hex` (3 or 6 digits) turned `degrees` round the hue wheel, as `#rrggbb`.
fn rotate(hex: &str, degrees: f32) -> String {
    let full: String = if hex.len() == 3 { hex.chars().flat_map(|ch| [ch, ch]).collect() } else { hex.to_string() };
    let channel = |ix: usize| f32::from(u8::from_str_radix(&full[ix..ix + 2], 16).unwrap_or(0)) / 255.0;
    let (r, g, b) = (channel(0), channel(2), channel(4));
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let lightness = (max + min) / 2.0;
    let delta = max - min;
    if delta < f32::EPSILON {
        return format!("#{hex}");
    }
    let saturation = delta / (1.0 - (2.0 * lightness - 1.0).abs());
    let hue = if max == r {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let hue = (hue + degrees).rem_euclid(360.0);
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let x = chroma * (1.0 - ((hue / 60.0).rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match (hue / 60.0) as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = lightness - chroma / 2.0;
    let byte = |value: f32| ((value + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}", byte(r), byte(g), byte(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hue_zero_is_the_starburst_as_drawn() {
        assert_eq!(svg_for_hue(0), GOD_SVG);
        assert_eq!(svg_for_hue(360), GOD_SVG);
    }

    #[test]
    fn a_hue_turns_colours_but_not_names_or_greys() {
        let teal = svg_for_hue(175);
        assert!(!teal.contains("#ffb062"), "the amber is turned");
        assert!(teal.contains("url(#bg)") && teal.contains("url(#core)"), "names are kept");
        assert!(teal.contains("stop-color=\"#fff\""), "white stays white");
        assert_eq!(teal.len(), GOD_SVG.len());
    }

    #[test]
    fn rotating_keeps_lightness_and_goes_round_the_wheel() {
        assert_eq!(rotate("ff0000", 120.0), "#00ff00");
        assert_eq!(rotate("ff0000", 240.0), "#0000ff");
        assert_eq!(rotate("ffb062", 360.0), "#ffb062");
        assert_eq!(rotate("888", 90.0), "#888");
    }
}
