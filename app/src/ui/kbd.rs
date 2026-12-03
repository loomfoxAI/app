use gpui::{div, prelude::*, px, svg, AnyElement, App, FontWeight, Hsla, Pixels, SharedString, Window};

use crate::icons::{ARROW_BIG_UP, CHEVRON_UP, COMMAND, CORNER_DOWN_LEFT, OPTION};

use crate::theme::ActiveTheme;

/// A keyboard key hint, e.g. `Kbd::new("Ctrl")`.
#[derive(IntoElement)]
pub struct Kbd {
    keys: SharedString,
    on_tooltip: bool,
    radius: Option<Pixels>,
}

impl Kbd {
    pub fn new(keys: impl Into<SharedString>) -> Self {
        Self { keys: keys.into(), on_tooltip: false, radius: None }
    }

    /// Colors the key for a tooltip's inverted surface.
    pub fn on_tooltip(mut self) -> Self {
        self.on_tooltip = true;
        self
    }

    /// Overrides the corner radius, e.g. 5px inside an input group like shadcn's
    /// `[&>kbd]:rounded-[calc(var(--radius)-5px)]`.
    pub fn radius(mut self, radius: impl Into<Pixels>) -> Self {
        self.radius = Some(radius.into());
        self
    }
}

impl RenderOnce for Kbd {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        // On a tooltip's dark surface the key is a light tint of it, like nova's
        // `in-data-[slot=tooltip-content]:bg-background/20 text-background`.
        let (bg, fg) = if self.on_tooltip {
            let dark = theme.background.l < 0.5;
            (theme.background.opacity(if dark { 0.1 } else { 0.2 }), theme.background)
        } else {
            (theme.muted, theme.muted_foreground)
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap_1()
            .h(px(20.0))
            .min_w(px(20.0))
            .px(px(4.0))
            .rounded(self.radius.unwrap_or(theme.radius_sm()))
            .bg(bg)
            .text_color(fg)
            .text_xs()
            .line_height(px(16.0))
            .font_weight(FontWeight::MEDIUM)
            .children(key_parts(&self.keys, fg))
    }
}

/// The key symbols Geist has no glyph for, drawn as 12px icons instead.
fn symbol(ch: char) -> Option<&'static [u8]> {
    match ch {
        '⌘' => Some(COMMAND),
        '⇧' => Some(ARROW_BIG_UP),
        '⌥' => Some(OPTION),
        '⌃' => Some(CHEVRON_UP),
        '⏎' | '↵' => Some(CORNER_DOWN_LEFT),
        _ => None,
    }
}

/// Splits the keys into runs of text and symbol icons.
fn key_parts(keys: &str, color: Hsla) -> Vec<AnyElement> {
    let mut parts = Vec::new();
    let mut text = String::new();
    for ch in keys.chars() {
        match symbol(ch) {
            Some(data) => {
                if !text.is_empty() {
                    parts.push(std::mem::take(&mut text).into_any_element());
                }
                parts.push(svg().data(data).flex_none().size(px(12.0)).text_color(color).into_any_element());
            }
            None => text.push(ch),
        }
    }
    if !text.is_empty() {
        parts.push(text.into_any_element());
    }
    parts
}

/// Keys that form one shortcut, such as `Ctrl` + `B`, laid out in a tight row. Children can be
/// `Kbd`s or plain text like `"+"` or `"then"`.
#[derive(IntoElement, Default)]
pub struct KbdGroup {
    children: Vec<AnyElement>,
}

impl KbdGroup {
    pub fn new() -> Self {
        Self::default()
    }
}

impl ParentElement for KbdGroup {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for KbdGroup {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .children(self.children)
    }
}
