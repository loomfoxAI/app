//! One session tab's terminal: a process in a PTY (loomfox-term) drawn with GPUI.
//!
//! The grid is painted on a canvas: cell backgrounds as quads, then text in runs of one style.
//! Each run starts at its column, and characters outside ASCII are painted one by one at their
//! own column, so a fallback font with other advances can't push the rest of the row out of line.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use gpui::{
    App, Bounds, ClipboardItem, Context, Entity, FocusHandle, Focusable, FontStyle, FontWeight, Hsla, KeyDownEvent,
    MouseButton, MouseDownEvent, Pixels, ScrollEvent, SharedString, StrikethroughStyle, TextAlign, TextRun,
    UnderlineStyle, Window, canvas, div, fill, outline, point, prelude::*, px, size,
};
use loomfox_agents::{AgentKind, SessionStatus};
use loomfox_term::{
    CellSnapshot, CursorShape, GridSize, KeyInput, Palette, Rgb, Snapshot, SpawnSpec, TermColor, Terminal, key_to_bytes,
};

const FONT_SIZE: f32 = 13.0;
const LINE_HEIGHT: f32 = 18.0;
const PADDING: f32 = 12.0;
/// After a burst of output, wait this long before the next redraw, so a flood of output
/// redraws at most ~120 times a second.
const REDRAW_THROTTLE: Duration = Duration::from_millis(8);

/// What a tab runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Launch {
    /// The user's login shell.
    Shell,
    /// An agent CLI, started through the login shell so it is found on the user's PATH even
    /// when the app was opened from Finder.
    Agent(AgentKind),
}

pub struct TerminalView {
    terminal: Option<Terminal>,
    /// Why the process could not start.
    error: Option<String>,
    launch: Launch,
    /// Shown as the title until the program sets one.
    name: String,
    focus: FocusHandle,
    mono: SharedString,
    palette: Palette,
    /// Scroll distance smaller than a line, kept for the next wheel event.
    scroll_remainder: f32,
}

impl TerminalView {
    pub fn new(
        launch: Launch,
        cwd: PathBuf,
        env: HashMap<String, String>,
        mono: SharedString,
        cx: &mut Context<Self>,
    ) -> Self {
        let shell = std::env::var("SHELL").ok().filter(|shell| !shell.is_empty()).unwrap_or_else(|| "/bin/zsh".into());
        let shell_name = std::path::Path::new(&shell)
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| shell.clone());
        let (args, name) = match &launch {
            Launch::Shell => (vec!["-l".to_string()], shell_name.clone()),
            Launch::Agent(agent) => {
                let command = agent.command();
                let script = format!(
                    "command -v {command} >/dev/null 2>&1 || {{ printf '\\033[33mloomfox: `{command}` is not on your PATH \
                     (looked up with {shell_name} -l). Install it, then open a new tab.\\033[0m\\n'; exit 127; }}; exec {command}"
                );
                (vec!["-lc".to_string(), script], agent.label().to_string())
            },
        };
        let spec = SpawnSpec { program: shell, args, cwd, env, title: None };
        let (terminal, error) = match Terminal::spawn(spec, GridSize::default()) {
            Ok(terminal) => (Some(terminal), None),
            Err(error) => (None, Some(format!("Could not start {name}: {error}"))),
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
        Self {
            terminal,
            error,
            launch,
            name,
            focus: cx.focus_handle(),
            mono,
            palette: Palette::loomfox(),
            scroll_remainder: 0.0,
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

    pub fn status(&self) -> SessionStatus {
        match &self.terminal {
            Some(terminal) => SessionStatus::from_exit(terminal.exit()),
            None => SessionStatus::NeedsYou,
        }
    }

    /// Types `text` into the program, for the screenshot check.
    #[cfg(feature = "screenshot")]
    pub fn type_text(&self, text: &str) {
        if let Some(terminal) = &self.terminal {
            terminal.write(text.as_bytes().to_vec());
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(terminal) = &self.terminal else { return };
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
        let Some(terminal) = &self.terminal else { return };
        let delta = event.delta.pixel_delta(px(LINE_HEIGHT)).y;
        self.scroll_remainder += f32::from(delta) / LINE_HEIGHT;
        let lines = self.scroll_remainder.trunc();
        if lines != 0.0 {
            self.scroll_remainder -= lines;
            // Scrolling up (positive delta) goes back into history.
            terminal.scroll(lines as i32);
            cx.notify();
        }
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
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                }),
            )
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
        let exit_line = exit.map(|code| match code {
            Some(code) => format!("Process exited with code {code}. Close the tab, or open a new one with +."),
            None => "Process was stopped by a signal. Close the tab, or open a new one with +.".to_string(),
        });
        root.flex()
            .flex_col()
            .child(
                canvas(
                    move |bounds, window, cx| prepaint(&view, &mono, bounds, window, cx),
                    // No cursor once the program is gone.
                    move |bounds, frame, window, cx| paint(frame, &palette, focused, exit.is_some(), bounds, window, cx),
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
fn prepaint(view: &Entity<TerminalView>, mono: &SharedString, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> Frame {
    let font = gpui::font(mono.clone());
    let text_system = window.text_system();
    let font_id = text_system.resolve_font(&font);
    let cell_width = text_system
        .advance(font_id, px(FONT_SIZE), 'm')
        .map(|advance| advance.width)
        .unwrap_or(px(FONT_SIZE * 0.6));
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

fn paint(frame: Frame, palette: &Palette, focused: bool, exited: bool, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let Some(snapshot) = frame.snapshot else { return };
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
            CursorShape::Underline => fill(Bounds::new(at + point(px(0.0), line_height - px(2.0)), size(width, px(2.0))), color),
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
