//! What the app does differently on Windows (the rest is in `loomfox_core::platform`): pausing
//! a tab's program, which file an entry or executable is, and the Trash. `unix.rs` keeps what
//! macOS and Linux always did; `windows.rs` is the Windows side. Notifications and the Dock's
//! badge are macOS only (`macos.rs`); elsewhere they do nothing.

use std::path::Path;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as sys;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as sys;

#[cfg(target_os = "macos")]
mod macos;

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

/// Posts a notification to Notification Center (through GPUI's, which needs the app bundle:
/// run from `cargo run` nothing shows). `tag` replaces an earlier one with the same tag.
#[cfg(target_os = "macos")]
pub fn notify(cx: &gpui::App, tag: &str, title: &str, body: &str) {
    cx.show_system_notification(gpui::SystemNotification {
        tag: tag.to_string().into(),
        title: title.to_string().into(),
        body: body.to_string().into(),
        actions: Vec::new(),
    });
}

#[cfg(not(target_os = "macos"))]
pub fn notify(_cx: &gpui::App, _tag: &str, _title: &str, _body: &str) {}

/// True while the key being handled is a plain Return (macOS: AppKit's current event; elsewhere
/// never). See `macos::handling_plain_return`.
#[cfg(target_os = "macos")]
pub fn handling_plain_return() -> bool {
    macos::handling_plain_return()
}

#[cfg(not(target_os = "macos"))]
pub fn handling_plain_return() -> bool {
    false
}

/// The sound your message makes as it goes (macOS only; silent offscreen).
pub fn play_sent_sound() {
    #[cfg(target_os = "macos")]
    if !cfg!(feature = "screenshot") {
        macos::play_sent_sound();
    }
}

/// A notification type's sound, or a picker's preview (macOS only; silent offscreen).
pub fn play_notice_sound(sound: &crate::ui_state::NoticeSound) {
    #[cfg(target_os = "macos")]
    if !cfg!(feature = "screenshot") {
        macos::play_notice_sound(sound);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = sound;
}

/// Starts the system's dictation into the focused text box (macOS only; nothing offscreen).
pub fn start_dictation() {
    #[cfg(target_os = "macos")]
    if !cfg!(feature = "screenshot") {
        macos::start_dictation();
    }
}

/// The number on the Dock icon; None takes it off.
#[cfg(target_os = "macos")]
pub fn set_dock_badge(count: Option<usize>) {
    macos::set_dock_badge(count)
}

#[cfg(not(target_os = "macos"))]
pub fn set_dock_badge(_count: Option<usize>) {}
