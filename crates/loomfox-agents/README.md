# loomfox-agents

Agent sessions for [Loomfox](https://loomfox.si), the desktop app and `loomfox` command for running
teams of AI coding agents.

A session is one worker running one coding agent (Claude Code, Codex, Gemini CLI and others) in a
git worktree. This crate has the agents Loomfox can start, the session record format, and the hook
agents report their state through. The terminal itself lives in `loomfox-term`.

Most people want the command instead: `cargo install loomfox`.

Source, docs and issues: <https://github.com/loomfoxAI/loomfox>. Licensed under MIT or Apache-2.0.
