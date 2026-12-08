//! A project's tile: its letters, picture, icon or emoji on a soft tint, as set in Project
//! settings, else its initials in a colour taken from its name (so it stays the same).

use gpui::{AnyElement, FontWeight, Hsla, IntoElement, ParentElement, Styled, div, img, px, rgb};
use loomfox_core::project::{IconKind, ProjectIcon, initials};

use crate::data::ProjectView;
use crate::tokens::icons::{
    BOOK_OPEN, BOT, CODE, FLASK_CONICAL, GLOBE, HEART, HOUSE, LAYERS, PALETTE, SHIELD, STAR,
    TERMINAL, icon,
};

/// The swatches, by the name kept in `project.toml`: (tile, text).
pub(in crate::shell) const SWATCHES: [(&str, u32, u32); 7] = [
    ("red", 0x3d1f1f, 0xff8a80),
    ("orange", 0x3a2a1a, 0xffc28c),
    ("yellow", 0x3a331a, 0xf2d06b),
    ("green", 0x1f3a2a, 0x7ad9a0),
    ("teal", 0x16332f, 0x6fd6c8),
    ("violet", 0x2c2540, 0xb8a6ff),
    ("pink", 0x3a1f30, 0xf59ac8),
];

/// The icons a project can use, by the name kept in `project.toml`.
pub(in crate::shell) const ICONS: [(&str, &[u8]); 12] = [
    ("code", CODE),
    ("terminal", TERMINAL),
    ("globe", GLOBE),
    ("star", STAR),
    ("heart", HEART),
    ("book", BOOK_OPEN),
    ("flask", FLASK_CONICAL),
    ("layers", LAYERS),
    ("bot", BOT),
    ("house", HOUSE),
    ("palette", PALETTE),
    ("shield", SHIELD),
];

/// The swatch a name gets when no colour is picked: the same name, the same colour.
pub(in crate::shell) fn auto_swatch(name: &str) -> usize {
    // FNV-1a: stable across runs and builds, unlike the std hasher.
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    (hash % SWATCHES.len() as u64) as usize
}

/// (tile, text) colours for a picked colour (a swatch name or `#rrggbb`), else the name's.
pub(in crate::shell) fn colors(name: &str, color: Option<&str>) -> (Hsla, Hsla) {
    if let Some(hex) = color
        .and_then(|color| color.strip_prefix('#'))
        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
    {
        let fg: Hsla = rgb(hex).into();
        return (fg.opacity(0.22), fg);
    }
    let ix = color
        .and_then(|color| SWATCHES.iter().position(|(key, _, _)| *key == color))
        .unwrap_or_else(|| auto_swatch(name));
    let (_, bg, fg) = SWATCHES[ix];
    (rgb(bg).into(), rgb(fg).into())
}

/// The tile for `project`, `size` points square.
pub(in crate::shell) fn project_tile(project: &ProjectView, size: f32) -> AnyElement {
    tile(&project.name, project.icon.as_ref(), size)
}

/// A company's tile: its icon when it has one, else its initials as before.
pub(in crate::shell) fn company_tile(company: &crate::data::CompanyView, size: f32) -> AnyElement {
    match &company.icon {
        Some(choice) => tile(&company.name, Some(choice), size),
        None => crate::ui::avatar::Avatar::new(company.initials.clone())
            .size(px(size))
            .radius(px(size / 4.0))
            .into_any_element(),
    }
}

/// The tile for a project called `name` drawn with `icon` (None: its initials).
pub(in crate::shell) fn tile(name: &str, icon_choice: Option<&ProjectIcon>, size: f32) -> AnyElement {
    let (bg, fg) = colors(name, icon_choice.and_then(|icon| icon.color.as_deref()));
    let base = || {
        div()
            .flex_none()
            .size(px(size))
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .rounded(px((size * 0.23).max(3.0)))
            .bg(bg)
            .text_color(fg)
    };
    let letters = |text: String| {
        base()
            .text_size(px(size * 0.45))
            .font_weight(FontWeight::SEMIBOLD)
            .child(text)
            .into_any_element()
    };
    match icon_choice {
        Some(ProjectIcon {
            kind: IconKind::Avatar,
            value,
            ..
        }) => img(std::path::PathBuf::from(value))
            .flex_none()
            .size(px(size))
            .rounded(px((size * 0.23).max(3.0)))
            .into_any_element(),
        Some(ProjectIcon {
            kind: IconKind::Icon,
            value,
            ..
        }) => match ICONS.iter().find(|(key, _)| key == value) {
            Some((_, data)) => base()
                .child(icon(data).size(px(size * 0.6)).text_color(fg))
                .into_any_element(),
            None => letters(initials(name)),
        },
        Some(ProjectIcon {
            kind: IconKind::Emoji,
            value,
            ..
        }) => base()
            .text_size(px(size * 0.62))
            .child(value.clone())
            .into_any_element(),
        Some(ProjectIcon {
            kind: IconKind::Letters,
            value,
            ..
        }) if !value.is_empty() => letters(value.clone()),
        _ => letters(initials(name)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_keeps_its_colour_and_a_picked_one_wins() {
        assert_eq!(
            auto_swatch("rate-rust-migration"),
            auto_swatch("rate-rust-migration")
        );
        let names = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
        assert!(
            names
                .iter()
                .map(|name| auto_swatch(name))
                .collect::<std::collections::HashSet<_>>()
                .len()
                > 1
        );
        let (_, violet) = colors("anything", Some("violet"));
        assert_eq!(violet, rgb(0xb8a6ff).into());
        let (_, custom) = colors("anything", Some("#123456"));
        assert_eq!(custom, rgb(0x123456).into());
    }
}
