//! First-run setup that reaches outside the Loomfox folder: the `loomfox` command on the PATH,
//! and the line that puts its folder on the login shell's PATH.
//!
//! - **The command**: `{bin}/loomfox` (`LOOMFOX_BIN_DIR`, else `~/.local/bin`) is a symlink to the
//!   CLI inside the app bundle, so app updates carry it along. A symlink there is repaired when it
//!   points elsewhere; anything else (a file, a folder) is never touched.
//! - **The PATH**: asked of the user's login shell itself (`$SHELL -lic`, with a timeout), not
//!   guessed. When `{bin}` is missing, one marked block can be appended to the shell's rc file
//!   (`~/.zshrc`, `~/.bash_profile` or fish's `config.fish`). Appending writes into the file in
//!   place, so a dotfile that is a symlink stays one; running it again changes nothing.
//!
//! Everything takes the home folder and the shell as arguments, so tests never touch the user's.

use crate::platform::RealPath;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

/// Marks the block Loomfox adds to an rc file.
pub const RC_MARK: &str = "# Added by Loomfox";

/// How long a login shell may take to start before it is given up on.
pub const SHELL_TIMEOUT: Duration = Duration::from_secs(10);

/// Where `loomfox` is linked: `LOOMFOX_BIN_DIR`, else `{home}/.local/bin`.
pub fn bin_dir(home: &Path) -> PathBuf {
    std::env::var_os("LOOMFOX_BIN_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/bin"))
}

/// What is at `{bin}/loomfox`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CliLink {
    Missing,
    /// A link to `target`.
    Linked,
    /// A link somewhere else (an older bundle, a deleted build): repaired by linking again.
    Stale(PathBuf),
    /// A file or folder of someone else's: left alone.
    Blocked,
}

pub fn cli_link(bin: &Path, target: &Path) -> CliLink {
    let link = cli_path(bin);
    let Ok(meta) = std::fs::symlink_metadata(&link) else { return CliLink::Missing };
    if !meta.file_type().is_symlink() {
        // Windows copies when it can't link (see `platform::link_or_copy`): a copy of `target`
        // is ours, and another copy is an older one to replace.
        if cfg!(windows) && meta.is_file() {
            let same = std::fs::read(&link).ok().is_some_and(|bytes| std::fs::read(target).ok() == Some(bytes));
            return if same { CliLink::Linked } else { CliLink::Stale(link) };
        }
        return CliLink::Blocked;
    }
    let points = std::fs::read_link(&link).unwrap_or_default();
    let same = |a: &Path, b: &Path| a == b || a.real_path().ok().is_some_and(|a| b.real_path().ok() == Some(a));
    if same(&points, target) { CliLink::Linked } else { CliLink::Stale(points) }
}

/// Links `{bin}/loomfox` to `target`, creating `bin` if needed. The new link is made under a
/// temporary name and renamed over the old one, so there is never a moment without a command.
/// Refuses when something other than a symlink is there.
pub fn link_cli(bin: &Path, target: &Path) -> Result<PathBuf, String> {
    let link = cli_path(bin);
    if cli_link(bin, target) == CliLink::Blocked {
        return Err(format!("{} is a file, not a link. Remove it to use the bundled command.", link.display()));
    }
    if !target.is_file() {
        return Err(format!("{} is missing.", target.display()));
    }
    std::fs::create_dir_all(bin).map_err(|error| format!("Could not make {}: {error}", bin.display()))?;
    let temporary = bin.join(format!(".loomfox-link-{}", std::process::id()));
    let _ = std::fs::remove_file(&temporary);
    crate::platform::link_or_copy(target, &temporary)
        .map_err(|error| format!("Could not link {}: {error}", link.display()))?;
    std::fs::rename(&temporary, &link).map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        format!("Could not link {}: {error}", link.display())
    })?;
    Ok(link)
}

/// `{bin}/loomfox` (`loomfox.exe` on Windows).
fn cli_path(bin: &Path) -> PathBuf {
    bin.join(crate::platform::exe_name("loomfox"))
}

/// The kind of login shell `shell` (a path like `/bin/zsh`) is, for its rc file and PATH line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellKind {
    Zsh,
    Bash,
    Fish,
    Other,
}

