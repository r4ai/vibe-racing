//! A multi-class race written into the shared memory layout and read into
//! the analysis, to show that what the adapter passes on (places, class
//! places, gaps, cumulative sector times, fuel, flags, the pit lane) is what
//! the engine needs.

use vr_core::layout::Writer;
use vr_core::{Capabilities, Flag};
use vr_engine::{
    EventKind, EventsParams, FuelBasis, GapMode, RaceApi, RaceState, SectorBasis, SectorsParams,
    SourceKind, StandingsParams,
};

use crate::convert::build_frame;
use crate::layout::{Parsed, Snapshot, testutil};
use crate::tracker::Tracker;

const LENGTH: f64 = 4000.0;
const DT: f64 = 0.05;
/// Name, slot, class, lap time, start (laps; B on the line, so its laps are
/// whole). The player drives B.
const CARS: [(&str, usize, f64, f64, f64); 4] = [
    ("A", 10, 1703.0, 80.0, 0.01),
    ("B", 11, 1703.0, 81.0, 0.0),
    ("C", 12, 1703.0, 82.0, -0.01),
    ("D", 13, 2922.0, 90.0, -0.02),
];
const ME: usize = 1;
/// C stops in its box at the line after three laps, for this long.
const PIT_CAR: usize = 2;
const STOP_S: f64 = 10.0;
const PIT_LANE: (f64, f64) = (2.97, 3.03);
/// A local yellow in sector 2.
const YELLOW: (f64, f64) = (200.0, 210.0);

struct Race {
    st: RaceState,
    /// What the player's gap to the car ahead was written as, last.
    fed_gap: f64,
}

