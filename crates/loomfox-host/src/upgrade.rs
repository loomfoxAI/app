//! A session host of another build than this program (an older one left running over an
//! install) is stale, not broken: it keeps serving until a quiet moment, then [`retire`] stops it
//! and the next connection starts a host of this build. Its sessions come back in place
//! ([`crate::recover`]).
//!
//! Hosts from 0.1.3+eb2bf9b on stop cleanly on SIGTERM: their sessions end "host lost" and their
//! files go. Older ones may not stop at all, so a host still there after [`STOP_GRACE`] is
//! killed, and what it would have done is done here.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use loomfox_core::platform;
use loomfox_core::run_end::{self, How};

use crate::Info;
use crate::client::Host;
use crate::server::Paths;

/// How long a host asked to stop gets before it is killed.
pub const STOP_GRACE: Duration = Duration::from_secs(5);

/// Whether `host` is of another build than this program (or too old to say).
pub fn stale(host: &Host) -> bool {
    host.build.as_deref() != Some(crate::BUILD)
}

/// Whether no session `listed` by the host is mid-turn or asking you something, by its own
/// session file: then the host can be swapped without cutting a turn short. Every session it
/// runs counts, a tab's hand-typed agent and one with no task too.
pub fn quiet(listed: &[Info]) -> bool {
    !listed
        .iter()
        .filter(|info| info.exited.is_none())
        .filter_map(|info| info.meta["session"].as_str())
        .filter_map(|file| loomfox_core::usage::read_session(Path::new(file), ""))
        .any(|session| matches!(session.status.as_deref(), Some("working" | "needs_you")))
}

/// How a host was stopped.
#[derive(Debug, PartialEq, Eq)]
pub enum Stopped {
    /// It stopped on SIGTERM.
    Asked,
    /// It was still there after [`STOP_GRACE`] and was killed.
    Killed,
}

/// Stops the host `host` is connected to in `dir`: SIGTERM, then SIGKILL after [`STOP_GRACE`].
/// After a kill its runs end "host lost", its socket and pid file go and its programs' process
/// groups are killed, as a host that stops by itself does. The connection is left to end with
/// the host, so the tabs it fed read as lost with it.
pub fn retire(dir: &Path, host: &Host, grace: Duration) -> io::Result<Stopped> {
    // What it runs, before it goes: afterwards nobody can say.
    let listed = host.list()?;
    retire_listed(dir, host.host_pid, &listed, grace)
}

/// [`retire`] for the host `pid`, which listed `listed`.
pub fn retire_listed(dir: &Path, pid: u32, listed: &[Info], grace: Duration) -> io::Result<Stopped> {
    if pid == 0 || pid == std::process::id() {
        return Err(io::Error::other("no host to stop"));
    }
    let running: Vec<(u32, Option<PathBuf>)> = listed
        .iter()
        .filter(|info| info.exited.is_none())
        .map(|info| (info.pid, info.meta["session"].as_str().map(PathBuf::from)))
        .collect();
    ask_to_stop(pid);
    let stopped = if gone_within(pid, grace) {
        Stopped::Asked
    } else {
        kill(pid);
        gone_within(pid, Duration::from_secs(2));
        Stopped::Killed
    };
    for (program, file) in &running {
        if let Some(file) = file
            && run_end::exit_line(file).is_none()
        {
            run_end::end_session(file, How::HostLost);
        }
        if platform::process_alive(*program) {
            platform::kill_group(*program);
        }
    }
    let paths = Paths::new(dir);
    if std::fs::read_to_string(&paths.pid).is_ok_and(|text| text.trim() == pid.to_string()) {
        let _ = std::fs::remove_file(&paths.pid);
    }
    if paths.socket.exists() && Host::connect(dir).is_err() {
        let _ = std::fs::remove_file(&paths.socket);
    }
    Ok(stopped)
}

fn gone_within(pid: u32, wait: Duration) -> bool {
    let deadline = Instant::now() + wait;
    while platform::process_alive(pid) {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

#[cfg(unix)]
fn ask_to_stop(pid: u32) {
    if let Ok(pid) = i32::try_from(pid) {
        // SAFETY: sends a signal; no memory is touched.
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
}

#[cfg(unix)]
fn kill(pid: u32) {
    if let Ok(pid) = i32::try_from(pid) {
        // SAFETY: sends a signal; no memory is touched.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
}

// Windows has no SIGTERM: the host and what it runs are ended outright.
#[cfg(not(unix))]
fn ask_to_stop(pid: u32) {
    platform::kill_group(pid);
}

#[cfg(not(unix))]
fn kill(pid: u32) {
    platform::kill_group(pid);
}
