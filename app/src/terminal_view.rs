//! One session tab's terminal: a process in a PTY (loomfox-term) drawn with GPUI.
//!
//! The grid is painted on a canvas: cell backgrounds as quads, then text in runs of one style.
//! Each run starts at its column, and characters outside ASCII are painted one by one at their
//! own column, so a fallback font with other advances can't push the rest of the row out of line.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, Bounds, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable, FontStyle, FontWeight, Hsla,
    KeyDownEvent, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollEvent,
    SharedString, StrikethroughStyle, TextAlign, TextRun, UnderlineStyle, Window, canvas, div, fill, outline, point,
    prelude::*, px, size,
};
use loomfox_agents::SessionStatus;
use loomfox_agents::catalog::{AgentSpec, Hooks};
use loomfox_agents::hook;
use loomfox_agents::session::{self, SessionEvent, SessionFile, Tail};
use loomfox_term::{
    CellSnapshot, CursorShape, GridSize, KeyInput, MouseModifiers, MouseReport, Palette, Rgb, Snapshot, SpawnSpec,
    TermColor, TermEvent, Terminal, encode_mouse, key_to_bytes,
};

const FONT_SIZE: f32 = 13.0;
const LINE_HEIGHT: f32 = 18.0;
const PADDING: f32 = 12.0;
/// After a burst of output, wait this long before the next redraw, so a flood of output
/// redraws at most ~120 times a second.
const REDRAW_THROTTLE: Duration = Duration::from_millis(8);
/// How often a tab reads its session file for new statuses.
const SESSION_POLL: Duration = Duration::from_millis(400);

/// What a tab runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Launch {
    /// The user's login shell.
    Shell,
    /// An agent CLI, started through the login shell so it is found on the user's PATH even
    /// when the app was opened from Finder.
    Agent(AgentSpec),
}

impl Launch {
    /// The `agent` field of the session record.
    pub fn agent_name(&self) -> String {
        match self {
            Launch::Shell => "shell".into(),
            Launch::Agent(agent) => agent.id.clone(),
        }
    }
}

/// Where a tab records its session: a new file in the project's `sessions/`.
pub struct Record {
    pub file: SessionFile,
    pub fox: Option<String>,
    pub company: Option<String>,
    pub project: Option<String>,
    /// The task the tab works on: its number, or `old-{folder}`.
    pub task: Option<String>,
}

/// A tab's session file, followed for the statuses the agent's hooks append.
struct Session {
    path: PathBuf,
    tail: Tail,
    reported: Option<SessionStatus>,
    detail: Option<String>,
}

/// The tab's process ended; the shell refreshes git status then.
pub struct Exited;

/// The grid's first cell and a cell's width, as last painted.
type GridPlace = (Point<Pixels>, Pixels);

pub struct TerminalView {
    terminal: Option<Terminal>,
    /// Why the process could not start.
    error: Option<String>,
    launch: Launch,
    session: Option<Session>,
    /// Shown as the title until the program sets one.
    name: String,
    focus: FocusHandle,
    mono: SharedString,
    palette: Palette,
    /// Scroll distance smaller than a line, kept for the next wheel event.
    scroll_remainder: f32,
    /// Where the grid was last painted (its first cell) and a cell's width, to turn mouse
    /// positions into cells.
    grid: Rc<Cell<Option<GridPlace>>>,
    /// The button held down, as last reported to the program.
    held: Option<loomfox_term::MouseButton>,
    /// The cell of the last reported move, so a move within a cell isn't sent again.
    last_cell: Option<(u16, u16)>,
}

impl EventEmitter<Exited> for TerminalView {}

/// The command an agent tab runs, with Loomfox's hooks pointed at the session file.
fn agent_command(agent: &AgentSpec, session: Option<&Path>) -> String {
    let mut command = hook::sh_quote(&agent.command);
    for arg in &agent.args {
        command.push(' ');
        command.push_str(&hook::sh_quote(arg));
    }
    let (Some(session), Ok(exe)) = (session, std::env::current_exe()) else {
        return command;
    };
    match agent.hooks {
        Hooks::Claude => {
            format!("{command} --settings {}", hook::sh_quote(&hook::claude_settings(&exe, session).to_string()))
        },
        Hooks::Codex => format!("{command} -c {}", hook::sh_quote(&hook::codex_notify_override(&exe, session))),
        Hooks::None => command,
    }
}

