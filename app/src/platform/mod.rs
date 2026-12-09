//! What the app does differently on Windows (the rest is in `loomfox_core::platform`): pausing
//! a tab's program, which file an entry or executable is, and the Trash. `unix.rs` keeps what
//! macOS and Linux always did; `windows.rs` is the Windows side.

use std::path::Path;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as sys;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as sys;

/// SIGSTOPs (or SIGCONTs) the process group `pid` leads, as a paused tab does. Only a program
/// leading its own group (as a PTY's does, after `setsid`): never Loomfox's group nor the
/// session host's, nor a pid not yet known. Windows has no such signals: nothing happens.
pub fn pause_group(pid: u32, paused: bool) {
    sys::pause_group(pid, paused)
}

/// Asks process `pid` to end: SIGTERM on Unix; on Windows, which has no such request for a
/// console program, it is ended (`taskkill /F`).
pub fn terminate(pid: u32) {
    sys::terminate(pid)
}

/// Which directory entry `path` is (not following a link): device and inode; on Windows the
/// volume serial and file index.
pub fn entry_id(path: &Path) -> Option<(u64, u64)> {
    sys::entry_id(path)
}

/// Which file an executable is: device, inode, size and modification time (seconds and
/// nanoseconds).
pub fn exe_id(path: &Path) -> Option<(u64, u64, u64, i64, i64)> {
    sys::exe_id(path)
}

/// Where a deleted file goes: the Trash (on macOS through the file manager API, not Finder
/// through AppleScript, so there is no automation prompt); the Recycle Bin on Windows.
pub fn trash_context() -> trash::TrashContext {
    sys::trash_context()
}
