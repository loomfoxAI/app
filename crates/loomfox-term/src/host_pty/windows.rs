//! Windows: a ConPTY through `portable-pty` (MIT, from WezTerm), whose reader blocks.
//!
//! portable-pty makes the console with PSEUDOCONSOLE_INHERIT_CURSOR: ConPTY first asks where
//! the cursor is (`ESC[6n`) and holds the program until it hears back. A session started with
//! no app watching would wait forever, so the host answers that one question itself (a fresh
//! screen's cursor is at 1;1) and takes it out of the output, so no app answers it again.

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
        let inner = self.master.try_clone_reader().map_err(other)?;
        Ok(Box::new(Output { inner, input: self.writer.try_clone()?, answered: false }))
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

/// ConPTY's cursor question, asked once as the console starts.
const ASK_CURSOR: &[u8] = b"\x1b[6n";
const CURSOR_AT_START: &[u8] = b"\x1b[1;1R";

/// The program's output, with ConPTY's opening cursor question answered and removed.
struct Output {
    inner: Box<dyn Read + Send>,
    input: Input,
    answered: bool,
}

impl Read for Output {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buffer)?;
        if self.answered || n == 0 {
            return Ok(n);
        }
        // The question is the console's first output, in one write.
        self.answered = true;
        let Some(at) = buffer[..n].windows(ASK_CURSOR.len()).position(|window| window == ASK_CURSOR) else {
            return Ok(n);
        };
        self.input.write_all(CURSOR_AT_START)?;
        buffer.copy_within(at + ASK_CURSOR.len()..n, at);
        match n - ASK_CURSOR.len() {
            // The question came alone: 0 would read as the end, so wait for what follows.
            0 => self.inner.read(buffer),
            left => Ok(left),
        }
    }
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

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::time::{Duration, Instant};

    use crate::{GridSize, HostPty, SpawnSpec};

    /// Nobody watches this console, as when `loomfox agent launch` starts a session with no
    /// app open: the program still runs, prints and exits.
    #[test]
    fn a_program_runs_with_no_terminal_answering_for_it() {
        let spec = SpawnSpec {
            program: "cmd.exe".into(),
            args: vec!["/c".into(), "echo loomfox-alone".into()],
            cwd: std::env::temp_dir(),
            ..Default::default()
        };
        let mut pty = HostPty::spawn(&spec, GridSize::default()).unwrap();
        let mut output = pty.output().unwrap();
        let exit = pty.take_exit().unwrap();
        let (send, done) = std::sync::mpsc::channel();
        std::thread::spawn(move || send.send(exit.wait()));
        let reader = std::thread::spawn(move || {
            let mut seen = Vec::new();
            let mut chunk = [0u8; 4096];
            let deadline = Instant::now() + Duration::from_secs(20);
            while Instant::now() < deadline && !String::from_utf8_lossy(&seen).contains("loomfox-alone") {
                match output.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => seen.extend_from_slice(&chunk[..n]),
                }
            }
            seen
        });
        let code = done.recv_timeout(Duration::from_secs(20)).expect("the program never exited");
        assert_eq!(code, Some(0));
        drop(pty);
        let seen = String::from_utf8_lossy(&reader.join().unwrap()).into_owned();
        assert!(seen.contains("loomfox-alone"), "{seen:?}");
        assert!(!seen.contains("\x1b[6n"), "the cursor question reached the screen: {seen:?}");
    }
}