impl ShellKind {
    pub fn of(shell: &str) -> Self {
        match Path::new(shell).file_name().and_then(|name| name.to_str()).unwrap_or_default() {
            "zsh" => Self::Zsh,
            "bash" => Self::Bash,
            "fish" => Self::Fish,
            _ => Self::Other,
        }
    }

    /// The file a login shell of this kind reads, under `home`.
    pub fn rc_file(self, home: &Path) -> Option<PathBuf> {
        match self {
            // zsh reads `$ZDOTDIR/.zshrc` when that is set; only honoured inside `home`, so a
            // test's home never leads to the user's files.
            Self::Zsh => Some(
                std::env::var_os("ZDOTDIR")
                    .map(PathBuf::from)
                    .filter(|dir| dir.starts_with(home))
                    .unwrap_or_else(|| home.to_path_buf())
                    .join(".zshrc"),
            ),
            // Terminal on macOS starts bash as a login shell, which reads .bash_profile.
            Self::Bash => Some(home.join(".bash_profile")),
            Self::Fish => Some(home.join(".config/fish/config.fish")),
            Self::Other => None,
        }
    }

    /// The line that puts `bin` on the PATH. `$HOME` stands for `home` when `bin` is inside it.
    pub fn path_line(self, bin: &Path, home: &Path) -> String {
        let dir = match bin.strip_prefix(home) {
            Ok(rest) if !rest.as_os_str().is_empty() => format!("$HOME/{}", rest.display()),
            _ => bin.display().to_string(),
        };
        match self {
            Self::Fish => format!("fish_add_path \"{dir}\""),
            _ => format!("export PATH=\"{dir}:$PATH\""),
        }
    }
}

/// The user's login shell: `$SHELL`, else zsh (the macOS default).
pub fn login_shell() -> String {
    std::env::var("SHELL").ok().filter(|shell| !shell.is_empty()).unwrap_or_else(|| "/bin/zsh".into())
}

const MARK: &str = "__LOOMFOX_OUT__";

/// Runs `script` in `shell` as an interactive login shell (`-lic`, so it reads every startup file
/// a Terminal window does) and returns what it printed between markers: startup files may print
/// banners of their own. `None` when it fails or takes longer than `timeout`; then the shell's
/// whole process group is ended. Output is read on its own thread up to the second marker, so a
/// program the startup files leave running with the same stdout can't hold it up.
pub fn run_login(shell: &str, script: &str, timeout: Duration) -> Option<String> {
    use std::io::Read;
    let wrapped = format!("printf '{MARK}'; {script}; printf '{MARK}'");
    let mut command = crate::platform::command(shell);
    command.args(["-lic", &wrapped]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = crate::platform::own_group(&mut command).spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match stdout.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(read) => bytes.extend_from_slice(&chunk[..read]),
            }
            if String::from_utf8_lossy(&bytes).matches(MARK).count() >= 2 {
                break;
            }
        }
        let _ = send.send(bytes);
    });
    let deadline = Instant::now() + timeout;
    let bytes = receive.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok();
    let text = bytes.map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    let out = text.as_deref().and_then(|text| {
        let start = text.find(MARK)? + MARK.len();
        let end = start + text[start..].find(MARK)?;
        Some(text[start..end].to_string())
    });
    if out.is_none() {
        // The group is the shell's own (process_group(0)): its pid.
        crate::platform::kill_group(child.id());
    }
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    out
}

/// The login shell's PATH.
pub fn login_path(shell: &str, timeout: Duration) -> Option<String> {
    // Windows has no login shell: a new terminal gets the user's PATH as this process has it.
    if cfg!(windows) {
        return std::env::var("PATH").ok();
    }
    run_login(shell, "printf %s \"$PATH\"", timeout)
}

/// Whether `dir` is one of `path`'s entries (compared as written and canonically).
pub fn path_has(path: &str, dir: &Path) -> bool {
    let canonical = dir.real_path().ok();
    std::env::split_paths(path).filter(|entry| !entry.as_os_str().is_empty()).any(|entry| {
        let entry = entry.as_path();
        entry == dir || (canonical.is_some() && entry.real_path().ok() == canonical)
    })
}

