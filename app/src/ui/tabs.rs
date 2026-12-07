use std::{rc::Rc, time::Duration};

use gpui::{
    div, point, prelude::*, px, svg, Animation, AnimationExt, App, BoxShadow, ElementId,
    FontWeight, Hsla, Pixels, SharedString, Window,
};

use crate::theme::ActiveTheme;
use crate::ui::popover::cubic_bezier;

type SelectHandler = Rc<dyn Fn(&usize, &mut Window, &mut App) + 'static>;

/// shadcn's `transition-all`: the newly active tab fades in its fill, shadow and color (and the
/// `Line` underline) over 150ms while the old one fades out.
const FADE: Duration = Duration::from_millis(150);
/// The list's inset around its tabs (`p-[3px]`).
const INSET: Pixels = px(3.0);

/// How the tab list and its active tab are drawn.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum TabsVariant {
    /// A muted track with the active tab raised on it.
    #[default]
    Default,
    /// No track: a 2px line under the active tab (beside it when vertical).
    Line,
}

/// The direction the tabs are laid out in.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum TabsOrientation {
    /// Tabs in a row.
    #[default]
    Horizontal,
    /// Tabs in a column, each as wide as the widest one. Put the panel beside the list.
    Vertical,
}

struct Tab {
    label: SharedString,
    icon: Option<&'static [u8]>,
}

/// A tab list. The parent view owns `selected` and renders the active panel.
#[derive(IntoElement)]
pub struct Tabs {
    id: ElementId,
    tabs: Vec<Tab>,
    selected: usize,
    variant: TabsVariant,
    orientation: TabsOrientation,
    full_width: bool,
    disabled: Vec<usize>,
    on_select: Option<SelectHandler>,
}

/// Which tab was active before the current one, so the change can fade.
struct TabsState {
    current: usize,
    previous: Option<usize>,
    /// Bumped on every selection change so the fade restarts.
    generation: usize,
}

impl Tabs {
    pub fn new(id: impl Into<ElementId>, selected: usize) -> Self {
        Self {
            id: id.into(),
            tabs: Vec::new(),
            selected,
            variant: TabsVariant::default(),
            orientation: TabsOrientation::default(),
            full_width: false,
            disabled: Vec::new(),
            on_select: None,
        }
    }

    pub fn tab(mut self, label: impl Into<SharedString>) -> Self {
        self.tabs.push(Tab { label: label.into(), icon: None });
        self
    }

    /// A tab with a 16px icon before its label, tinted like the label.
    pub fn tab_with_icon(mut self, icon: &'static [u8], label: impl Into<SharedString>) -> Self {
        self.tabs.push(Tab { label: label.into(), icon: Some(icon) });
        self
    }

