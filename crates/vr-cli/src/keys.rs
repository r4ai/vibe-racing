//! Pressing the driver's key bindings in the game, for the in-car settings a
//! game's SDK cannot change. Key names are read by [`vr_core::keys`].

use vr_core::ControlError;
#[cfg(test)]
use vr_core::keys::code;
use vr_core::keys::{Chord, parse};
use vr_server::control::Keys;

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
}
