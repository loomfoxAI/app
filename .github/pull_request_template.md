<!-- Keep each pull request to one change. Fill in every section; write "N/A" and why if one doesn't apply. -->

## What and why

<!-- What changes for the person using Loomfox (or for a developer), and why it's needed. -->

## Issue

<!-- Fixes #123 / Refs #123. Outside contributors: link an issue for anything larger than a fix.
     Only link public GitHub issues, not tasks in your own tools. -->

## Before and after

<!-- For any change people can see or feel: screenshots or a short recording, pasted here
     (don't commit them). An offscreen render is fine:
     LOOMFOX_ROOT=/tmp/lf LOOMFOX_SCREENSHOT=/tmp/after.png cargo run -p loomfox-app --features screenshot
     No visible change: write N/A. -->

## How it's tested

<!-- The test that fails without this change, and anything you checked by hand. -->

## Risk

<!-- What could break: data in ~/loomfox, running agent sessions, the CLI's JSON output, macOS-only
     code, agent permissions. "Low, because …" is fine. -->

## AI used

<!-- Which model and tool wrote or helped with this change, for example "Claude Opus 5.5 in Claude
     Code". If none: "None, written by hand". -->

## Checklist

- [ ] `cargo test --workspace` passes
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` shows no warnings
- [ ] I formatted only the code I changed (no workspace-wide `cargo fmt`)
- [ ] Tests used a scratch `LOOMFOX_ROOT` and stub agents, not real ones
- [ ] No personal paths, names, emails, keys or tokens in the diff
- [ ] `docs/DEVELOPING.md` is updated if behavior changed, and ported code is credited in `THIRD_PARTY_NOTICES.md`