/// Whether `rc` already holds Loomfox's block.
pub fn rc_has_block(rc: &Path) -> bool {
    std::fs::read_to_string(rc).is_ok_and(|text| text.lines().any(|line| line.trim() == RC_MARK))
}

/// Appends Loomfox's block (the mark, then `line`) to `rc`, creating the file (and its folder)
/// when there is none. Returns `false` when the block is already there. Written in place, so a
/// symlinked rc file stays a symlink and its target gets the line; anything that isn't a file
/// (a folder, a broken link) is refused.
pub fn add_rc_block(rc: &Path, line: &str) -> Result<bool, String> {
    if rc_has_block(rc) {
        return Ok(false);
    }
    match std::fs::metadata(rc) {
        Ok(meta) if !meta.is_file() => return Err(format!("{} is not a file.", rc.display())),
        Err(_) if std::fs::symlink_metadata(rc).is_ok() => {
            return Err(format!("{} is a link to nothing; fix it first.", rc.display()));
        },
        _ => {},
    }
    if let Some(dir) = rc.parent() {
        std::fs::create_dir_all(dir).map_err(|error| format!("Could not make {}: {error}", dir.display()))?;
    }
    // A dotfiles manager's link is followed once, here, on purpose; the append itself then
    // refuses any link, so nothing can be swapped in between.
    let target = if std::fs::symlink_metadata(rc).is_ok_and(|meta| meta.file_type().is_symlink()) {
        rc.real_path().map_err(|error| format!("Could not follow {}: {error}", rc.display()))?
    } else {
        rc.to_path_buf()
    };
    let existing = std::fs::read(&target).unwrap_or_default();
    let lead = if existing.is_empty() || existing.ends_with(b"\n") { "\n" } else { "\n\n" };
    crate::fs::append_line(&target, format!("{lead}{RC_MARK}\n{line}\n").as_bytes())
        .map_err(|error| format!("Could not write {}: {error}", rc.display()))?;
    Ok(true)
}

/// The `loomfox` a new Terminal window runs: where `command -v` finds it and the version its
/// `loomfox status` reports (or `--version`, when there is no Loomfox folder yet).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verified {
    pub path: PathBuf,
    pub version: String,
}

pub fn verify_cli(shell: &str, timeout: Duration) -> Option<Verified> {
    let script = "command -v loomfox || exit 0; loomfox status 2>/dev/null | head -n 1; loomfox --version";
    parse_verified(&run_login(shell, script, timeout)?)
}

fn parse_verified(out: &str) -> Option<Verified> {
    let mut lines = out.lines().map(str::trim).filter(|line| !line.is_empty());
    let path = PathBuf::from(lines.next()?);
    let version = lines.find_map(|line| {
        let rest = line.strip_prefix("Loomfox ").or_else(|| line.strip_prefix("loomfox "))?;
        rest.chars().next().filter(char::is_ascii_digit).map(|_| rest.to_string())
    })?;
    Some(Verified { path, version })
}

/// Removes `{bin}/loomfox` when it is Loomfox's own link to `target`. Returns `false` when there
/// is none. A link elsewhere or a file of someone else's is left, saying why.
pub fn unlink_cli(bin: &Path, target: &Path) -> Result<bool, String> {
    let link = cli_path(bin);
    match cli_link(bin, target) {
        CliLink::Missing => Ok(false),
        CliLink::Linked => {
            std::fs::remove_file(&link).map_err(|error| format!("Could not remove {}: {error}", link.display()))?;
            Ok(true)
        },
        CliLink::Stale(points) => {
            Err(format!("{} points to {}, not this Loomfox; it was left.", link.display(), points.display()))
        },
        CliLink::Blocked => Err(format!("{} is a file, not Loomfox's link; it was left.", link.display())),
    }
}