impl TerminalView {
    pub fn new(
        launch: Launch,
        cwd: PathBuf,
        env: HashMap<String, String>,
        record: Option<Record>,
        meta: serde_json::Value,
        mono: SharedString,
        cx: &mut Context<Self>,
    ) -> Self {
        let shell = std::env::var("SHELL").ok().filter(|shell| !shell.is_empty()).unwrap_or_else(|| "/bin/zsh".into());
        let shell_name = std::path::Path::new(&shell)
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| shell.clone());
        let session_path = record.as_ref().map(|record| record.file.path.clone());
        let (args, name, cmd) = match &launch {
            Launch::Shell => (vec!["-l".to_string()], shell_name.clone(), format!("{shell} -l")),
            Launch::Agent(agent) => {
                let bare = hook::sh_quote(&agent.command);
                let shown = agent.command.replace('\'', "");
                let command = agent_command(agent, session_path.as_deref());
                let script = format!(
                    "command -v {bare} >/dev/null 2>&1 || {{ printf '\\033[33mloomfox: `{shown}` is not on your PATH \
                     (looked up with {shell_name} -l). Install it, then open a new tab.\\033[0m\\n'; exit 127; }}; exec {command}"
                );
                // Tests and screenshots point detection at stub agents; start those, not the real ones.
                let script = match std::env::var("LOOMFOX_AGENT_PATH") {
                    Ok(path) if !path.is_empty() => {
                        format!("export PATH={}:\"$PATH\"; {script}", hook::sh_quote(&path))
                    },
                    _ => script,
                };
                (vec!["-lc".to_string(), script], agent.name.clone(), command)
            },
        };
        let mut env = env;
        if let Launch::Agent(agent) = &launch {
            env.extend(agent.env.iter().cloned());
        }
        if let Some(path) = &session_path {
            env.insert("LOOMFOX_SESSION".into(), path.to_string_lossy().to_string());
        }
        let session = record.map(|record| {
            let start = SessionEvent::Start {
                session: record.file.id.clone(),
                agent: launch.agent_name(),
                fox: record.fox,
                company: record.company,
                project: record.project,
                worktree: cwd.to_string_lossy().to_string(),
                task: record.task,
                cmd: cmd.clone(),
            };
            if let Err(error) = session::append(&record.file.path, start) {
                eprintln!("loomfox: could not write {}: {error}", record.file.path.display());
            }
            Session { tail: Tail::new(&record.file.path), path: record.file.path, reported: None, detail: None }
        });
        let spec = SpawnSpec { program: shell, args, cwd, env, title: None };
        // The session host keeps the program running past this app (quit, update); without
        // one, the tab runs it itself.
        let mut meta = meta;
        meta["launch"] = launch.agent_name().into();
        meta["name"] = name.clone().into();
        if let Some(session) = &session {
            meta["session"] = session.path.to_string_lossy().to_string().into();
        }
        let hosted = crate::host::shared().and_then(|host| match host.spawn(&spec, GridSize::default(), meta) {
            Ok((terminal, _)) => Some(terminal),
            Err(error) => {
                eprintln!("loomfox: the session host couldn't start {name} ({error}); running it here");
                None
            },
        });
        let terminal = match hosted {
            Some(terminal) => Ok(terminal),
            None => {
                Terminal::spawn(spec, GridSize::default()).map_err(|error| format!("Could not start {name}: {error}"))
            },
        };
        Self::with_terminal(terminal, launch, session, name, mono, cx)
    }

    /// A tab for a session the host kept from an earlier app: its output so far, then what
    /// follows. Its session file already has its start.
    pub fn restore(
        host: &std::sync::Arc<crate::host::client::Host>,
        info: &crate::host::Info,
        launch: Launch,
        mono: SharedString,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = info.meta["name"].as_str().unwrap_or(&info.program).to_string();
        let session = info.meta["session"].as_str().map(PathBuf::from).map(|path| Session {
            tail: Tail::new(&path),
            path,
            reported: None,
            detail: None,
        });
        let terminal = host.attach(info).map_err(|error| format!("Could not show {name}: {error}"));
        Self::with_terminal(terminal, launch, session, name, mono, cx)
    }

    fn with_terminal(
        terminal: Result<Terminal, String>,
        launch: Launch,
        session: Option<Session>,
        name: String,
        mono: SharedString,
        cx: &mut Context<Self>,
    ) -> Self {
        let (terminal, error) = match terminal {
            Ok(terminal) => (Some(terminal), None),
            Err(error) => (None, Some(error)),
        };
        if let Some(terminal) = &terminal {
            let events = terminal.events();
            cx.spawn(async move |this, cx| {
                while let Ok(first) = events.recv().await {
                    let mut batch = vec![first];
                    while let Ok(event) = events.try_recv() {
                        batch.push(event);
                    }
                    let applied = this.update(cx, |view, cx| {
                        if let Some(terminal) = view.terminal.as_mut() {
                            batch.iter().for_each(|event| terminal.apply(event));
                        }
                        if let Some(code) = batch.iter().find_map(|event| match event {
                            TermEvent::Exited(code) => Some(*code),
                            _ => None,
                        }) {
                            view.record_exit(code);
                            cx.emit(Exited);
                        }
                        cx.notify();
                    });
                    if applied.is_err() {
                        break;
                    }
                    cx.background_executor().timer(REDRAW_THROTTLE).await;
                }
            })
            .detach();
        }
        if session.is_some() {
            // Follow the statuses the agent's hooks append.
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(SESSION_POLL).await;
                    if this.update(cx, |view, cx| view.poll_session(cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        Self {
            terminal,
            error,
            launch,
            session,
            name,
            focus: cx.focus_handle(),
            mono,
            palette: Palette::loomfox(),
            scroll_remainder: 0.0,
            grid: Rc::default(),
            held: None,
            last_cell: None,
        }
    }

    fn record_exit(&mut self, code: Option<i32>) {
        let hosted = self.terminal.as_ref().is_some_and(Terminal::is_remote);
        if let Some(session) = &mut self.session {
            // Statuses appended before the exit still count for the detail line.
            session.tail.poll();
            // The session host writes the exit line of the programs it runs.
            if hosted {
                return;
            }
            if let Err(error) = session::append(&session.path, SessionEvent::Exit { code }) {
                eprintln!("loomfox: could not write {}: {error}", session.path.display());
            }
        }
    }

    fn poll_session(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else {
            return;
        };
        let mut changed = false;
        for record in session.tail.poll() {
            if let SessionEvent::Status { status, detail } = record.event {
                changed |= session.reported != Some(status) || session.detail != detail;
                session.reported = Some(status);
                session.detail = detail;
            }
        }
        if changed {
            cx.notify();
        }
    }

    pub fn launch(&self) -> &Launch {
        &self.launch
    }

    /// The program's own title (OSC 0/2), else the program name.
    pub fn title(&self) -> String {
        self.terminal
            .as_ref()
            .and_then(|terminal| terminal.program_title())
            .filter(|title| !title.trim().is_empty())
            .unwrap_or(&self.name)
            .to_string()
    }

    /// The process exit first, then what the agent last reported, then running (idle for a
    /// shell at its prompt, working for an agent).
    pub fn status(&self) -> SessionStatus {
        let Some(terminal) = &self.terminal else {
            return SessionStatus::NeedsYou;
        };
        let reported = self.session.as_ref().and_then(|session| session.reported);
        SessionStatus::effective(self.launch == Launch::Shell, reported, terminal.exit())
    }

    /// What the agent said with its last status, such as Claude's notification message.
    pub fn status_detail(&self) -> Option<&str> {
        self.session.as_ref().and_then(|session| session.detail.as_deref())
    }

    #[cfg(feature = "screenshot")]
    pub fn session_path(&self) -> Option<&Path> {
        self.session.as_ref().map(|session| session.path.as_path())
    }

    /// Types `text` into the program, as if typed.
    pub fn type_text(&self, text: &str) {
        if let Some(terminal) = &self.terminal {
            terminal.write(text.as_bytes().to_vec());
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(terminal) = &self.terminal else {
            return;
        };
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        if modifiers.platform {
            // Everything else with Command stays with the app (Cmd+T, Cmd+W, Cmd+K, ...).
            match keystroke.key.as_str() {
                "v" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        terminal.paste(&text);
                        cx.stop_propagation();
                    }
                },
                "c" => {
                    if let Some(text) = terminal.selection_text() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        cx.stop_propagation();
                    }
                },
                _ => {},
            }
            return;
        }
        let input = KeyInput {
            key: &keystroke.key,
            key_char: keystroke.key_char.as_deref(),
            ctrl: modifiers.control,
            alt: modifiers.alt,
            shift: modifiers.shift,
            platform: false,
        };
        if let Some(bytes) = key_to_bytes(&input, terminal.app_cursor()) {
            terminal.write(bytes);
            cx.stop_propagation();
        }
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(terminal) = &self.terminal else {
            return;
        };
        let delta = event.delta.pixel_delta(px(LINE_HEIGHT)).y;
        self.scroll_remainder += f32::from(delta) / LINE_HEIGHT;
        let lines = self.scroll_remainder.trunc();
        if lines != 0.0 {
            self.scroll_remainder -= lines;
            // A program tracking the mouse gets the wheel instead of the scrollback.
            let wheel = if lines > 0.0 { MouseReport::WheelUp } else { MouseReport::WheelDown };
            if !event.modifiers.shift && terminal.mouse_mode().wants(wheel) {
                for _ in 0..(lines.abs() as usize).min(10) {
                    self.report(wheel, event.position, event.modifiers);
                }
                return;
            }
            // Scrolling up (positive delta) goes back into history.
            terminal.scroll(lines as i32);
            cx.notify();
        }
    }
}

