# Loomfox (desktop app)

One desktop app with three modes: **Companies** (Slack-like AI companies of foxes), **Code** (an
agent development environment, Orca-style) and **Market**. This repository is the skeleton, with
the Code mode shell first. It is written in Rust with [GPUI](https://www.gpui.rs) and
[hyuskui](https://ui.hyuskui.com) components.

## Layout

```
Cargo.toml              workspace; pins GPUI to the Zed commit hyuskui is tested against
rust-toolchain.toml     Rust 1.100.0, the version that Zed commit builds with
app/                    binary `loomfox`: the GPUI window
  src/main.rs           opens the window (1440x900, transparent titlebar)
  src/shell.rs          the Code mode shell (see "The window" below)
  src/data.rs           what the shell shows, read through loomfox-core, with sample fallbacks
  src/brand.rs          brandbook colors the theme has no slot for (apricot, success, ...)
  src/fonts.rs          bundled Inter and JetBrains Mono; IBM Plex Mono if installed
  src/theme.rs          hyuskui theme; the dark palette is edited toward the brandbook
  src/icons.rs          hyuskui's Lucide icons
  src/ui/               hyuskui components (button, badge, avatar, tabs, tooltip, kbd,
                        scroll_area, progress, separator, popover), copied in and yours to edit
  assets/fonts/         TTFs and their licenses (SIL OFL 1.1)
crates/loomfox-core     no UI: the ~/loomfox folder as data
crates/loomfox-agents   session types (AgentKind, SessionStatus, Session) and a stub source
crates/loomfox-term     placeholder for the terminal; a sample transcript for now
```

### loomfox-core

Reads the `~/loomfox` folder described in `~/loomfox/README.md`:

- `Loomfox::open(root)` then `globes()` then `companies()` then `projects()` and `foxes()`, then
  `Project::worktrees(&fox_names)`, plus `sessions()`, `channels()` and `repo()`.
- Every listing tolerates missing pieces: a missing folder is an empty list, and a missing or
  broken `*.toml` falls back to the folder name. Hidden entries (`.DS_Store`, `.git`) are skipped.
- `worktrees/{fox}-{branch}` is split against the company's fox names first (longest wins), so
  names with `-` work. Otherwise it splits on the first `-`.
- `Scope::new(globe, company, fox)` resolves:
  - `skills()`: one entry per name, the most specific level winning (fox, then company, then globe).
  - `memories()`: every memory file at every level, fox first. Memories are all loaded; they don't
    shadow each other.

  Both list files only. Reading them is the agent runtime's job.
- `list_dir(path)` lists a folder with directories first. The Files panel uses it.

Unit tests build a tempdir fixture of a small `~/loomfox`.

## The window

- **Top bar**: a centered hyuskui `Tabs` switcher for Companies | Code | Market. Companies and
  Market show a placeholder page.
- **Rail** (64px): one avatar per company read from the core, with a tooltip and a `+` button.
  If `~/loomfox` has no companies, it shows samples (KS, CR, BD, DL).
- **Sidebar** (260px): the company name and a "project · N worktrees" line. Below that, the
  WORKTREES rows (fox avatar, branch, "fox · agent · status", status dot), "main · your shell",
  "+ New worktree" and PROJECTS. Rows are clickable.
- **Main**: a header with the worktree name, its path and an `IDE ▾` button. Then the session tab
  bar: status icon, agent mark, fox, task and ×, then `+`. Below it, a monospace terminal area
  with sample agent output.
- **Right panel** (300px): icon tabs for Files, Agents, Source control and Checks. Files shows the
  real company folder tree; folders open and close on click, and `repo/` is not expanded. The
  other tabs are placeholders.
- **Footer** (32px): plan meters (Claude, Codex), weekly token use, "Needs a look" and an
  `All N foxes ▾` button.

## Run

```sh
cargo run -p loomfox          # opens the window (macOS)
cargo test                    # core, agents and term unit tests
cargo clippy --workspace --all-targets
```

The app reads `~/loomfox`. Set `LOOMFOX_ROOT=/some/folder` to point it elsewhere.

You can check the layout without Screen Recording permission. This renders the window offscreen
through GPUI's test-support, saves a PNG and quits:

```sh
LOOMFOX_SCREENSHOT=/tmp/loomfox.png cargo run -p loomfox --features screenshot
```

### Build notes

- `gpui_platform` is built with two features:
  - `font-kit`: without it, gpui_macos falls back to a no-op text system and draws no text at all.
  - `runtime_shaders`: compiles the Metal shaders when the app starts. Building then doesn't need
    Xcode's Metal Toolchain, a separate download (`xcodebuild -downloadComponent MetalToolchain`).
    Once that toolchain is installed, you can drop the feature to precompile the shaders.
- The workspace mirrors Zed's `[patch.crates-io]` entries (async-task, async-process, calloop) so
  the GPUI git dependencies resolve.
- The hyuskui components came from the hyuskui repo's CLI (`crates/hyuskui`, 0.0.7). The installed
  `cargo-hyuskui` (0.1.0) ships an older registry without `scroll-area`. `theme.rs` is the registry
  version with the dark palette edited.

## Stubbed

- **Sessions**: `loomfox-agents::StubSessions` returns the same four sample sessions for every
  worktree. No PTY, no agent processes, and `sessions/*.jsonl` is not parsed.
- **Terminal**: `loomfox-term` is a placeholder. The plan is `alacritty_terminal` (Apache-2.0)
  drawn with GPUI. Zed's GPL `terminal_view` must not be copied.
- **Worktrees**: if the company has no `worktrees/` (true for today's `test_company`), the sidebar
  shows three sample rows, and the subtitle says "(sample)". Status and agent for real worktrees
  are placeholders (claude, idle).
- Git status letters in Files, the footer's plan and token numbers, and the "IDE", "+", "New
  worktree" and "All foxes" buttons are static.
- **Fonts**: IBM Plex Mono is not bundled. The app uses it when it is installed and falls back to
  the bundled JetBrains Mono.
- The agent marks are text glyphs, not logos. The fox avatars are initials, not portraits.