/// Takes Loomfox's block (its mark and the `line` after it, and the blank line before it that
/// [`add_rc_block`] adds) out of `rc`. Returns `false` when there is no block. A block whose line
/// was changed is left, so nothing of the user's is lost. Written in place, like adding.
pub fn remove_rc_block(rc: &Path, line: &str) -> Result<bool, String> {
    let Ok(text) = std::fs::read_to_string(rc) else { return Ok(false) };
    let lines: Vec<&str> = text.lines().collect();
    let Some(at) = lines.iter().position(|each| each.trim() == RC_MARK) else { return Ok(false) };
    if lines.get(at + 1).map(|next| next.trim()) != Some(line.trim()) {
        return Err(format!("The Loomfox lines in {} were changed; remove them by hand.", rc.display()));
    }
    let start = if at > 0 && lines[at - 1].trim().is_empty() { at - 1 } else { at };
    let mut kept: Vec<&str> = lines[..start].to_vec();
    kept.extend_from_slice(&lines[at + 2..]);
    let mut out = kept.join("\n");
    if !out.is_empty() && text.ends_with('\n') {
        out.push('\n');
    }
    std::fs::write(rc, out).map_err(|error| format!("Could not write {}: {error}", rc.display()))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn the_command_is_linked_repaired_and_never_over_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("home/.local/bin");
        let target = dir.path().join("Loomfox.app/Contents/Resources/bin/loomfox");
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, "#!/bin/sh\n").unwrap();
        assert_eq!(cli_link(&bin, &target), CliLink::Missing);
        link_cli(&bin, &target).unwrap();
        assert_eq!(cli_link(&bin, &target), CliLink::Linked);
        // An older build's link is repaired.
        let old = dir.path().join("old/loomfox");
        std::fs::remove_file(bin.join("loomfox")).unwrap();
        std::os::unix::fs::symlink(&old, bin.join("loomfox")).unwrap();
        assert_eq!(cli_link(&bin, &target), CliLink::Stale(old));
        link_cli(&bin, &target).unwrap();
        assert_eq!(std::fs::read_link(bin.join("loomfox")).unwrap(), target);
        // A file of the user's stays.
        std::fs::remove_file(bin.join("loomfox")).unwrap();
        std::fs::write(bin.join("loomfox"), "mine").unwrap();
        assert_eq!(cli_link(&bin, &target), CliLink::Blocked);
        assert!(link_cli(&bin, &target).unwrap_err().contains("is a file"));
        assert_eq!(std::fs::read_to_string(bin.join("loomfox")).unwrap(), "mine");
        assert_eq!(std::fs::read_dir(&bin).unwrap().count(), 1, "no temporary link left behind");
    }

    #[cfg(unix)]
    #[test]
    fn the_path_line_suits_the_shell() {
        let home = Path::new("/Users/mina");
        let bin = home.join(".local/bin");
        assert_eq!(ShellKind::of("/bin/zsh").path_line(&bin, home), "export PATH=\"$HOME/.local/bin:$PATH\"");
        assert_eq!(ShellKind::of("/opt/homebrew/bin/fish").path_line(&bin, home), "fish_add_path \"$HOME/.local/bin\"");
        assert_eq!(ShellKind::of("/bin/bash").rc_file(home), Some(home.join(".bash_profile")));
        assert_eq!(ShellKind::of("/bin/tcsh").rc_file(home), None);
        assert_eq!(ShellKind::Zsh.path_line(Path::new("/opt/bin"), home), "export PATH=\"/opt/bin:$PATH\"");
        assert!(path_has("/usr/bin:/Users/mina/.local/bin", &bin) && !path_has("/usr/bin", &bin));
    }

    #[cfg(unix)]
    #[test]
    fn the_rc_block_is_added_once_and_through_a_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let dotfiles = dir.path().join("dotfiles/zshrc");
        std::fs::create_dir_all(dotfiles.parent().unwrap()).unwrap();
        std::fs::write(&dotfiles, "alias ll='ls -l'").unwrap();
        let rc = dir.path().join(".zshrc");
        std::os::unix::fs::symlink(&dotfiles, &rc).unwrap();
        let line = "export PATH=\"$HOME/.local/bin:$PATH\"";
        assert!(add_rc_block(&rc, line).unwrap());
        assert!(!add_rc_block(&rc, line).unwrap(), "idempotent");
        assert!(std::fs::symlink_metadata(&rc).unwrap().file_type().is_symlink(), "still a link");
        assert_eq!(std::fs::read_to_string(&dotfiles).unwrap(), format!("alias ll='ls -l'\n\n{RC_MARK}\n{line}\n"));
        // A missing file is created; a folder or a dangling link is refused.
        let fish = dir.path().join(".config/fish/config.fish");
        assert!(add_rc_block(&fish, "fish_add_path x").unwrap());
        assert!(add_rc_block(dir.path(), line).is_err());
        let dangling = dir.path().join(".bash_profile");
        std::os::unix::fs::symlink(dir.path().join("nowhere"), &dangling).unwrap();
        assert!(add_rc_block(&dangling, line).is_err());
    }

    #[test]
    fn verification_reads_status_then_version() {
        let status = "/Users/mina/.local/bin/loomfox\nLoomfox 0.1.0\nloomfox 0.1.0\n";
        assert_eq!(
            parse_verified(status),
            Some(Verified { path: "/Users/mina/.local/bin/loomfox".into(), version: "0.1.0".into() })
        );
        // No Loomfox folder yet: status says nothing, --version still answers.
        assert_eq!(parse_verified("/opt/bin/loomfox\nloomfox 0.2.0\n").unwrap().version, "0.2.0");
        assert_eq!(parse_verified(""), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_login_shell_is_asked_and_given_up_on() {
        let dir = tempfile::tempdir().unwrap();
        // A "shell" that prints a banner first, as startup files do.
        let shell = dir.path().join("sh-with-banner");
        std::fs::write(&shell, "#!/bin/sh\necho '(base) welcome'\nshift\nexec /bin/sh -c \"$1\"\n").unwrap();
        std::fs::set_permissions(&shell, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let out = run_login(shell.to_str().unwrap(), "printf %s hello", SHELL_TIMEOUT);
        assert_eq!(out.as_deref(), Some("hello"));
        let slow = run_login(shell.to_str().unwrap(), "sleep 5", Duration::from_millis(200));
        assert_eq!(slow, None);
        // A program left running with the shell's stdout doesn't hold up the answer.
        let start = Instant::now();
        let out = run_login(shell.to_str().unwrap(), "(sleep 5 &) ; printf %s done", SHELL_TIMEOUT);
        assert_eq!(out.as_deref(), Some("done"));
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[cfg(unix)]
    #[test]
    fn undo_removes_only_loomfoxs_own_link_and_block() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        let target = dir.path().join("loomfox-real");
        std::fs::write(&target, "#!/bin/sh\n").unwrap();
        assert!(!unlink_cli(&bin, &target).unwrap(), "nothing to remove");
        link_cli(&bin, &target).unwrap();
        assert!(unlink_cli(&bin, &target).unwrap());
        assert!(std::fs::symlink_metadata(bin.join("loomfox")).is_err());
        // A link elsewhere, or a file, is someone else's.
        std::os::unix::fs::symlink(dir.path().join("other"), bin.join("loomfox")).unwrap();
        assert!(unlink_cli(&bin, &target).is_err());
        std::fs::remove_file(bin.join("loomfox")).unwrap();
        std::fs::write(bin.join("loomfox"), "mine").unwrap();
        assert!(unlink_cli(&bin, &target).is_err());
        assert_eq!(std::fs::read_to_string(bin.join("loomfox")).unwrap(), "mine");

        let rc = dir.path().join(".zshrc");
        let before = "alias ll='ls -l'\nexport EDITOR=nvim\n";
        std::fs::write(&rc, before).unwrap();
        let line = "export PATH=\"$HOME/.local/bin:$PATH\"";
        assert!(!remove_rc_block(&rc, line).unwrap());
        add_rc_block(&rc, line).unwrap();
        assert!(remove_rc_block(&rc, line).unwrap());
        assert_eq!(std::fs::read_to_string(&rc).unwrap(), before);
        // An edited block stays.
        add_rc_block(&rc, line).unwrap();
        let edited = std::fs::read_to_string(&rc).unwrap().replace(".local/bin", "bin");
        std::fs::write(&rc, &edited).unwrap();
        assert!(remove_rc_block(&rc, line).is_err());
        assert_eq!(std::fs::read_to_string(&rc).unwrap(), edited);
    }
}