impl TerminalView {
    /// The zero-based cell under `position`, clamped to the grid.
    fn cell_at(&self, position: Point<Pixels>) -> Option<(u16, u16)> {
        let (origin, cell_width) = self.grid.get()?;
        let size = self.terminal.as_ref()?.size();
        let col = (f32::from(position.x - origin.x) / f32::from(cell_width)).floor().max(0.0) as u16;
        let row = (f32::from(position.y - origin.y) / LINE_HEIGHT).floor().max(0.0) as u16;
        Some((col.min(size.cols.saturating_sub(1)), row.min(size.rows.saturating_sub(1))))
    }

    /// Sends `report` to the program if it tracks the mouse. Shift keeps the mouse local, as
    /// in other terminals. Returns whether it was sent.
    fn report(&mut self, report: MouseReport, position: Point<Pixels>, modifiers: Modifiers) -> bool {
        let Some(terminal) = &self.terminal else { return false };
        let mode = terminal.mouse_mode();
        if modifiers.shift || !mode.wants(report) {
            return false;
        }
        let Some((col, row)) = self.cell_at(position) else { return false };
        if matches!(report, MouseReport::Move(_)) && self.last_cell == Some((col, row)) {
            return true;
        }
        self.last_cell = Some((col, row));
        let mods = MouseModifiers { shift: false, alt: modifiers.alt, ctrl: modifiers.control };
        if let Some(bytes) = encode_mouse(report, col, row, mods, mode.sgr) {
            terminal.write(bytes);
        }
        true
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let Some(button) = term_button(event.button) else { return };
        if self.report(MouseReport::Press(button), event.position, event.modifiers) {
            self.held = Some(button);
            cx.stop_propagation();
        }
    }

