//! Bundled fonts: Inter for the UI, JetBrains Mono as the code font until IBM Plex Mono is
//! bundled. See assets/fonts/README.md for licenses.

use std::borrow::Cow;

use gpui::{App, SharedString};

pub const SANS: &str = "Inter";
/// The brandbook's code font, used when it is installed.
const PREFERRED_MONO: &str = "IBM Plex Mono";
const BUNDLED_MONO: &str = "JetBrains Mono";

pub fn load(cx: &App) {
    let fonts: Vec<Cow<'static, [u8]>> = vec![
        Cow::Borrowed(include_bytes!("../assets/fonts/Inter-400.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Inter-500.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Inter-600.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMono-400.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMono-500.ttf")),
    ];
    // Without them GPUI falls back to the system font, so a failure is worth a line, not a crash.
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        eprintln!("loomfox: failed to load bundled fonts: {error:#}");
    }
}

/// IBM Plex Mono if the system has it, else the bundled JetBrains Mono.
pub fn mono(cx: &App) -> SharedString {
    let installed = cx.text_system().all_font_names();
    if installed.iter().any(|name| name == PREFERRED_MONO) {
        PREFERRED_MONO.into()
    } else {
        BUNDLED_MONO.into()
    }
}
