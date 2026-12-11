//! Where a task stands, drawn the same on every screen: the badge (its shape and name in a
//! pill), the line under a task (its shape and words) and the words on its buttons. The state
//! itself comes from [`loomfox_core::task_state`]; nothing here decides it.

use gpui::{AnyElement, App, Hsla, SharedString, div, prelude::*, px};
use loomfox_core::task_state::{Action, TaskState, Tone};

use crate::shell::atoms::glyphs::Glyph;
use crate::shell::pages::onboarding::probed;
use crate::tokens::theme::Theme;

/// The state's colour: its shape's (amber working, orange waits on you, red failed, blue in
/// review, cream done, grey quiet).
pub(in crate::shell) fn state_color(state: &TaskState, theme: &Theme) -> Hsla {
    Glyph::of(state).color(theme)
}

/// The badge: the state's shape and name in a pill of its colour (`badge-{id}-{shape}`).
pub(in crate::shell) fn state_badge(state: &TaskState, id: impl Into<SharedString>, theme: &Theme, cx: &App) -> AnyElement {
    let id: SharedString = id.into();
    let glyph = Glyph::of(state);
    let color = state_color(state, theme);
    let quiet = matches!(glyph, Glyph::Queued | Glyph::NoUpdate | Glyph::AfterRestart);
    probed(
        format!("badge-{id}-{}", glyph.name()),
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(5.0))
            .px(px(8.0))
            .h(px(22.0))
            .rounded_full()
            .border_1()
            .border_color(if quiet { theme.border } else { color.opacity(0.7) })
            .text_xs()
            .whitespace_nowrap()
            .text_color(if quiet { theme.muted_foreground } else { color })
            .child(crate::shell::glyph_mark(glyph, 12.0, format!("badge-{id}"), theme, cx))
            .child(state.name()),
    )
}

/// The line under a task: its shape, then `text` (else the state's own words). The words take
/// the state's colour when it waits on you, failed or is in review; otherwise they stay muted.
pub(in crate::shell) fn state_line(
    state: &TaskState,
    text: Option<String>,
    id: impl Into<SharedString>,
    now: u64,
    theme: &Theme,
    cx: &App,
) -> AnyElement {
    let id: SharedString = id.into();
    let face = state.face(now);
    let colored = matches!(face.tone, Tone::Attention | Tone::Failed | Tone::Review) || (text.is_none() && face.tone == Tone::Live);
    let glyph = Glyph::of(state);
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .min_w_0()
        .child(probed(format!("line-{id}-{}", glyph.name()), crate::shell::glyph_mark(glyph, 12.0, format!("line-{id}"), theme, cx)))
        .child(
            div()
                .min_w_0()
                .text_size(px(12.5))
                .truncate()
                .text_color(if colored { state_color(state, theme) } else { theme.muted_foreground })
                .child(text.unwrap_or(face.label)),
        )
        .into_any_element()
}

/// A state's action as its button says it.
pub(in crate::shell) fn action_label(action: Action) -> &'static str {
    match action {
        Action::Answer => "Answer",
        Action::Reply => "Reply",
        Action::Review => "Review",
        Action::MarkDone => "Mark done",
        Action::OpenTerminal => "Open terminal",
        Action::Stop => "Stop",
        Action::CheckIn => "Check in",
    }
}

#[cfg(test)]
mod tests {
    use super::action_label;
    use loomfox_core::task_state::{Action, TaskState};

    #[test]
    fn every_row_button_has_its_word() {
        let now = 1_800_000_000;
        let states = [
            (TaskState::Working { detail: None }, Some("Stop")),
            (TaskState::Unverified { since: now - 7200, after_restart: false }, Some("Check in")),
            (TaskState::Review, Some("Review")),
            (TaskState::NeedsYou { question: String::new(), since: now }, Some("Answer")),
            (TaskState::Done, None),
        ];
        for (state, word) in states {
            assert_eq!(state.row_action(now).map(action_label), word, "{state:?}");
        }
        assert_eq!(action_label(Action::MarkDone), "Mark done");
    }
}