    /// Draws the list as a muted track (the default) or with an underline.
    pub fn variant(mut self, variant: TabsVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Lays the tabs out in a row (the default) or a column.
    pub fn orientation(mut self, orientation: TabsOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Stretches the list to its container, sharing the width equally between the tabs.
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    /// Tab indices that are dimmed and can't be selected.
    pub fn disabled(mut self, indices: impl IntoIterator<Item = usize>) -> Self {
        self.disabled = indices.into_iter().collect();
        self
    }

    pub fn on_select(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

fn ease(t: f32) -> f32 {
    cubic_bezier(0.4, 0.0, 0.2, 1.0, t)
}

fn mix(from: Hsla, to: Hsla, t: f32) -> Hsla {
    let from = if from.a == 0.0 { to.opacity(0.0) } else { from };
    let to = if to.a == 0.0 { from.opacity(0.0) } else { to };
    gpui::Hsla {
        h: if from.s == 0.0 { to.h } else if to.s == 0.0 { from.h } else { from.h + (to.h - from.h) * t },
        s: from.s + (to.s - from.s) * t,
        l: from.l + (to.l - from.l) * t,
        a: from.a + (to.a - from.a) * t,
    }
}

/// `shadow-sm` at `strength` (0 to 1).
fn shadow_sm(strength: f32) -> Vec<BoxShadow> {
    let color = gpui::black().opacity(0.1 * strength);
    vec![
        BoxShadow { color, offset: point(px(0.0), px(1.0)), blur_radius: px(3.0), spread_radius: px(0.0), inset: false },
        BoxShadow { color, offset: point(px(0.0), px(1.0)), blur_radius: px(2.0), spread_radius: px(-1.0), inset: false },
    ]
}

impl RenderOnce for Tabs {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let selected = self.selected;
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| TabsState {
            current: selected,
            previous: None,
            generation: 0,
        });
        let (previous, generation) = state.update(cx, |state, _| {
            if state.current != selected {
                state.previous = Some(state.current);
                state.current = selected;
                state.generation += 1;
            }
            (state.previous, state.generation)
        });

        let theme = cx.theme();
        let dark = theme.background.l < 0.5;
        let vertical = self.orientation == TabsOrientation::Vertical;
        let line = self.variant == TabsVariant::Line;
        let fg = theme.foreground;
        // `text-foreground/60`, or `text-muted-foreground` in dark mode.
        let idle_fg = if dark { theme.muted_foreground } else { fg.opacity(0.6) };
        // The active tab's raised fill: the background, or `bg-input/30` with an input-colored
        // border in dark mode.
        let (active_bg, active_border) = if line {
            (gpui::transparent_black(), gpui::transparent_black())
        } else if dark {
            (theme.input.opacity(0.3), theme.input)
        } else {
            (theme.background, gpui::transparent_black())
        };
        let full_width = self.full_width;

        let disabled = Rc::new(self.disabled);
        let tabs = self.tabs.into_iter().enumerate().map(|(ix, tab)| {
            let active = ix == selected;
            let was_active = previous == Some(ix);
            let is_disabled = disabled.contains(&ix);
            let handler = self.on_select.clone().filter(|_| !is_disabled && !active);

            // Paints the tab with `t` of the way to active (1) from idle (0).
            let paint = move |this: gpui::Stateful<gpui::Div>, t: f32| {
                let color = mix(idle_fg, fg, t);
                this.text_color(color)
                    .bg(active_bg.opacity(t))
                    .border_color(active_border.opacity(t))
                    .when(!line, |this| this.shadow(shadow_sm(t)))
            };

            let underline = line.then(|| {
                // Hangs just outside the tab, over the list's inset, like shadcn's `after:`
                // bar (`bottom-[-5px]`, or `-right-1` when vertical).
                let bar = div().absolute().bg(fg);
                let bar = if vertical {
                    bar.top_0().bottom_0().right(px(-4.0)).w(px(2.0))
                } else {
                    bar.left_0().right_0().bottom(px(-5.0)).h(px(2.0))
                };
                if active || was_active {
                    bar.with_animation(
                        ("tab-underline", generation),
                        Animation::new(FADE).with_easing(ease),
                        move |bar, t| bar.opacity(if active { t } else { 1.0 - t }),
                    )
                    .into_any_element()
                } else {
                    bar.opacity(0.0).into_any_element()
                }
            });

            let icon_color = if active { fg } else { idle_fg };
            let base = div()
                .id(ix)
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .when(vertical, |this| this.w_full().justify_start().h(px(26.0)))
                .when(!vertical, |this| this.h(px(25.0)))
                .when(full_width && !vertical, |this| this.flex_1())
                .px(px(6.0))
                .when(tab.icon.is_some(), |this| this.pl(px(4.0)))
                .rounded(theme.radius_md())
                .border_1()
                .text_sm()
                .line_height(px(20.0))
                .font_weight(FontWeight::MEDIUM)
                .whitespace_nowrap()
                .when(is_disabled, |this| this.opacity(0.5))
                .when(!is_disabled && !active, move |this| {
                    this.cursor_pointer().hover(move |style| style.text_color(fg))
                })
                .when_some(handler, |this, handler| {
                    this.on_click(move |_, window, cx| handler(&ix, window, cx))
                })
                .children(tab.icon.map(|data| {
                    svg().data(data).flex_none().size(px(16.0)).text_color(icon_color)
                }))
                .child(tab.label)
                .children(underline);

            if active || was_active {
                base.with_animation(
                    ("tab-fade", generation),
                    Animation::new(FADE).with_easing(ease),
                    move |this, t| paint(this, if active { t } else { 1.0 - t }),
                )
                .into_any_element()
            } else {
                paint(base, 0.0).into_any_element()
            }
        });

        // Each tab is probed as `{id}-{ix}` for the screenshot clicks.
        let probe = format!("{}-", self.id);
        div()
            .on_children_prepainted(move |bounds, _, _| crate::probe::record_all(&probe, &bounds))
            .id(self.id)
            .flex()
            .p(INSET)
            .text_color(theme.muted_foreground)
            .when(!vertical, |this| this.items_center().h(px(32.0)))
            .when(vertical, |this| this.flex_col())
            .when(full_width, |this| this.w_full())
            .when(line, |this| this.gap_1())
            .when(!line, |this| this.rounded(theme.radius_lg()).bg(theme.muted))
            .children(tabs)
    }
}
