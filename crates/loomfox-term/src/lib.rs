//! Terminals for session tabs.
//!
//! A [`Terminal`] runs one program in a PTY and keeps its screen with `alacritty_terminal`
//! (Apache-2.0). The UI reads a [`Snapshot`] of the visible cells, sends input with
//! [`Terminal::write`], and redraws when [`Terminal::events`] yields. Nothing here comes from
//! Zed's GPL `terminal` or `terminal_view` crates.

mod color;
mod keys;
mod mouse;

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{CursorShape as VteCursorShape, Processor};

pub use color::{Palette, Rgb, TermColor, rgb};
pub use keys::{KeyInput, key_to_bytes};
pub use mouse::{MouseButton, MouseMode, MouseModifiers, MouseReport, MouseTracking, encode_mouse};

/// What to run, and where.
#[derive(Clone, Debug, Default)]
pub struct SpawnSpec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: HashMap<String, String>,
    /// A title to show until the program sets one.
    pub title: Option<String>,
}

/// The terminal's size: the grid and the pixel size of one cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridSize {
    pub cols: u16,
    pub rows: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

impl Default for GridSize {
    fn default() -> Self {
        Self { cols: 80, rows: 24, cell_width: 8, cell_height: 16 }
    }
}

impl GridSize {
    fn window_size(self) -> WindowSize {
        WindowSize {
            num_lines: self.rows.max(1),
            num_cols: self.cols.max(1),
            cell_width: self.cell_width,
            cell_height: self.cell_height,
        }
    }

    fn term_size(self) -> TermSize {
        TermSize::new(self.cols.max(1) as usize, self.rows.max(1) as usize)
    }
}

/// Something the UI may want to react to. Every variant means "redraw".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TermEvent {
    /// New output.
    Wakeup,
    /// The program set its title (OSC 0/2). `None` resets it.
    Title(Option<String>),
    Bell,
    /// The program exited. `None` if it was killed by a signal.
    Exited(Option<i32>),
}

/// A PTY owned by another process (the session host): where input, resizes and kills go.
/// The output comes back through the [`Feed`] [`Terminal::remote`] returns.
pub trait Backend: Send + Sync {
    /// Input the terminal itself sends: answers to the program's queries.
    fn input(&self, bytes: Vec<u8>);
    /// Input the user typed or pasted here. When several apps show one program, only the one
    /// typed into last answers its queries.
    fn typed(&self, bytes: Vec<u8>) {
        self.input(bytes);
    }
    fn resize(&self, size: GridSize);
    fn kill(&self);
}

/// Where a terminal's input goes: its own PTY loop, or a [`Backend`].
#[derive(Clone)]
enum Io {
    Local(EventLoopSender),
    Remote(Arc<dyn Backend>),
}

impl Io {
    fn input(&self, bytes: Vec<u8>) {
        match self {
            Io::Local(sender) => {
                let _ = sender.send(Msg::Input(bytes.into()));
            },
            Io::Remote(backend) => backend.input(bytes),
        }
    }
}

/// Forwards alacritty's events to the UI's channel, and answers the PTY for it.
#[derive(Clone)]
struct Listener {
    events: async_channel::Sender<TermEvent>,
    pty: Arc<FairMutex<Option<Io>>>,
    /// Set while old output is replayed: queries in it (cursor position, colours, device
    /// attributes) must not be answered into the live program as if typed.
    replaying: Arc<std::sync::atomic::AtomicBool>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let event = match event {
            Event::Wakeup => TermEvent::Wakeup,
            Event::Title(title) => TermEvent::Title(Some(title)),
            Event::ResetTitle => TermEvent::Title(None),
            Event::Bell => TermEvent::Bell,
            Event::ChildExit(status) => TermEvent::Exited(status.code()),
            // Replies to queries such as cursor position reports.
            Event::PtyWrite(text) => {
                if self.replaying.load(std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                if let Some(io) = self.pty.lock().as_ref() {
                    io.input(text.into_bytes());
                }
                return;
            },
            _ => return,
        };
        // The channel is unbounded, so this only fails once the UI dropped the terminal.
        let _ = self.events.try_send(event);
    }
}

/// How the cursor is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Beam,
    Underline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorSnapshot {
    pub col: usize,
    /// Row on screen, 0 at the top.
    pub row: usize,
    pub shape: CursorShape,
}

