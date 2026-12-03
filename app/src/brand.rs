//! Brandbook colors that the shadcn-shaped theme has no slot for.

use gpui::{Hsla, rgb};

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

/// The darker of the two panel shades (sidebar, right panel, footer).
pub fn panel() -> Hsla {
    hex(0x101011)
}

/// The lighter panel shade (headers, the active tab).
pub fn panel_raised() -> Hsla {
    hex(0x141416)
}

pub fn fox_orange() -> Hsla {
    hex(0xff9a4b)
}

pub fn apricot() -> Hsla {
    hex(0xffc28c)
}

pub fn success() -> Hsla {
    hex(0x7ad9a0)
}

/// Ready sessions: done, waiting to be looked at.
pub fn ready() -> Hsla {
    hex(0x7aa7ff)
}

pub fn idle() -> Hsla {
    hex(0x6b6a70)
}