    fn on_mouse_up(&mut self, event: &MouseUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(button) = term_button(event.button) else { return };
        if self.held.take().is_some() && self.report(MouseReport::Release(button), event.position, event.modifiers) {
            cx.stop_propagation();
        }
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _window: &mut Window, _cx: &mut Context<Self>) {
        let held = self.held.filter(|_| event.pressed_button.is_some());
        self.report(MouseReport::Move(held), event.position, event.modifiers);
    }
}

fn term_button(button: MouseButton) -> Option<loomfox_term::MouseButton> {
    match button {
        MouseButton::Left => Some(loomfox_term::MouseButton::Left),
        MouseButton::Middle => Some(loomfox_term::MouseButton::Middle),
        MouseButton::Right => Some(loomfox_term::MouseButton::Right),
        _ => None,
    }
}

impl TerminalView {
    /// The tab is going away (closed, or the app quits) while its process runs: the process is
    /// hung up on, so its session file gets an exit line. Only once. A program in the session
    /// host keeps running when the app quits, and the host writes its exit line.
    pub fn record_hangup(&mut self) {
        let running = self.terminal.as_ref().is_some_and(|terminal| terminal.exit().is_none() && !terminal.is_remote());
        if running && let Some(session) = self.session.take() {
            let _ = session::append(&session.path, SessionEvent::Exit { code: None });
        }
    }
}

impl TerminalView {
    /// The tab was closed: end its program (in the session host too).
    pub fn close(&mut self) {
        if let Some(terminal) = &self.terminal {
            terminal.kill();
        }
    }