fn race_until(end_s: f64) -> Race {
    let mut w = testutil::image();
    w.set("SessionType", 2.0)
        .set("SessionPhase", 5.0)
        .set("SessionIteration", 1.0)
        .set("SessionLengthFormat", 1.0)
        .set("NumberOfLaps", 20.0)
        .set("VehicleInfo.SlotId", CARS[ME].1 as f64)
        .text("PlayerName", CARS[ME].0)
        .text("TrackName", "Hockenheimring")
        .text("LayoutName", "Grand Prix")
        .set("LayoutLength", LENGTH)
        .set("SectorStartFactors.Sector2", 1.0 / 3.0)
        .set("SectorStartFactors.Sector3", 2.0 / 3.0)
        .set("FuelCapacity", 100.0)
        .set("NumCars", 4.0);
    for (i, (name, slot, class, _, _)) in CARS.iter().enumerate() {
        let d = |f: &str| format!("DriverData[{i}].{f}");
        w.text(&d("DriverInfo.Name"), name)
            .set(&d("DriverInfo.SlotId"), *slot as f64)
            .set(&d("DriverInfo.CarNumber"), *slot as f64)
            .set(&d("DriverInfo.ClassId"), *class)
            .set(&d("CurrentLapValid"), 1.0)
            .set(&d("FinishStatus"), 0.0);
    }
    let mut st = RaceState::new("r3e", SourceKind::Live, Capabilities::ALL);
    let mut t = Tracker::default();
    let mut progress: [f64; 4] = CARS.map(|c| c.4);
    let mut lap_start = [0.0f64; 4];
    let mut sector = [0usize; 4];
    let mut current = [[-1.0f64; 3]; 4];
    let mut previous = [[-1.0f64; 3]; 4];
    let mut best = [[-1.0f64; 3]; 4];
    let mut stop_left = STOP_S;
    let mut fed_gap = 0.0;
    let mut step = 0u32;
    loop {
        let now = f64::from(step) * DT;
        if now > end_s {
            break;
        }
        // Move every car.
        let mut speed = [0.0f64; 4];
        for i in 0..4 {
            let lap_s = CARS[i].3;
            let at_box = i == PIT_CAR && progress[i] >= 3.0 && stop_left > 0.0;
            if at_box {
                stop_left -= DT;
                continue;
            }
            speed[i] = LENGTH / lap_s;
            let before = progress[i];
            progress[i] += DT / lap_s;
            if before.floor() < progress[i].floor() {
                // Over the line; the first time is the start.
                if before >= 0.0 {
                    let lap = now - lap_start[i];
                    current[i][2] = lap;
                    previous[i] = current[i];
                    if best[i][2] < 0.0 || lap < best[i][2] {
                        best[i] = current[i];
                    }
                }
                current[i] = [-1.0; 3];
                lap_start[i] = now;
                sector[i] = 0;
            }
            let s = (progress[i].rem_euclid(1.0) * 3.0) as usize;
            if s > sector[i] {
                current[i][sector[i]] = now - lap_start[i];
                sector[i] = s;
            }
        }
        // The order, overall and in class.
        let order = |filter: &dyn Fn(usize) -> bool| -> Vec<usize> {
            let mut v: Vec<usize> = (0..4).filter(|i| filter(*i)).collect();
            v.sort_by(|a, b| progress[*b].total_cmp(&progress[*a]));
            v
        };
        let overall = order(&|_| true);
        for (p, i) in overall.iter().enumerate() {
            let i = *i;
            let d = |f: &str| format!("DriverData[{i}].{f}");
            let class = order(&|j| CARS[j].2 == CARS[i].2);
            let in_class = class.iter().position(|j| *j == i).unwrap_or(0);
            let ahead = p.checked_sub(1).map(|a| overall[a]);
            let delta = ahead.map_or(-1.0, |a| (progress[a] - progress[i]) * CARS[i].3);
            let pit = i == PIT_CAR && (PIT_LANE.0..PIT_LANE.1).contains(&progress[i]);
            w.set(&d("Place"), (p + 1) as f64)
                .set(&d("PlaceClass"), (in_class + 1) as f64)
                .set(&d("CompletedLaps"), progress[i].floor().max(0.0))
                .set(&d("LapDistanceFraction"), progress[i].rem_euclid(1.0))
                .set(&d("LapDistance"), progress[i].rem_euclid(1.0) * LENGTH)
                .set(&d("TrackSector"), (sector[i] + 1) as f64)
                .set(&d("LapTimeCurrentSelf"), now - lap_start[i])
                .set(&d("TimeDeltaFront"), delta)
                .set(&d("InPitlane"), f64::from(u8::from(pit)))
                .set(&d("CarSpeed"), speed[i]);
            for k in 0..3 {
                let n = k + 1;
                w.set(
                    &d(&format!("SectorTimeCurrentSelf.Sector{n}")),
                    current[i][k],
                )
                .set(
                    &d(&format!("SectorTimePreviousSelf.Sector{n}")),
                    previous[i][k],
                )
                .set(&d(&format!("SectorTimeBestSelf.Sector{n}")), best[i][k]);
            }
            if i == ME {
                fed_gap = delta;
                w.set("Position", (p + 1) as f64)
                    .set("PositionClass", (in_class + 1) as f64)
                    .set("CompletedLaps", progress[i].floor().max(0.0))
                    .set("LapTimePreviousSelf", previous[i][2])
                    .set("LapTimeBestSelf", best[i][2])
                    .set("LapTimeCurrentSelf", now - lap_start[i])
                    .set("LapDistanceFraction", progress[i].rem_euclid(1.0))
                    .set("CarSpeed", speed[i])
                    .set("FuelLeft", 60.0 - 2.5 * progress[i])
                    .set("Gear", 4.0)
                    .set("TimeDeltaFront", delta);
            }
        }
        let yellow = f64::from(u8::from((YELLOW.0..YELLOW.1).contains(&now)));
        w.set("Flags.Yellow", yellow)
            .set("Flags.SectorYellow.Sector2", yellow)
            .set("Player.GameSimulationTime", now + 1.0)
            .set("Player.GameSimulationTicks", (now * 400.0).round());
        let frame = frame_of(&w, &mut t, now);
        st.ingest_at(frame, (now * 1000.0) as i64);
        step += 1;
    }
    Race { st, fed_gap }
}

fn frame_of(w: &Writer<'_>, t: &mut Tracker, now: f64) -> vr_core::Frame {
    let Parsed::Ok(s) = Snapshot::parse(&w.bytes) else {
        panic!("not parsed")
    };
    build_frame(&s, t, (now * 1000.0) as i64)
}

