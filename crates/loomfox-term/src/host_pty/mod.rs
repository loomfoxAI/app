//! A program in a PTY with no screen: the session host's side of a [`crate::Terminal::remote`].
//! It only moves bytes; the app parses them. Unix uses alacritty's PTY (`unix.rs`); Windows a
//! ConPTY through `portable-pty` (`windows.rs`), since alacritty's Windows reader never blocks.

use std::io::{self, Read, Write};

use crate::{GridSize, SpawnSpec};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as sys;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as sys;

/// A program's output as the session host reads it.
pub trait PtyOutput: Read + Send {
    /// Whether more output is waiting right now, so the host can take it in the same go:
    /// macOS hands a terminal's output over about 1 KB at a time.
    fn ready(&self) -> bool {
        false
    }
}

/// A program running in a PTY.
pub struct HostPty {
    sys: sys::Pty,
}

impl HostPty {
    /// Starts `spec.program` as [`crate::Terminal::spawn`] would (same environment defaults).
    pub fn spawn(spec: &SpawnSpec, size: GridSize) -> io::Result<Self> {
        let mut spec = spec.clone();
        spec.env.entry("TERM".into()).or_insert_with(|| "xterm-256color".into());
        spec.env.entry("COLORTERM".into()).or_insert_with(|| "truecolor".into());
        Ok(Self { sys: sys::Pty::spawn(&spec, size)? })
    }

    pub fn pid(&self) -> u32 {
        self.sys.pid()
    }

    /// The program's output, read until it and everything it started have closed the terminal
    /// (or, on Windows, until the PTY is dropped).
    pub fn output(&self) -> io::Result<Box<dyn PtyOutput>> {
        self.sys.output()
    }

    /// Where to write the program's input.
    pub fn input(&self) -> io::Result<PtyInput> {
        self.sys.input().map(PtyInput)
    }

    pub fn resize(&mut self, size: GridSize) {
        self.sys.resize(size);
    }

    /// Hangs up on the program or kills it, from any thread.
    pub fn process(&self) -> PtyProcess {
        PtyProcess(self.sys.process())
    }

    /// Waits for the program to exit, on a thread of its own. Given once.
    pub fn take_exit(&mut self) -> Option<PtyExit> {
        self.sys.take_exit().map(PtyExit)
    }

    /// Tells the program to redraw (SIGWINCH to the PTY's foreground process group). Windows
    /// has no such signal: nothing happens.
    pub fn redraw(&self) {
        self.sys.redraw();
    }
}

/// The program's input; cloned for each writer.
pub struct PtyInput(sys::Input);

impl PtyInput {
    pub fn try_clone(&self) -> io::Result<Self> {
        self.0.try_clone().map(Self)
    }
}

impl Write for PtyInput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

/// Ends the program: [`PtyProcess::hang_up`] first, then [`PtyProcess::kill`] if it stays.
#[derive(Clone)]
pub struct PtyProcess(sys::Process);

impl PtyProcess {
    /// SIGHUP to its process group (it leads its own session). Windows can't ask a console
    /// program to quit from outside: it is ended as [`PtyProcess::kill`] would.
    pub fn hang_up(&self) {
        self.0.hang_up();
    }

    /// SIGKILL to its process group; on Windows the process is terminated, and what it started
    /// goes when the PTY closes.
    pub fn kill(&self) {
        self.0.kill();
    }
}

/// The program's exit, to wait for.
pub struct PtyExit(sys::Exit);

impl PtyExit {
    /// Blocks until the program exits: `Some(code)`, or `None` when a signal ended it.
    pub fn wait(self) -> Option<i32> {
        self.0.wait()
    }
}
