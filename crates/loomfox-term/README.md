# loomfox-term

Terminals for [Loomfox](https://loomfox.si), the desktop app and `loomfox` command for running
teams of AI coding agents.

A `Terminal` runs one program in a PTY and keeps its screen with
[`alacritty_terminal`](https://crates.io/crates/alacritty_terminal). A UI reads a snapshot of the
visible cells, sends input, and redraws on events. Key and color helpers are included. There is no
UI here.

Most people want the command instead: `cargo install loomfox`.

Source, docs and issues: <https://github.com/loomfoxAI/loomfox>. Licensed under MIT or Apache-2.0.
