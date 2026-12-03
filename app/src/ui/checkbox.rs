use std::sync::Arc;

use gpui::{
    div, point, prelude::*, px, svg, AnimationExt, App, BoxShadow, ClickEvent, ElementId,
    FocusHandle, FontWeight, Hsla, Interpolate, KeyboardButton, SharedString, SpringAnimation,
    SpringConfig, Window,
};

use crate::theme::{focus_visible, ActiveTheme, FocusRing};
use crate::icons::CHECK;

type ToggleHandler = Box<dyn Fn(&bool, &mut Window, &mut App) + 'static>;

/// A quick (~150ms), critically damped spring for the fill, border and check mark.
const CHECK_SPRING: SpringConfig = SpringConfig::new(900.0, 60.0, 1.0);

/// A controlled checkbox: the parent view owns `checked` and updates it in `on_toggle`.
/// It is a tab stop; Space toggles it once focused, and a focus ring shows for keyboard use.
#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    checked: bool,
    label: Option<SharedString>,
    description: Option<SharedString>,
    disabled: bool,
    invalid: bool,
    label_weight: FontWeight,
    plain_label: bool,
    focus_handle: Option<FocusHandle>,
    on_toggle: Option<ToggleHandler>,
}

impl Checkbox {
    pub fn new(id: impl Into<ElementId>, checked: bool) -> Self {
        Self {
            id: id.into(),
            checked,
            label: None,
            description: None,
            disabled: false,
            invalid: false,
            label_weight: FontWeight::MEDIUM,
            plain_label: false,
            focus_handle: None,
            on_toggle: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Muted helper text under the label. Clicking it toggles the checkbox too.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Draws a destructive border, ring and label, like `aria-invalid` in shadcn/ui.
    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    /// The label's weight: medium by default, like shadcn's `FieldLabel`. Lists of options
    /// often use `FontWeight::NORMAL`, as shadcn's group example does with `font-normal`.
    pub fn label_weight(mut self, weight: FontWeight) -> Self {
        self.label_weight = weight;
        self
    }

    /// A plain `Label` on a 14px line, as in shadcn's first checkbox example, instead of the
    /// `FieldLabel`'s 19.25px one.
    pub fn plain_label(mut self, plain: bool) -> Self {
        self.plain_label = plain;
        self
    }

    /// Focus the checkbox through this handle, such as `form.focus_handle(..)` or one from
    /// `cx.focus_handle()`, to move focus to it from code. Without one it keeps its own.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Receives the *next* checked value.
    pub fn on_toggle(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let checked = self.checked;
        let disabled = self.disabled;
        let invalid = self.invalid;
        let has_description = self.description.is_some();
        let focus = control_focus(&self.id, self.focus_handle, disabled, window, cx);
        // Like CSS `:focus-visible`: the ring shows for keyboard use and after the form moves focus
        // here, not after a click.
        let focus_visible = focus_visible(&focus, window, cx);

        let theme = cx.theme();
        let dark = theme.background.l < 0.5;
        // shadcn's nova checkbox: an input-colored border that turns primary when checked. An
        // invalid box has a destructive border until checked, and a destructive ring either way.
        let (idle_border, checked_border) = if focus_visible {
            (theme.ring, theme.ring)
        } else if invalid {
            (theme.destructive, theme.primary)
        } else {
            (theme.input, theme.primary)
        };
        let ring = if invalid {
            Some(theme.destructive.opacity(if dark { 0.4 } else { 0.2 }))
        } else {
            focus_visible.then(|| theme.ring.opacity(0.5))
        };
        // `dark:bg-input/30` when unchecked. GPUI paints a shadow under the whole shape, so a
        // ringed control gets an opaque fill to keep the ring outside it, as in CSS.
        let base = match (ring.is_some(), dark) {
            (true, true) => theme.background.blend(theme.input.opacity(0.3)),
            (true, false) => theme.background,
            (false, true) => theme.input.opacity(0.3),
            (false, false) => theme.input.opacity(0.0),
        };
        let fill = theme.primary;
        let mark = theme.primary_foreground;

        let box_el = div()
            .size(px(16.0))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(4.0))
            .border_1()
            // Like shadcn's `mt-px` next to a label and description.
            .when(has_description, |this| this.mt(px(1.0)))
            .when_some(ring, |this, color| {
                this.shadow(vec![BoxShadow {
                    color,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(3.),
                    inset: false,
                }])
            })
            // The check has `transition-none`, so it appears and goes at once; the fill and
            // border fade like `transition-colors`.
            .when(checked, |this| {
                this.child(svg().data(CHECK).flex_none().size(px(14.0)).text_color(mark))
            })
            .with_spring(
                "checked",
                SpringAnimation::new(CHECK_SPRING).to(checked),
                move |this, phase| {
                    let t = phase.interpolate_clamped(0.0, 1.0);
                    this.border_color(Hsla::interpolate(idle_border, checked_border, t))
                        .bg(mix(base, fill, t))
                },
            );

        let label = self.label.map(|label| {
            div()
                .font_weight(self.label_weight)
                .line_height(if self.plain_label && !has_description { px(14.0) } else { px(19.25) })
                .when(invalid, |this| this.text_color(theme.destructive))
                .child(label)
        });

        div()
            .id(self.id)
            .when(!disabled, |this| this.track_focus(&focus).end_visible_focus_on_press(&focus, cx))
            .flex()
            .gap_2()
            .when(has_description, |this| this.w_full().items_start())
            .when(!has_description, |this| this.items_center())
            .text_sm()
            .text_color(theme.foreground)
            .when(disabled, |this| this.opacity(0.5).cursor_not_allowed())
            .when(!disabled, |this| this.cursor_pointer())
            .child(box_el)
            .map(|this| match self.description {
                Some(description) => this.child(
                    div()
                        .flex_1()
                        // Lets long text wrap within the row.
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .children(label)
                        .child(
                            div()
                                .line_height(px(21.0))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(theme.muted_foreground)
                                .child(description),
                        ),
                ),
                None => this.children(label),
            })
            .when_some(self.on_toggle.filter(|_| !disabled), |this, handler| {
                this.on_click(move |event, window, cx| {
                    // GPUI clicks a focused element on Space and Enter; a native checkbox only
                    // toggles on Space.
                    if !is_enter(event) {
                        handler(&!checked, window, cx)
                    }
                })
            })
    }
}

/// The handle the caller gave, or one kept across frames under the control's id: a RenderOnce
/// control is rebuilt every frame, but focus has to stay on the same handle. Disabled controls
/// drop out of the Tab order.
fn control_focus(
    id: &ElementId,
    handle: Option<FocusHandle>,
    disabled: bool,
    window: &mut Window,
    cx: &mut App,
) -> FocusHandle {
    let handle = handle.unwrap_or_else(|| {
        let key = ElementId::NamedChild(Arc::new(id.clone()), "focus".into());
        window
            .use_keyed_state(key, cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone()
    });
    handle.tab_stop(!disabled)
}

fn is_enter(event: &ClickEvent) -> bool {
    matches!(event, ClickEvent::Keyboard(key) if key.button == KeyboardButton::Enter)
}

/// Blends like CSS: a transparent end only fades the other color in or out.
fn mix(from: Hsla, to: Hsla, t: f32) -> Hsla {
    let from = if from.a == 0.0 { to.opacity(0.0) } else { from };
    Hsla::interpolate(from, to, t)
}
