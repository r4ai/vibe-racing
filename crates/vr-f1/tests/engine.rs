//! F1 25's packets through the analysis: laps, fuel, sectors and rivals come
//! out as they do for any game.

use vr_core::Capabilities;
use vr_engine::{LapsParams, RaceApi, RaceState, SectorBasis, SourceKind};
use vr_f1::State;
use vr_f1::fake::{Car, Session};

const LAP_S: f64 = 90.0;
const HZ: f64 = 10.0;
const LEN: f64 = 5807.0;
/// Fuel burnt a lap, kg.
const BURN_KG: f64 = 1.5;

/// The player chasing a rival 2 s ahead, three laps and a bit at Suzuka.
fn race() -> RaceState {
    let mut st = RaceState::new("f1-25", SourceKind::Live, Capabilities::ALL);
    let mut game = State::default();
    let mut s = Session::race(vec![Car::new("Ada", 4, 2), Car::new("Grace", 81, 1)]);
    let frames = (3.4 * LAP_S * HZ) as usize;
    for i in 0..frames {
        let t = i as f64 / HZ;
        s.time_s = t as f32;
        for (slot, ahead_s) in [(0, 0.0), (1, 2.0)] {
            let c = &mut s.cars[slot];
            let tc = t + ahead_s;
            let done = (tc / LAP_S) as usize;
            c.lap = done as u8 + 1;
            c.lap_distance_m = (tc % LAP_S) / LAP_S * LEN;
            c.laps_ms = vec![(LAP_S * 1000.0) as u32; done];
            c.gap_to_leader_ms = if slot == 0 { 2000 } else { 0 };
            c.fuel_kg = 60.0 - BURN_KG * tc / LAP_S;
        }
        let now = 1_000_000 + (t * 1000.0) as i64;
        // The slow packets now and then, lap data every time.
        let packets = if i % 5 == 0 {
            s.packets()
        } else {
            vec![s.telemetry(), s.status(), s.lap_data()]
        };
        for p in packets {
            if let Some(f) = game.ingest(&p, now) {
                st.ingest_at(f, now);
            }
        }
    }
    st
}

#[test]
fn laps_fuel_sectors_and_rivals() {
    let st = race();
    let laps = st.laps(&LapsParams::default()).unwrap();
    let times: Vec<f64> = laps.laps.iter().filter_map(|l| l.time_s).collect();
    assert_eq!(times, [90.0, 90.0, 90.0], "{laps:?}");

    let fuel = st.fuel().unwrap().fuel.unwrap();
    let per_lap = fuel.per_lap_l.unwrap();
    assert!((per_lap - BURN_KG / 0.75).abs() < 0.05, "{per_lap}");
    assert_eq!(fuel.capacity_l, Some(110.0 / 0.75));

    let sectors = st.sectors(&Default::default()).unwrap();
    assert_eq!(sectors.basis, SectorBasis::GameLines, "{sectors:?}");
    assert_eq!(sectors.starts, [0.0, 1900.0 / LEN, 3900.0 / LEN]);

    let s = st.standings(&Default::default()).unwrap();
    assert_eq!(s.rows.len(), 2, "{s:?}");
    let brief = st.brief().unwrap().to_text();
    assert!(brief.starts_with("[f1-25 live"), "{brief}");
    assert!(brief.contains("Suzuka"), "{brief}");
    assert!(brief.contains("Grace"), "{brief}");
}
