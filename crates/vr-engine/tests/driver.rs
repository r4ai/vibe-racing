//! One car in detail, found the way a driver names it.

use vr_core::Capabilities;
use vr_engine::*;
use vr_replay::{SynthConfig, synth_frames};

fn run(until_s: Option<f64>) -> RaceState {
    let mut st = RaceState::new("synthetic", SourceKind::Synthetic, Capabilities::ALL);
    for f in synth_frames(SynthConfig::default(), until_s) {
        let ts = f.timestamp_ms;
        st.ingest_at(f, ts);
    }
    st
}

fn ask(st: &RaceState, car: &str) -> ApiResult<DriverReport> {
    st.driver(&DriverParams {
        car: Some(car.into()),
        laps: Some(3),
    })
}

fn number(r: &DriverReport) -> &str {
    &r.car.as_ref().unwrap().number
}

#[test]
fn your_own_car_tells_its_stops_and_stint() {
    let st = run(None);
    let me = ask(&st, "me").unwrap();
    assert_eq!(number(&me), "23");
    assert!(me.is_player);
    assert_eq!(
        (me.pit_stops, me.last_pit_lap, me.stint_laps),
        (1, Some(9), Some(11))
    );
    assert_eq!(me.laps_completed, Some(20));
    assert_eq!(
        me.recent_laps.iter().map(|l| l.lap).collect::<Vec<_>>(),
        [18, 19, 20]
    );
    assert_eq!(
        (me.to_you.as_ref(), me.ahead_of_you, me.pace_vs_you_s),
        (None, None, None)
    );
    for spec in ["", "you", "player", " ME "] {
        assert_eq!(ask(&st, spec).unwrap().car, me.car, "{spec:?}");
    }
    let text = me.to_text();
    assert!(text.contains("#23 You (you)"), "{text}");
    assert!(
        text.contains("stops 1 (last on lap 9) | stint 11 laps"),
        "{text}"
    );
}

#[test]
fn another_car_is_told_against_you() {
    let st = run(Some(400.0));
    let me = ask(&st, "me").unwrap();
    let my_place = me.car.as_ref().unwrap().position.unwrap();
    let ahead = ask(&st, "ahead").unwrap();
    assert_eq!(ahead.car.as_ref().unwrap().position, Some(my_place - 1));
    assert_eq!(ahead.ahead_of_you, Some(true));
    assert!(!ahead.is_player);
    let gap = ahead.to_you.as_ref().unwrap();
    assert_eq!(gap.car, ahead.car.clone().unwrap());
    assert_eq!(
        ahead.pace_vs_you_s,
        Some(ahead.avg_clean_lap_s.unwrap() - me.avg_clean_lap_s.unwrap())
    );
    // The car ahead is what is asked about when no car is named.
    let default = st.driver(&DriverParams::default()).unwrap();
    assert_eq!(default.car, ahead.car);
    // Three laps asked, five by default.
    assert_eq!(ahead.recent_laps.len(), 3);
    assert_eq!(default.recent_laps.len(), 4);
    assert_eq!(ask(&st, "front").unwrap().car, ahead.car);
    assert_eq!(
        ask(&st, &format!("#{}", number(&ahead))).unwrap().car,
        ahead.car
    );

    let behind = ask(&st, "behind").unwrap();
    assert_eq!(behind.car.as_ref().unwrap().position, Some(my_place + 1));
    assert_eq!(behind.ahead_of_you, Some(false));
    assert_eq!(ask(&st, "back").unwrap().car, behind.car);
    assert!(
        ahead.to_text().contains("ahead of you"),
        "{}",
        ahead.to_text()
    );
}

#[test]
fn places_names_and_numbers_find_the_car() {
    let st = run(Some(400.0));
    let leader = ask(&st, "leader").unwrap();
    assert_eq!(leader.car.as_ref().unwrap().position, Some(1));
    for spec in ["first", "p1", "P1"] {
        assert_eq!(ask(&st, spec).unwrap().car, leader.car, "{spec}");
    }
    let p3 = ask(&st, "p3").unwrap();
    assert_eq!(p3.car.as_ref().unwrap().position, Some(3));
    let senna = ask(&st, "senna").unwrap();
    assert_eq!(senna.car.as_ref().unwrap().driver, "A. Senna");
    assert_eq!(ask(&st, "A. SENNA").unwrap().car, senna.car);
    assert_eq!(ask(&st, number(&senna)).unwrap().car, senna.car);
}

#[test]
fn a_car_that_is_not_there_is_not_found() {
    let st = run(Some(400.0));
    let msg = |spec: &str| match ask(&st, spec) {
        Err(ApiError::NotFound(m)) => m,
        other => panic!("{spec}: {other:?}"),
    };
    assert_eq!(msg("999"), "car #999");
    assert_eq!(msg("#999"), "car #999");
    assert_eq!(msg("nobody"), "car `nobody`");
    assert_eq!(msg("p99"), "car `p99`");
    let many = msg(". ");
    assert!(many.starts_with("`.` names 11 drivers: #"), "{many}");
}

#[test]
fn nothing_to_tell_before_the_race() {
    let st = RaceState::new("synthetic", SourceKind::Synthetic, Capabilities::ALL);
    let r = ask(&st, "leader").unwrap();
    assert_eq!((r.car, r.pit_stops, r.recent_laps.len()), (None, 0, 0));
}

#[test]
fn the_best_lap_is_the_faster_of_the_laps_seen_and_the_games() {
    let mut st = run(Some(400.0));
    let seen = ask(&st, "me").unwrap().best_lap_s.unwrap();
    let mut f = st.frame().unwrap().clone();
    let me = f.cars.iter_mut().find(|c| c.is_player).unwrap();
    // A best from before we were reading.
    me.best_lap_s = Some(seen - 5.0);
    f.session.time_s += 0.1;
    f.timestamp_ms += 100;
    let ts = f.timestamp_ms;
    st.ingest_at(f.clone(), ts);
    assert_eq!(ask(&st, "me").unwrap().best_lap_s, Some(seen - 5.0));
    // A slower one from the game does not hide a lap seen.
    let me = f.cars.iter_mut().find(|c| c.is_player).unwrap();
    me.best_lap_s = Some(seen + 5.0);
    f.session.time_s += 0.1;
    f.timestamp_ms += 100;
    let ts = f.timestamp_ms;
    st.ingest_at(f, ts);
    assert_eq!(ask(&st, "me").unwrap().best_lap_s, Some(seen));
}
