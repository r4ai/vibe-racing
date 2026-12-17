//! One color for a lap wherever it is drawn. The reference of a view is
//! white; every other lap has its own color, the same in the board's
//! panels and the tabs, kept while it stays on screen.

use iced::Color;

use super::Key;
use crate::palette::LAPS;

/// The color each lap compared on screen has.
#[derive(Debug, Default)]
pub struct Colors(Vec<(Key, Color)>);

impl Colors {
    /// `compared`: the laps drawn against a reference somewhere. Laps gone
    /// give their color back; a lap that came takes the first color no lap
    /// has, in the order given.
    pub fn assign(&mut self, compared: &[Key]) {
        let own = &LAPS[1..];
        self.0.retain(|(k, _)| compared.contains(k));
        for k in compared {
            if self.0.iter().any(|(h, _)| h == k) {
                continue;
            }
            let free = own
                .iter()
                .copied()
                .find(|c| self.0.iter().all(|(_, u)| u != c))
                .unwrap_or(own[self.0.len() % own.len()]);
            self.0.push((k.clone(), free));
        }
    }

    /// The colors of a view's laps: the first, its reference, white.
    pub fn of(&self, keys: &[Key]) -> Vec<Color> {
        keys.iter()
            .enumerate()
            .map(|(i, k)| match self.0.iter().find(|(h, _)| h == k) {
                Some((_, c)) if i > 0 => *c,
                _ => LAPS[0],
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(lap: i32) -> Key {
        Key {
            session: "s".into(),
            lap,
        }
    }

    #[test]
    fn a_lap_keeps_its_color_in_every_view() {
        let mut c = Colors::default();
        c.assign(&[key(2), key(3)]);
        assert_eq!(
            c.of(&[key(1), key(2), key(3)]),
            vec![LAPS[0], LAPS[1], LAPS[2]]
        );
        // Another view compares lap 3 alone: still lap 3's color.
        assert_eq!(c.of(&[key(1), key(3)]), vec![LAPS[0], LAPS[2]]);
        // As a reference it is white.
        assert_eq!(c.of(&[key(3), key(2)]), vec![LAPS[0], LAPS[1]]);
        // Lap 2 goes: its color is the first free one for lap 4.
        c.assign(&[key(3), key(4)]);
        assert_eq!(
            c.of(&[key(1), key(4), key(3)]),
            vec![LAPS[0], LAPS[1], LAPS[2]]
        );
    }

    #[test]
    fn past_the_palette_the_colors_go_round() {
        let mut c = Colors::default();
        let keys: Vec<Key> = (1..=6).map(key).collect();
        c.assign(&keys);
        let mut drawn = vec![key(0)];
        drawn.extend(keys[3..].iter().cloned());
        assert_eq!(c.of(&drawn), vec![LAPS[0], LAPS[4], LAPS[1], LAPS[2]]);
        assert_eq!(c.of(&[key(0), key(9)]), vec![LAPS[0], LAPS[0]]);
    }
}
