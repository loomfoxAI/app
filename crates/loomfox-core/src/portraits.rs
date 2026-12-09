//! The sample portraits Loomfox offers a new worker, `sample:0` to `sample:6`. They are
//! Loomfox's own art; the app shows them in its picker and the command takes them by number.

/// The sample portraits, all PNG.
pub const SAMPLES: [&[u8]; 7] = [
    include_bytes!("../assets/portraits/fox-0.png"),
    include_bytes!("../assets/portraits/fox-1.png"),
    include_bytes!("../assets/portraits/fox-2.png"),
    include_bytes!("../assets/portraits/fox-3.png"),
    include_bytes!("../assets/portraits/fox-4.png"),
    include_bytes!("../assets/portraits/fox-5.png"),
    include_bytes!("../assets/portraits/fox-6.png"),
];
