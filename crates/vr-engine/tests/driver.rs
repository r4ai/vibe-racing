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

/// The race of `run`, its last frame changed by `edit` first.
fn run_with(until_s: Option<f64>, edit: impl Fn(&mut vr_core::Frame)) -> RaceState {
    let mut frames = synth_frames(SynthConfig::default(), until_s);
    if let Some(f) = frames.last_mut() {
        edit(f);
    }
    let mut st = RaceState::new("synthetic", SourceKind::Synthetic, Capabilities::ALL);
    for f in frames {
        let ts = f.timestamp_ms;
        st.ingest_at(f, ts);
    }
    st
}

/// A car of the race that is not the player's, by its place in the list.
fn other(f: &vr_core::Frame, nth: usize) -> usize {
    f.cars.iter().filter(|c| !c.is_player).nth(nth).unwrap().idx
}

#[test]
fn a_cars_values_are_given_as_the_game_has_them() {
    let st = run_with(Some(400.0), |f| {
        let (a, b) = (other(f, 0), other(f, 1));
        let me_pos = f.player_car().unwrap().position;
        for c in &mut f.cars {
            if c.idx == a {
                c.extra.speed_mps = Some(10.0);
                c.last_lap_s = Some(0.0);
                c.best_lap_s = Some(0.0);
                c.extra.grid_position = Some(5);
                c.position = Some(2);
                c.number = "71".into();
            } else if c.idx == b {
                // Level with the player: not ahead.
                c.position = me_pos;
                c.number = "72".into();
                c.last_lap_s = Some(91.5);
            } else if c.is_player {
                // Known as the player by the frame, whatever the car says.
                c.is_player = false;
            }
        }
    });
    let r = ask(&st, "71").unwrap();
    assert_eq!(r.speed_kmh, Some(36.0));
    assert_eq!(r.last_lap_s, None, "nought is no lap");
    assert!(r.best_lap_s.is_some_and(|b| b > 0.0), "{:?}", r.best_lap_s);
    assert_eq!(r.places_gained, Some(3));
    let level = ask(&st, "72").unwrap();
    assert_eq!(level.ahead_of_you, Some(false));
    assert_eq!(level.last_lap_s, Some(91.5));
    assert!(ask(&st, "me").unwrap().is_player);
}

#[test]
fn a_place_is_in_the_class_only_when_there_are_classes() {
    // One class, its places numbered otherwise: the overall place counts.
    let st = run_with(Some(400.0), |f| {
        for c in &mut f.cars {
            c.class_id = Some(1);
            c.class_position = c.position.map(|p| 100 - p);
        }
    });
    assert_eq!(ask(&st, "p3").unwrap().car.unwrap().position, Some(3));
    // Two classes: the place in the player's. Each class numbered from the
    // end of the list, so the first car of either is not P2.
    let st = run_with(Some(400.0), |f| {
        let mine = f.player_car().unwrap().idx % 2;
        let mut next = [1u32, 1u32];
        for c in f.cars.iter_mut().rev() {
            let k = usize::from(c.idx % 2 != mine);
            c.class_id = Some(k as i32 + 1);
            c.class_position = Some(next[k]);
            c.number = format!("{}{}", ["a", "b"][k], next[k]);
            next[k] += 1;
        }
        assert!(next.iter().all(|n| *n > 3), "{next:?}");
    });
    assert_eq!(number(&ask(&st, "p2").unwrap()), "a2");
}

#[test]
fn the_text_tells_what_there_is_and_only_that() {
    let st = run(Some(400.0));
    let mut r = ask(&st, "ahead").unwrap();
    r.retired = Some(false);
    r.lap_invalid = Some(false);
    r.laps_led = Some(0);
    r.grid_position = None;
    r.p2p_left = None;
    r.fast_repairs_used = None;
    r.sector_s.clear();
    let text = r.to_text();
    for absent in ["OUT", "lap invalid", "led ", "started", "sectors", "\n\n"] {
        assert!(!text.contains(absent), "{absent:?} in {text}");
    }
    r.retired = Some(true);
    r.out_reason = Some("engine".into());
    r.lap_invalid = Some(true);
    r.laps_led = Some(1);
    r.grid_position = Some(5);
    r.places_gained = Some(3);
    r.sector_s = vec![Some(30.0)];
    r.best_sector_s = vec![Some(29.5)];
    let text = r.to_text();
    for present in [
        " | OUT (engine) | lap invalid\n",
        "\nstarted P5 (+3) | led 1 laps\n",
        "\nsectors last 30.000 | best 29.500\n",
    ] {
        assert!(text.contains(present), "{present:?} not in {text}");
    }
    // The gap: laps when a lap or more, else seconds, else nothing known.
    let mut g = r.to_you.clone().unwrap();
    let line = |r: &DriverReport| {
        r.to_text()
            .lines()
            .find(|l| l.contains("ahead of you"))
            .unwrap()
            .split(' ')
            .next()
            .unwrap()
            .to_string()
    };
    g.laps = 1;
    g.gap_s = Some(1.234);
    r.to_you = Some(g.clone());
    assert_eq!(line(&r), "1");
    g.laps = 0;
    r.to_you = Some(g.clone());
    assert_eq!(line(&r), "1.23s");
    g.gap_s = None;
    r.to_you = Some(g);
    assert_eq!(line(&r), "--");
}
