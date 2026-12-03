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
  src/terminal_view.rs  one tab's live terminal: input, scrolling, painting the grid
  src/data.rs           what the shell shows, read through loomfox-core, with sample fallbacks
  src/brand.rs          brandbook colors the theme has no slot for (apricot, success, ...)
  src/fonts.rs          bundled Inter and JetBrains Mono; IBM Plex Mono if installed
  src/theme.rs          hyuskui theme; the dark palette is edited toward the brandbook
  src/icons.rs          hyuskui's Lucide icons
  src/ui/               hyuskui components (button, badge, avatar, tabs, tooltip, kbd,
                        scroll_area, progress, separator, popover, dropdown_menu), copied in
                        and yours to edit
  assets/fonts/         TTFs and their licenses (SIL OFL 1.1)
crates/loomfox-core     no UI: the ~/loomfox folder as data
crates/loomfox-agents   session types (AgentKind, SessionStatus, Session); status from process exit
crates/loomfox-term     terminals: a PTY and screen state (alacritty_terminal), key and color helpers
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

### loomfox-term

`Terminal::spawn(SpawnSpec { program, args, cwd, env, title }, GridSize)` starts a program in a
PTY. It uses `alacritty_terminal` (Apache-2.0) for the PTY, the parser and the screen. None of
its code comes from Zed's GPL `terminal` or `terminal_view` crates. The handle offers:

- `write`, and `paste`, which uses bracketed paste when the program asks for it.
- `resize(GridSize)` and `scroll(lines)` through the scrollback (10,000 lines).
- `snapshot()`: the visible cells (char, fg, bg, bold, italic, underline, strikeout,
  wide-character halves), the cursor's position and shape, and app-cursor mode.
- `events()`, an async channel of `Wakeup`, `Title` (OSC 0/2), `Bell` and `Exited(code)`.
  `apply` records titles and exits from it.
- `title()`, which picks the spawn title, else the program's title, else the program name.
  `exit()` returns the exit code; `kill()` stops the program.

Pure helpers, with unit tests:

- `key_to_bytes`: xterm sequences for printable keys, Enter, Backspace, Tab, Shift+Tab, Esc, the
  arrows (and their application-cursor form), Home and End, PgUp and PgDn, Insert and Delete,
  F1 to F12, Ctrl+letter and Ctrl+symbol, Alt as an ESC prefix, and modifier parameters.
  Command keys map to nothing and stay with the app.
- `Palette`: resolves the 16 ANSI colors, the 256-color table and truecolor. The Loomfox palette
  uses brand colors: fox orange is yellow, apricot is bright yellow, the brand green is green,
  and the default text is chalk on night.

Integration tests run `/bin/sh` and check:

- output reaches the grid;
- exit codes 0 and 3 are observed;
- OSC titles are read;
- typed input reaches the program;
- SGR colors are parsed;
- resizing changes the grid size;
- a missing program doesn't panic.

## The window

- **Top bar**: a centered hyuskui `Tabs` switcher for Companies | Code | Market. Companies and
  Market show a placeholder page.
- **Rail** (64px): one avatar per company read from the core, with a tooltip and a `+` button.
  If `~/loomfox` has no companies, it shows samples (KS, CR, BD, DL).
- **Sidebar** (260px): the company name and a "project · N worktrees" line. Below that, the
  WORKTREES rows (fox avatar, branch, "fox · agent · status", status dot), "main · your shell",
  "+ New worktree" and PROJECTS. Rows are clickable.
- **Main**: a header with the worktree name, the folder its tabs run in, and an `IDE ▾` button.
  Below it is the tab bar. Each tab is a **live terminal**:
  - **Tab contents**: a status icon, a shell or agent mark, the fox (on agent tabs), the title
    and ×. The title is the program's OSC title, else the program name.
  - **Status** comes from the process. A running process is working (green ring), exit 0 is
    done (check), and any other exit needs you (orange).
  - **× kills the process** and closes the tab.
  - **`+`** opens a menu: Terminal (`$SHELL -l`), Claude Code (`claude`) or Codex (`codex`).
    Agents start through `$SHELL -lc`, so they are found on the user's PATH even when the app was
    opened from Finder. If one is missing, the tab prints a one-line message and exits with
    code 127. Tabs in a worktree get `LOOMFOX_FOX` and `LOOMFOX_COMPANY`.
  - **Every worktree has its own tabs.** Each worktree, and each company's "main · your shell",
    starts with one shell tab at launch. Switching worktrees switches the tab set; the
    processes keep running.
  - **Missing folders**: a sample worktree whose folder doesn't exist runs in the company
    folder, and the header says so.
  - **Terminal behavior**: clicking focuses it and keys go to the process. Cmd+V pastes, and
    Cmd+C copies a selection (selection itself is not wired yet); other Cmd shortcuts stay with
    the app. The wheel scrolls the scrollback, the PTY resizes with the panel, and redraws are
    throttled to about 120 a second.
  - **Drawing**: cell backgrounds are quads. Text is painted in shaped runs per style, and each
    run starts at its own column. Characters outside ASCII (wide CJK, emoji, box drawing) are
    painted one at a time, so they can't push a row out of line. Cursors are a block, beam or
    underline, with a hollow block when the tab is unfocused and no cursor after the process
    exits.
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
# Also type into the active tab first; each \n is Enter:
LOOMFOX_SCREENSHOT=/tmp/loomfox.png LOOMFOX_SCREENSHOT_TYPE='ls\necho loomfox\n' \
  cargo run -p loomfox --features screenshot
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

## Stubbed and known gaps

- **Agent state**: status comes from the process alone (running, exit 0, other exit). The app
  doesn't tell an agent that is waiting on you from one that is working yet.
  `sessions/*.jsonl` is not read or written.
- **Terminal**:
  - No mouse selection, so Cmd+C has nothing to copy.
  - No mouse reporting to programs, and the wheel scrolls the scrollback even in full-screen
    programs such as vim or less.
  - No IME composition.
  - No cursor blink.
  - Bold is not drawn as a bright color.
  - The programs' own OSC 4 color changes are ignored.
- **Shortcuts**: Cmd+T and Cmd+W are not bound yet. They pass through untouched, so binding them
  later won't conflict with the terminal.
- **Fox picker**: there isn't one. Agent tabs use the worktree's fox.
- **Sample worktrees**: if the company has no `worktrees/` (true for today's `test_company`), the
  sidebar shows three sample rows, and the subtitle says "(sample)". Their terminals run in the
  company folder.
- **Static UI**: the git status letters in Files, the footer's plan and token numbers, and the
  "IDE", "New worktree" and "All foxes" buttons don't do anything yet.
- **Fonts**: IBM Plex Mono is not bundled. The app uses it when it is installed and falls back to
  the bundled JetBrains Mono.
- **Marks and avatars**: agent marks are text glyphs, not logos, and fox avatars are initials.
