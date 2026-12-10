//! Names as Live for Speed writes them: colour codes in drivers' names,
//! short track codes, tyre compound numbers.

/// A name without LFS's `^` codes: `^1` .. `^9` colours, `^L` .. `^K` code
/// pages, and the escapes for characters a name cannot hold (`^v` is `|`).
pub fn plain(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut chars = name.chars();
    while let Some(c) = chars.next() {
        if c != '^' {
            out.push(c);
            continue;
        }
        let Some(code) = chars.next() else {
            out.push('^');
            break;
        };
        let escaped = match code {
            'v' => '|',
            'a' => '*',
            'c' => ':',
            'd' => '\\',
            's' => '/',
            'q' => '?',
            't' => '"',
            'l' => '<',
            'r' => '>',
            'h' => '#',
            '^' => '^',
            // Colours and code pages: nothing to show.
            '0'..='9' | 'L' | 'G' | 'C' | 'J' | 'E' | 'T' | 'B' | 'H' | 'S' | 'K' => continue,
            other => {
                out.push('^');
                other
            }
        };
        out.push(escaped);
    }
    out.trim().to_string()
}

/// The tracks by the first two letters of their short code (`BL1R`).
const TRACKS: [(&str, &str); 9] = [
    ("BL", "Blackwood"),
    ("SO", "South City"),
    ("FE", "Fern Bay"),
    ("AU", "Autocross"),
    ("KY", "Kyoto Ring"),
    ("WE", "Westhill"),
    ("AS", "Aston"),
    ("RO", "Rockingham"),
    ("LA", "Layout Square"),
];

/// `BL1R` → (`Blackwood`, `1R`): the track and its configuration (number,
/// `R` reversed, `X`/`Y` open). An unknown code stays as it is.
pub fn track(code: &str) -> (String, Option<String>) {
    let known = code
        .get(..2)
        .and_then(|p| TRACKS.iter().find(|(c, _)| *c == p));
    match known {
        Some((_, name)) => {
            let config = &code[2..];
            (
                (*name).to_string(),
                (!config.is_empty()).then(|| config.to_string()),
            )
        }
        None => (code.to_string(), None),
    }
}

/// `TYRE_x` by number.
pub fn compound(n: u8) -> Option<&'static str> {
    Some(match n {
        0 => "R1",
        1 => "R2",
        2 => "R3",
        3 => "R4",
        4 => "road super",
        5 => "road normal",
        6 => "hybrid",
        7 => "knobbly",
        _ => return None,
    })
}

/// The compounds on a car, `Tyres[4]` in LFS's order (RL, RR, FL, FR): one
/// name when all four match, else front and rear.
pub fn compounds(tyres: [u8; 4]) -> Option<String> {
    let [rl, rr, fl, fr] = tyres.map(compound);
    if [rl, rr, fl, fr].iter().all(|c| *c == rl) {
        return rl.map(str::to_string);
    }
    let axle = |l: Option<&str>, r: Option<&str>| match (l, r) {
        (Some(l), Some(r)) if l == r => l.to_string(),
        (l, r) => format!("{}/{}", l.unwrap_or("?"), r.unwrap_or("?")),
    };
    Some(format!("{} front, {} rear", axle(fl, fr), axle(rl, rr)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_codes_and_escapes() {
        assert_eq!(plain("^1Red ^7White"), "Red White");
        assert_eq!(plain("^LLatin^EEuro"), "LatinEuro");
        assert_eq!(
            plain("a^vb^ac^cd^de^sf^qg^th^li^rj^hk^^l"),
            "a|b*c:d\\e/f?g\"h<i>j#k^l"
        );
        assert_eq!(plain("^8 Max ^9"), "Max");
        // Not a code: kept as it is.
        assert_eq!(plain("^x"), "^x");
        assert_eq!(plain("end^"), "end^");
        assert_eq!(plain("^0^1^2^3^4^5^6^7^8^9X"), "X");
        assert_eq!(plain("^G^C^J^T^B^H^S^KY"), "Y");
    }

    #[test]
    fn track_codes() {
        assert_eq!(track("BL1R"), ("Blackwood".into(), Some("1R".into())));
        assert_eq!(track("SO4"), ("South City".into(), Some("4".into())));
        assert_eq!(track("LA"), ("Layout Square".into(), None));
        assert_eq!(track("KY2X").0, "Kyoto Ring");
        assert_eq!(track("FE3").0, "Fern Bay");
        assert_eq!(track("AU1").0, "Autocross");
        assert_eq!(track("WE2").0, "Westhill");
        assert_eq!(track("AS5").0, "Aston");
        assert_eq!(track("RO1").0, "Rockingham");
        assert_eq!(track("ZZ9"), ("ZZ9".into(), None));
        assert_eq!(track("B"), ("B".into(), None));
    }

    #[test]
    fn tyre_compounds() {
        let names: Vec<_> = (0..9).map(compound).collect();
        assert_eq!(
            names,
            [
                Some("R1"),
                Some("R2"),
                Some("R3"),
                Some("R4"),
                Some("road super"),
                Some("road normal"),
                Some("hybrid"),
                Some("knobbly"),
                None
            ]
        );
        assert_eq!(compounds([1; 4]).as_deref(), Some("R2"));
        assert_eq!(
            compounds([2, 2, 1, 1]).as_deref(),
            Some("R2 front, R3 rear")
        );
        assert_eq!(
            compounds([2, 3, 1, 9]).as_deref(),
            Some("R2/? front, R3/R4 rear")
        );
        assert_eq!(compounds([9; 4]), None);
    }
}