#[test]
fn the_engine_reads_an_r3e_race() {
    let Race { st, fed_gap } = race_until(400.0);
    let b = st.brief().unwrap();
    assert_eq!(b.meta.game, "r3e");
    let me = b.player.unwrap();
    assert_eq!(me.car.driver, "B");
    assert_eq!(me.car.position, Some(2));
    assert_eq!(me.car.class_position, Some(2));
    assert_eq!((me.cars_total, me.cars_in_class), (4, 3));
    let last = me.last_lap_s.unwrap();
    assert!((last - CARS[ME].3).abs() <= DT + 1e-6, "{last}");

    // The gap to the car ahead is the game's, added up through the places.
    let ahead = b.ahead.unwrap();
    assert_eq!(ahead.car.driver, "A");
    assert_eq!(ahead.mode, GapMode::RaceTime);
    let gap = ahead.gap_s.unwrap();
    assert!((gap - fed_gap).abs() < 2e-4, "{gap} vs {fed_gap}");
    let trend = ahead.trend_s_per_lap.unwrap();
    assert!((trend - 1.0).abs() < 0.1, "a second a lap: {trend}");
    assert_eq!(b.behind.unwrap().car.driver, "C");

    // Class places as the game gives them.
    let rows = st
        .standings(&StandingsParams {
            class_only: Some(false),
            ..Default::default()
        })
        .unwrap()
        .rows;
    let places: Vec<(String, Option<u32>, Option<u32>)> = rows
        .iter()
        .map(|r| (r.car.driver.clone(), r.car.position, r.car.class_position))
        .collect();
    assert_eq!(
        places,
        [
            ("A".to_string(), Some(1), Some(1)),
            ("B".to_string(), Some(2), Some(2)),
            ("C".to_string(), Some(3), Some(3)),
            ("D".to_string(), Some(4), Some(1)),
        ]
    );

    let fuel = b.fuel.unwrap();
    assert_eq!(fuel.basis, FuelBasis::History);
    let per_lap = fuel.per_lap_l.unwrap();
    assert!((per_lap - 2.5).abs() < 0.01, "{per_lap}");

    let s = st.sectors(&SectorsParams::default()).unwrap();
    assert_eq!(s.basis, SectorBasis::GameLines);
    assert_eq!(s.starts.len(), 3);
    for (got, want) in s.starts.iter().zip([0.0, 1.0 / 3.0, 2.0 / 3.0]) {
        assert!((got - want).abs() < 1e-6, "{:?}", s.starts);
    }
    // The game's sector times, split from its cumulative ones.
    let frame = st.frame().unwrap();
    let mine = frame.player_car().unwrap();
    assert_eq!(mine.extra.sector_s.len(), 3);
    for t in mine.extra.sector_s.iter().chain(&mine.extra.best_sector_s) {
        let t = t.unwrap();
        assert!((t - 27.0).abs() <= DT + 1e-6, "a third of 81 s: {t}");
    }

    let events = st
        .events(&EventsParams {
            limit: Some(10_000),
            ..Default::default()
        })
        .unwrap()
        .events;
    let has = |f: &dyn Fn(&EventKind) -> bool| events.iter().any(|e| f(&e.kind));
    assert!(has(
        &|k| matches!(k, EventKind::PitEntry { driver, is_player: false, .. } if driver == "C")
    ));
    assert!(has(
        &|k| matches!(k, EventKind::PitExit { driver, is_player: false, .. } if driver == "C")
    ));
    for flag in [Flag::Yellow, Flag::YellowWaving] {
        assert!(has(&|k| *k == EventKind::FlagRaised { flag }), "{flag:?}");
        assert!(has(&|k| *k == EventKind::FlagCleared { flag }), "{flag:?}");
    }
    let laps: Vec<i32> = events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::LapCompleted { lap, .. } => Some(lap),
            _ => None,
        })
        .collect();
    assert_eq!(laps.len(), 4, "{laps:?}");

    // The pit stop shows in C's laps.
    let laps = st
        .laps(&vr_engine::LapsParams {
            car: Some("12".into()),
            last: Some(10),
        })
        .unwrap()
        .laps;
    assert!(laps.iter().any(|l| l.pit), "{laps:?}");
    assert!(laps.iter().any(|l| !l.pit), "{laps:?}");
}
