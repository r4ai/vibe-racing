use vr_core::{SessionKind, SessionPhase, TrackSurface};

use super::*;
use crate::fake::Drive;

const NOW: i64 = 1_700_000_000_000;

fn one(d: &Drive) -> Frame {
    State::default().ingest(&d.packet(), NOW).expect("a frame")
}

#[test]
fn a_motorsport_packet_fills_the_frame() {
    let mut d = Drive::new(Format::Motorsport);
    d.rpm = 6500.0;
    d.max_rpm = 8200.0;
    d.speed = 61.5;
    d.gear = 5;
    d.accel_in = 255;
    d.brake_in = 51;
    d.clutch_in = 255;
    d.accel = [2.0, 9.8, -4.0];
    d.velocity = [1.5, 0.25, 61.0];
    d.angular = [0.1, 0.3, 0.05];
    d.travel_m = [0.01, 0.02, 0.03, 0.04];
    d.tire_temp_f = [212.0, 32.0, 0.0, 167.0];
    d.tire_wear = [0.25, 0.0, 1.5, -0.5];
    d.lap_number = 3;
    d.position = 4;
    d.best_lap = 89.5;
    d.last_lap = 90.25;
    d.current_lap = 12.5;
    d.race_time = 283.0;
    d.car_class = 6;
    d.track = 860;
    let f = one(&d);

    assert_eq!(f.game, "forza");
    assert_eq!((f.tick, f.timestamp_ms), (1, NOW));
    assert_eq!(f.player_car_idx, Some(0));
    assert_eq!(f.weather, None);
    let s = &f.session;
    assert_eq!(s.session_num, 0);
    assert_eq!(s.kind, SessionKind::Other);
    assert_eq!(s.phase, SessionPhase::Racing);
    assert_eq!(s.time_s, 283.0);
    assert!(s.flags.is_empty());
    let t = s.track.as_ref().unwrap();
    assert_eq!((t.name.as_str(), t.length_m), ("track 860", None));
    assert_eq!(
        (s.laps_total, s.time_remaining_s, s.uid),
        (None, None, None)
    );

    assert_eq!(f.cars.len(), 1);
    let c = f.player_car().unwrap();
    assert_eq!(
        (c.idx, c.number.as_str(), c.driver.as_str()),
        (0, "0", "Player")
    );
    assert!(c.is_player);
    assert_eq!(c.class_id, Some(6));
    assert_eq!(c.class_name, None);
    assert_eq!(c.position, Some(4));
    assert_eq!(c.class_position, None);
    assert_eq!((c.lap, c.laps_completed), (Some(4), Some(3)));
    assert_eq!(c.lap_dist_pct, None);
    assert!(!c.on_pit_road);
    assert_eq!(c.surface, TrackSurface::OnTrack);
    assert_eq!((c.best_lap_s, c.last_lap_s), (Some(89.5), Some(90.25)));
    assert_eq!(c.gap_to_leader_s, None);
    assert_eq!(c.extra.gear, Some(5));
    assert_eq!(c.extra.rpm, Some(6500.0));
    assert_eq!(c.extra.speed_mps, Some(61.5));

    let p = f.player.as_ref().unwrap();
    assert!(p.on_track);
    assert_eq!(p.speed_mps, Some(61.5));
    assert_eq!(p.rpm, Some(6500.0));
    assert_eq!(p.gear, Some(5));
    assert_eq!(p.throttle, Some(1.0));
    assert_eq!(p.brake, Some(0.2));
    assert_eq!(p.current_lap_s, Some(12.5));
    assert_eq!(
        (p.fuel_l, p.fuel_capacity_l, p.fuel_use_lph),
        (None, None, None)
    );
    let car = &p.car;
    assert_eq!(car.clutch, Some(0.0));
    assert_eq!(car.redline_rpm, Some(8200.0));
    assert_eq!(car.lat_accel_mps2, Some(-2.0));
    assert_eq!(car.long_accel_mps2, Some(-4.0));
    assert_eq!(car.velocity_x_mps, Some(61.0));
    assert_eq!(car.velocity_y_mps, Some(-1.5));
    assert_eq!(
        car.yaw_rate_rps.map(|y| (y * 1e6).round() / 1e6),
        Some(-0.3)
    );
    assert_eq!(car.steering_rad, None);

    let ty = &car.tyres;
    assert!(ty.live);
    assert_eq!(ty.lf.temp_c, [None, Some(100.0), None]);
    assert_eq!(ty.rf.temp_c, [None, Some(0.0), None]);
    // 0 °F: not sent.
    assert_eq!(ty.lr.temp_c, [None, None, None]);
    assert_eq!(ty.rr.temp_c, [None, Some(75.0), None]);
    assert_eq!(ty.lf.tread, [None, Some(0.75), None]);
    assert_eq!(ty.rf.tread, [None, Some(1.0), None]);
    assert_eq!(ty.lr.tread, [None, Some(0.0), None]);
    assert_eq!(ty.rr.tread, [None, Some(1.0), None]);
    let w = car.wheels.as_ref().unwrap();
    let travel = [&w.lf, &w.rf, &w.lr, &w.rr].map(|w| w.travel_m.map(|t| (t * 1e6).round() / 1e6));
    assert_eq!(travel, [Some(0.01), Some(0.02), Some(0.03), Some(0.04)]);
    assert_eq!(w.lf.surface_c, [None, Some(100.0), None]);
    assert_eq!(w.lr.surface_c, [None, None, None]);
    assert_eq!(w.lf.speed_mps, None);
}