/// One cell as the UI draws it. `fg` and `bg` are already swapped for inverse video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellSnapshot {
    pub c: char,
    pub fg: TermColor,
    pub bg: TermColor,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
    /// The first half of a double-width character; the next cell is its spacer.
    pub wide: bool,
    /// The second half of a double-width character: draw nothing.
    pub spacer: bool,
}

impl Default for CellSnapshot {
    fn default() -> Self {
        Self {
            c: ' ',
            fg: TermColor::Foreground,
            bg: TermColor::Background,
            bold: false,
            italic: false,
            underline: false,
            strikeout: false,
            wide: false,
            spacer: false,
        }
    }
}

/// The visible screen.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub cols: usize,
    pub rows: Vec<Vec<CellSnapshot>>,
    /// `None` while scrolled away from the bottom or hidden by the program.
    pub cursor: Option<CursorSnapshot>,
    /// Lines scrolled back from the bottom.
    pub display_offset: usize,
    /// DECCKM, for [`key_to_bytes`].
    pub app_cursor: bool,
}

impl Snapshot {
    /// The screen as plain text, one line per row with trailing spaces trimmed.
    pub fn text(&self) -> String {
        self.rows
            .iter()
            .map(|row| {
                let line: String = row.iter().filter(|cell| !cell.spacer).map(|cell| cell.c).collect();
                line.trim_end().to_string()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// A program running in a PTY, and its screen.
pub struct Terminal {
    term: Arc<FairMutex<Term<Listener>>>,
    pty: Io,
    events: async_channel::Receiver<TermEvent>,
    size: GridSize,
    pid: u32,
    program: String,
    spec_title: Option<String>,
    title: Option<String>,
    exit: Option<Option<i32>>,
}

impl Terminal {
    /// Starts `spec.program` in a new PTY of `size`.
    pub fn spawn(spec: SpawnSpec, size: GridSize) -> io::Result<Self> {
        let mut env = spec.env.clone();
        env.entry("TERM".into()).or_insert_with(|| "xterm-256color".into());
        env.entry("COLORTERM".into()).or_insert_with(|| "truecolor".into());
        let options = tty::Options {
            shell: Some(tty::Shell::new(spec.program.clone(), spec.args.clone())),
            working_directory: Some(spec.cwd.clone()),
            // Keep the last output of a program that exits right away.
            drain_on_exit: true,
            env,
            #[cfg(target_os = "windows")]
            escape_args: true,
        };
        let pty = tty::new(&options, size.window_size(), 0)?;
        let pid = pty.child().id();

        let (sender, events) = async_channel::unbounded();
        let pty_slot = Arc::new(FairMutex::new(None));
        let listener = Listener { events: sender, pty: pty_slot.clone(), replaying: Arc::default() };
        let config = Config { scrolling_history: 10_000, ..Config::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &size.term_size(), listener.clone())));
        let event_loop = EventLoop::new(term.clone(), listener, pty, true, false)?;
        let channel = Io::Local(event_loop.channel());
        *pty_slot.lock() = Some(channel.clone());
        event_loop.spawn();

        let program = std::path::Path::new(&spec.program)
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or(spec.program.clone());
        Ok(Self { term, pty: channel, events, size, pid, program, spec_title: spec.title, title: None, exit: None })
    }

    /// A terminal for a program running in another process's PTY (`pid`, started as
    /// `program`): its screen is kept here from the output given to the returned [`Feed`].
    /// Dropping it leaves the program running; [`Terminal::kill`] stops it.
    pub fn remote(backend: Arc<dyn Backend>, pid: u32, program: &str, size: GridSize) -> (Self, Feed) {
        let (sender, events) = async_channel::unbounded();
        let io = Io::Remote(backend);
        let replaying = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let listener = Listener {
            events: sender.clone(),
            pty: Arc::new(FairMutex::new(Some(io.clone()))),
            replaying: replaying.clone(),
        };
        let config = Config { scrolling_history: 10_000, ..Config::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &size.term_size(), listener)));
        let program = std::path::Path::new(program)
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or(program.to_string());
        let feed = Feed { term: term.clone(), parser: Processor::new(), events: sender, replaying };
        let terminal = Self { term, pty: io, events, size, pid, program, spec_title: None, title: None, exit: None };
        (terminal, feed)
    }

