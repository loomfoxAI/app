//! macOS and Linux: alacritty's PTY, read and written as plain files.

use std::fs::File;
use std::io::{self, Read};
use std::os::fd::AsRawFd;

use alacritty_terminal::tty;

use crate::{GridSize, SpawnSpec};

pub struct Pty {
    pty: tty::Pty,
    pid: u32,
    exit_taken: bool,
}

pub type Input = File;

impl Pty {
    pub fn spawn(spec: &SpawnSpec, size: GridSize) -> io::Result<Self> {
        let options = tty::Options {
            shell: Some(tty::Shell::new(spec.program.clone(), spec.args.clone())),
            working_directory: Some(spec.cwd.clone()),
            drain_on_exit: false,
            env: spec.env.clone(),
        };
        let pty = tty::new(&options, size.window_size(), 0)?;
        let pid = pty.child().id();
        // alacritty's own loop polls the PTY; the host reads it from a thread instead.
        let fd = pty.file().as_raw_fd();
        // SAFETY: fcntl on a descriptor this PTY owns, only clearing O_NONBLOCK.
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFL);
            if flags >= 0 {
                libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK);
            }
        }
        Ok(Self { pty, pid, exit_taken: false })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn output(&self) -> io::Result<Box<dyn super::PtyOutput>> {
        Ok(Box::new(Output(self.pty.file().try_clone()?)))
    }

    pub fn input(&self) -> io::Result<Input> {
        self.pty.file().try_clone()
    }

    pub fn resize(&mut self, size: GridSize) {
        use alacritty_terminal::event::OnResize;
        self.pty.on_resize(size.window_size());
    }

    pub fn process(&self) -> Process {
        Process { pid: self.pid }
    }

    pub fn take_exit(&mut self) -> Option<Exit> {
        (!std::mem::replace(&mut self.exit_taken, true)).then_some(Exit { pid: self.pid })
    }

    pub fn redraw(&self) {
        // SAFETY: tcgetpgrp only reads from a descriptor this PTY owns.
        let group = unsafe { libc::tcgetpgrp(self.pty.file().as_raw_fd()) };
        if group > 0 {
            // SAFETY: kill only sends a signal.
            unsafe { libc::kill(-group, libc::SIGWINCH) };
        }
    }
}

#[derive(Clone)]
pub struct Process {
    pid: u32,
}

impl Process {
    /// SIGHUP, then SIGCONT, as a shell does for a stopped job: a paused program gets to handle
    /// the hangup instead of waiting, stopped, for the kill.
    pub fn hang_up(&self) {
        signal_group(self.pid, libc::SIGHUP);
        signal_group(self.pid, libc::SIGCONT);
    }

    pub fn kill(&self) {
        signal_group(self.pid, libc::SIGKILL);
    }
}

/// Signals the program's process group (it leads its own session).
fn signal_group(pid: u32, signal: i32) {
    // SAFETY: kill only sends a signal.
    unsafe {
        if libc::kill(-(pid as i32), signal) != 0 {
            libc::kill(pid as i32, signal);
        }
    }
}

pub struct Exit {
    pid: u32,
}

impl Exit {
    pub fn wait(self) -> Option<i32> {
        let pid = self.pid;
        let mut status = 0;
        loop {
            // SAFETY: waitpid on our own child, writing its status into a local.
            let waited = unsafe { libc::waitpid(pid as i32, &mut status, 0) };
            if waited == pid as i32 {
                break if libc::WIFEXITED(status) { Some(libc::WEXITSTATUS(status)) } else { None };
            }
            if waited < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                break None;
            }
        }
    }
}

struct Output(File);

impl Read for Output {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl super::PtyOutput for Output {
    fn ready(&self) -> bool {
        let mut ready = libc::pollfd { fd: self.0.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one valid pollfd, and a zero timeout: it never waits.
        unsafe { libc::poll(&mut ready, 1, 0) > 0 && ready.revents & libc::POLLIN != 0 }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::CommandExt;
    use std::process::Command;
    use std::time::{Duration, Instant};

    use super::Process;

    #[test]
    fn a_paused_program_handles_the_hangup() {
        let mark = std::env::temp_dir().join(format!("loomfox-hup-{}", std::process::id()));
        let _ = std::fs::remove_file(&mark);
        let mut child = Command::new("/bin/sh")
            .args(["-c", "trap 'touch \"$0\"; exit 0' HUP; while :; do sleep 0.1; done"])
            .arg(&mark)
            .process_group(0)
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        // SAFETY: kill only sends a signal.
        unsafe { libc::kill(-(child.id() as i32), libc::SIGSTOP) };

        Process { pid: child.id() }.hang_up();

        let until = Instant::now() + Duration::from_secs(5);
        while child.try_wait().unwrap().is_none() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        let handled = mark.exists();
        Process { pid: child.id() }.kill();
        let _ = child.wait();
        let _ = std::fs::remove_file(&mark);
        assert!(handled, "the hangup was handled once the program went on");
    }
}