#[test]
fn celsius_at_the_fixed_points() {
    assert_eq!(celsius(32.0), 0.0);
    assert_eq!(celsius(212.0), 100.0);
    assert_eq!(celsius(-40.0), -40.0);
}

#[test]
fn gears_inputs_and_zeros() {
    for (raw, want) in [
        (0, Some(-1)),
        (1, Some(1)),
        (10, Some(10)),
        (11, None),
        (255, None),
    ] {
        let mut d = Drive::new(Format::Dash);
        d.gear = raw;
        let f = one(&d);
        assert_eq!(f.player.unwrap().gear, want, "{raw}");
    }
    let mut d = Drive::new(Format::Dash);
    d.accel_in = 0;
    d.brake_in = 255;
    d.clutch_in = 0;
    d.position = 0;
    d.best_lap = 0.0;
    d.last_lap = 0.0;
    d.current_lap = 0.0;
    d.max_rpm = 0.0;
    d.tire_temp_f = [0.1, 0.0, -1.0, 0.0];
    let f = one(&d);
    let p = f.player.as_ref().unwrap();
    assert_eq!(
        (p.throttle, p.brake, p.car.clutch),
        (Some(0.0), Some(1.0), Some(1.0))
    );
    assert_eq!(p.current_lap_s, None);
    assert_eq!(p.car.redline_rpm, None);
    let c = f.player_car().unwrap();
    assert_eq!((c.position, c.best_lap_s, c.last_lap_s), (None, None, None));
    let t = &p.car.tyres;
    assert_eq!(
        t.lf.temp_c[1].map(|c| (c * 1e3).round() / 1e3),
        Some(-17.722)
    );
    assert_eq!((t.rf.temp_c[1], t.lr.temp_c[1]), (None, None));
    // FM7: no tyre wear, no track.
    assert_eq!(t.lf.tread, [None, None, None]);
    assert_eq!(f.session.track, None);
    assert_eq!(f.session.time_s, 0.0);
}

#[test]
fn the_sled_is_motion_only() {
    let mut d = Drive::new(Format::Sled);
    d.velocity = [3.0, 12.0, 4.0];
    d.timestamp_ms = 10_000;
    let mut st = State::default();
    let f = st.ingest(&d.packet(), NOW).unwrap();
    let p = f.player.as_ref().unwrap();
    // The length of the velocity.
    assert_eq!(p.speed_mps, Some(13.0));
    assert_eq!(p.rpm, Some(6000.0));
    assert_eq!((p.gear, p.throttle, p.current_lap_s), (None, None, None));
    assert_eq!(p.car.tyres.lf.temp_c, [None, None, None]);
    let c = f.player_car().unwrap();
    assert_eq!((c.lap, c.laps_completed, c.position), (None, None, None));
    assert_eq!(c.class_id, Some(5));
    // The clock: from the first packet, by the game's milliseconds.
    assert_eq!(f.session.time_s, 0.0);
    d.timestamp_ms = 12_500;
    let f = st.ingest(&d.packet(), NOW).unwrap();
    assert_eq!(f.session.time_s, 2.5);
    assert_eq!(f.tick, 2);
    // It wraps around.
    let mut st = State::default();
    d.timestamp_ms = u32::MAX - 499;
    st.ingest(&d.packet(), NOW).unwrap();
    d.timestamp_ms = 500;
    assert_eq!(st.ingest(&d.packet(), NOW).unwrap().session.time_s, 1.0);
}

#[test]
fn horizon_reads_past_its_extra_bytes() {
    let mut d = Drive::new(Format::Horizon);
    d.speed = 33.0;
    d.lap_number = 1;
    d.gear = 3;
    d.fuel = 0.5;
    d.tire_temp_f = [122.0; 4];
    let p = d.packet();
    assert_eq!(p.len(), 324);
    for bytes in [&p[..], &p[..323]] {
        let f = State::default().ingest(bytes, NOW).unwrap();
        let pl = f.player.as_ref().unwrap();
        assert_eq!(pl.speed_mps, Some(33.0));
        assert_eq!(pl.gear, Some(3));
        assert_eq!(pl.car.tyres.rr.temp_c, [None, Some(50.0), None]);
        assert_eq!(pl.car.tyres.rr.tread, [None, None, None]);
        assert_eq!(f.player_car().unwrap().laps_completed, Some(1));
        assert_eq!(f.session.track, None);
    }
}