    /// Events from the PTY thread. Await `recv()` to know when to redraw, then call
    /// [`Terminal::apply`] for each event.
    pub fn events(&self) -> async_channel::Receiver<TermEvent> {
        self.events.clone()
    }

    /// Records a title or exit from `event`.
    pub fn apply(&mut self, event: &TermEvent) {
        match event {
            TermEvent::Title(title) => self.title = title.clone(),
            TermEvent::Exited(code) => self.exit = Some(*code),
            TermEvent::Wakeup | TermEvent::Bell => {},
        }
    }

    /// Drains pending events without waiting and applies them. Returns how many there were.
    pub fn poll(&mut self) -> usize {
        let mut count = 0;
        while let Ok(event) = self.events.try_recv() {
            self.apply(&event);
            count += 1;
        }
        count
    }

    /// Sends input to the program. Typing scrolls back to the bottom, as in most terminals.
    pub fn write(&self, bytes: impl Into<Vec<u8>>) {
        let bytes = bytes.into();
        if bytes.is_empty() || self.exit.is_some() {
            return;
        }
        {
            let mut term = self.term.lock();
            if term.grid().display_offset() != 0 {
                term.scroll_display(Scroll::Bottom);
            }
        }
        match &self.pty {
            Io::Remote(backend) => backend.typed(bytes),
            local => local.input(bytes),
        }
    }

    /// Pastes `text`, wrapped in bracketed-paste markers when the program asked for them.
    pub fn paste(&self, text: &str) {
        let bracketed = self.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        let text = sanitize_paste(text);
        if bracketed {
            self.write(format!("\x1b[200~{text}\x1b[201~"));
        } else {
            self.write(text);
        }
    }

    pub fn resize(&mut self, size: GridSize) {
        if size == self.size || size.cols == 0 || size.rows == 0 {
            return;
        }
        self.size = size;
        self.term.lock().resize(size.term_size());
        match &self.pty {
            Io::Local(sender) => {
                let _ = sender.send(Msg::Resize(size.window_size()));
            },
            Io::Remote(backend) => backend.resize(size),
        }
    }

    pub fn size(&self) -> GridSize {
        self.size
    }

    /// Scrolls the view by `lines`: positive goes back into history.
    pub fn scroll(&self, lines: i32) {
        if lines != 0 {
            self.term.lock().scroll_display(Scroll::Delta(lines));
        }
    }

    /// Whether the program switched arrows to application mode (DECCKM), for [`key_to_bytes`].
    pub fn app_cursor(&self) -> bool {
        self.term.lock().mode().contains(TermMode::APP_CURSOR)
    }

    /// The mouse events the program asked for, if any.
    pub fn mouse_mode(&self) -> MouseMode {
        let term = self.term.lock();
        let mode = term.mode();
        let tracking = if mode.contains(TermMode::MOUSE_MOTION) {
            MouseTracking::Motion
        } else if mode.contains(TermMode::MOUSE_DRAG) {
            MouseTracking::Drag
        } else if mode.contains(TermMode::MOUSE_REPORT_CLICK) {
            MouseTracking::Click
        } else {
            MouseTracking::Off
        };
        MouseMode { tracking, sgr: mode.contains(TermMode::SGR_MOUSE) }
    }

