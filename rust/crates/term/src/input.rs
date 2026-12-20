//! What the terminal sends for keys and the mouse (xterm encodings): cursor/editing/function keys with modifiers,
//! Ctrl and Alt combinations, mouse reports (X10 and SGR).

/// A key without text of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermKey {
    /// Enter -> CR.
    Enter,
    /// Backspace -> DEL (0x7f), as xterm does.
    Backspace,
    /// Tab.
    Tab,
    /// Escape.
    Escape,
    /// Cursor keys.
    Up,
    /// See `Up`.
    Down,
    /// See `Up`.
    Left,
    /// See `Up`.
    Right,
    /// Home.
    Home,
    /// End.
    End,
    /// Page up.
    PageUp,
    /// Page down.
    PageDown,
    /// Delete.
    Delete,
    /// Insert.
    Insert,
    /// Function key 1..=12.
    F(u8),
}

/// Modifier keys held with a key.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    /// Shift.
    pub shift: bool,
    /// Alt (sends ESC before the character).
    pub alt: bool,
    /// Ctrl.
    pub ctrl: bool,
}

impl Mods {
    /// xterm modifier parameter: 1 + shift + 2 alt + 4 ctrl (1 = none).
    fn param(self) -> u8 {
        1 + u8::from(self.shift) + 2 * u8::from(self.alt) + 4 * u8::from(self.ctrl)
    }
}

/// Bytes for `key`. `app_cursor`: the application asked for cursor keys in application mode (`ESC O A`).
pub fn encode_key(key: TermKey, mods: Mods, app_cursor: bool) -> Vec<u8> {
    use TermKey::*;
    let m = mods.param();
    // CSI 1 ; m X  for cursor-like keys,  CSI n ; m ~  for editing keys
    let csi_letter = |c: char| -> Vec<u8> {
        if m > 1 {
            format!("\x1b[1;{m}{c}").into_bytes()
        } else if app_cursor && "ABCDHF".contains(c) {
            format!("\x1bO{c}").into_bytes()
        } else {
            format!("\x1b[{c}").into_bytes()
        }
    };
    let csi_tilde = |n: u8| -> Vec<u8> {
        if m > 1 {
            format!("\x1b[{n};{m}~").into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };
    let with_alt = |mut v: Vec<u8>| -> Vec<u8> {
        if mods.alt {
            v.insert(0, 0x1b);
        }
        v
    };
    match key {
        Enter => with_alt(b"\r".to_vec()),
        Backspace => with_alt(if mods.ctrl { b"\x08".to_vec() } else { b"\x7f".to_vec() }),
        Tab => {
            if mods.shift {
                b"\x1b[Z".to_vec()
            } else {
                with_alt(b"\t".to_vec())
            }
        }
        Escape => with_alt(b"\x1b".to_vec()),
        Up => csi_letter('A'),
        Down => csi_letter('B'),
        Right => csi_letter('C'),
        Left => csi_letter('D'),
        Home => csi_letter('H'),
        End => csi_letter('F'),
        PageUp => csi_tilde(5),
        PageDown => csi_tilde(6),
        Delete => csi_tilde(3),
        Insert => csi_tilde(2),
        F(n @ 1..=4) => {
            let c = ['P', 'Q', 'R', 'S'][usize::from(n) - 1];
            if m > 1 {
                format!("\x1b[1;{m}{c}").into_bytes()
            } else {
                format!("\x1bO{c}").into_bytes()
            }
        }
        F(n @ 5..=12) => csi_tilde([15, 17, 18, 19, 20, 21, 23, 24][usize::from(n) - 5]),
        F(_) => Vec::new(),
    }
}

/// Bytes for a character typed with Ctrl and/or Alt held (`Ctrl+A` -> 0x01, `Alt+x` -> `ESC x`, `Ctrl+Alt+a` -> `ESC 0x01`).
/// `None` when the combination has no terminal meaning (the caller then sends nothing).
pub fn encode_chord(c: char, mods: Mods) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    if mods.alt {
        out.push(0x1b);
    }
    if mods.ctrl {
        let b = match c.to_ascii_lowercase() {
            l @ 'a'..='z' => l as u8 - b'a' + 1,
            ' ' | '@' | '2' => 0,
            '[' | '3' => 0x1b,
            '\\' | '4' => 0x1c,
            ']' | '5' => 0x1d,
            '^' | '6' => 0x1e,
            '_' | '/' | '7' | '-' => 0x1f,
            '?' | '8' => 0x7f,
            _ => return None,
        };
        out.push(b);
    } else {
        let mut buf = [0u8; 4];
        out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
    }
    Some(out)
}

