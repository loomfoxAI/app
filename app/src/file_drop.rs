//! What a terminal gets when files are dropped on it, after Orca's terminal drop writer
//! (`terminal-drop-path-writer.ts`, `image-path-paste.ts`, `shell-path-quoting.ts`; MIT, see
//! THIRD_PARTY_NOTICES.md). Other files are typed as shell-quoted paths; images are pasted, so
//! agents' TUIs take them as attachments the way they take a pasted screenshot.

use std::path::Path;

/// Extensions pasted as images.
const IMAGES: [&str; 8] = ["png", "jpg", "jpeg", "gif", "svg", "webp", "bmp", "ico"];

#[derive(Debug, PartialEq)]
pub enum Input {
    /// Typed as if by hand.
    Type(String),
    /// Pasted (bracketed, when the program asks for it).
    Paste(String),
}

pub fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| IMAGES.contains(&extension.to_ascii_lowercase().as_str()))
}

/// The input for dropping `paths`, in order.
pub fn inputs(paths: &[&Path]) -> Vec<Input> {
    let mut out = Vec::new();
    for (ix, path) in paths.iter().enumerate() {
        let text = path.to_string_lossy();
        let image = is_image(path).then(|| image_text(&text)).flatten();
        let Some(image) = image else {
            out.push(Input::Type(format!("{} ", quote(&text))));
            continue;
        };
        out.push(Input::Paste(image.clone()));
        // Raw image paths delimit themselves to an agent; anything else needs a space after.
        let next_raw = paths.get(ix + 1).is_some_and(|next| is_image(next) && raw_ok(&next.to_string_lossy()));
        if ix + 1 < paths.len() && !(image == text && next_raw) {
            out.push(Input::Type(" ".into()));
        }
    }
    out
}

/// A path as a POSIX shell word: bare when it is only safe characters, else single-quoted.
pub fn quote(path: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_./@:-".contains(c);
    if !path.is_empty() && path.chars().all(plain) {
        path.to_string()
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    }
}

fn control(path: &str) -> bool {
    path.chars().any(|c| (c as u32) < 0x20 || c as u32 == 0x7f)
}

/// Whether an image path can be pasted as it is: agents split on spaces and shell characters.
fn raw_ok(path: &str) -> bool {
    !control(path) && !path.chars().any(|c| " \"'`$;&|<>(){}[]*?!#\\".contains(c))
}

/// An image path as pasted: raw when safe, else backslash-escaped (agents undo one level of
/// backslashes, but strip only one pair of quotes). None when a control character would be
/// changed by the paste, so it's typed instead.
fn image_text(path: &str) -> Option<String> {
    if control(path) {
        return None;
    }
    if raw_ok(path) {
        return Some(path.to_string());
    }
    let keep = |c: char| c.is_ascii_alphanumeric() || "_./@:-".contains(c) || (c as u32) >= 0x80;
    Some(path.chars().fold(String::new(), |mut out, c| {
        if !keep(c) {
            out.push('\\');
        }
        out.push(c);
        out
    }))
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
    fn files_are_typed_and_images_pasted() {
        let paths = [Path::new("/Users/ren/booking/README.md")];
        assert_eq!(inputs(&paths), [Input::Type("/Users/ren/booking/README.md ".into())]);
        let shots = [Path::new("/tmp/calendar.png"), Path::new("/tmp/Screen Shot 1.PNG"), Path::new("/tmp/b.txt")];
        assert_eq!(
            inputs(&shots),
            [
                // Followed by an image that has to be escaped, so a space separates them.
                Input::Paste("/tmp/calendar.png".into()),
                Input::Type(" ".into()),
                Input::Paste(r"/tmp/Screen\ Shot\ 1.PNG".into()),
                Input::Type(" ".into()),
                Input::Type("/tmp/b.txt ".into()),
            ]
        );
        let raw = [Path::new("/tmp/a.png"), Path::new("/tmp/b.webp")];
        assert_eq!(inputs(&raw), [Input::Paste("/tmp/a.png".into()), Input::Paste("/tmp/b.webp".into())]);
        assert!(is_image(Path::new("/x.y/shot.JPeG")) && !is_image(Path::new("/x.png/notes")));
    }
}
