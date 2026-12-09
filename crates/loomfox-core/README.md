# loomfox-core

The data layer of [Loomfox](https://loomfox.si), the desktop app and `loomfox` command for running
teams of AI coding agents.

Everything Loomfox knows lives in plain folders under `~/loomfox`: companies, workers, projects,
tasks (one Markdown file each), git worktrees, channels, skills and memories. This crate reads and
writes them, and has no UI. The app and the command both go through it, so they always agree.

Most people want the command instead: `cargo install loomfox`.

Source, docs and issues: <https://github.com/loomfoxAI/loomfox>. Licensed under MIT or Apache-2.0.