    /// The program's pid and the screen's text, for logs.
    pub fn describe(&self) -> Option<(u32, String)> {
        self.terminal.as_ref().map(|terminal| (terminal.pid(), terminal.snapshot().text()))
    }
}

impl Drop for TerminalView {
    fn drop(&mut self) {
        self.record_hangup();
    }
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let background = hsla(self.palette.background);
        let root = div()
            .id("terminal")
            .key_context("Terminal")
            .track_focus(&self.focus)
            .flex_1()
            .min_h_0()
            .min_w_0()
            .size_full()
            .bg(background)
            .cursor_text()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::on_mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_scroll(cx.listener(Self::on_scroll));

        if let Some(error) = &self.error {
            return root.child(
                div()
                    .p(px(PADDING))
                    .font_family(self.mono.clone())
                    .text_size(px(FONT_SIZE))
                    .text_color(hsla(self.palette.ansi[3]))
                    .child(error.clone()),
            );
        }

        let view = cx.entity();
        let focused = self.focus.is_focused(window);
        let exit = self.terminal.as_ref().and_then(|terminal| terminal.exit());
        let mono = self.mono.clone();
        let palette = self.palette.clone();
        let grid = self.grid.clone();
        let exit_line = exit.map(|code| match code {
            Some(code) => {
                format!("Process exited with code {code}. Close the tab, or open a new one with +.")
            },
            None => "Process was stopped by a signal. Close the tab, or open a new one with +.".to_string(),
        });
        root.flex()
            .flex_col()
            .child(
                canvas(
                    move |bounds, window, cx| prepaint(&view, &mono, bounds, window, cx),
                    // No cursor once the program is gone.
                    move |bounds, frame, window, cx| {
                        grid.set(Some((bounds.origin + point(px(PADDING), px(PADDING)), frame.cell_width)));
                        paint(frame, &palette, focused, exit.is_some(), bounds, window, cx)
                    },
                )
                .flex_1()
                .min_h_0()
                .w_full(),
            )
            .when_some(exit_line, |this, line| {
                this.child(
                    div()
                        .flex_none()
                        .px(px(PADDING))
                        .py_1()
                        .border_t_1()
                        .border_color(hsla(self.palette.ansi[0]))
                        .text_xs()
                        .text_color(hsla(self.palette.ansi[8]))
                        .child(line),
                )
            })
    }
}

/// What `paint` needs: the screen and the cell size it was laid out with.
struct Frame {
    snapshot: Option<Snapshot>,
    font: gpui::Font,
    cell_width: Pixels,
}