    /// The visible screen, read under the terminal's lock.
    pub fn snapshot(&self) -> Snapshot {
        let term = self.term.lock();
        let content = term.renderable_content();
        let cols = term.columns();
        let lines = term.screen_lines();
        let offset = content.display_offset as i32;
        let mut rows = vec![vec![CellSnapshot::default(); cols]; lines];
        for indexed in content.display_iter {
            let row = indexed.point.line.0 + offset;
            let col = indexed.point.column.0;
            if row < 0 || row as usize >= lines || col >= cols {
                continue;
            }
            let cell = &indexed.cell;
            let flags = cell.flags;
            let (mut fg, mut bg) = (TermColor::from(cell.fg), TermColor::from(cell.bg));
            if flags.contains(Flags::DIM)
                && let TermColor::Indexed(index @ 0..=7) = fg
            {
                fg = TermColor::Dim(index);
            } else if flags.contains(Flags::DIM) && fg == TermColor::Foreground {
                fg = TermColor::DimForeground;
            }
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            rows[row as usize][col] = CellSnapshot {
                c: if flags.contains(Flags::HIDDEN) { ' ' } else { cell.c },
                fg,
                bg,
                bold: flags.contains(Flags::BOLD),
                italic: flags.contains(Flags::ITALIC),
                underline: flags.intersects(Flags::ALL_UNDERLINES),
                strikeout: flags.contains(Flags::STRIKEOUT),
                wide: flags.contains(Flags::WIDE_CHAR),
                spacer: flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER),
            };
        }
        let cursor_row = content.cursor.point.line.0 + offset;
        let shape = match content.cursor.shape {
            VteCursorShape::Block | VteCursorShape::HollowBlock => Some(CursorShape::Block),
            VteCursorShape::Beam => Some(CursorShape::Beam),
            VteCursorShape::Underline => Some(CursorShape::Underline),
            VteCursorShape::Hidden => None,
        };
        let cursor = shape.filter(|_| cursor_row >= 0 && (cursor_row as usize) < lines).map(|shape| CursorSnapshot {
            col: content.cursor.point.column.0,
            row: cursor_row as usize,
            shape,
        });
        Snapshot {
            cols,
            rows,
            cursor,
            display_offset: content.display_offset,
            app_cursor: content.mode.contains(TermMode::APP_CURSOR),
        }
    }

    /// The selected text. Selection is not wired to the UI yet, so this is usually `None`.
    pub fn selection_text(&self) -> Option<String> {
        self.term.lock().selection_to_string()
    }

    /// The tab title: the spawn title, else the program's own (OSC 0/2), else its name.
    pub fn title(&self) -> &str {
        self.spec_title.as_deref().or(self.title.as_deref()).unwrap_or(&self.program)
    }

    /// The title the program set, if any.
    pub fn program_title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn program(&self) -> &str {
        &self.program
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// `None` while running; `Some(code)` once exited (`code` is `None` after a signal).
    pub fn exit(&self) -> Option<Option<i32>> {
        self.exit
    }

    /// The same terminal, for the program with `pid` (a [`Terminal::remote`] made before its
    /// program's pid was known).
    pub fn with_pid(mut self, pid: u32) -> Self {
        self.pid = pid;
        self
    }

    /// Whether the program runs in another process's PTY (see [`Terminal::remote`]).
    pub fn is_remote(&self) -> bool {
        matches!(self.pty, Io::Remote(_))
    }

    /// Stops the program: the PTY loop shuts down and hangs up on it.
    pub fn kill(&self) {
        match &self.pty {
            Io::Local(sender) => {
                let _ = sender.send(Msg::Shutdown);
            },
            Io::Remote(backend) => backend.kill(),
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        // A remote program outlives this view of it (that's what the session host is for).
        if let Io::Local(sender) = &self.pty {
            let _ = sender.send(Msg::Shutdown);
        }
    }
}

/// A program in a PTY with no screen: the session host's side of a [`Terminal::remote`]. It
/// only moves bytes; the app parses them.
pub struct HostPty {
    pty: tty::Pty,
    pid: u32,
}

impl HostPty {
    /// Starts `spec.program` as [`Terminal::spawn`] would (same environment defaults).
    pub fn spawn(spec: &SpawnSpec, size: GridSize) -> io::Result<Self> {
        let mut env = spec.env.clone();
        env.entry("TERM".into()).or_insert_with(|| "xterm-256color".into());
        env.entry("COLORTERM".into()).or_insert_with(|| "truecolor".into());
        let options = tty::Options {
            shell: Some(tty::Shell::new(spec.program.clone(), spec.args.clone())),
            working_directory: Some(spec.cwd.clone()),
            drain_on_exit: false,
            env,
            #[cfg(target_os = "windows")]
            escape_args: true,
        };
        let pty = tty::new(&options, size.window_size(), 0)?;
        let pid = pty.child().id();
        // alacritty's own loop polls the PTY; the host reads it from a thread instead.
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            let fd = pty.file().as_raw_fd();
            // SAFETY: fcntl on a descriptor this PTY owns, only clearing O_NONBLOCK.
            unsafe {
                let flags = libc::fcntl(fd, libc::F_GETFL);
                if flags >= 0 {
                    libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK);
                }
            }
        }
        Ok(Self { pty, pid })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// A handle on the PTY's master side, to read output from or write input to.
    pub fn file(&self) -> io::Result<std::fs::File> {
        self.pty.file().try_clone()
    }

    pub fn resize(&mut self, size: GridSize) {
        use alacritty_terminal::event::OnResize;
        self.pty.on_resize(size.window_size());
    }

    /// The PTY's foreground process group, to tell it to redraw (SIGWINCH).
    #[cfg(unix)]
    pub fn foreground_group(&self) -> Option<i32> {
        use std::os::fd::AsRawFd;
        // SAFETY: tcgetpgrp only reads from a descriptor this PTY owns.
        let group = unsafe { libc::tcgetpgrp(self.pty.file().as_raw_fd()) };
        (group > 0).then_some(group)
    }
}

