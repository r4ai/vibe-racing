//! Pressing the driver's key bindings in the game, for the in-car settings a
//! game's SDK cannot change. Names such as `F5`, `Ctrl+Shift+B`, `[`, `Num+`.

use vr_core::ControlError;
use vr_server::control::Keys;

/// A key: Windows virtual-key code, with the modifiers held while pressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chord {
    pub mods: Vec<u16>,
    pub key: u16,
}

const SHIFT: u16 = 0x10;
const CTRL: u16 = 0x11;
const ALT: u16 = 0x12;

/// The virtual-key code of one key name.
fn code(name: &str) -> Option<u16> {
    let n = name.trim().to_lowercase();
    let one = |c: char| Some(c as u16);
    Some(match n.as_str() {
        "shift" => SHIFT,
        "ctrl" | "control" => CTRL,
        "alt" => ALT,
        "space" => 0x20,
        "enter" | "return" => 0x0D,
        "tab" => 0x09,
        "esc" | "escape" => 0x1B,
        "backspace" => 0x08,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "home" => 0x24,
        "end" => 0x23,
        "insert" | "ins" => 0x2D,
        "delete" | "del" => 0x2E,
        "num+" | "numplus" | "add" => 0x6B,
        "num-" | "numminus" | "subtract" => 0x6D,
        "num*" | "multiply" => 0x6A,
        "num/" | "divide" => 0x6F,
        ";" => 0xBA,
        "=" => 0xBB,
        "," => 0xBC,
        "-" => 0xBD,
        "." => 0xBE,
        "/" => 0xBF,
        "`" => 0xC0,
        "[" => 0xDB,
        "\\" => 0xDC,
        "]" => 0xDD,
        "'" => 0xDE,
        _ => {
            if let Some(d) = n.strip_prefix("num").and_then(|d| d.parse::<u16>().ok())
                && d <= 9
            {
                return Some(0x60 + d);
            }
            if let Some(f) = n.strip_prefix('f').and_then(|d| d.parse::<u16>().ok())
                && (1..=24).contains(&f)
            {
                return Some(0x6F + f);
            }
            let mut chars = n.chars();
            match (chars.next(), chars.next()) {
                (Some(c @ 'a'..='z'), None) => return one(c.to_ascii_uppercase()),
                (Some(c @ '0'..='9'), None) => return one(c),
                _ => return None,
            }
        }
    })
}

/// Reads a key name: modifiers joined with `+`, the key last.
pub fn parse(name: &str) -> Result<Chord, ControlError> {
    let bad = || ControlError::Invalid(format!("unknown key `{name}`"));
    // `Num+` and `+`-joined chords: split on `+` not at the very end.
    let trimmed = name.trim();
    let (body, plus) = match trimmed.strip_suffix('+') {
        Some(b) if b.ends_with('+') || b.is_empty() => (b.trim_end_matches('+'), "+"),
        Some(b) if b.to_lowercase().ends_with("num") => (b, "+"),
        // `Shift+` joins nothing: a key left out, not a key to guess.
        Some(_) => return Err(bad()),
        None => (trimmed, ""),
    };
    let mut parts: Vec<String> = body
        .split('+')
        .filter(|p| !p.trim().is_empty())
        .map(str::to_string)
        .collect();
    if !plus.is_empty() {
        match parts.last_mut() {
            Some(last) if last.to_lowercase().ends_with("num") => last.push('+'),
            _ => parts.push("=".to_string()), // `+` is shift+`=`, below
        }
    }
    let Some(last) = parts.pop() else {
        return Err(bad());
    };
    let mut mods: Vec<u16> = parts
        .iter()
        .map(|m| match code(m) {
            Some(c @ (SHIFT | CTRL | ALT)) => Ok(c),
            _ => Err(bad()),
        })
        .collect::<Result<_, _>>()?;
    if plus == "+" && !last.to_lowercase().ends_with("num+") {
        mods.push(SHIFT);
    }
    Ok(Chord {
        mods,
        key: code(&last).ok_or_else(bad)?,
    })
}

/// Whether a virtual key sits on the extended part of the keyboard: its scan
/// code is the numpad's twin (Up is keypad 8) unless sent with
/// `KEYEVENTF_EXTENDEDKEY`.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn extended(vk: u16) -> bool {
    // PgUp, PgDn, End, Home, the arrows; Insert, Delete; Num/.
    matches!(vk, 0x21..=0x28 | 0x2D | 0x2E | 0x6F)
}

/// Presses keys with `SendInput`, held long enough for a game to see them.
pub struct WinKeys;

/// What presses keys here: Windows only.
pub fn for_this_computer() -> Option<Box<dyn Keys>> {
    cfg!(windows).then(|| Box::new(WinKeys) as Box<dyn Keys>)
}

impl Keys for WinKeys {
    fn press(&mut self, key: &str) -> Result<(), ControlError> {
        let chord = parse(key)?;
        send(&chord)
    }
}

#[cfg(windows)]
use imp::send;

/// `SendInput`: only testable at a Windows desktop with a game to see it.
#[cfg(windows)]
mod imp {
    use super::{Chord, extended};
    use vr_core::ControlError;

