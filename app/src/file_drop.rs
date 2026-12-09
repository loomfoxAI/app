//! What a terminal gets when files are dropped on it, after Orca's terminal drop writer
//! (`terminal-drop-path-writer.ts`, `image-path-paste.ts`, `shell-path-quoting.ts`; MIT, see
//! THIRD_PARTY_NOTICES.md). Other files are typed as shell-quoted paths; images are pasted, so
//! agents' TUIs take them as attachments the way they take a pasted screenshot.

use std::path::Path;

/// Extensions pasted as images.
const IMAGES: [&str; 8] = ["png", "jpg", "jpeg", "gif", "svg", "webp", "bmp", "ico"];

/// What reads the dropped text, which decides how a path with control characters is sent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Receiver {
    /// zsh or bash, which decode ANSI-C `$'...'` quoting.
    AnsiCShell,
    /// Anything else (an agent's TUI, another shell): such a path is refused.
    Other,
}

impl Receiver {
    /// The user's login shell, judged by `$SHELL`.
    pub fn login_shell() -> Self {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
        match Path::new(&shell).file_name().and_then(|name| name.to_str()) {
            Some("zsh" | "bash") => Self::AnsiCShell,
            _ => Self::Other,
        }
    }
}

pub fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| IMAGES.contains(&extension.to_ascii_lowercase().as_str()))
}

/// The text for dropping `paths`, in order, to send as one (bracketed) paste: no control or
/// invisible characters, and never a return, so nothing runs until the user presses Enter.
/// Err names a path that can't be sent safely to `receiver`.
pub fn text(paths: &[&Path], receiver: Receiver) -> Result<String, String> {
    let mut out = String::new();
    for (ix, path) in paths.iter().enumerate() {
        let path_text = path.to_string_lossy();
        let image = (is_image(path) && !unsafe_path(path)).then(|| image_text(&path_text));
        match image {
            Some(image) => {
                out.push_str(&image);
                // Raw image paths delimit themselves to an agent; anything else needs a space after.
                let next_raw = paths.get(ix + 1).is_some_and(|next| is_image(next) && raw_ok(&next.to_string_lossy()));
                if ix + 1 < paths.len() && !(image == path_text && next_raw) {
                    out.push(' ');
                }
            },
            None => {
                out.push_str(&encode(path, receiver)?);
                out.push(' ');
            },
        }
    }
    Ok(out)
}

/// A path as one shell word that is safe to send to a terminal: bare or single-quoted when it
/// is UTF-8 without control or invisible characters; otherwise ANSI-C `$'...'` quoted with
/// `\xNN` escapes for its bytes for zsh and bash, and refused for anything else.
pub fn encode(path: &Path, receiver: Receiver) -> Result<String, String> {
    if let Some(text) = path.to_str().filter(|_| !unsafe_path(path)) {
        return Ok(quote(text));
    }
    if receiver == Receiver::Other {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        return Err(format!(
            "Not dropped: \u{201c}{}\u{201d} has control or invisible characters in its name.",
            crate::commands::shown(&name).replace('\n', "\\u{a}")
        ));
    }
    let mut out = String::from("$'");
    for &byte in path.as_os_str().as_encoded_bytes() {
        match byte {
            b'\'' | b'\\' => out.push_str(&format!("\\x{byte:02x}")),
            0x20..=0x7e => out.push(byte as char),
            _ => out.push_str(&format!("\\x{byte:02x}")),
        }
    }
    out.push('\'');
    Ok(out)
}

/// A path as a POSIX shell word: bare when it is only safe characters, else single-quoted.
/// Only for paths without control characters; see [`encode`].
pub fn quote(path: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_./@:-".contains(c);
    if !path.is_empty() && path.chars().all(plain) {
        path.to_string()
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    }
}

/// Whether `path` isn't UTF-8 or has a control or invisible character.
fn unsafe_path(path: &Path) -> bool {
    path.to_str().is_none_or(unsafe_text)
}

/// Whether `text` has a character a terminal or shell could act on or hide: C0, DEL, C1, or a
/// Unicode format character (bidi controls, zero-width spaces).
fn unsafe_text(text: &str) -> bool {
    text.chars().any(|c| c.is_control() || crate::commands::invisible(c))
}

/// Whether an image path can be pasted as it is: agents split on spaces and shell characters.
fn raw_ok(path: &str) -> bool {
    !unsafe_text(path) && !path.chars().any(|c| " \"'`$;&|<>(){}[]*?!#\\".contains(c))
}

