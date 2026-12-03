use gpui::{div, prelude::*, px, App, FontWeight, SharedString, Window};

use crate::theme::ActiveTheme;

/// Text that names a form control. Place it next to the control in a row or column.
#[derive(IntoElement)]
pub struct Label {
    text: SharedString,
    disabled: bool,
}

impl Label {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            disabled: false,
        }
    }

    /// Dims the label to match a disabled control next to it.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for Label {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        // shadcn's `flex items-center gap-2 text-sm leading-none`: a 14px line, centered when
        // a row stretches the label to a taller neighbour such as a 16px checkbox.
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_sm()
            .line_height(px(14.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(cx.theme().foreground)
            .when(self.disabled, |this| this.opacity(0.5))
            .child(self.text)
    }
}
