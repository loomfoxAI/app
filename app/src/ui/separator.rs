use gpui::{div, prelude::*, px, App, Window};

use crate::theme::ActiveTheme;

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Orientation {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(IntoElement, Default)]
pub struct Separator {
    orientation: Orientation,
}

impl Separator {
    pub fn horizontal() -> Self {
        Self { orientation: Orientation::Horizontal }
    }

    pub fn vertical() -> Self {
        Self { orientation: Orientation::Vertical }
    }
}

impl RenderOnce for Separator {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let line = div().flex_none().bg(cx.theme().border);
        match self.orientation {
            Orientation::Horizontal => line.w_full().h(px(1.0)),
            // shadcn's `self-stretch` sizes it from a flex row's content; `h_full` still fills a
            // parent with a fixed height that isn't a flex row.
            Orientation::Vertical => line.h_full().self_stretch().w(px(1.0)),
        }
    }
}
