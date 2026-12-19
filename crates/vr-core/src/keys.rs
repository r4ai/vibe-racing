//! Key names as the driver writes them (`F5`, `Ctrl+Shift+B`, `[`, `Num+`),
//! read as Windows virtual-key codes: for the in-car settings `vr control`
//! presses and for the keyboard bindings written into a game's files.

use crate::ControlError;

/// A key: Windows virtual-key code, with the modifiers held while pressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chord {
    pub mods: Vec<u16>,
    pub key: u16,
}

pub const SHIFT: u16 = 0x10;
pub const CTRL: u16 = 0x11;
pub const ALT: u16 = 0x12;

/// The virtual-key code of one key name.
pub fn code(name: &str) -> Option<u16> {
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

/// The name of a virtual key, as [`parse`] reads it back (`0x41` → `A`).
pub fn name(vk: u16) -> Option<String> {
    const NAMED: [(u16, &str); 30] = [
        (SHIFT, "Shift"),
        (CTRL, "Ctrl"),
        (ALT, "Alt"),
        (0x20, "Space"),
        (0x0D, "Enter"),
        (0x09, "Tab"),
        (0x1B, "Esc"),
        (0x08, "Backspace"),
        (0x26, "Up"),
        (0x28, "Down"),
        (0x25, "Left"),
        (0x27, "Right"),
        (0x21, "PgUp"),
        (0x22, "PgDn"),
        (0x24, "Home"),
        (0x23, "End"),
        (0x2D, "Insert"),
        (0x2E, "Delete"),
        (0x6B, "Num+"),
        (0x6D, "Num-"),
        (0x6A, "Num*"),
        (0x6F, "Num/"),
        (0xBA, ";"),
        (0xBB, "="),
        (0xBC, ","),
        (0xBD, "-"),
        (0xBE, "."),
        (0xBF, "/"),
        (0xC0, "`"),
        (0xDB, "["),
    ];
    if let Some((_, n)) = NAMED.iter().find(|(c, _)| *c == vk) {
        return Some((*n).to_string());
    }
    match vk {
        0xDC => Some("\\".into()),
        0xDD => Some("]".into()),
        0xDE => Some("'".into()),
        0x30..=0x39 | 0x41..=0x5A => Some(char::from(vk as u8).to_string()),
        0x60..=0x69 => Some(format!("Num{}", vk - 0x60)),
        0x70..=0x87 => Some(format!("F{}", vk - 0x6F)),
        _ => None,
    }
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

    #[test]
    fn unknown_keys_are_refused() {
        for bad in ["", "F0", "F25", "Num10", "Hyper+A", "A+B", "ab"] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn every_named_key_reads_back_as_itself() {
        for vk in 0..=0xFFu16 {
            if let Some(n) = name(vk) {
                assert_eq!(code(&n), Some(vk), "{n}");
            }
        }
        assert_eq!(name(0x41).as_deref(), Some("A"));
        assert_eq!(name(0x74).as_deref(), Some("F5"));
        assert_eq!(name(0x87).as_deref(), Some("F24"));
        assert_eq!(name(0x88), None);
        assert_eq!(name(0x60).as_deref(), Some("Num0"));
        assert_eq!(name(0xDC).as_deref(), Some("\\"));
        assert_eq!(name(0x07), None);
        // Every key `parse` knows has its name: 3 modifiers, 30 others named,
        // 10 digits, 26 letters, 10 numpad digits, 24 function keys.
        assert_eq!((0..=0xFFu16).filter_map(name).count(), 103);
        assert_eq!(name(0xDD).as_deref(), Some("]"));
        assert_eq!(name(0xDE).as_deref(), Some("'"));
        assert_eq!(name(0x5A).as_deref(), Some("Z"));
        assert_eq!(name(0x39).as_deref(), Some("9"));
        assert_eq!(name(0x69).as_deref(), Some("Num9"));
    }
}
