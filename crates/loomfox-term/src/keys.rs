//! Key presses to the bytes a terminal program expects (xterm conventions).

/// A key press, independent of the UI toolkit. `key` uses GPUI's names: `a`, `enter`,
/// `backspace`, `tab`, `escape`, `up`, `pageup`, `f1`, `space`, ...; `key_char` is the text the
/// key would type, if any.
#[derive(Clone, Debug, Default)]
pub struct KeyInput<'a> {
    pub key: &'a str,
    pub key_char: Option<&'a str>,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Command (macOS) / Super. Those keys belong to the app, so they map to nothing.
    pub platform: bool,
}

/// The bytes for `input`, or `None` if the terminal should not get it. `app_cursor` is DECCKM
/// (set by full-screen programs), which changes what arrows and Home/End send.
pub fn key_to_bytes(input: &KeyInput, app_cursor: bool) -> Option<Vec<u8>> {
    if input.platform {
        return None;
    }
    // xterm's modifier parameter: 1 + shift + 2*alt + 4*ctrl.
    let modifier = 1 + input.shift as u8 + 2 * input.alt as u8 + 4 * input.ctrl as u8;

    let cursor = |letter: char| -> Vec<u8> {
        if modifier > 1 {
            format!("\x1b[1;{modifier}{letter}").into_bytes()
        } else if app_cursor {
            format!("\x1bO{letter}").into_bytes()
        } else {
            format!("\x1b[{letter}").into_bytes()
        }
    };
    let tilde = |code: u8| -> Vec<u8> {
        if modifier > 1 { format!("\x1b[{code};{modifier}~").into_bytes() } else { format!("\x1b[{code}~").into_bytes() }
    };

    let special = match input.key {
        "up" => Some(cursor('A')),
        "down" => Some(cursor('B')),
        "right" => Some(cursor('C')),
        "left" => Some(cursor('D')),
        "home" => Some(cursor('H')),
        "end" => Some(cursor('F')),
        "insert" => Some(tilde(2)),
        "delete" => Some(tilde(3)),
        "pageup" => Some(tilde(5)),
        "pagedown" => Some(tilde(6)),
        "f1" => Some(b"\x1bOP".to_vec()),
        "f2" => Some(b"\x1bOQ".to_vec()),
        "f3" => Some(b"\x1bOR".to_vec()),
        "f4" => Some(b"\x1bOS".to_vec()),
        "f5" => Some(tilde(15)),
        "f6" => Some(tilde(17)),
        "f7" => Some(tilde(18)),
        "f8" => Some(tilde(19)),
        "f9" => Some(tilde(20)),
        "f10" => Some(tilde(21)),
        "f11" => Some(tilde(23)),
        "f12" => Some(tilde(24)),
        _ => None,
    };
    if special.is_some() {
        return special;
    }

    let base: Vec<u8> = match input.key {
        "enter" => b"\r".to_vec(),
        "escape" => b"\x1b".to_vec(),
        "tab" if input.shift => return Some(b"\x1b[Z".to_vec()),
        "tab" => b"\t".to_vec(),
        "backspace" if input.ctrl => b"\x08".to_vec(),
        "backspace" => b"\x7f".to_vec(),
        "space" if input.ctrl => vec![0],
        "space" => b" ".to_vec(),
        key if input.ctrl => vec![ctrl_byte(key)?],
        key => {
            // With Alt the typed char is macOS's Option-composed one; the terminal wants the
            // plain key behind an ESC.
            if input.alt {
                let mut chars = key.chars();
                let (Some(c), None) = (chars.next(), chars.next()) else { return None };
                let c = if input.shift { c.to_ascii_uppercase() } else { c };
                c.to_string().into_bytes()
            } else {
                input.key_char.filter(|text| !text.is_empty())?.as_bytes().to_vec()
            }
        },
    };
    if input.alt {
        let mut bytes = vec![0x1b];
        bytes.extend(base);
        Some(bytes)
    } else {
        Some(base)
    }
}

