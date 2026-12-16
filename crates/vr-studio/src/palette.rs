//! The colors that mean something, the same on every screen: time lost
//! and gained, the best, a mark to look at, cold and hot, and the laps.
//! Everything else takes the theme's colors. Tailwind's 400 shades, which
//! read on the dark background.

use iced::Color;

/// Time lost (red-400).
pub const LOSS: Color = Color::from_rgb8(0xf8, 0x71, 0x71);
/// Time gained (green-400).
pub const GAIN: Color = Color::from_rgb8(0x4a, 0xde, 0x80);
/// Neither: within the noise (zinc-400).
pub const EVEN: Color = Color::from_rgb8(0xa1, 0xa1, 0xaa);
/// The best of a session or of all time, as timing screens show it
/// (purple-400).
pub const BEST: Color = Color::from_rgb8(0xc0, 0x84, 0xfc);
/// A mark to look at: a change, an event, a flag (amber-400).
pub const MARK: Color = Color::from_rgb8(0xfb, 0xbf, 0x24);
/// Below the working window (blue-400).
pub const COLD: Color = Color::from_rgb8(0x60, 0xa5, 0xfa);
/// Above it (red-400).
pub const HOT: Color = LOSS;
/// Inside it (zinc-200).
pub const FINE: Color = Color::from_rgb8(0xe4, 0xe4, 0xe7);
/// A line drawn over the laps: the run's pace with the fuel taken out.
pub const DERIVED: Color = COLD;

/// The laps, the reference first: white, then colors that stay apart on
/// a dark background.
pub const LAPS: [Color; 5] = [
    Color::from_rgb8(0xf4, 0xf4, 0xf5),
    Color::from_rgb8(0xf9, 0x73, 0x16),
    Color::from_rgb8(0x38, 0xbd, 0xf8),
    Color::from_rgb8(0xa3, 0xe6, 0x35),
    Color::from_rgb8(0xe8, 0x79, 0xf9),
];

/// The wheels in the order of `vr_lab::lap::WHEELS`: a hue an axle (blue
/// the front, amber the rear), the right a shade lighter. The rear's
/// lines are dashed too.
pub const WHEELS: [Color; 4] = [
    Color::from_rgb8(0x3b, 0x82, 0xf6),
    Color::from_rgb8(0x93, 0xc5, 0xfd),
    Color::from_rgb8(0xf5, 0x9e, 0x0b),
    Color::from_rgb8(0xfc, 0xd3, 0x4d),
];

/// The gears from 1st, a hue each round the wheel: neighbours apart.
pub const GEARS: [Color; 8] = [
    Color::from_rgb8(0xf8, 0x71, 0x71),
    Color::from_rgb8(0xfb, 0x92, 0x3c),
    Color::from_rgb8(0xfa, 0xcc, 0x15),
    Color::from_rgb8(0x4a, 0xde, 0x80),
    Color::from_rgb8(0x22, 0xd3, 0xee),
    Color::from_rgb8(0x60, 0xa5, 0xfa),
    Color::from_rgb8(0xa7, 0x8b, 0xfa),
    Color::from_rgb8(0xf4, 0x72, 0xb6),
];

/// The `i`th lap's color of `colors`; past them, the palette's.
pub fn lap(colors: &[Color], i: usize) -> Color {
    colors.get(i).copied().unwrap_or(LAPS[i % LAPS.len()])
}

/// Red for time lost, green for time gained, grey within 5 ms.
pub fn gain(d: f64) -> Color {
    if d > 0.005 {
        LOSS
    } else if d < -0.005 {
        GAIN
    } else {
        EVEN
    }
}

/// A level between its low and high as a color: blue low, grey in the
/// middle, red high, as the tyre temperatures read.
pub fn ramp(t: f32) -> Color {
    let t = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let mix = |a: Color, b: Color, u: f32| Color {
        r: a.r + (b.r - a.r) * u,
        g: a.g + (b.g - a.g) * u,
        b: a.b + (b.b - a.b) * u,
        a: 1.0,
    };
    if t < 0.5 {
        mix(COLD, FINE, t * 2.0)
    } else {
        mix(FINE, HOT, (t - 0.5) * 2.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ramp_runs_cold_to_hot() {
        assert_eq!(ramp(0.0), COLD);
        assert_eq!(ramp(0.5), FINE);
        assert_eq!(ramp(1.0), HOT);
        assert_eq!(ramp(-1.0), COLD);
        assert_eq!(ramp(2.0), HOT);
        assert_eq!(ramp(f32::NAN), FINE);
        let quarter = ramp(0.25);
        assert!((quarter.r - (COLD.r + FINE.r) / 2.0).abs() < 1e-6);
        let three = ramp(0.75);
        assert!((three.g - (FINE.g + HOT.g) / 2.0).abs() < 1e-6);
    }

    #[test]
    fn a_lap_takes_its_color_or_the_palettes_in_turn() {
        let own = Color::from_rgb8(1, 2, 3);
        assert_eq!(lap(&[own], 0), own);
        assert_eq!(lap(&[own], 1), LAPS[1]);
        assert_eq!(lap(&[], 7), LAPS[2], "round again past the last");
    }
}