#[test]
fn menus_and_strangers_give_no_frame() {
    let mut st = State::default();
    let mut d = Drive::new(Format::Motorsport);
    d.race_on = false;
    assert!(st.ingest(&d.packet(), NOW).is_none());
    assert!(st.extras().is_none(), "nothing kept from the menus");
    assert!(st.ingest(&[0u8; 300], NOW).is_none());
    assert!(st.ingest(&[], NOW).is_none());
    d.race_on = true;
    let f = st.ingest(&d.packet(), NOW).unwrap();
    assert_eq!(f.tick, 1, "only frames count");
}

#[test]
fn a_new_car_track_or_restart_is_a_new_session() {
    let mut st = State::default();
    let mut d = Drive::new(Format::Motorsport);
    d.race_time = 100.0;
    d.timestamp_ms = 5_000;
    let num = |st: &mut State, d: &Drive| st.ingest(&d.packet(), NOW).unwrap().session.session_num;
    assert_eq!(num(&mut st, &d), 0);
    // Time goes on, or back (a rewind): the same session.
    d.race_time = 101.0;
    assert_eq!(num(&mut st, &d), 0);
    d.race_time = 95.0;
    assert_eq!(num(&mut st, &d), 0);
    // Back to the start: restarted.
    d.race_time = 0.999;
    assert_eq!(num(&mut st, &d), 1);
    d.race_time = 0.5;
    assert_eq!(num(&mut st, &d), 2, "back again, still under a second");
    d.race_time = 1.0;
    assert_eq!(num(&mut st, &d), 2);
    d.race_time = 0.999;
    assert_eq!(num(&mut st, &d), 3);
    d.race_time = 1.5;
    assert_eq!(num(&mut st, &d), 3);
    d.race_time = 1.0;
    assert_eq!(num(&mut st, &d), 3, "back, but not under a second");
    d.car_ordinal += 1;
    assert_eq!(num(&mut st, &d), 4);
    d.track += 1;
    assert_eq!(num(&mut st, &d), 5);
    assert_eq!(num(&mut st, &d), 5);

    // The Sled's clock starts again with the session.
    let mut st = State::default();
    let mut d = Drive::new(Format::Sled);
    d.timestamp_ms = 1_000;
    st.ingest(&d.packet(), NOW).unwrap();
    d.timestamp_ms = 4_000;
    assert_eq!(st.ingest(&d.packet(), NOW).unwrap().session.time_s, 3.0);
    d.car_ordinal += 1;
    d.timestamp_ms = 9_000;
    let f = st.ingest(&d.packet(), NOW).unwrap();
    assert_eq!((f.session.session_num, f.session.time_s), (1, 0.0));
    d.timestamp_ms = 9_250;
    assert_eq!(st.ingest(&d.packet(), NOW).unwrap().session.time_s, 0.25);
}

#[test]
fn extras_pass_every_field_on() {
    let mut st = State::default();
    assert!(st.extras().is_none());
    let mut d = Drive::new(Format::Motorsport);
    d.fuel = 0.625;
    d.slip_ratio = [0.5, 0.0, 1.25, 0.0];
    d.pi = 812;
    st.ingest(&d.packet(), NOW).unwrap();
    let x = st.extras().unwrap();
    let ch = |n: &str| {
        x.channels
            .iter()
            .find(|c| c.name == n)
            .unwrap_or_else(|| panic!("{n}"))
            .clone()
    };
    assert_eq!(ch("forza.Fuel").value, json!(0.625));
    assert_eq!(ch("forza.Fuel").description, "0 empty, 1 full");
    assert_eq!(ch("forza.TireSlipRatioRearLeft").value, json!(1.25));
    assert_eq!(ch("forza.CarPerformanceIndex").value, json!(812));
    assert_eq!(ch("forza.CarOrdinal").value, json!(2844));
    assert_eq!(ch("forza.TrackOrdinal").value, json!(110));
    assert_eq!(ch("forza.TireTempFrontLeft").unit, "degF");
    assert_eq!(x.channels.len(), MOTORSPORT_FIELDS);
    assert_eq!(
        x.info,
        Some(json!({
            "format": "motorsport dash",
            "games": "Forza Motorsport (2023)",
            "packetBytes": 331,
        }))
    );
    assert_eq!(x.setup, None);
    // The latest format wins.
    st.ingest(&Drive::new(Format::Horizon).packet(), NOW)
        .unwrap();
    let x = st.extras().unwrap();
    assert_eq!(x.info.unwrap()["format"], "horizon dash");
    assert!(x.channels.iter().any(|c| c.name == "forza.CarGroup"));
    assert!(!x.channels.iter().any(|c| c.name == "forza.trailing"));
}

/// 17 + 9 × 4 + 5 Sled, 27 Dash, 5 Motorsport.
const MOTORSPORT_FIELDS: usize = 17 + 36 + 5 + 27 + 5;

#[test]
fn capabilities_are_the_players_car_only() {
    assert_eq!(
        CAPABILITIES,
        Capabilities {
            multi_car: false,
            gaps: false,
            fuel: false,
            incidents: false,
            weather: false,
            flags: false,
        }
    );
    assert_eq!(GAME, "forza");
}
