//! macOS and Linux: what Loomfox always did.

use std::ffi::OsString;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub fn home() -> Option<OsString> {
    std::env::var_os("HOME")
}

pub fn state_dir() -> Option<PathBuf> {
    home().filter(|home| !home.is_empty()).map(|home| PathBuf::from(home).join("Library/Application Support/Loomfox"))
}

pub fn local_offset(at: u64) -> i64 {
    let Ok(time) = libc::time_t::try_from(at) else { return 0 };
    // SAFETY: localtime_r writes only into `tm`, which lives on this stack frame.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&time, &mut tm).is_null() {
            return 0;
        }
        tm.tm_gmtoff
    }
}

pub fn file_id(path: &Path) -> Option<i64> {
    Some(std::fs::symlink_metadata(path).ok()?.ino() as i64)
}

pub fn own_group(command: &mut Command) -> &mut Command {
    command.process_group(0)
}

pub fn kill_group(pid: u32) {
    let _ = Command::new("/bin/kill").args(["-KILL", &format!("-{pid}")]).stderr(Stdio::null()).status();
}

pub fn link_or_copy(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

pub fn symlink(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

pub fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

pub fn runnable(meta: &std::fs::Metadata) -> bool {
    meta.permissions().mode() & 0o111 != 0
}

pub fn executable_names(command: &str) -> Vec<String> {
    vec![command.to_string()]
}
