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
  src/data.rs           what the shell shows: companies, code projects and worktrees, from
                        loomfox-core and git
  src/brand.rs          brandbook colors the theme has no slot for (apricot, success, ...)
  src/fonts.rs          bundled Inter and JetBrains Mono; IBM Plex Mono if installed
  src/theme.rs          hyuskui theme; the dark palette is edited toward the brandbook
  src/icons.rs          hyuskui's Lucide icons
  src/ui/               hyuskui components (button, badge, avatar, tabs, tooltip, kbd,
                        scroll_area, progress, separator, popover, dropdown_menu, dialog,
                        input, label), copied in
                        and yours to edit
  assets/fonts/         TTFs and their licenses (SIL OFL 1.1)
crates/loomfox-core     no UI: the ~/loomfox folder as data
crates/loomfox-agents   session types, the sessions/*.jsonl format, and `loomfox hook`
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
- `git` runs the `git` command (no libgit2):
  - `list_worktrees` parses `git worktree list --porcelain`.
  - `status` parses `git status --porcelain=v1 -b` into ahead, behind and a changed-file count.
  - `check_branch_name` runs `git check-ref-format --branch`.
  - `add_worktree` runs `git worktree add -b {branch} worktrees/{fox}-{slug} {base}` in `repo/`.
    The slug is the branch with `/` turned into `-`, and a leading `{fox}-` is not repeated.
    Failures return git's stderr.
- `Project::code_worktrees(&foxes)` lists the main checkout (`repo/`) first, then the worktrees
  git knows, then folders under `worktrees/` that git doesn't know. Those are flagged
  `WorktreeKind::NotGit`. Each one records its branch, HEAD and whether its folder exists.

### Session records (loomfox-agents)

Every tab Loomfox opens in a project worktree writes
`projects/{project}/sessions/{YYYY-MM-DD-HHMMSS}-{6 hex}.jsonl`. This includes plain shell tabs,
whose `agent` is `"shell"`. Each file holds one JSON object per line, is append-only, and uses
UTC times:

```
{"ts":"2026-12-03T14:05:09Z","event":"start","session":"2026-12-03-140509-3fa2c1","agent":"claude","fox":"ren","company":"Kitsune Studio","project":"booking","worktree":"/…/worktrees/ren-fix-auth","task":null,"cmd":"claude --settings '…'"}
{"ts":"2026-12-03T14:05:12Z","event":"status","status":"working","detail":"UserPromptSubmit"}
{"ts":"2026-12-03T14:06:40Z","event":"status","status":"needs_you","detail":"Claude needs your permission to use Bash"}
{"ts":"2026-12-03T14:09:02Z","event":"exit","code":0}
```

- `status` is one of `working`, `needs_you`, `ready` or `idle`, and `detail` is optional.
- `code` is `null` when a signal ended the process, or when the tab was closed while the process
  ran.
- The app writes `start` and `exit`. Agents append `status` lines through hook mode.
- Each line is a single append write.

The tab's shell gets `LOOMFOX_SESSION` (the file), `LOOMFOX_COMPANY`, `LOOMFOX_PROJECT` and
`LOOMFOX_FOX`.

**Hook mode.** The app binary doubles as the hook command:

```
loomfox hook --session <file> --claude <HookEvent>    # Claude Code's hook JSON on stdin
loomfox hook --session <file> --codex <payload-json>  # Codex's notify argument
loomfox hook --session <file> --status needs_you [--detail <text>]
```

- **Claude Code** starts as `claude --settings '<json>'`. The JSON is inline and per session, and
  registers one command hook per event. The user's `~/.claude` settings are not touched; Claude
  Code merges these hooks with theirs. The events map to statuses like this:

  | Claude Code event | Status |
  |---|---|
  | `SessionStart` | idle |
  | `UserPromptSubmit`, `PreToolUse`, `PostToolUse` | working |
  | `Notification` | needs_you (Claude's `message` becomes the detail) |
  | `Stop` | ready |

  `PostToolUse` is not in the original mapping. It moves a tab off "needs you" once you answer a
  permission prompt and the tool runs.
- **Codex** starts as `codex -c 'notify=["<loomfox>","hook","--session","<file>","--codex"]'`.
  Codex runs that program with one JSON argument. Its only event, `agent-turn-complete`, maps to
  ready. Otherwise a running Codex tab shows working.

**What a tab shows**: `SessionStatus::effective`.
1. The process exit wins: exit 0 is ready, and any other exit needs you.
2. While the process runs, the agent's latest reported status counts.
3. Without a report, a shell is idle (dashed ring) and an agent is working.

A worktree's dot and the footer's "Needs a look" use each worktree's most urgent tab. Tabs read
their session file every 400ms, reading only complete new lines.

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
  With no companies, the window says where it looked. At launch it selects the first company
  that has a code project.
- **Sidebar** (260px): the company name and a "N code projects · N worktrees" line. Below that,
  each code project (a project with `repo/`) has a section:
  - `main` with "your shell", then one row per worktree.
  - Each row shows the fox avatar, the branch, a "fox · agent · status" line and a status dot.
  - A small git line shows `↑ahead ↓behind · N changed` or `clean`. It says "not a git worktree"
    or "folder missing" instead when that applies.

  A company without code projects says "No code projects yet". Then come "+ New worktree" and
  PROJECTS. Worktrees and git status are read again:
  - off the UI thread every 5 seconds,
  - when the window comes to the front,
  - when a tab's process exits,
  - after creating a worktree.
- **New worktree** opens a hyuskui dialog with these fields:
  - project and fox (from `foxes/`, or none);
  - branch, prefilled with `{fox}/`, which follows the fox while it is just the prefix;
  - base branch, which defaults to the repo's current branch.

  The dialog previews the folder. Create (or Enter) validates the name and runs
  `git worktree add` off the UI thread, then selects the new worktree and opens a shell tab in it.
  If git fails, its message shows in the dialog.
- **Main**: a header with the worktree name, the folder its tabs run in, and an `IDE ▾` button.
  Below it is the tab bar. Each tab is a **live terminal**:
  - **Tab contents**: a status icon, a shell or agent mark, the fox (on agent tabs), the title
    and ×. The title is the program's OSC title, else the program name.
  - **Status** comes from the session record and the process (see "Session records"). Working
    is a green ring, idle a dashed grey ring, ready a blue check and needs you an orange dot. On
    needs you, the header shows the agent's message.
  - **× kills the process** and closes the tab.
  - **`+`** opens the new-tab menu (see "The + menu" below). Agents start through `$SHELL -lc`,
    so they are found on the user's PATH even when the app was opened from Finder. If one is
    missing, the tab prints a one-line message and exits with code 127.
  - **Every worktree has its own tabs.** A worktree gets a shell tab the first time you open it.
    Tab sets are keyed by folder, so they survive reloads. Switching worktrees switches the tab
    set; the processes keep running.
  - **Missing folders**: a worktree git lists whose folder is gone runs in the project folder,
    and the header says so.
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
  real company folder tree; folders open and close on click. `repo/` and the folders in
  `worktrees/` are not expanded. The
  other tabs are placeholders.
- **Footer** (32px): plan meters (Claude, Codex), weekly token use, "Needs a look" and an
  `All N foxes ▾` button.

## The + menu

A popover under the tab bar's `+` (300px):

1. **Search**, focused on open. Typing filters one result list grouped as Open tabs (jumps to
   the tab), Agents (starts it) and Files (the company folder, without `repo/`, `worktrees/`,
   `sessions/` and hidden entries, at most 2000). The last row is "Run `<text>` in a new
   terminal". Ranking: exact, then prefix, then word start, then substring, then letters in
   order (labels only; a worktree or folder counts only as a substring, at a quarter). ↑/↓ move,
   Enter runs, Esc closes. Picking a file opens its folders in the Files panel and marks it; file
   tabs come later.
2. **Quick row**: Terminal (⌘T), Browser and New file (disabled, "Soon"), and a gear for Agent
   settings.
3. **Agents**: one row per agent that is switched on and found on the login shell's PATH, with
   its mark and name. The default agent shows ⌘⌥T. Clicking the row starts it in this worktree
   as the worktree's fox. `›` (or →) opens a submenu:
   - **Run as**: None or any fox of the company. The worktree's fox is preselected.
   - **Open in**: This worktree, or New worktree…, which opens the New worktree dialog with that
     fox. After the worktree is created, the agent starts there as its only tab (no extra shell).
4. **Agent settings…**.

Built-in agents:

| Agent | Command | Status from |
|---|---|---|
| Claude Code | `claude` | Loomfox's hooks |
| Claude Agent Teams | `claude` with `CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS=1` | Loomfox's hooks |
| Codex | `codex` | `notify` |
| Gemini CLI, Cursor Agent, Grok, OpenCode, Amp, Aider | `gemini`, `cursor-agent`, `grok`, `opencode`, `amp`, `aider` | the process (running or exited) |

The agent-teams variable is from Claude Code's docs
(https://code.claude.com/docs/en/agent-teams).

Agent marks are stand-ins, not logos: a rounded tile with one or two letters in a hue per agent.
Tabs use the same mark.

The login shell's PATH is read once in the background (`$SHELL -lc`, between markers, so startup
output such as conda's `(base)` doesn't matter). Each agent's command is looked up on it. The
lookup runs again when Agent settings opens or changes.

### Agent settings and `agents.toml`

The dialog lists every agent with its mark, command, "Found at /path" or "Not installed", and an
on/off switch. Agents that are off are left out of the menu. Custom agents can be edited or
removed. "Add agent" takes a name, a command and optional args (split on spaces).

Changes are saved to `{LOOMFOX_ROOT or ~/loomfox}/globes/{account}/agents.toml`, the globe of the
selected company. The file is written only by these actions. A missing file means "built-ins,
all on". If the file can't be parsed, the dialog shows the error and the built-ins are used.

```toml
[[agent]]
id = "gemini"        # a built-in's id: only switches it
enabled = false

[[agent]]
id = "my-agent"      # anything else: a custom agent
name = "My agent"
command = "my-agent"
args = ["--fast"]
enabled = true       # optional, defaults to true
```

The format is defined in `crates/loomfox-core/src/agents.rs`.

### Keyboard

- ⌘T: a new terminal in the selected worktree.
- ⌘⌥T: start the default agent, which is the last one started from the menu (this run only), else
  Claude Code.
- ⌘W: close the current tab.
- ⌘1–⌘8: switch to that tab. ⌘9 switches to the last tab.

These work with a terminal focused: the terminal passes ⌘-keys it doesn't use on to the app.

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

The screenshot run also understands these variables:

- `LOOMFOX_SCREENSHOT_OPEN_ALL=1` opens a shell in every worktree.
- `LOOMFOX_SCREENSHOT_NEEDS=<branch text>` runs the real `loomfox hook --status needs_you` against
  that worktree's first tab.
- `LOOMFOX_SCREENSHOT_SELECT=<branch text>` selects a worktree.
- `LOOMFOX_SCREENSHOT_DIALOG=1` opens New worktree. Adding `LOOMFOX_SCREENSHOT_CREATE=<branch>`
  also creates that branch through the dialog.
- `LOOMFOX_SCREENSHOT_KEYS=cmd-t,cmd-alt-t` presses those keys with the terminal focused, then
  prints the tab list.
- `LOOMFOX_SCREENSHOT_MENU=1` opens the + menu. Any other value is typed into its search.
  `LOOMFOX_SCREENSHOT_SUBMENU=<agent id>` also opens that agent's submenu.
- `LOOMFOX_SCREENSHOT_AGENTS=1` opens Agent settings.

`LOOMFOX_AGENT_PATH=<dirs>`, for tests and screenshots, replaces the login shell's PATH for agent
detection. Agent tabs also put it at the front of their PATH, so stub agents start instead of the
real ones.

Point `LOOMFOX_ROOT` at a scratch folder for these checks: opening tabs writes session files.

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

- **Agent state**:
  - Claude Code doesn't report the moment you answer a permission prompt; the next
    `PreToolUse`/`PostToolUse` does.
  - Codex reports only turn completion, so "needs you" (approvals) is not visible for Codex.
  - Other agents show working or exited.
  - Sessions are not resumed or listed after a restart.
  - Quitting the app does not write `exit` lines; closing a tab does.
- **Worktrees**: there is no file watcher; reloads run on the timer, on focus, on exit and on
  create. Removing a worktree is not in the UI. Tabs of a worktree that disappears keep running
  but are hidden.
- **Terminal**:
  - No mouse selection, so Cmd+C has nothing to copy.
  - No mouse reporting to programs, and the wheel scrolls the scrollback even in full-screen
    programs such as vim or less.
  - No IME composition.
  - No cursor blink.
  - Bold is not drawn as a bright color.
  - The programs' own OSC 4 color changes are ignored.
- **+ menu**: Browser and New file are placeholders. Picking a file reveals it in Files instead
  of opening it. Custom agents get no status hooks. The last-used agent is not saved across
  restarts. The submenu has no keyboard navigation of its own (→ opens it, ← and Esc close it,
  then use the mouse).
- **Static UI**: the footer's plan and token numbers, and the "IDE" and "All foxes" buttons,
  don't do anything yet. Files has no git letters.
- **Fonts**: IBM Plex Mono is not bundled. The app uses it when it is installed and falls back to
  the bundled JetBrains Mono.
- **Marks and avatars**: agent marks are letter tiles, not logos, and fox avatars are initials.

## Build the macOS app

```sh
scripts/bundle-macos.sh            # builds target/release/Loomfox.app
scripts/bundle-macos.sh --install  # also copies it to /Applications
```

The bundle holds the release binary, `Info.plist` (bundle id `si.loomfox.app`) and the icon from `app/assets/icon/AppIcon.icns`. Fonts are compiled into the binary. It is signed ad hoc so it runs on this Mac; sharing it with others needs a Developer ID signature and notarization. Set `LOOMFOX_ROOT` to open a folder other than `~/loomfox` (with Finder: `open --env LOOMFOX_ROOT=/path Loomfox.app`).
