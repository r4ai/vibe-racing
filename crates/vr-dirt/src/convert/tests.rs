use super::*;
use crate::fake::packet;

fn one(changes: &[(&str, f64)]) -> Frame {
    State::default().ingest(&packet(changes), 7).unwrap()
}

#[test]
fn a_packet_mid_stage() {
    let mut st = State::default();
    assert!(st.extras().is_none());
    assert!(st.ingest(&[0u8; 263], 0).is_none(), "not the 264 bytes");
    assert!(st.ingest(&[0u8; 265], 0).is_none());
    let f = st.ingest(&packet(&[]), 1_234).unwrap();
    assert_eq!(
        (f.game.as_str(), f.tick, f.timestamp_ms),
        ("dirt", 1, 1_234)
    );
    let s = &f.session;
    assert_eq!(
        (s.session_num, s.kind, s.phase),
        (0, SessionKind::Other, SessionPhase::Racing)
    );
    assert_eq!(s.time_s, 95.0);
    assert_eq!((s.laps_total, s.laps_remaining), (Some(1), Some(1)));
    let track = s.track.as_ref().unwrap();
    assert_eq!(
        (track.name.as_str(), track.length_m),
        ("stage 6000 m", Some(6000.0))
    );
    assert_eq!(f.player_car_idx, Some(0));
    let c = f.player_car().unwrap();
    assert!(c.is_player);
    assert_eq!((c.lap, c.laps_completed), (Some(1), Some(0)));
    assert_eq!(c.lap_dist_pct, Some(0.375));
    assert_eq!(c.position, None, "no position on a stage");
    assert_eq!(c.last_lap_s, None);
    assert_eq!(
        (c.extra.gear, c.extra.rpm, c.extra.speed_mps),
        (Some(4), Some(6500.0), Some(30.0))
    );
    let p = f.player.as_ref().unwrap();
    assert!(p.on_track);
    assert_eq!(
        (p.speed_mps, p.rpm, p.gear),
        (Some(30.0), Some(6500.0), Some(4))
    );
    assert_eq!((p.throttle, p.brake), (Some(0.75), Some(0.0)));
    assert_eq!(p.current_lap_s, Some(80.0));
    assert_eq!(
        (p.fuel_l, p.fuel_capacity_l),
        (None, None),
        "DR2 sends no fuel"
    );
    let car = &p.car;
    assert_eq!(car.clutch, Some(0.0));
    assert_eq!(car.lat_accel_mps2, Some(0.5 * 9.80665));
    assert_eq!(car.long_accel_mps2, Some(-0.25 * 9.80665));
    assert_eq!(car.redline_rpm, Some(8000.0));
    let w = car.wheels.as_ref().unwrap();
    assert_eq!((w.lf.speed_mps, w.rr.speed_mps), (Some(30.0), Some(31.0)));
    assert_eq!(
        (w.lf.travel_m, w.rf.travel_m, w.lr.travel_m, w.rr.travel_m),
        (Some(0.032), Some(0.048), Some(0.064), Some(0.016))
    );
    assert_eq!(w.lf.shock_mps, Some(0.125));
    assert_eq!(
        (w.lf.brake_temp_c, w.rr.brake_temp_c),
        (Some(300.0), Some(250.0))
    );
    let x = st.extras().unwrap();
    assert_eq!(x.info.unwrap()["packetBytes"], 264);
    assert!(x.channels.iter().any(|c| c.name == "dirt.Sector1Time"));
}

#[test]
fn gears_rpm_and_ends() {
    let g = |v: f64| one(&[("Gear", v)]).player.unwrap().gear;
    assert_eq!(g(0.0), Some(0), "neutral");
    assert_eq!(g(1.0), Some(1));
    assert_eq!(g(9.0), Some(9));
    assert_eq!(g(10.0), Some(-1), "reverse");
    assert_eq!(g(11.0), None);
    assert_eq!(g(-1.0), None);
    assert_eq!(gear(None), None);
    // Nothing for unset limits.
    let p = one(&[("MaxRpm", 0.0)]).player.unwrap();
    assert_eq!(p.car.redline_rpm, None);
    // A finished stage: its time, the checkered flag.
    let f = one(&[("LastLapTime", 312.5), ("LapsCompleted", 1.0)]);
    assert_eq!(f.session.phase, SessionPhase::Checkered);
    assert_eq!(f.player_car().unwrap().last_lap_s, Some(312.5));
    assert_eq!(f.session.laps_remaining, Some(0));
    // More done than in the event: none left, not fewer than none.
    assert_eq!(
        one(&[("LapsCompleted", 3.0)]).session.laps_remaining,
        Some(0)
    );
    // No count of stages: neither total nor remaining.
    let s = one(&[("TotalLaps", 0.0)]).session;
    assert_eq!((s.laps_total, s.laps_remaining), (None, None));
    // No length: no track.
    assert!(one(&[("TrackLength", 0.0)]).session.track.is_none());
    // The race games of the format send a position and fuel.
    let f = one(&[
        ("CarPos", 3.0),
        ("FuelCapacity", 60.0),
        ("FuelInTank", 20.0),
    ]);
    assert_eq!(f.player_car().unwrap().position, Some(3));
    let p = f.player.unwrap();
    assert_eq!((p.fuel_l, p.fuel_capacity_l), (Some(20.0), Some(60.0)));
    // Progress past the ends is held to them.
    assert_eq!(
        one(&[("Progress", 1.25)])
            .player_car()
            .unwrap()
            .lap_dist_pct,
        Some(1.0)
    );
    assert_eq!(
        one(&[("Progress", -0.125)])
            .player_car()
            .unwrap()
            .lap_dist_pct,
        Some(0.0)
    );
    // Not started yet: no stage time.
    assert_eq!(one(&[("LapTime", 0.0)]).player.unwrap().current_lap_s, None);
}

#[test]
fn a_new_stage_or_a_restart_is_a_new_session() {
    let mut st = State::default();
    let num =
        |st: &mut State, c: &[(&str, f64)]| st.ingest(&packet(c), 0).unwrap().session.session_num;
    assert_eq!(num(&mut st, &[("RunTime", 10.0)]), 0);
    assert_eq!(num(&mut st, &[("RunTime", 11.0)]), 0);
    assert_eq!(
        num(&mut st, &[("RunTime", 11.0)]),
        0,
        "the clock held: same"
    );
    assert_eq!(num(&mut st, &[("RunTime", 2.0)]), 1, "restarted");
    assert_eq!(
        num(&mut st, &[("RunTime", 3.0), ("TrackLength", 8000.0)]),
        2,
        "another stage"
    );
    assert_eq!(
        num(&mut st, &[("RunTime", 4.0), ("TrackLength", 8000.0)]),
        2
    );
}
