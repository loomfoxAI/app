//! Mouse reports for programs that turn on xterm mouse tracking (DECSET 1000, 1002 or 1003),
//! encoded as SGR (DECSET 1006) or as the original X10-style bytes. Written from xterm's
//! "Mouse Tracking" documentation (ctlseqs).

/// Which mouse events the program asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MouseTracking {
    #[default]
    Off,
    /// 1000: presses and releases.
    Click,
    /// 1002: also moves while a button is held.
    Drag,
    /// 1003: every move.
    Motion,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MouseMode {
    pub tracking: MouseTracking,
    /// 1006: `ESC [ < b ; x ; y M/m` instead of three raw bytes.
    pub sgr: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseReport {
    Press(MouseButton),
    Release(MouseButton),
    /// A move, with the button held if any.
    Move(Option<MouseButton>),
    WheelUp,
    WheelDown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MouseModifiers {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

impl MouseMode {
    /// Whether `report` is one the program asked for.
    pub fn wants(&self, report: MouseReport) -> bool {
        match (self.tracking, report) {
            (MouseTracking::Off, _) => false,
            (_, MouseReport::Move(None)) => self.tracking == MouseTracking::Motion,
            (MouseTracking::Click, MouseReport::Move(Some(_))) => false,
            _ => true,
        }
    }
}

fn button_code(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
    }
}

/// The bytes reporting `report` at the zero-based cell (`col`, `row`). `None` when the legacy
/// encoding can't express the position (past column or row 223).
pub fn encode_mouse(report: MouseReport, col: u16, row: u16, mods: MouseModifiers, sgr: bool) -> Option<Vec<u8>> {
    let (mut code, release) = match report {
        MouseReport::Press(button) => (button_code(button), false),
        // The legacy encoding can't say which button was released.
        MouseReport::Release(button) => (if sgr { button_code(button) } else { 3 }, true),
        MouseReport::Move(button) => (32 + button.map(button_code).unwrap_or(3), false),
        MouseReport::WheelUp => (64, false),
        MouseReport::WheelDown => (65, false),
    };
    if mods.shift {
        code += 4;
    }
    if mods.alt {
        code += 8;
    }
    if mods.ctrl {
        code += 16;
    }
    let (x, y) = (u32::from(col) + 1, u32::from(row) + 1);
    if sgr {
        return Some(format!("\x1b[<{code};{x};{y}{}", if release { 'm' } else { 'M' }).into_bytes());
    }
    let byte = |value: u32| u8::try_from(value + 32).ok();
    Some(vec![0x1b, b'[', b'M', byte(u32::from(code))?, byte(x)?, byte(y)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: MouseModifiers = MouseModifiers { shift: false, alt: false, ctrl: false };

    #[test]
    fn sgr_press_release_and_wheel() {
        let left = MouseButton::Left;
        assert_eq!(encode_mouse(MouseReport::Press(left), 4, 9, NONE, true).unwrap(), b"\x1b[<0;5;10M");
        assert_eq!(encode_mouse(MouseReport::Release(left), 4, 9, NONE, true).unwrap(), b"\x1b[<0;5;10m");
        assert_eq!(encode_mouse(MouseReport::WheelDown, 0, 0, NONE, true).unwrap(), b"\x1b[<65;1;1M");
        let ctrl = MouseModifiers { ctrl: true, ..NONE };
        assert_eq!(
            encode_mouse(MouseReport::Move(Some(MouseButton::Right)), 300, 1, ctrl, true).unwrap(),
            b"\x1b[<50;301;2M"
        );
    }

    #[test]
    fn legacy_bytes_and_limits() {
        assert_eq!(
            encode_mouse(MouseReport::Press(MouseButton::Left), 0, 0, NONE, false).unwrap(),
            [0x1b, b'[', b'M', 32, 33, 33]
        );
        assert_eq!(
            encode_mouse(MouseReport::Release(MouseButton::Right), 1, 2, NONE, false).unwrap(),
            [0x1b, b'[', b'M', 35, 34, 35]
        );
        assert_eq!(encode_mouse(MouseReport::Press(MouseButton::Left), 223, 0, NONE, false), None);
    }

    #[test]
    fn modes_choose_what_is_reported() {
        let click = MouseMode { tracking: MouseTracking::Click, sgr: true };
        assert!(click.wants(MouseReport::Press(MouseButton::Left)));
        assert!(!click.wants(MouseReport::Move(Some(MouseButton::Left))));
        let drag = MouseMode { tracking: MouseTracking::Drag, sgr: true };
        assert!(drag.wants(MouseReport::Move(Some(MouseButton::Left))));
        assert!(!drag.wants(MouseReport::Move(None)));
        assert!(MouseMode { tracking: MouseTracking::Motion, sgr: false }.wants(MouseReport::Move(None)));
        assert!(!MouseMode::default().wants(MouseReport::WheelUp));
    }
}
