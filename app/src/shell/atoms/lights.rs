//! The user's avatar: a light, never a fox (fox portraits are for workers). Four forms (flare,
//! haze, ring, star) in any colour, drawn from layered shapes, until they add a picture of their
//! own (`avatar.png` in the app's folder, see `foxes::you_avatar`).

use gpui::{AnyElement, BoxShadow, Hsla, IntoElement, ParentElement, Styled, div, hsla, point, px};
use serde::{Deserialize, Serialize};

/// A light's shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Form {
    /// A bright core fading out to a dark rim.
    #[default]
    Flare,
    /// A soft glow with no edge.
    Haze,
    /// A lit circle around a dark middle.
    Ring,
    /// A four-pointed sparkle.
    Star,
}

impl Form {
    pub const ALL: [Form; 4] = [Form::Flare, Form::Haze, Form::Ring, Form::Star];
}

/// A light: its form and hue (degrees, 0–360).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Light {
    pub form: Form,
    pub hue: u16,
}

/// The warm apricot the default light has.
pub const DEFAULT_HUE: u16 = 28;

/// Hues the picker offers: apricot first, then round the wheel.
pub const HUES: [u16; 6] = [DEFAULT_HUE, 350, 280, 210, 160, 50];

impl Default for Light {
    fn default() -> Self {
        Self { form: Form::Flare, hue: DEFAULT_HUE }
    }
}

/// The light's own colour at `lightness`.
pub fn tint(hue: u16, lightness: f32) -> Hsla {
    hsla(f32::from(hue % 360) / 360.0, 0.85, lightness, 1.0)
}

/// `light` as a square of `size` points with rounded corners, on a near-black ground.
pub fn avatar(light: Light, size: f32) -> AnyElement {
    let ground = hsla(f32::from(light.hue % 360) / 360.0, 0.25, 0.08, 1.0);
    let center = |d: f32| div().absolute().left(px((size - d) / 2.0)).top(px((size - d) / 2.0)).size(px(d));
    let glow = |color: Hsla, blur: f32, spread: f32| BoxShadow {
        color,
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    };
    let layers: Vec<AnyElement> = match light.form {
        Form::Flare => {
            // Rings from the rim in: dark to the light's colour to near white.
            const STEPS: usize = 12;
            (0..STEPS)
                .map(|step| {
                    let t = step as f32 / STEPS as f32;
                    let d = size * 1.1 * (1.0 - t);
                    let lightness = 0.12 + 0.8 * t * t;
                    center(d).rounded_full().bg(tint(light.hue, lightness)).into_any_element()
                })
                .collect()
        },
        Form::Haze => vec![
            center(size * 0.5)
                .rounded_full()
                .bg(tint(light.hue, 0.7).opacity(0.9))
                .shadow(vec![glow(tint(light.hue, 0.6).opacity(0.8), size * 0.5, size * 0.1)])
                .into_any_element(),
        ],
        Form::Ring => vec![
            center(size * 0.62)
                .rounded_full()
                .border(px((size * 0.1).max(1.5)))
                .border_color(tint(light.hue, 0.72))
                .shadow(vec![glow(tint(light.hue, 0.55).opacity(0.7), size * 0.25, 0.0)])
                .into_any_element(),
        ],
        Form::Star => {
            let long = size * 0.78;
            let thin = (size * 0.07).max(1.5);
            let color = tint(light.hue, 0.85);
            vec![
                center(size * 0.16)
                    .rounded_full()
                    .bg(color)
                    .shadow(vec![glow(tint(light.hue, 0.6).opacity(0.9), size * 0.35, size * 0.05)])
                    .into_any_element(),
                div()
                    .absolute()
                    .left(px((size - thin) / 2.0))
                    .top(px((size - long) / 2.0))
                    .w(px(thin))
                    .h(px(long))
                    .rounded_full()
                    .bg(color)
                    .into_any_element(),
                div()
                    .absolute()
                    .left(px((size - long) / 2.0))
                    .top(px((size - thin) / 2.0))
                    .w(px(long))
                    .h(px(thin))
                    .rounded_full()
                    .bg(color)
                    .into_any_element(),
            ]
        },
    };
    div()
        .flex_none()
        .relative()
        .overflow_hidden()
        .size(px(size))
        .rounded(px(size * 0.1875))
        .bg(ground)
        .children(layers)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Form, Light};

    #[test]
    fn a_light_round_trips_as_its_form_and_hue() {
        let light = Light { form: Form::Star, hue: 210 };
        let text = serde_json::to_string(&light).unwrap();
        assert_eq!(text, r#"{"form":"star","hue":210}"#);
        assert_eq!(serde_json::from_str::<Light>(&text).unwrap(), light);
    }
}
