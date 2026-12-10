//! The sample portraits Loomfox offers a new worker, `sample:0` to `sample:14`. They are
//! Loomfox's own art; the app shows them in its picker and the command takes them by number.
//! `fox-7` to `fox-14` were generated for Loomfox with Higgsfield (Nano Banana Pro),
//! 2026-12-11, in the style of the first seven. No third-party credit applies.

/// The sample portraits, all PNG.
pub const SAMPLES: [&[u8]; 15] = [
    include_bytes!("../assets/portraits/fox-0.png"),
    include_bytes!("../assets/portraits/fox-1.png"),
    include_bytes!("../assets/portraits/fox-2.png"),
    include_bytes!("../assets/portraits/fox-3.png"),
    include_bytes!("../assets/portraits/fox-4.png"),
    include_bytes!("../assets/portraits/fox-5.png"),
    include_bytes!("../assets/portraits/fox-6.png"),
    include_bytes!("../assets/portraits/fox-7.png"),
    include_bytes!("../assets/portraits/fox-8.png"),
    include_bytes!("../assets/portraits/fox-9.png"),
    include_bytes!("../assets/portraits/fox-10.png"),
    include_bytes!("../assets/portraits/fox-11.png"),
    include_bytes!("../assets/portraits/fox-12.png"),
    include_bytes!("../assets/portraits/fox-13.png"),
    include_bytes!("../assets/portraits/fox-14.png"),
];