    pub fn send(chord: &Chord) -> Result<(), ControlError> {
        use std::time::Duration;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
            KEYEVENTF_SCANCODE, MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput,
        };
        // Games read scan codes; send those.
        let input = |vk: u16, up: bool| {
            // SAFETY: a pure lookup.
            let scan = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) } as u16;
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: 0,
                        wScan: scan,
                        dwFlags: KEYEVENTF_SCANCODE
                            | if up { KEYEVENTF_KEYUP } else { 0 }
                            | if extended(vk) {
                                KEYEVENTF_EXTENDEDKEY
                            } else {
                                0
                            },
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            }
        };
        let send = |inputs: &[INPUT]| {
            // SAFETY: a slice of initialized inputs and its true length and size.
            let n = unsafe {
                SendInput(
                    inputs.len() as u32,
                    inputs.as_ptr(),
                    std::mem::size_of::<INPUT>() as i32,
                )
            };
            if n as usize == inputs.len() {
                Ok(())
            } else {
                Err(ControlError::Failed("SendInput was blocked".into()))
            }
        };
        let down: Vec<INPUT> = chord
            .mods
            .iter()
            .chain(std::iter::once(&chord.key))
            .map(|k| input(*k, false))
            .collect();
        let up: Vec<INPUT> = std::iter::once(&chord.key)
            .chain(chord.mods.iter().rev())
            .map(|k| input(*k, true))
            .collect();
        if let Err(e) = send(&down) {
            // Some may have gone down: none is left held.
            let _ = send(&up);
            return Err(e);
        }
        // Held for a frame or two: games poll the keyboard.
        std::thread::sleep(Duration::from_millis(40));
        send(&up)
    }
}

#[cfg(not(windows))]
fn send(_: &Chord) -> Result<(), ControlError> {
    Err(ControlError::Unsupported(
        "pressing keys off Windows".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(mods: &[u16], key: u16) -> Chord {
        Chord {
            mods: mods.to_vec(),
            key,
        }
    }

    #[test]
    fn key_names_read_as_virtual_keys() {
        assert_eq!(parse("F5").unwrap(), chord(&[], 0x74));
        assert_eq!(parse("f1").unwrap(), chord(&[], 0x70));
        assert_eq!(parse("F24").unwrap(), chord(&[], 0x87));
        assert_eq!(parse("b").unwrap(), chord(&[], 0x42));
        assert_eq!(parse("7").unwrap(), chord(&[], 0x37));
        assert_eq!(parse("Ctrl+Shift+B").unwrap(), chord(&[CTRL, SHIFT], 0x42));
        assert_eq!(parse("alt + 1").unwrap(), chord(&[ALT], 0x31));
        assert_eq!(parse("[").unwrap(), chord(&[], 0xDB));
        assert_eq!(parse("]").unwrap(), chord(&[], 0xDD));
        assert_eq!(parse("Num+").unwrap(), chord(&[], 0x6B));
        assert_eq!(parse("Num-").unwrap(), chord(&[], 0x6D));
        assert_eq!(parse("Num0").unwrap(), chord(&[], 0x60));
        assert_eq!(parse("Num9").unwrap(), chord(&[], 0x69));
        assert_eq!(parse("Ctrl+Num+").unwrap(), chord(&[CTRL], 0x6B));
        assert_eq!(parse("+").unwrap(), chord(&[SHIFT], 0xBB));
        assert_eq!(parse("PgUp").unwrap(), chord(&[], 0x21));
        assert_eq!(parse("Up").unwrap(), chord(&[], 0x26));
        for (name, vk) in [
            ("Enter", 0x0D),
            ("return", 0x0D),
            ("Tab", 0x09),
            ("Esc", 0x1B),
            ("escape", 0x1B),
            ("Backspace", 0x08),
            (";", 0xBA),
            (",", 0xBC),
            ("-", 0xBD),
            (".", 0xBE),
            ("/", 0xBF),
            ("`", 0xC0),
            ("\\", 0xDC),
            ("'", 0xDE),
        ] {
            assert_eq!(parse(name).unwrap(), chord(&[], vk), "{name}");
        }
    }

    #[test]
    fn a_plus_at_the_end_is_the_plus_key_only_when_doubled_or_alone_or_after_num() {
        // `Ctrl++`: Ctrl with `+`, which is Shift+`=`.
        assert_eq!(parse("Ctrl++").unwrap(), chord(&[CTRL, SHIFT], 0xBB));
        // A lone trailing `+` joins nothing: refused, not guessed.
        for bad in ["A+", "Ctrl+", "Shift +"] {
            assert!(
                matches!(parse(bad), Err(ControlError::Invalid(_))),
                "{bad:?}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_has_keys_to_press() {
        assert!(for_this_computer().is_some());
    }

    #[cfg(not(windows))]
    #[test]
    fn keys_are_pressed_only_on_windows() {
        assert!(for_this_computer().is_none());
        assert!(matches!(
            WinKeys.press("F5"),
            Err(ControlError::Unsupported(_))
        ));
        assert!(matches!(
            WinKeys.press("Hyper"),
            Err(ControlError::Invalid(_))
        ));
    }

    #[test]
    fn the_keys_beside_the_numpad_are_sent_as_extended() {
        for name in [
            "Up", "Down", "Left", "Right", "PgUp", "PgDn", "Home", "End", "Insert", "Delete",
            "Num/",
        ] {
            assert!(extended(parse(name).unwrap().key), "{name}");
        }
        for name in [
            "Num8", "Num2", "Num+", "Num*", "Space", "F5", "b", "[", "Ctrl", "Shift",
        ] {
            assert!(!extended(code(name).unwrap()), "{name}");
        }
        assert!(!extended(0x20));
        assert!(!extended(0x29));
        assert!(!extended(0x2C));
        assert!(!extended(0x2F));
        assert!(!extended(0x6E));
        assert!(!extended(0x70));
    }

    #[test]
    fn unknown_keys_are_refused() {
        for bad in ["", "F0", "F25", "Num10", "Hyper+A", "A+B", "ab"] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }
}