/// An image path (without control characters) as pasted: raw when safe, else backslash-escaped
/// (agents undo one level of backslashes, but strip only one pair of quotes).
fn image_text(path: &str) -> String {
    if raw_ok(path) {
        return path.to_string();
    }
    let keep = |c: char| c.is_ascii_alphanumeric() || "_./@:-".contains(c) || (c as u32) >= 0x80;
    path.chars().fold(String::new(), |mut out, c| {
        if !keep(c) {
            out.push('\\');
        }
        out.push(c);
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_quoted_only_when_needed() {
        assert_eq!(quote("/Users/ren/booking/server.js"), "/Users/ren/booking/server.js");
        assert_eq!(quote("/Users/ren/Clinic notes.md"), "'/Users/ren/Clinic notes.md'");
        assert_eq!(quote("/tmp/ren's plan.txt"), r"'/tmp/ren'\''s plan.txt'");
    }

    #[test]
    fn files_are_quoted_and_images_raw() {
        let shell = Receiver::AnsiCShell;
        let paths = [Path::new("/Users/ren/booking/README.md")];
        assert_eq!(text(&paths, shell).unwrap(), "/Users/ren/booking/README.md ");
        let shots = [Path::new("/tmp/calendar.png"), Path::new("/tmp/Screen Shot 1.PNG"), Path::new("/tmp/b.txt")];
        // Followed by an image that has to be escaped, so a space separates them.
        assert_eq!(text(&shots, shell).unwrap(), r"/tmp/calendar.png /tmp/Screen\ Shot\ 1.PNG /tmp/b.txt ");
        let raw = [Path::new("/tmp/a.png"), Path::new("/tmp/b.webp")];
        assert_eq!(text(&raw, shell).unwrap(), "/tmp/a.png/tmp/b.webp");
        assert!(is_image(Path::new("/x.y/shot.JPeG")) && !is_image(Path::new("/x.png/notes")));
    }

    /// Undoes `$'...'` quoting the way zsh and bash do, for the escapes [`encode`] writes.
    fn decode_ansi_c(word: &str) -> Vec<u8> {
        let inner = word.strip_prefix("$'").and_then(|word| word.strip_suffix('\'')).expect("$'...'");
        let bytes = inner.as_bytes();
        let (mut out, mut ix) = (Vec::new(), 0);
        while ix < bytes.len() {
            if bytes[ix] == b'\\' {
                assert_eq!(bytes[ix + 1], b'x', "{word}");
                out.push(u8::from_str_radix(&inner[ix + 2..ix + 4], 16).unwrap());
                ix += 4;
            } else {
                assert_ne!(bytes[ix], b'\'', "an unescaped quote ends the word early: {word}");
                out.push(bytes[ix]);
                ix += 1;
            }
        }
        out
    }

    #[test]
    fn names_with_control_characters_never_reach_the_terminal_raw() {
        let names = [
            "/tmp/foo'\nrm -rf ~",
            "/tmp/a\rb.txt",
            "/tmp/\u{1b}[2Jclear.md",
            "/tmp/csi\u{9b}2J.png",
            "/tmp/invoice\u{202e}fdp.exe",
            "/tmp/ren's\u{200b}plan.txt",
        ];
        for name in names {
            let dropped = text(&[Path::new(name)], Receiver::AnsiCShell).unwrap();
            assert!(!dropped.chars().any(|c| c.is_control() || crate::commands::invisible(c)), "{dropped:?}");
            assert!(!dropped.ends_with('\r') && !dropped.contains(['\r', '\n']), "{dropped:?}");
            let word = dropped.strip_suffix(' ').unwrap();
            assert!(word.starts_with("$'"), "{word}");
            assert_eq!(decode_ansi_c(word), name.as_bytes(), "{word}");
            // Anything but zsh or bash gets nothing, and a notice instead.
            assert!(text(&[Path::new(name)], Receiver::Other).is_err());
        }
        // The same image dropped among others still can't slip through as a raw paste.
        let mixed = [Path::new("/tmp/ok.png"), Path::new("/tmp/csi\u{9b}2J.png")];
        let dropped = text(&mixed, Receiver::AnsiCShell).unwrap();
        assert!(!dropped.chars().any(char::is_control), "{dropped:?}");
        // A plain quote alone needs no ANSI-C quoting.
        assert_eq!(encode(Path::new("/tmp/ren's plan.txt"), Receiver::Other).unwrap(), r"'/tmp/ren'\''s plan.txt'");
        // A name that isn't UTF-8 goes byte for byte, not with replacement characters.
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let latin1 = Path::new(std::ffi::OsStr::from_bytes(b"/tmp/caf\xe9.txt"));
            assert_eq!(encode(latin1, Receiver::AnsiCShell).unwrap(), r"$'/tmp/caf\xe9.txt'");
            assert!(encode(latin1, Receiver::Other).is_err());
        }
    }
}