/// Measures a cell, resizes the PTY to fit `bounds`, and takes the screen.
fn prepaint(
    view: &Entity<TerminalView>,
    mono: &SharedString,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Frame {
    let font = gpui::font(mono.clone());
    let text_system = window.text_system();
    let font_id = text_system.resolve_font(&font);
    let cell_width =
        text_system.advance(font_id, px(FONT_SIZE), 'm').map(|advance| advance.width).unwrap_or(px(FONT_SIZE * 0.6));
    let usable = size(bounds.size.width - px(PADDING * 2.0), bounds.size.height - px(PADDING * 2.0));
    let cols = (f32::from(usable.width) / f32::from(cell_width)).floor().max(1.0) as u16;
    let rows = (f32::from(usable.height) / LINE_HEIGHT).floor().max(1.0) as u16;
    let snapshot = view.update(cx, |view, _| {
        let terminal = view.terminal.as_mut()?;
        terminal.resize(GridSize {
            cols,
            rows,
            cell_width: f32::from(cell_width).round() as u16,
            cell_height: LINE_HEIGHT as u16,
        });
        Some(terminal.snapshot())
    });
    Frame { snapshot, font, cell_width }
}

fn paint(
    frame: Frame,
    palette: &Palette,
    focused: bool,
    exited: bool,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(snapshot) = frame.snapshot else {
        return;
    };
    let cell_width = frame.cell_width;
    let line_height = px(LINE_HEIGHT);
    let origin = bounds.origin + point(px(PADDING), px(PADDING));
    let cell_origin = |col: usize, row: usize| origin + point(cell_width * col as f32, line_height * row as f32);

    // Backgrounds: one quad per run of cells with the same non-default background.
    for (row, cells) in snapshot.rows.iter().enumerate() {
        let mut col = 0;
        while col < cells.len() {
            let bg = cells[col].bg;
            let start = col;
            while col < cells.len() && cells[col].bg == bg {
                col += 1;
            }
            if bg != TermColor::Background {
                let quad = Bounds::new(cell_origin(start, row), size(cell_width * (col - start) as f32, line_height));
                window.paint_quad(fill(quad, hsla(palette.resolve(bg))));
            }
        }
    }

    // The cursor goes under the text, so a block cursor's character is painted on top of it.
    let cursor = snapshot.cursor.filter(|_| !exited);
    if let Some(cursor) = cursor {
        let at = cell_origin(cursor.col, cursor.row);
        let wide = snapshot.rows.get(cursor.row).and_then(|row| row.get(cursor.col)).is_some_and(|cell| cell.wide);
        let width = if wide { cell_width * 2.0 } else { cell_width };
        let color = hsla(palette.cursor);
        let quad = match cursor.shape {
            CursorShape::Block if focused => fill(Bounds::new(at, size(width, line_height)), color),
            CursorShape::Block => outline(Bounds::new(at, size(width, line_height)), color, gpui::BorderStyle::Solid),
            CursorShape::Beam => fill(Bounds::new(at, size(px(2.0), line_height)), color),
            CursorShape::Underline => {
                fill(Bounds::new(at + point(px(0.0), line_height - px(2.0)), size(width, px(2.0))), color)
            },
        };
        window.paint_quad(quad);
    }

    for (row, cells) in snapshot.rows.iter().enumerate() {
        let solid_cursor_col = cursor
            .filter(|cursor| focused && cursor.row == row && cursor.shape == CursorShape::Block)
            .map(|cursor| cursor.col);
        let mut col = 0;
        while col < cells.len() {
            let cell = cells[col];
            if cell.spacer || (cell.c == ' ' && !cell.underline && !cell.strikeout) {
                col += 1;
                continue;
            }
            // A run: same style, ASCII only, not crossing the solid cursor.
            let start = col;
            let mut text = String::new();
            if cell.c.is_ascii() && Some(col) != solid_cursor_col {
                while col < cells.len()
                    && same_style(&cells[col], &cell)
                    && cells[col].c.is_ascii()
                    && !cells[col].spacer
                    && Some(col) != solid_cursor_col
                {
                    text.push(cells[col].c);
                    col += 1;
                }
            } else {
                text.push(cell.c);
                col += 1;
            }
            let trimmed = if cell.underline || cell.strikeout { text.as_str() } else { text.trim_end() };
            if trimmed.is_empty() {
                continue;
            }
            let on_cursor = Some(start) == solid_cursor_col;
            let color = if on_cursor { hsla(palette.background) } else { hsla(palette.resolve(cell.fg)) };
            paint_run(trimmed, &cell, color, &frame.font, cell_origin(start, row), line_height, window, cx);
        }
    }
}

fn same_style(a: &CellSnapshot, b: &CellSnapshot) -> bool {
    a.fg == b.fg && a.bold == b.bold && a.italic == b.italic && a.underline == b.underline && a.strikeout == b.strikeout
}

#[allow(clippy::too_many_arguments)]
fn paint_run(
    text: &str,
    cell: &CellSnapshot,
    color: Hsla,
    font: &gpui::Font,
    origin: gpui::Point<Pixels>,
    line_height: Pixels,
    window: &mut Window,
    cx: &mut App,
) {
    let mut font = font.clone();
    if cell.bold {
        font.weight = FontWeight::BOLD;
    }
    if cell.italic {
        font.style = FontStyle::Italic;
    }
    let run = TextRun {
        len: text.len(),
        font,
        color,
        background_color: None,
        underline: cell.underline.then_some(UnderlineStyle { thickness: px(1.0), color: Some(color), wavy: false }),
        strikethrough: cell.strikeout.then_some(StrikethroughStyle { thickness: px(1.0), color: Some(color) }),
    };
    let line = window.text_system().shape_line(SharedString::from(text.to_string()), px(FONT_SIZE), &[run], None);
    let _ = line.paint(origin, line_height, TextAlign::Left, None, window, cx);
}

fn hsla(color: Rgb) -> Hsla {
    gpui::rgb(((color.r as u32) << 16) | ((color.g as u32) << 8) | color.b as u32).into()
}
