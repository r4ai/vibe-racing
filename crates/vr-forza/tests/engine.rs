//! Forza Motorsport's packets through the analysis: laps and the best lap come
//! out as they do for any game; fuel, a fraction of an unknown tank, is not
//! made into litres.

use vr_engine::{FuelBasis, LapsParams, RaceApi, RaceState, SourceKind};
use vr_forza::fake::Drive;
use vr_forza::{CAPABILITIES, Format, State};

const HZ: f64 = 10.0;
/// The laps driven, then a bit of the next.
const LAPS: [f64; 3] = [91.0, 89.5, 90.0];
const END_S: f64 = 300.0;
/// Fuel burnt a lap, of a full tank.
const BURN: f64 = 0.04;

fn race() -> RaceState {
    let mut st = RaceState::new("forza", SourceKind::Live, CAPABILITIES);
    let mut game = State::default();
    let mut d = Drive::new(Format::Motorsport);
    d.position = 3;
    let crossings: Vec<f64> = LAPS
        .iter()
        .scan(0.0, |t, l| {
            *t += l;
            Some(*t)
        })
        .collect();
    let frames = (END_S * HZ) as usize;
    for i in 0..=frames {
        let t = i as f64 / HZ;
        let done = crossings.iter().filter(|c| **c <= t).count();
        let lap_start = if done == 0 { 0.0 } else { crossings[done - 1] };
        d.race_time = t as f32;
        d.timestamp_ms = 10_000 + (t * 1000.0) as u32;
        d.lap_number = done as u16;
        d.current_lap = (t - lap_start) as f32;
        d.last_lap = if done == 0 {
            0.0
        } else {
            LAPS[done - 1] as f32
        };
        d.best_lap = LAPS[..done].iter().copied().reduce(f64::min).unwrap_or(0.0) as f32;
        d.fuel = (1.0 - BURN * t / 90.0) as f32;
        d.distance_m = (t * 50.0) as f32;
        let now = 1_000_000 + (t * 1000.0) as i64;
        if let Some(f) = game.ingest(&d.packet(), now) {
            st.ingest_at(f, now);
        }
    }
    st
}

#[test]
fn laps_best_lap_and_no_invented_fuel() {
    let st = race();
    let laps = st.laps(&LapsParams::default()).unwrap();
    let rows: Vec<(i32, Option<f64>)> = laps.laps.iter().map(|l| (l.lap, l.time_s)).collect();
    assert_eq!(
        rows,
        [(1, Some(91.0)), (2, Some(89.5)), (3, Some(90.0))],
        "{laps:?}"
    );
    assert_eq!(laps.best_lap_s, Some(89.5));
    assert!(laps.laps.iter().all(|l| l.fuel_used_l.is_none()));
    assert!(laps.laps.iter().all(|l| l.position == Some(3)));

    // The tank's size is not sent: no litres, no per-lap use.
    let fuel = st.fuel().unwrap().fuel.unwrap();
    assert_eq!(fuel.fuel_l, None);
    assert_eq!(fuel.per_lap_l, None);
    assert_eq!(fuel.capacity_l, None);
    assert_eq!(fuel.basis, FuelBasis::None);

    let brief = st.brief().unwrap();
    assert_eq!(brief.meta.game, "forza");
    let text = brief.to_text();
    assert!(text.starts_with("[forza live"), "{text}");
    assert!(text.contains("track 110"), "{text}");
}
