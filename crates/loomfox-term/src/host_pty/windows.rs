//! Windows: a ConPTY through `portable-pty` (MIT, from WezTerm), whose reader blocks.

use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};

use portable_pty::{Child, ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::{GridSize, SpawnSpec};

pub struct Pty {
    master: Box<dyn MasterPty + Send>,
    writer: Input,
    child: Option<Box<dyn Child + Send + Sync>>,
    process: Process,
    pid: u32,
}

fn pty_size(size: GridSize) -> PtySize {
    PtySize {
        rows: size.rows.max(1),
        cols: size.cols.max(1),
        pixel_width: size.cols.max(1).saturating_mul(size.cell_width),
        pixel_height: size.rows.max(1).saturating_mul(size.cell_height),
    }
}

fn other(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(error.to_string())
}

impl Pty {
    pub fn spawn(spec: &SpawnSpec, size: GridSize) -> io::Result<Self> {
        let pair = native_pty_system().openpty(pty_size(size)).map_err(other)?;
        let mut command = CommandBuilder::new(&spec.program);
        command.args(&spec.args);
        command.cwd(&spec.cwd);
        for (key, value) in &spec.env {
            command.env(key, value);
        }
        let child = pair.slave.spawn_command(command).map_err(other)?;
        // The program holds the console now; our copy of its end would keep output open.
        drop(pair.slave);
        let pid = child.process_id().unwrap_or(0);
        let process = Process { killer: Arc::new(Mutex::new(child.clone_killer())) };
        let writer = Input { writer: Arc::new(Mutex::new(pair.master.take_writer().map_err(other)?)) };
        Ok(Self { master: pair.master, writer, child: Some(child), process, pid })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn output(&self) -> io::Result<Box<dyn Read + Send>> {
        self.master.try_clone_reader().map_err(other)
    }

    pub fn input(&self) -> io::Result<Input> {
        self.writer.try_clone()
    }

    pub fn resize(&mut self, size: GridSize) {
        let _ = self.master.resize(pty_size(size));
    }

    pub fn process(&self) -> Process {
        self.process.clone()
    }

    pub fn take_exit(&mut self) -> Option<Exit> {
        self.child.take().map(|child| Exit { child })
    }

    /// ConPTY redraws on a resize; there is no signal to send.
    pub fn redraw(&self) {}
}

/// ConPTY's input pipe can be taken only once: writers share it.
pub struct Input {
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
}

impl Input {
    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self { writer: self.writer.clone() })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Box<dyn Write + Send>> {
        self.writer.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Write for Input {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.lock().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.lock().flush()
    }
}

#[derive(Clone)]
pub struct Process {
    killer: Arc<Mutex<Box<dyn ChildKiller + Send + Sync>>>,
}

impl Process {
    pub fn hang_up(&self) {
        self.kill();
    }

    pub fn kill(&self) {
        let _ = self.killer.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).kill();
    }
}

pub struct Exit {
    child: Box<dyn Child + Send + Sync>,
}

impl Exit {
    pub fn wait(mut self) -> Option<i32> {
        // Windows has no signals: every exit has a code (a killed program's is 1).
        self.child.wait().ok().map(|status| status.exit_code() as i32)
    }
}
