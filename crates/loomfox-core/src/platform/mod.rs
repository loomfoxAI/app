//! The few things Loomfox does differently on Windows: where home and the app's state live,
//! the local clock's offset, a file's identity, process groups, links and executable bits.
//! Each is one function here; `unix.rs` keeps what macOS and Linux always did and `windows.rs`
//! is the Windows side, so callers never need a `#[cfg]` of their own.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as sys;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as sys;

/// The home folder as the environment gives it: `HOME`; on Windows `HOME` when set, else
/// `USERPROFILE`. Callers filter out an empty value as before.
pub fn home() -> Option<OsString> {
    sys::home()
}

/// The app's own state folder (the session host, trusted repos, update state):
/// `~/Library/Application Support/Loomfox`; on Windows `%LOCALAPPDATA%\Loomfox`.
pub fn state_dir() -> Option<PathBuf> {
    sys::state_dir()
}

/// The local clock's offset from UTC at `at` (seconds since the epoch), in seconds.
pub fn local_offset(at: u64) -> i64 {
    sys::local_offset(at)
}

/// A number naming the file at `path` itself (not a link's target) for as long as it exists:
/// its inode; on Windows its volume serial and file index.
pub fn file_id(path: &Path) -> Option<i64> {
    sys::file_id(path)
}

/// Starts `command` in a process group of its own, so [`kill_group`] ends what it starts too.
pub fn own_group(command: &mut Command) -> &mut Command {
    sys::own_group(command)
}

/// Kills the process group led by `pid` (started with [`own_group`]); on Windows the process
/// tree under `pid`.
pub fn kill_group(pid: u32) {
    sys::kill_group(pid)
}

/// Makes `link` point at `target` (a file or a folder). Windows makes symlinks only with
/// Developer Mode or admin rights; without them it copies `target` there instead (a folder's
/// symlinks are skipped, as [`crate::fs::copy_fresh`] does).
pub fn link_or_copy(target: &Path, link: &Path) -> io::Result<()> {
    sys::link_or_copy(target, link)
}

/// Sets `path`'s Unix mode bits (`0o755`, `0o600`, …). Windows has none: nothing to do.
pub fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
    sys::set_mode(path, mode)
}

/// Whether `path` is a file this user can run: an execute bit; on Windows any file (the
/// extension is chosen by [`executable_names`]).
pub fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && sys::runnable(&meta))
}

/// The file names `command` may have on disk: itself; on Windows also with each `PATHEXT`
/// extension (`claude.exe`, `codex.cmd`) when it has none of its own.
pub fn executable_names(command: &str) -> Vec<String> {
    sys::executable_names(command)
}

/// The command's own file name in a bin folder: `loomfox`; `loomfox.exe` on Windows.
pub fn exe_name(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// Whether `command` names a path (has a separator) rather than a name to look up on `PATH`.
pub fn is_path_like(command: &str) -> bool {
    command.contains('/') || (cfg!(windows) && command.contains('\\'))
}
