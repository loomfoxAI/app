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

/// The illustrations' paper: their panels are exactly this, so the art has no edge.
pub fn cream() -> Hsla {
    hex(0xf4ead8)
}

/// Ink on cream.
pub fn ink() -> Hsla {
    hex(0x1b1712)
}

pub fn success() -> Hsla {
    hex(0x7ad9a0)
}

/// Working sessions and workers: amber, so green only ever means done.
pub fn working() -> Hsla {
    hex(0xf5b83d)
}

/// Ready sessions: done, waiting to be looked at. Emerald.
pub fn ready() -> Hsla {
    hex(0x34d399)
}

/// A session whose program ended with an error.
pub fn failed() -> Hsla {
    hex(0xf26d6d)
}

/// The task-state tokens' done: a check in warm white. Not [`cream`], the illustrations' paper.
pub fn done() -> Hsla {
    hex(0xfff5df)
}

/// The task-state tokens' quiet grey: queued, no update, waiting on, paused, idle.
pub fn quiet() -> Hsla {
    hex(0x8e8d91)
}

/// The task-state tokens' blue: in review.
pub fn review() -> Hsla {
    hex(0x8ab4ff)
}

pub fn idle() -> Hsla {
    hex(0x6b6a70)
}
