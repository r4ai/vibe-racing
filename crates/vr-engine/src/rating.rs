//! Strength of field and what a finishing place does to the rating, for
//! games that rate the drivers (iRacing's iRating).
//!
//! The game does not publish its formulas. These are the ones the community
//! worked out and checked against results for years (CrewChief and the
//! rating calculators use them): an estimate, within a few points.

use vr_core::{CarState, Frame, SessionKind};

/// The scale of the ratings (the formulas' 1600 / ln 2).
const BR: f64 = 1600.0 / std::f64::consts::LN_2;

/// Strength of field: an average that weights the field towards its lower
/// ratings, so one very fast driver lifts it little.
pub fn sof(ratings: &[f64]) -> Option<f64> {
    if ratings.is_empty() {
        return None;
    }
    let sum: f64 = ratings.iter().map(|r| (-r / BR).exp()).sum();
    Some(BR * (ratings.len() as f64 / sum).ln())
}

/// How likely a driver rated `a` finishes ahead of one rated `b`.
fn beats(a: f64, b: f64) -> f64 {
    let (ea, eb) = ((-a / BR).exp(), (-b / BR).exp());
    let (qa, qb) = ((1.0 - ea) * eb, (1.0 - eb) * ea);
    qa / (qa + qb)
}

/// The change of rating for finishing at `place` (from 1) in a field rated
/// `ratings`, the driver's own at `me`; everybody started.
pub fn change(ratings: &[f64], me: usize, place: usize) -> Option<f64> {
    let n = ratings.len();
    let mine = *ratings.get(me)?;
    if n < 2 || !(1..=n).contains(&place) {
        return None;
    }
    // Drivers expected to finish behind: against oneself it is even.
    let expected: f64 = ratings.iter().map(|r| beats(mine, *r)).sum::<f64>() - 0.5;
    let n = n as f64;
    let place = place as f64;
    let fudge = (n / 2.0 - place) / 100.0;
    Some((n - place - expected - fudge) * 200.0 / n)
}

/// The cars rated, of the player's class.
fn field<'a>(f: &'a Frame, player: &CarState) -> Vec<&'a CarState> {
    f.cars
        .iter()
        .filter(|c| c.class_id == player.class_id && c.rating.is_some_and(|r| r > 0))
        .collect()
}

/// Strength of the player's class.
pub(crate) fn class_sof(f: &Frame) -> Option<i32> {
    let player = f.player_car()?;
    let r: Vec<f64> = field(f, player)
        .iter()
        .filter_map(|c| c.rating.map(f64::from))
        .collect();
    sof(&r).map(|s| s.round() as i32)
}

/// What the rating would do if the race ended with the class as it runs now.
pub(crate) fn estimate(f: &Frame) -> Option<f64> {
    if f.session.kind != SessionKind::Race {
        return None;
    }
    let player = f.player_car()?;
    let mut cars = field(f, player);
    // By place in class; those without one at the back.
    cars.sort_by_key(|c| (c.class_position.is_none(), c.class_position, c.idx));
    player.class_position?;
    let me = cars.iter().position(|c| c.idx == player.idx)?;
    let ratings: Vec<f64> = cars
        .iter()
        .filter_map(|c| c.rating.map(f64::from))
        .collect();
    change(&ratings, me, me + 1).map(|c| (c * 10.0).round() / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Option<f64>, b: f64, tol: f64) -> bool {
        a.is_some_and(|a| (a - b).abs() < tol)
    }

    #[test]
    fn field_strength() {
        assert!(near(sof(&[2000.0; 20]), 2000.0, 1e-9));
        // One fast driver lifts it less than the plain average (2250).
        let s = sof(&[1500.0, 1500.0, 1500.0, 4500.0]).unwrap();
        assert!(s > 1500.0 && s < 2250.0, "{s}");
        // ln(4 / (3 e^(-1500/BR) + e^(-4500/BR))) * BR
        let want = BR * (4.0 / (3.0 * (-1500.0 / BR).exp() + (-4500.0 / BR).exp())).ln();
        assert!(near(Some(s), want, 1e-9));
        assert_eq!(sof(&[]), None);
    }

    #[test]
    fn even_field_and_places() {
        // Equal ratings: each beats each half the time.
        assert!((beats(2000.0, 2000.0) - 0.5).abs() < 1e-12);
        // Worked out by hand: 2000 points better wins 83 % of the time.
        assert!((beats(3000.0, 1000.0) - 0.831_098_914_28).abs() < 1e-9);
        assert!((beats(3000.0, 1000.0) + beats(1000.0, 3000.0) - 1.0).abs() < 1e-12);
        let r = [2000.0; 10];
        // Expected 4.5 behind; first: (10 - 1 - 4.5 - 0.04) * 20 = 89.2.
        assert!(near(change(&r, 0, 1), 89.2, 1e-9));
        // Fifth is the middle: (10 - 5 - 4.5 - 0) * 20 = 10.
        assert!(near(change(&r, 0, 5), 10.0, 1e-9));
        // Last: (10 - 10 - 4.5 + 0.05) * 20 = -89.
        assert!(near(change(&r, 0, 10), -89.0, 1e-9));
        assert_eq!(change(&r, 0, 0), None);
        assert_eq!(change(&r, 0, 11), None);
        assert_eq!(change(&r, 10, 1), None);
        assert_eq!(change(&[2000.0], 0, 1), None);
    }

    #[test]
    fn beating_stronger_drivers_gives_more() {
        let weak = [1000.0, 3000.0, 3000.0];
        let strong = [3000.0, 1000.0, 1000.0];
        let a = change(&weak, 0, 1).unwrap();
        let b = change(&strong, 0, 1).unwrap();
        assert!((a - 110.479_855_237).abs() < 1e-6, "{a}");
        assert!((b - 22.186_811_429).abs() < 1e-6, "{b}");
        assert!(change(&strong, 0, 3).unwrap() < change(&weak, 0, 3).unwrap());
    }
}
