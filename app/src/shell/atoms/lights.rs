//! The light the user once picked as their avatar (a form and a hue), kept only so saved UI
//! states with `profile.light` still load. The GOD is drawn as the starburst now, in their
//! globe's hue (see `atoms::starburst`); nothing draws a light.

use serde::{Deserialize, Serialize};

/// A light's shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Form {
    #[default]
    Flare,
    Haze,
    Ring,
    Star,
}

/// A light: its form and hue (degrees, 0–360).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Light {
    pub form: Form,
    pub hue: u16,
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