/// What happened with the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseAction {
    /// Button pressed (0 left, 1 middle, 2 right).
    Press(u8),
    /// Button released.
    Release(u8),
    /// Moved with a button held (drag) or without (`None`).
    Move(Option<u8>),
    /// Wheel up.
    WheelUp,
    /// Wheel down.
    WheelDown,
}

/// Which reports the application asked for (from the terminal modes).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MouseModes {
    /// 1000: clicks (and the wheel).
    pub click: bool,
    /// 1002: also movement with a button held.
    pub drag: bool,
    /// 1003: all movement.
    pub motion: bool,
    /// 1006: SGR encoding.
    pub sgr: bool,
}

impl MouseModes {
    /// Is any mouse reporting on?
    pub fn any(self) -> bool {
        self.click || self.drag || self.motion
    }
}

/// The report for a mouse event at cell (`col`, `row`), 0-based; `None` when the modes say it is not wanted.
pub fn encode_mouse(modes: MouseModes, action: MouseAction, col: usize, row: usize, mods: Mods) -> Option<Vec<u8>> {
    if !modes.any() {
        return None;
    }
    let (mut b, release) = match action {
        MouseAction::Press(n) => (n, false),
        MouseAction::Release(n) => (n, true),
        MouseAction::WheelUp => (64, false),
        MouseAction::WheelDown => (65, false),
        MouseAction::Move(Some(n)) => {
            if !(modes.drag || modes.motion) {
                return None;
            }
            (n + 32, false)
        }
        MouseAction::Move(None) => {
            if !modes.motion {
                return None;
            }
            (3 + 32, false)
        }
    };
    if mods.shift {
        b += 4;
    }
    if mods.alt {
        b += 8;
    }
    if mods.ctrl {
        b += 16;
    }
    if modes.sgr {
        let end = if release { 'm' } else { 'M' };
        return Some(format!("\x1b[<{};{};{}{end}", b, col + 1, row + 1).into_bytes());
    }
    // X10: no coordinates above 223; release is button 3
    if col >= 223 || row >= 223 {
        return None;
    }
    if release {
        b = (b & !3) | 3;
    }
    Some(vec![0x1b, b'[', b'M', 32 + b, 32 + col as u8 + 1, 32 + row as u8 + 1])
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Mods = Mods {
        shift: false,
        alt: false,
        ctrl: false,
    };
    const CTRL: Mods = Mods {
        shift: false,
        alt: false,
        ctrl: true,
    };
    const ALT: Mods = Mods {
        shift: false,
        alt: true,
        ctrl: false,
    };
    const SHIFT: Mods = Mods {
        shift: true,
        alt: false,
        ctrl: false,
    };

    #[test]
    fn cursor_keys_follow_the_application_mode() {
        assert_eq!(encode_key(TermKey::Up, NONE, false), b"\x1b[A");
        assert_eq!(encode_key(TermKey::Up, NONE, true), b"\x1bOA");
        assert_eq!(encode_key(TermKey::Enter, NONE, true), b"\r");
        assert_eq!(encode_key(TermKey::Backspace, NONE, false), b"\x7f");
    }

    #[test]
    fn modified_keys_use_the_xterm_parameter() {
        assert_eq!(encode_key(TermKey::Left, CTRL, false), b"\x1b[1;5D");
        assert_eq!(encode_key(TermKey::Right, ALT, true), b"\x1b[1;3C");
        assert_eq!(encode_key(TermKey::Home, SHIFT, false), b"\x1b[1;2H");
        assert_eq!(encode_key(TermKey::Delete, CTRL, false), b"\x1b[3;5~");
        assert_eq!(encode_key(TermKey::PageUp, NONE, false), b"\x1b[5~");
        assert_eq!(encode_key(TermKey::Tab, SHIFT, false), b"\x1b[Z");
        assert_eq!(encode_key(TermKey::Backspace, ALT, false), b"\x1b\x7f");
        assert_eq!(encode_key(TermKey::Enter, ALT, false), b"\x1b\r");
    }

    #[test]
    fn function_keys() {
        assert_eq!(encode_key(TermKey::F(1), NONE, false), b"\x1bOP");
        assert_eq!(encode_key(TermKey::F(4), NONE, false), b"\x1bOS");
        assert_eq!(encode_key(TermKey::F(5), NONE, false), b"\x1b[15~");
        assert_eq!(encode_key(TermKey::F(10), NONE, false), b"\x1b[21~");
        assert_eq!(encode_key(TermKey::F(12), NONE, false), b"\x1b[24~");
        assert_eq!(encode_key(TermKey::F(5), CTRL, false), b"\x1b[15;5~");
        assert_eq!(encode_key(TermKey::F(2), SHIFT, false), b"\x1b[1;2Q");
    }

    #[test]
    fn chords() {
        assert_eq!(encode_chord('c', CTRL), Some(vec![3]));
        assert_eq!(encode_chord('C', CTRL), Some(vec![3]));
        assert_eq!(encode_chord('d', CTRL), Some(vec![4]));
        assert_eq!(encode_chord('z', CTRL), Some(vec![26]));
        assert_eq!(encode_chord(' ', CTRL), Some(vec![0]));
        assert_eq!(encode_chord('[', CTRL), Some(vec![0x1b]));
        assert_eq!(encode_chord('\\', CTRL), Some(vec![0x1c]));
        assert_eq!(encode_chord('x', ALT), Some(b"\x1bx".to_vec()));
        assert_eq!(encode_chord('ы', ALT), Some("\x1bы".as_bytes().to_vec()));
        assert_eq!(
            encode_chord(
                'a',
                Mods {
                    ctrl: true,
                    alt: true,
                    shift: false
                }
            ),
            Some(vec![0x1b, 1])
        );
        assert_eq!(encode_chord('é', CTRL), None);
    }

    #[test]
    fn mouse_sgr_and_x10() {
        let sgr = MouseModes {
            click: true,
            sgr: true,
            ..Default::default()
        };
        assert_eq!(
            encode_mouse(sgr, MouseAction::Press(0), 4, 9, NONE),
            Some(b"\x1b[<0;5;10M".to_vec())
        );
        assert_eq!(
            encode_mouse(sgr, MouseAction::Release(0), 4, 9, NONE),
            Some(b"\x1b[<0;5;10m".to_vec())
        );
        assert_eq!(
            encode_mouse(sgr, MouseAction::WheelUp, 0, 0, NONE),
            Some(b"\x1b[<64;1;1M".to_vec())
        );
        assert_eq!(
            encode_mouse(sgr, MouseAction::Press(2), 0, 0, CTRL),
            Some(b"\x1b[<18;1;1M".to_vec())
        );
        assert_eq!(
            encode_mouse(sgr, MouseAction::Move(Some(0)), 1, 1, NONE),
            None,
            "no drag reports in click mode"
        );
        let x10 = MouseModes {
            click: true,
            drag: true,
            ..Default::default()
        };
        assert_eq!(
            encode_mouse(x10, MouseAction::Press(0), 0, 0, NONE),
            Some(vec![0x1b, b'[', b'M', 32, 33, 33])
        );
        assert_eq!(
            encode_mouse(x10, MouseAction::Release(0), 0, 0, NONE),
            Some(vec![0x1b, b'[', b'M', 35, 33, 33])
        );
        assert_eq!(
            encode_mouse(x10, MouseAction::Move(Some(0)), 2, 3, NONE),
            Some(vec![0x1b, b'[', b'M', 64, 35, 36])
        );
        assert_eq!(
            encode_mouse(x10, MouseAction::Press(0), 300, 0, NONE),
            None,
            "X10 cannot address column 300"
        );
        assert_eq!(
            encode_mouse(MouseModes::default(), MouseAction::Press(0), 0, 0, NONE),
            None
        );
    }
}