/// Ctrl+key as a C0 control byte: Ctrl+A is 0x01, Ctrl+[ is ESC, Ctrl+? is DEL.
fn ctrl_byte(key: &str) -> Option<u8> {
    let mut chars = key.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else { return None };
    match c.to_ascii_lowercase() {
        c @ 'a'..='z' => Some(c as u8 - b'a' + 1),
        '@' | '2' => Some(0),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '^' | '6' => Some(0x1e),
        '_' | '-' | '7' => Some(0x1f),
        '?' | '8' => Some(0x7f),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: &str) -> KeyInput<'_> {
        KeyInput { key, key_char: Some(key), ..Default::default() }
    }

    fn bytes(input: KeyInput) -> Option<Vec<u8>> {
        key_to_bytes(&input, false)
    }

    #[test]
    fn printable_uses_the_typed_text() {
        assert_eq!(bytes(key("a")), Some(b"a".to_vec()));
        let shifted = KeyInput { key: "a", key_char: Some("A"), shift: true, ..Default::default() };
        assert_eq!(bytes(shifted), Some(b"A".to_vec()));
        let unicode = KeyInput { key: "e", key_char: Some("é"), ..Default::default() };
        assert_eq!(bytes(unicode), Some("é".as_bytes().to_vec()));
    }

    #[test]
    fn editing_keys() {
        assert_eq!(bytes(KeyInput { key: "enter", ..Default::default() }), Some(b"\r".to_vec()));
        assert_eq!(bytes(KeyInput { key: "backspace", ..Default::default() }), Some(vec![0x7f]));
        assert_eq!(bytes(KeyInput { key: "tab", ..Default::default() }), Some(b"\t".to_vec()));
        assert_eq!(bytes(KeyInput { key: "tab", shift: true, ..Default::default() }), Some(b"\x1b[Z".to_vec()));
        assert_eq!(bytes(KeyInput { key: "escape", ..Default::default() }), Some(vec![0x1b]));
        assert_eq!(bytes(KeyInput { key: "delete", ..Default::default() }), Some(b"\x1b[3~".to_vec()));
        assert_eq!(bytes(KeyInput { key: "space", key_char: Some(" "), ..Default::default() }), Some(b" ".to_vec()));
    }

    #[test]
    fn arrows_follow_app_cursor_mode() {
        let up = KeyInput { key: "up", ..Default::default() };
        assert_eq!(key_to_bytes(&up, false), Some(b"\x1b[A".to_vec()));
        assert_eq!(key_to_bytes(&up, true), Some(b"\x1bOA".to_vec()));
        let left = KeyInput { key: "left", ..Default::default() };
        assert_eq!(key_to_bytes(&left, false), Some(b"\x1b[D".to_vec()));
        let ctrl_right = KeyInput { key: "right", ctrl: true, ..Default::default() };
        assert_eq!(key_to_bytes(&ctrl_right, true), Some(b"\x1b[1;5C".to_vec()));
    }

    #[test]
    fn navigation_keys() {
        let home = KeyInput { key: "home", ..Default::default() };
        assert_eq!(key_to_bytes(&home, false), Some(b"\x1b[H".to_vec()));
        assert_eq!(key_to_bytes(&home, true), Some(b"\x1bOH".to_vec()));
        assert_eq!(bytes(KeyInput { key: "end", ..Default::default() }), Some(b"\x1b[F".to_vec()));
        assert_eq!(bytes(KeyInput { key: "pageup", ..Default::default() }), Some(b"\x1b[5~".to_vec()));
        assert_eq!(bytes(KeyInput { key: "pagedown", ..Default::default() }), Some(b"\x1b[6~".to_vec()));
    }

    #[test]
    fn ctrl_letters_are_control_bytes() {
        assert_eq!(bytes(KeyInput { key: "c", ctrl: true, ..Default::default() }), Some(vec![0x03]));
        assert_eq!(bytes(KeyInput { key: "a", ctrl: true, ..Default::default() }), Some(vec![0x01]));
        assert_eq!(bytes(KeyInput { key: "[", ctrl: true, ..Default::default() }), Some(vec![0x1b]));
        assert_eq!(bytes(KeyInput { key: "space", ctrl: true, ..Default::default() }), Some(vec![0]));
    }

    #[test]
    fn alt_prefixes_escape() {
        let alt_b = KeyInput { key: "b", key_char: Some("∫"), alt: true, ..Default::default() };
        assert_eq!(bytes(alt_b), Some(b"\x1bb".to_vec()));
        let alt_backspace = KeyInput { key: "backspace", alt: true, ..Default::default() };
        assert_eq!(bytes(alt_backspace), Some(b"\x1b\x7f".to_vec()));
        let ctrl_alt_x = KeyInput { key: "x", ctrl: true, alt: true, ..Default::default() };
        assert_eq!(bytes(ctrl_alt_x), Some(vec![0x1b, 0x18]));
    }

    #[test]
    fn platform_shortcuts_stay_with_the_app() {
        let cmd_t = KeyInput { key: "t", key_char: Some("t"), platform: true, ..Default::default() };
        assert_eq!(bytes(cmd_t), None);
    }
}
