//! The names behind the game's ids (the specification's appendices).

/// Track id → circuit.
pub fn track(id: i8) -> Option<&'static str> {
    Some(match id {
        0 => "Melbourne",
        2 => "Shanghai",
        3 => "Sakhir (Bahrain)",
        4 => "Catalunya",
        5 => "Monaco",
        6 => "Montreal",
        7 => "Silverstone",
        9 => "Hungaroring",
        10 => "Spa",
        11 => "Monza",
        12 => "Singapore",
        13 => "Suzuka",
        14 => "Abu Dhabi",
        15 => "Texas",
        16 => "Brazil",
        17 => "Austria",
        19 => "Mexico",
        20 => "Baku (Azerbaijan)",
        26 => "Zandvoort",
        27 => "Imola",
        29 => "Jeddah",
        30 => "Miami",
        31 => "Las Vegas",
        32 => "Losail",
        39 => "Silverstone (Reverse)",
        40 => "Austria (Reverse)",
        41 => "Zandvoort (Reverse)",
        _ => return None,
    })
}

/// Team id → team.
pub fn team(id: u8) -> Option<&'static str> {
    Some(match id {
        0 => "Mercedes",
        1 => "Ferrari",
        2 => "Red Bull Racing",
        3 => "Williams",
        4 => "Aston Martin",
        5 => "Alpine",
        6 => "RB",
        7 => "Haas",
        8 => "McLaren",
        9 => "Sauber",
        41 => "F1 Generic",
        104 => "F1 Custom Team",
        129 => "Konnersport",
        142 => "APXGP '24",
        154 => "APXGP '25",
        155 => "Konnersport '24",
        158 => "Art GP '24",
        159 => "Campos '24",
        160 => "Rodin Motorsport '24",
        161 => "AIX Racing '24",
        162 => "DAMS '24",
        163 => "Hitech '24",
        164 => "MP Motorsport '24",
        165 => "Prema '24",
        166 => "Trident '24",
        167 => "Van Amersfoort Racing '24",
        168 => "Invicta '24",
        185 => "Mercedes '24",
        186 => "Ferrari '24",
        187 => "Red Bull Racing '24",
        188 => "Williams '24",
        189 => "Aston Martin '24",
        190 => "Alpine '24",
        191 => "RB '24",
        192 => "Haas '24",
        193 => "McLaren '24",
        194 => "Sauber '24",
        _ => return None,
    })
}

/// Visual tyre compound → what the driver sees on the sidewall. F1 modern
/// and classic, and F2: the ids do not overlap.
pub fn compound(id: u8) -> Option<&'static str> {
    Some(match id {
        7 => "intermediate",
        8 | 10 | 15 => "wet",
        9 => "dry",
        16 | 20 => "soft",
        17 | 21 => "medium",
        18 | 22 => "hard",
        19 => "super soft",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(track(0), Some("Melbourne"));
        assert_eq!(track(13), Some("Suzuka"));
        assert_eq!(track(41), Some("Zandvoort (Reverse)"));
        assert_eq!(track(1), None, "Paul Ricard is gone");
        assert_eq!(track(-1), None);
        assert_eq!(team(8), Some("McLaren"));
        assert_eq!(team(194), Some("Sauber '24"));
        assert_eq!(team(255), None);
        let c: Vec<_> = [7, 8, 9, 10, 15, 16, 17, 18, 19, 20, 21, 22, 0]
            .map(compound)
            .to_vec();
        assert_eq!(
            c,
            [
                Some("intermediate"),
                Some("wet"),
                Some("dry"),
                Some("wet"),
                Some("wet"),
                Some("soft"),
                Some("medium"),
                Some("hard"),
                Some("super soft"),
                Some("soft"),
                Some("medium"),
                Some("hard"),
                None
            ]
        );
    }

    #[test]
    fn every_track_and_team() {
        let tracks: Vec<_> = (i8::MIN..=i8::MAX)
            .filter_map(|i| track(i).map(|n| (i, n)))
            .collect();
        assert_eq!(
            tracks,
            [
                (0, "Melbourne"),
                (2, "Shanghai"),
                (3, "Sakhir (Bahrain)"),
                (4, "Catalunya"),
                (5, "Monaco"),
                (6, "Montreal"),
                (7, "Silverstone"),
                (9, "Hungaroring"),
                (10, "Spa"),
                (11, "Monza"),
                (12, "Singapore"),
                (13, "Suzuka"),
                (14, "Abu Dhabi"),
                (15, "Texas"),
                (16, "Brazil"),
                (17, "Austria"),
                (19, "Mexico"),
                (20, "Baku (Azerbaijan)"),
                (26, "Zandvoort"),
                (27, "Imola"),
                (29, "Jeddah"),
                (30, "Miami"),
                (31, "Las Vegas"),
                (32, "Losail"),
                (39, "Silverstone (Reverse)"),
                (40, "Austria (Reverse)"),
                (41, "Zandvoort (Reverse)")
            ]
        );
        let teams: Vec<_> = (0..=u8::MAX)
            .filter_map(|i| team(i).map(|n| (i, n)))
            .collect();
        assert_eq!(
            teams,
            [
                (0, "Mercedes"),
                (1, "Ferrari"),
                (2, "Red Bull Racing"),
                (3, "Williams"),
                (4, "Aston Martin"),
                (5, "Alpine"),
                (6, "RB"),
                (7, "Haas"),
                (8, "McLaren"),
                (9, "Sauber"),
                (41, "F1 Generic"),
                (104, "F1 Custom Team"),
                (129, "Konnersport"),
                (142, "APXGP '24"),
                (154, "APXGP '25"),
                (155, "Konnersport '24"),
                (158, "Art GP '24"),
                (159, "Campos '24"),
                (160, "Rodin Motorsport '24"),
                (161, "AIX Racing '24"),
                (162, "DAMS '24"),
                (163, "Hitech '24"),
                (164, "MP Motorsport '24"),
                (165, "Prema '24"),
                (166, "Trident '24"),
                (167, "Van Amersfoort Racing '24"),
                (168, "Invicta '24"),
                (185, "Mercedes '24"),
                (186, "Ferrari '24"),
                (187, "Red Bull Racing '24"),
                (188, "Williams '24"),
                (189, "Aston Martin '24"),
                (190, "Alpine '24"),
                (191, "RB '24"),
                (192, "Haas '24"),
                (193, "McLaren '24"),
                (194, "Sauber '24")
            ]
        );
    }
}