/// Output for a [`Terminal::remote`], from whichever thread reads it.
pub struct Feed {
    term: Arc<FairMutex<Term<Listener>>>,
    parser: Processor,
    events: async_channel::Sender<TermEvent>,
    replaying: Arc<std::sync::atomic::AtomicBool>,
}

impl Feed {
    /// Parses `bytes` into the screen.
    pub fn output(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut *self.term.lock(), bytes);
        let _ = self.events.try_send(TermEvent::Wakeup);
    }

    /// Parses output saved from before this terminal existed. Nothing in it is answered: a
    /// query in old output would otherwise type its answer into the program now. (Clipboard
    /// requests, OSC 52, are never acted on by these terminals.)
    pub fn replay(&mut self, bytes: &[u8]) {
        use std::sync::atomic::Ordering;
        struct Reset<'a>(&'a std::sync::atomic::AtomicBool);
        impl Drop for Reset<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::SeqCst);
            }
        }
        self.replaying.store(true, Ordering::SeqCst);
        let _reset = Reset(&self.replaying);
        self.parser.advance(&mut *self.term.lock(), bytes);
        let _ = self.events.try_send(TermEvent::Wakeup);
    }

    /// The program exited (`None`: killed by a signal).
    pub fn exited(&self, code: Option<i32>) {
        let _ = self.events.try_send(TermEvent::Exited(code));
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn sh(script: &str) -> SpawnSpec {
        SpawnSpec {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            cwd: std::env::temp_dir(),
            ..Default::default()
        }
    }

    /// Polls until `done` holds or five seconds pass.
    fn wait_for(terminal: &mut Terminal, done: impl Fn(&Terminal) -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            terminal.poll();
            if done(terminal) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn runs_a_program_and_sees_it_exit() {
        let mut terminal = Terminal::spawn(sh("printf hello; sleep 0.2"), GridSize::default()).unwrap();
        assert!(wait_for(&mut terminal, |t| t.snapshot().text().contains("hello")), "no output");
        assert!(wait_for(&mut terminal, |t| t.exit().is_some()), "exit not observed");
        assert_eq!(terminal.exit(), Some(Some(0)));
        assert_eq!(terminal.title(), "sh");
    }

    #[test]
    fn reports_a_failing_exit_code_and_title() {
        let script = "printf '\\033]0;busy fox\\007'; sleep 0.1; exit 3";
        let mut terminal = Terminal::spawn(sh(script), GridSize::default()).unwrap();
        assert!(wait_for(&mut terminal, |t| t.exit().is_some()));
        assert_eq!(terminal.exit(), Some(Some(3)));
        assert_eq!(terminal.program_title(), Some("busy fox"));
        assert_eq!(terminal.title(), "busy fox");
    }

    #[test]
    fn spawn_title_wins_over_the_program_title() {
        let spec = SpawnSpec { title: Some("Fix auth".into()), ..sh("printf '\\033]0;other\\007'") };
        let mut terminal = Terminal::spawn(spec, GridSize::default()).unwrap();
        assert!(wait_for(&mut terminal, |t| t.exit().is_some()));
        assert_eq!(terminal.title(), "Fix auth");
    }

    #[test]
    fn input_reaches_the_program_and_colors_parse() {
        let script = "read line; printf '\\033[31m%s\\033[0m' \"$line\"; sleep 0.2";
        let mut terminal = Terminal::spawn(sh(script), GridSize::default()).unwrap();
        terminal.write(b"fox\r".to_vec());
        assert!(wait_for(&mut terminal, |t| t.snapshot().text().contains("fox")));
        // The echoed input is uncolored; the printf output is red.
        let snapshot = terminal.snapshot();
        let red = snapshot.rows.iter().flatten().any(|cell| cell.c == 'f' && cell.fg == TermColor::Indexed(1));
        assert!(red, "expected a red 'f' in:\n{}", snapshot.text());
    }

    #[test]
    fn resize_changes_the_grid() {
        let mut terminal = Terminal::spawn(sh("sleep 0.3"), GridSize::default()).unwrap();
        terminal.resize(GridSize { cols: 100, rows: 30, cell_width: 8, cell_height: 16 });
        let snapshot = terminal.snapshot();
        assert_eq!((snapshot.cols, snapshot.rows.len()), (100, 30));
    }

    #[test]
    fn missing_program_does_not_panic() {
        let spec = SpawnSpec { program: "/definitely/not/here".into(), ..sh("") };
        // Either spawning fails or the child exits non-zero; both are fine, a panic is not.
        if let Ok(mut terminal) = Terminal::spawn(spec, GridSize::default()) {
            assert!(wait_for(&mut terminal, |t| t.exit().is_some()));
            assert_ne!(terminal.exit(), Some(Some(0)));
        }
    }
}

#[cfg(test)]
mod remote_tests {
    use std::sync::Mutex;

    use super::*;

    #[derive(Default)]
    struct Recorder {
        input: Mutex<Vec<u8>>,
        typed: Mutex<Vec<u8>>,
    }

    impl Backend for Recorder {
        fn input(&self, bytes: Vec<u8>) {
            self.input.lock().unwrap().extend(bytes);
        }
        fn typed(&self, bytes: Vec<u8>) {
            self.typed.lock().unwrap().extend(bytes);
        }
        fn resize(&self, _: GridSize) {}
        fn kill(&self) {}
    }

    /// Cursor position, device attributes, background colour, DECRQSS, XTVERSION and an OSC 52
    /// clipboard read.
    const QUERIES: &[u8] = b"old\x1b[6n\x1b[c\x1b]11;?\x07\x1bP$qm\x1b\\\x1b[>q\x1b]52;c;?\x07 output";

    #[test]
    fn replayed_queries_are_not_answered() {
        let recorder = Arc::new(Recorder::default());
        let (terminal, mut feed) = Terminal::remote(recorder.clone(), 1, "sh", GridSize::default());
        feed.replay(QUERIES);
        assert!(recorder.input.lock().unwrap().is_empty(), "{:?}", recorder.input.lock().unwrap());
        assert!(terminal.snapshot().text().contains("old output"));
        // Live output is answered as before, by this terminal only.
        feed.output(b"\x1b[6n");
        assert!(!recorder.input.lock().unwrap().is_empty());
        // Typing goes the typed way.
        terminal.write(b"ls\r".to_vec());
        assert_eq!(*recorder.typed.lock().unwrap(), b"ls\r");
    }
}

/// Makes clipboard text safe to send: line breaks become `\r`, and every other control
/// character (ESC included) except tab is dropped. Without ESC, pasted text can't close a
/// bracketed paste early or inject escape sequences, however the markers are nested.
pub fn sanitize_paste(text: &str) -> String {
    text.replace("\r\n", "\r")
        .chars()
        .filter_map(|c| match c {
            '\n' | '\r' => Some('\r'),
            '\t' => Some('\t'),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

#[cfg(test)]
mod paste_tests {
    use super::sanitize_paste;

    #[test]
    fn sanitize_paste_strips_nested_end_markers() {
        let evil = "a\x1b[20\x1b[201~1~\nrm -rf ~\n";
        let out = sanitize_paste(evil);
        assert!(!out.contains('\x1b'));
        assert_eq!(out, "a[20[201~1~\rrm -rf ~\r");
    }

    #[test]
    fn sanitize_paste_keeps_text_tabs_and_line_breaks() {
        assert_eq!(sanitize_paste("x\ty\r\nz\u{7}\u{9b}31m"), "x\ty\rz31m");
    }
}
