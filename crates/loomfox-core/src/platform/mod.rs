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

/// What separates the folders of a `PATH` value.
pub const PATH_SEPARATOR: char = if cfg!(windows) { ';' } else { ':' };

/// The command's own file name in a bin folder: `loomfox`; `loomfox.exe` on Windows.
pub fn exe_name(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// Whether `command` names a path (has a separator) rather than a name to look up on `PATH`.
pub fn is_path_like(command: &str) -> bool {
    command.contains('/') || (cfg!(windows) && command.contains('\\'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_keeps_its_id_and_another_file_has_another() {
        let dir = tempfile::tempdir().unwrap();
        let (one, two) = (dir.path().join("one"), dir.path().join("two"));
        std::fs::write(&one, "1").unwrap();
        std::fs::write(&two, "2").unwrap();
        assert!(file_id(&one).is_some());
        assert_eq!(file_id(&one), file_id(&one));
        assert_ne!(file_id(&one), file_id(&two));
        // A folder has one too (the trust key is a repository's .git folder).
        assert!(file_id(dir.path()).is_some());
        assert_eq!(file_id(&dir.path().join("missing")), None);
    }

    #[test]
    fn a_link_or_its_copy_reads_as_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let skill = dir.path().join("skills/review");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), "review").unwrap();
        let linked = dir.path().join("plugin/review");
        std::fs::create_dir_all(linked.parent().unwrap()).unwrap();
        link_or_copy(&skill, &linked).unwrap();
        assert_eq!(std::fs::read_to_string(linked.join("SKILL.md")).unwrap(), "review");
        let file = dir.path().join("plugin/notes.md");
        link_or_copy(&skill.join("SKILL.md"), &file).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "review");
    }

    #[test]
    fn the_local_offset_is_a_real_time_zone() {
        let offset = local_offset(1_765_000_000);
        assert!((-14 * 3600..=14 * 3600).contains(&offset), "{offset}");
        assert_eq!(offset % 60, 0);
    }

    #[test]
    fn program_names_and_paths() {
        assert_eq!(exe_name("loomfox"), format!("loomfox{}", std::env::consts::EXE_SUFFIX));
        assert!(is_path_like("/usr/local/bin/claude"));
        assert!(!is_path_like("claude"));
        let names = executable_names("claude");
        if cfg!(windows) {
            assert!(names.contains(&"claude.exe".to_string()), "{names:?}");
            assert!(!names.contains(&"claude".to_string()));
            assert_eq!(executable_names("claude.exe"), ["claude.exe"]);
            assert!(is_path_like(r"C:\Tools\claude.exe"));
        } else {
            assert_eq!(names, ["claude"]);
        }
    }

    #[test]
    fn home_and_the_state_folder() {
        // Whatever the machine, the state folder is named for Loomfox.
        if let Some(dir) = state_dir() {
            assert!(dir.ends_with("Loomfox"), "{}", dir.display());
        }
        if cfg!(windows) {
            assert!(home().is_some_and(|home| !home.is_empty()), "USERPROFILE is always set");
        }
    }

    #[test]
    fn a_group_started_apart_is_ended_with_what_it_started() {
        let mut command = if cfg!(windows) {
            let mut command = Command::new("ping");
            command.args(["-n", "30", "127.0.0.1"]);
            command
        } else {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", "sleep 30"]);
            command
        };
        command.stdout(std::process::Stdio::null());
        let mut child = own_group(&mut command).spawn().unwrap();
        kill_group(child.id());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while child.try_wait().unwrap().is_none() {
            assert!(std::time::Instant::now() < deadline, "the group outlived kill_group");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}
