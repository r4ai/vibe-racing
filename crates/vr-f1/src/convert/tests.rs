use super::*;
use crate::fake::{Car, Session};
use crate::layout::{LAP, LAP_DATA, Layout, Writer, packet};

fn field() -> Session {
    let mut ada = Car::new("Ada Lovelace", 44, 2);
    ada.lap = 3;
    ada.lap_distance_m = 2903.5;
    ada.laps_ms = vec![92_000, 90_500];
    ada.gap_to_leader_ms = 61_250;
    ada.wear_pct = [10.0, 12.0, 20.0, 25.0];
    ada.fuel_kg = 75.0;
    let mut grace = Car::new("Grace Hopper", 1, 1);
    grace.team = 2;
    grace.lap = 3;
    grace.laps_ms = vec![91_000, 90_000];
    grace.compound = 16;
    let mut kat = Car::new("Katherine Johnson", 7, 3);
    kat.lap = 2;
    kat.pit_status = 2;
    kat.lap_distance_m = -50.0;
    Session::race(vec![ada, grace, kat])
}

fn run(st: &mut State, s: &Session) -> Option<Frame> {
    s.packets()
        .iter()
        .map(|p| st.ingest(p, 1000))
        .last()
        .flatten()
}

#[test]
fn a_race_comes_out_whole() {
    let mut st = State::default();
    let s = field();
    let f = run(&mut st, &s).expect("lap data makes a frame");
    assert_eq!(
        (f.game.as_str(), f.tick, f.timestamp_ms),
        ("f1-25", 1, 1000)
    );
    let ss = &f.session;
    assert_eq!(ss.kind, SessionKind::Race);
    assert_eq!(ss.phase, SessionPhase::Racing);
    assert_eq!(ss.session_num, 0);
    assert_eq!(ss.uid, Some(0x1234_5678_9abc_def0));
    assert_eq!((ss.laps_total, ss.laps_remaining), (Some(10), Some(8)));
    assert_eq!(ss.time_remaining_s, Some(3600.0));
    assert_eq!(ss.time_total_s, Some(3600.0));
    assert_eq!(ss.time_of_day_s, Some(54_000.0));
    assert_eq!(ss.cautions, Some(3));
    assert_eq!(ss.caution_laps, None);
    assert!(ss.flags.is_empty());
    let t = ss.track.as_ref().unwrap();
    assert_eq!(t.name, "Suzuka");
    assert_eq!(t.length_m, Some(5807.0));
    assert_eq!(t.sectors, [0.0, 1900.0 / 5807.0, 3900.0 / 5807.0]);
    let w = f.weather.as_ref().unwrap();
    assert_eq!((w.air_temp_c, w.track_temp_c), (Some(24.0), Some(34.0)));
    assert_eq!(w.wetness, Some(Wetness::Dry));
    assert_eq!(w.skies.as_deref(), Some("partly cloudy"));

    assert_eq!(f.cars.len(), 3);
    assert_eq!(f.player_car_idx, Some(0));
    let me = f.player_car().unwrap();
    assert!(me.is_player);
    assert_eq!(me.driver, "Ada Lovelace");
    assert_eq!(me.number, "44");
    assert_eq!(me.team.as_deref(), Some("McLaren"));
    assert_eq!((me.position, me.class_position), (Some(2), Some(2)));
    assert_eq!((me.lap, me.laps_completed), (Some(3), Some(2)));
    assert_eq!(me.lap_dist_pct, Some(2903.5 / 5807.0));
    assert_eq!(me.last_lap_s, Some(90.5));
    assert_eq!(me.best_lap_s, Some(90.5));
    assert_eq!(me.extra.best_lap_num, Some(2));
    assert_eq!(me.gap_to_leader_s, Some(61.25));
    assert_eq!(me.surface, TrackSurface::OnTrack);
    assert!(!me.on_pit_road);
    assert_eq!(me.extra.tyre_compound.as_deref(), Some("medium"));
    assert_eq!(me.extra.speed_mps, Some(250.0 / 3.6));
    assert_eq!((me.extra.gear, me.extra.rpm), (Some(7), Some(11_000.0)));
    assert_eq!(me.extra.retired, Some(false));
    assert_eq!(me.extra.lap_invalidated, Some(false));
    // 90 500 ms in thirds: 30 166, 30 166, 30 168.
    assert_eq!(
        me.extra.sector_s,
        [Some(30.166), Some(30.166), Some(30.168)]
    );
    assert_eq!(me.extra.best_sector_s, me.extra.sector_s);

    let leader = f.car(1).unwrap();
    assert_eq!(leader.gap_to_leader_s, Some(0.0));
    assert_eq!(leader.team.as_deref(), Some("Red Bull Racing"));
    assert_eq!(leader.extra.tyre_compound.as_deref(), Some("soft"));
    assert_eq!(leader.best_lap_s, Some(90.0));
    let boxed = f.car(2).unwrap();
    assert_eq!(boxed.surface, TrackSurface::InPitStall);
    assert!(boxed.on_pit_road);
    assert_eq!(boxed.last_lap_s, None, "no lap yet");
    assert_eq!(boxed.best_lap_s, None);
    assert!(boxed.extra.sector_s.is_empty());
    assert!(boxed.extra.best_sector_s.is_empty());
    assert_eq!(boxed.lap_dist_pct, Some(5757.0 / 5807.0), "behind the line");

    let p = f.player.as_ref().unwrap();
    assert!(p.on_track);
    assert_eq!(p.speed_mps, Some(250.0 / 3.6));
    assert_eq!(
        (p.gear, p.rpm, p.throttle),
        (Some(7), Some(11_000.0), Some(1.0))
    );
    assert_eq!(p.fuel_l, Some(100.0));
    assert_eq!(p.fuel_capacity_l, Some(110.0 / 0.75));
    assert_eq!(p.incidents, Some(0));
    assert_eq!(p.current_lap_s, Some(1.0));
    assert_eq!(p.water_temp_c, Some(105.0));
    let c = &p.car;
    assert_eq!(c.clutch, Some(1.0));
    assert!(c.warnings.is_empty());
    assert!(c.tyres.live);
    // The game's RL, RR, FL, FR in the frame's LF, RF, LR, RR.
    assert_eq!(c.tyres.lf.temp_c, [None, Some(100.0), None]);
    assert_eq!(c.tyres.rr.temp_c, [None, Some(96.0), None]);
    assert_eq!(c.tyres.lf.core_c, Some(110.0));
    assert_eq!(c.tyres.lf.tread, [None, Some(0.8), None]);
    assert_eq!(c.tyres.rf.min_tread(), Some(0.75));
    assert_eq!(c.tyres.lr.min_tread(), Some(0.9));
    assert_eq!(c.tyres.lf.hot_kpa, Some(23.0 * PSI_KPA));
    assert_eq!(c.tyres.lr.hot_kpa, Some(21.0 * PSI_KPA));
    assert_eq!(c.tyre_compound.as_deref(), Some("medium"));
    let wh = c.wheels.as_ref().unwrap();
    assert_eq!(wh.lf.brake_temp_c, Some(620.0));
    assert_eq!(wh.rr.brake_temp_c, Some(510.0));
    assert_eq!(wh.lf.load_n, Some(2500.0));
    assert_eq!(wh.lr.load_n, Some(3000.0));
    assert_eq!(wh.lf.camber_rad, Some(f64::from(-0.05f32)));
    assert_eq!(wh.lf.speed_mps, Some(f64::from((250.0 / 3.6) as f32)));
    assert_eq!(wh.lf.pressure_kpa, c.tyres.lf.hot_kpa);
    assert_eq!(wh.lf.surface_c, [None, Some(100.0), None]);
    let ids: Vec<(&str, f64)> = c
        .controls
        .iter()
        .map(|c| (c.id.as_str(), c.value))
        .collect();
    assert_eq!(
        ids,
        [
            ("brake_bias", 56.0),
            ("traction_control", 0.0),
            ("abs", 0.0),
            ("fuel_mix", 1.0),
            ("ers_mode", 1.0)
        ]
    );
    assert_eq!(c.drs_active, Some(false));
    assert_eq!(c.drs_available, Some(true));
    assert_eq!(c.battery_pct, Some(0.75));
    assert_eq!(c.pit.speed_limit_mps, Some(80.0 / 3.6));
    assert_eq!(c.pit.in_stall, Some(false));
    assert_eq!(c.pit.service_active, Some(false));
    assert_eq!(c.pit.window, None);
    assert_eq!(c.pit.planned, None);
    assert_eq!(c.penalty_s, None);
    let d = c.damage.as_ref().unwrap();
    assert_eq!(d.worst(), Some(0.0));

    // The extras: the player's slots, the session, the field, the setup.
    let x = st.extras().unwrap();
    let ch = |n: &str| {
        x.channels
            .iter()
            .find(|c| c.name == n)
            .map(|c| c.value.clone())
    };
    assert_eq!(ch("f1.status.fuelRemainingLaps"), Some(json!(2.5)));
    assert_eq!(ch("f1.status.actualTyreCompound"), Some(json!(18)));
    assert_eq!(ch("f1.telemetry.mfdPanelIndex"), Some(json!(255)));
    assert_eq!(ch("f1.telemetry.carTelemetryData"), None, "not every car's");
    assert!(ch("f1.motion_ex.wheelSlipRatio").is_some());
    assert!(x.channels.windows(2).all(|w| w[0].name <= w[1].name));
    let info = x.info.unwrap();
    assert_eq!(info["session"]["trackId"], 13);
    assert_eq!(info["participants"].as_array().unwrap().len(), 3);
    assert_eq!(info["participants"][1]["name"], "Grace Hopper");
    assert_eq!(info["participants"][1]["carIdx"], 1);
    assert!(info["participants"][0].get("liveryColours").is_none());
    assert_eq!(info["gameVersion"], "1.00");
    assert_eq!(info["events"], json!([]));
    let setup = x.setup.unwrap();
    let item = |p: &str| {
        setup
            .items
            .iter()
            .find(|i| i.path == p)
            .unwrap()
            .value
            .clone()
    };
    assert_eq!(item("Aero/FrontWing"), "25");
    assert_eq!(item("Brakes/BrakeBias"), "56 %");
    assert_eq!(item("Suspension/FrontCamber"), "-3.50 deg");
    assert_eq!(item("Tyres/FrontLeftPressure"), "29.5 psi");
    assert_eq!(item("Fuel/FuelLoad"), "100.0 kg");
    assert_eq!(setup.items.len(), 23);
}

#[test]
fn ignores_what_is_not_f1_25() {
    let mut st = State::default();
    let s = field();
    let lap = s.lap_data();
    assert!(st.ingest(&lap[..lap.len() - 1], 0).is_none(), "short");
    let mut long = lap.clone();
    long.push(0);
    assert!(st.ingest(&long, 0).is_none(), "long");
    let mut old = lap.clone();
    old[0..2].copy_from_slice(&2024u16.to_le_bytes());
    assert!(st.ingest(&old, 0).is_none(), "F1 24");
    assert!(st.ingest(&lap[..10], 0).is_none(), "not even a header");
    let motion = packet(id::MOTION, s.uid, 0.0, 0, &[0; 1320]);
    assert!(st.ingest(&motion, 0).is_none(), "not read");
    assert!(st.extras().is_none(), "no lap data yet");
    // Lap data alone is enough for a frame, without names or a track.
    let f = st.ingest(&lap, 5).unwrap();
    assert_eq!(f.car(1).unwrap().driver, "Car 1");
    assert_eq!(f.car(1).unwrap().number, "1");
    assert_eq!(f.car(1).unwrap().team, None);
    assert_eq!(f.session.kind, SessionKind::Other);
    assert_eq!(f.session.track, None);
    assert_eq!(f.weather, None);
    assert_eq!(f.car(0).unwrap().lap_dist_pct, None, "no track length");
    assert_eq!(f.car(0).unwrap().gap_to_leader_s, None, "not known a race");
    assert!(!st.has_session());
    assert!(st.extras().unwrap().setup.is_none());
}

#[test]
fn a_new_session_starts_over() {
    let mut st = State::default();
    let mut s = field();
    run(&mut st, &s).unwrap();
    st.ingest(&s.event("CHQF", &[]), 0);
    assert_eq!(
        st.ingest(&s.lap_data(), 0).unwrap().session.phase,
        SessionPhase::Checkered
    );
    s.uid = 99;
    s.session_type = 5;
    let f = st.ingest(&s.lap_data(), 0).unwrap();
    assert_eq!(f.session.session_num, 1);
    assert_eq!(f.session.uid, Some(99));
    assert_eq!(f.session.phase, SessionPhase::Racing, "events forgotten");
    assert_eq!(f.session.track, None, "the old session's packets are gone");
    assert_eq!(f.car(0).unwrap().best_lap_s, None, "and the histories");
    let f = run(&mut st, &s).unwrap();
    assert_eq!(f.session.kind, SessionKind::Qualify);
    assert_eq!(
        (f.session.laps_total, f.session.laps_remaining),
        (None, None)
    );
    assert_eq!(f.car(0).unwrap().gap_to_leader_s, None, "only in races");
    // The top bit of the id cannot go into the frame's signed number.
    s.uid = u64::MAX;
    let f = st.ingest(&s.lap_data(), 0).unwrap();
    assert_eq!((f.session.session_num, f.session.uid), (2, Some(i64::MAX)));
}

#[test]
fn flags_and_phases_follow_the_events() {
    let mut st = State::default();
    let mut s = field();
    run(&mut st, &s);
    let phase = |st: &mut State, s: &Session| st.ingest(&s.lap_data(), 0).unwrap().session;
    st.ingest(&s.event("STLG", &[3]), 0);
    assert_eq!(phase(&mut st, &s).phase, SessionPhase::Warmup);
    st.ingest(&s.event("LGOT", &[]), 0);
    assert_eq!(phase(&mut st, &s).phase, SessionPhase::Racing);
    st.ingest(&s.event("RDFL", &[]), 0);
    assert_eq!(phase(&mut st, &s).flags, [Flag::Red]);
    st.ingest(&s.event("SCAR", &[1, 0]), 0);
    assert_eq!(phase(&mut st, &s).flags, [Flag::Red], "deployed: still red");
    st.ingest(&s.event("SCAR", &[1, 3]), 0);
    assert!(phase(&mut st, &s).flags.is_empty(), "resumed");
    st.ingest(&s.event("RDFL", &[]), 0);
    st.ingest(&s.event("LGOT", &[]), 0);
    assert!(phase(&mut st, &s).flags.is_empty(), "restarted");

    for (sc, flags, ph) in [
        (1, vec![Flag::Caution], SessionPhase::Racing),
        (2, vec![Flag::Caution], SessionPhase::Racing),
        (3, vec![], SessionPhase::ParadeLaps),
        (0, vec![], SessionPhase::Racing),
    ] {
        s.safety_car = sc;
        st.ingest(&s.session(), 0);
        let ss = phase(&mut st, &s);
        assert_eq!((ss.flags, ss.phase), (flags, ph), "safety car {sc}");
    }

    st.ingest(&s.event("CHQF", &[]), 0);
    let ss = phase(&mut st, &s);
    assert_eq!(
        (ss.flags, ss.phase),
        (vec![Flag::Checkered], SessionPhase::Checkered)
    );
    st.ingest(&s.event("SEND", &[]), 0);
    assert_eq!(phase(&mut st, &s).phase, SessionPhase::CoolDown);
    st.ingest(&s.event("SSTA", &[]), 0);
    let ss = phase(&mut st, &s);
    assert_eq!((ss.flags, ss.phase), (vec![], SessionPhase::Racing));

    // The events kept for the extras, but not the floods.
    st.ingest(&s.event("BUTN", &[1, 0, 0, 0]), 0);
    st.ingest(&s.event("SPTP", &[0; 12]), 0);
    let mut pen = [0u8; 12];
    pen[..7].copy_from_slice(&[4, 7, 2, 1, 5, 3, 0]);
    st.ingest(&s.event("PENA", &pen), 0);
    let mut ftlp = [0u8; 12];
    ftlp[0] = 1;
    ftlp[1..5].copy_from_slice(&89.5f32.to_le_bytes());
    st.ingest(&s.event("FTLP", &ftlp), 0);
    for code in [
        "RTMT", "DRSD", "TMPT", "RCWN", "DTSV", "OVTK", "COLL", "DRSE",
    ] {
        st.ingest(&s.event(code, &[2, 1, 0, 0, 0]), 0);
    }
    let mut sgsv = [0u8; 12];
    sgsv[0] = 3;
    sgsv[1..5].copy_from_slice(&10.5f32.to_le_bytes());
    st.ingest(&s.event("SGSV", &sgsv), 0);
    let info = st.extras().unwrap().info.unwrap();
    let log = info["events"].as_array().unwrap();
    let codes: Vec<&str> = log.iter().map(|e| e["code"].as_str().unwrap()).collect();
    assert!(!codes.contains(&"BUTN") && !codes.contains(&"SPTP"));
    let pena = log.iter().find(|e| e["code"] == "PENA").unwrap();
    assert_eq!(
        pena["details"],
        json!({"penaltyType": 4, "infringementType": 7, "vehicleIdx": 2,
               "otherVehicleIdx": 1, "time": 5, "lapNum": 3, "placesGained": 0})
    );
    let ft = log.iter().find(|e| e["code"] == "FTLP").unwrap();
    assert_eq!(ft["details"], json!({"vehicleIdx": 1, "lapTime": 89.5}));
    let ov = log.iter().find(|e| e["code"] == "OVTK").unwrap();
    assert_eq!(
        ov["details"],
        json!({"overtakingVehicleIdx": 2, "beingOvertakenVehicleIdx": 1})
    );
    let details = |code: &str| {
        log.iter()
            .find(|e| e["code"] == code)
            .map(|e| e["details"].clone())
    };
    assert_eq!(details("RTMT"), Some(json!({"vehicleIdx": 2, "reason": 1})));
    assert_eq!(details("DRSD"), Some(json!({"reason": 2})));
    for code in ["TMPT", "RCWN", "DTSV"] {
        assert_eq!(details(code), Some(json!({"vehicleIdx": 2})), "{code}");
    }
    assert_eq!(
        details("SGSV"),
        Some(json!({"vehicleIdx": 3, "stopTime": 10.5}))
    );
    assert_eq!(
        details("COLL"),
        Some(json!({"vehicle1Idx": 2, "vehicle2Idx": 1}))
    );
    assert_eq!(details("DRSE"), Some(json!({})), "no details known");
    // The log keeps the latest only.
    for _ in 0..40 {
        st.ingest(&s.event("COLL", &[0, 1]), 0);
    }
    let info = st.extras().unwrap().info.unwrap();
    assert_eq!(info["events"].as_array().unwrap().len(), EVENT_LOG);
}

/// The player's own lap data, with the rest of the field as `field()`.
fn with_player_lap(s: &Session, edit: impl Fn(&mut Writer)) -> Vec<u8> {
    let lap = s.lap_data();
    let body = &lap[29..];
    let mut w = Writer::new(&LAP_DATA);
    w.bytes.copy_from_slice(body);
    let mut l = Writer::new(&LAP);
    l.bytes.copy_from_slice(&body[..LAP.size]);
    edit(&mut l);
    w.sub("lapData", 0, &l);
    packet(id::LAP_DATA, s.uid, 0.0, s.player, &w.bytes)
}

#[test]
fn penalties_flags_and_the_pit_window() {
    let mut st = State::default();
    let s = field();
    run(&mut st, &s);
    let f = st
        .ingest(
            &with_player_lap(&s, |l| {
                l.set("penalties", 5.0)
                    .set("totalWarnings", 2.0)
                    .set("numUnservedDriveThroughPens", 1.0)
                    .set("currentLapInvalid", 1.0)
                    .set("pitStatus", 1.0);
            }),
            0,
        )
        .unwrap();
    let me = f.player_car().unwrap();
    assert_eq!(me.surface, TrackSurface::ApproachingPits);
    assert!(me.on_pit_road);
    assert_eq!(me.extra.lap_invalidated, Some(true));
    let p = f.player.unwrap();
    assert_eq!(p.incidents, Some(2));
    assert_eq!(p.car.penalty_s, Some(5.0));
    assert_eq!(p.car.pit.planned.as_deref(), Some("drive through"));
    assert_eq!(
        p.car.pit.penalty,
        Some(Penalty {
            kind: PenaltyKind::DriveThrough,
            count: 1,
            seconds: None,
            laps_left: None,
        })
    );
    assert_eq!(p.car.pit.in_stall, Some(false));
    assert_eq!(
        p.car.pit.service_active,
        Some(false),
        "pitting, not in the box"
    );
    // In the box: being serviced.
    let f = st
        .ingest(&with_player_lap(&s, |l| _ = l.set("pitStatus", 2.0)), 0)
        .unwrap();
    let pit = f.player.unwrap().car.pit;
    assert_eq!((pit.in_stall, pit.service_active), (Some(true), Some(true)));
    // No unserved penalties: none, not a drive-through of zero.
    let f = st.ingest(&with_player_lap(&s, |_| {}), 0).unwrap();
    assert_eq!(f.player.unwrap().car.pit.penalty, None);
    let f = st
        .ingest(
            &with_player_lap(&s, |l| {
                l.set("numUnservedStopGoPens", 1.0).set("resultStatus", 7.0);
            }),
            0,
        )
        .unwrap();
    assert_eq!(f.player_car().unwrap().extra.retired, Some(true));
    let p = f.player.unwrap();
    assert_eq!(p.car.pit.planned.as_deref(), Some("stop and go"));
    assert_eq!(
        p.car.pit.penalty,
        Some(Penalty {
            kind: PenaltyKind::StopGo,
            count: 1,
            seconds: None,
            laps_left: None,
        })
    );
    // In the garage: not on track.
    let f = st
        .ingest(
            &with_player_lap(&s, |l| {
                l.set("driverStatus", 0.0);
            }),
            0,
        )
        .unwrap();
    assert_eq!(f.player_car().unwrap().surface, TrackSurface::InPitStall);
    assert!(!f.player.unwrap().on_track);
    // An empty slot is no car; the player's then is none.
    let f = st
        .ingest(
            &with_player_lap(&s, |l| {
                l.set("resultStatus", 1.0);
            }),
            0,
        )
        .unwrap();
    assert_eq!(f.cars.len(), 2);
    assert_eq!((f.player_car_idx, f.player.is_none()), (None, true));
    // Spectating: no player at all.
    let mut watching = s.clone();
    watching.player = 255;
    let f = st.ingest(&watching.lap_data(), 0).unwrap();
    assert_eq!(f.player_car_idx, None);
    assert!(f.cars.iter().all(|c| !c.is_player));
}

#[test]
fn small_conversions() {
    assert_eq!(
        (1..=18).map(session_kind).collect::<Vec<_>>(),
        [
            [SessionKind::Practice; 4].as_slice(),
            &[SessionKind::Qualify; 10],
            &[SessionKind::Race; 3],
            &[SessionKind::Other],
        ]
        .concat()
    );
    assert_eq!(session_kind(0), SessionKind::Other);
    assert_eq!(
        [-1, 0, 1, 2, 3, 4].map(fia_flag),
        [
            None,
            None,
            Some(Flag::Green),
            Some(Flag::Blue),
            Some(Flag::Yellow),
            None
        ]
    );
    assert_eq!(ms(Some(0.0)), None);
    assert_eq!(ms(Some(1500.0)), Some(1.5));
    assert_eq!(split(Some(500.0), Some(1.0)), Some(60.5));
    assert_eq!(split(Some(0.0), Some(0.0)), None);
    assert_eq!(split(None, Some(1.0)), None);
    assert_eq!(lap_pct(0.0, 100.0), Some(0.0));
    assert_eq!(lap_pct(100.0, 100.0), Some(1.0));
    assert_eq!(lap_pct(-25.0, 100.0), Some(0.75));
    assert_eq!(lap_pct(-150.0, 100.0), None);
    assert_eq!(lap_pct(150.0, 100.0), None);
    let w = |code: u8| {
        let mut x = Writer::new(&crate::layout::SESSION);
        x.set("weather", f64::from(code));
        let b = x.bytes.clone();
        let v = weather(View::new(&crate::layout::SESSION, &b));
        (v.wetness, v.skies)
    };
    assert_eq!(w(0), (Some(Wetness::Dry), Some("clear".into())));
    assert_eq!(w(2), (Some(Wetness::Dry), Some("overcast".into())));
    assert_eq!(w(3), (Some(Wetness::LightlyWet), Some("overcast".into())));
    assert_eq!(w(4), (Some(Wetness::VeryWet), Some("overcast".into())));
    assert_eq!(w(5), (Some(Wetness::ExtremelyWet), Some("overcast".into())));
    assert_eq!(w(6), (None, None));
}

#[test]
fn hurt_cars_and_off_track() {
    use crate::layout::{CAR_DAMAGE, CAR_TELEMETRY, DAMAGE, TELEMETRY};
    let mut st = State::default();
    let s = field();
    run(&mut st, &s);
    let mut d = Writer::new(&DAMAGE);
    d.set("frontLeftWingDamage", 10.0)
        .set("frontRightWingDamage", 40.0)
        .set("rearWingDamage", 5.0)
        .set("floorDamage", 20.0)
        .set("diffuserDamage", 30.0)
        .set("engineDamage", 15.0)
        .set_all("brakesDamage", &[1.0, 2.0, 3.0, 4.0])
        .set("engineBlown", 1.0);
    let mut all = Writer::new(&CAR_DAMAGE);
    all.sub("carDamageData", 0, &d);
    st.ingest(&packet(id::CAR_DAMAGE, s.uid, 0.0, 0, &all.bytes), 0);
    let mut t = Writer::new(&TELEMETRY);
    t.set_all("surfaceType", &[7.0, 4.0, 6.0, 0.0])
        .set("clutch", 100.0)
        .set("drs", 1.0);
    let mut tel = Writer::new(&CAR_TELEMETRY);
    tel.sub("carTelemetryData", 0, &t);
    let mut t2 = Writer::new(&TELEMETRY);
    t2.set_all("surfaceType", &[7.0, 7.0, 0.0, 1.0]);
    tel.sub("carTelemetryData", 1, &t2);
    st.ingest(&packet(id::CAR_TELEMETRY, s.uid, 0.0, 0, &tel.bytes), 0);
    let f = st.ingest(&s.lap_data(), 0).unwrap();
    assert_eq!(f.player_car().unwrap().surface, TrackSurface::OffTrack);
    assert_eq!(f.car(1).unwrap().surface, TrackSurface::OnTrack, "two out");
    let p = f.player.unwrap();
    let dm = p.car.damage.unwrap();
    assert_eq!(dm.front, Some(0.4));
    assert_eq!(dm.rear, Some(0.05));
    assert_eq!(dm.aero, Some(0.3));
    assert_eq!(dm.engine, Some(0.15));
    assert_eq!(dm.brakes, [Some(0.03), Some(0.04), Some(0.01), Some(0.02)]);
    assert_eq!(p.car.warnings, [Warning::Engine]);
    assert_eq!(p.car.clutch, Some(0.0));
    assert_eq!(p.car.drs_active, Some(true));
    // No tyre temperatures or pressures: none, not zero.
    assert_eq!(p.car.tyres.lf.temp_c, [None, None, None]);
    assert_eq!(p.car.tyres.lf.hot_kpa, None);
    assert_eq!(p.water_temp_c, None);
}

/// `packet` with car `i`'s slot of `array` edited.
fn edit_car(
    packet_bytes: &[u8],
    all: &'static Layout,
    one: &'static Layout,
    array: &str,
    i: usize,
    edit: impl Fn(&mut Writer),
) -> Vec<u8> {
    let (head, body) = packet_bytes.split_at(29);
    let mut w = Writer::new(all);
    w.bytes.copy_from_slice(body);
    let mut c = Writer::new(one);
    c.bytes
        .copy_from_slice(&View::new(all, body).bytes(array).unwrap()[i * one.size..][..one.size]);
    edit(&mut c);
    w.sub(array, i, &c);
    [head, &w.bytes].concat()
}

/// The session packet, edited.
fn edit_session(s: &Session, edit: impl Fn(&mut Writer)) -> Vec<u8> {
    let p = s.session();
    let (head, body) = p.split_at(29);
    let mut w = Writer::new(&crate::layout::SESSION);
    w.bytes.copy_from_slice(body);
    edit(&mut w);
    [head, &w.bytes].concat()
}

#[test]
fn zero_means_not_known() {
    use crate::layout::{CAR_STATUS, CAR_TELEMETRY, PARTICIPANT, PARTICIPANTS, STATUS, TELEMETRY};
    let s = field();
    let session = |edit: &dyn Fn(&mut Writer)| {
        let mut st = State::default();
        run(&mut st, &s);
        st.ingest(&edit_session(&s, edit), 0);
        st.ingest(&s.lap_data(), 0).unwrap()
    };
    let f = session(&|w| {
        w.set("trackLength", 0.0)
            .set("totalLaps", 0.0)
            .set("sessionDuration", 0.0)
            .set("pitSpeedLimit", 0.0);
    });
    assert_eq!(f.session.track.as_ref().unwrap().length_m, None);
    assert_eq!(f.car(0).unwrap().lap_dist_pct, None);
    assert_eq!(
        (f.session.laps_total, f.session.laps_remaining),
        (None, None)
    );
    assert_eq!(f.session.time_total_s, None);
    assert_eq!(f.player.unwrap().car.pit.speed_limit_mps, None);

    // The pit window needs both laps.
    let window = |ideal: f64, latest: f64| {
        session(&|w| {
            w.set("pitStopWindowIdealLap", ideal)
                .set("pitStopWindowLatestLap", latest);
        })
        .player
        .unwrap()
        .car
        .pit
        .window
    };
    assert_eq!(
        window(20.0, 25.0),
        Some(PitWindow {
            from: 20.0,
            to: 25.0,
            unit: WindowUnit::Lap
        })
    );
    assert_eq!(window(0.0, 25.0), None);
    assert_eq!(window(20.0, 0.0), None);

    // Sector lines on the start line, at the end or out of order are none.
    let sectors = |s2: f64, s3: f64| {
        session(&|w| {
            w.set("sector2LapDistanceStart", s2)
                .set("sector3LapDistanceStart", s3);
        })
        .session
        .track
        .unwrap()
        .sectors
    };
    assert_eq!(
        sectors(1900.0, 3900.0),
        [0.0, 1900.0 / 5807.0, 3900.0 / 5807.0]
    );
    for (s2, s3) in [
        (0.0, 3900.0),
        (1900.0, 5807.0),
        (1900.0, 1900.0),
        (3900.0, 1900.0),
    ] {
        assert!(sectors(s2, s3).is_empty(), "{s2} {s3}");
    }

    // A yellow in any marshal zone, only a yellow.
    let zones = |flags: [i8; 2]| {
        session(&|w| {
            w.set("numMarshalZones", 2.0);
            let mut b = [0u8; 10];
            b[4] = flags[0] as u8;
            b[9] = flags[1] as u8;
            w.raw("marshalZones", &b);
        })
        .session
        .flags
    };
    assert_eq!(zones([0, 3]), [Flag::Yellow]);
    assert!(zones([1, 2]).is_empty());

    // The player's lap and place unknown; Katherine without a number.
    let mut st = State::default();
    run(&mut st, &s);
    let parts = edit_car(
        &s.participants(),
        &PARTICIPANTS,
        &PARTICIPANT,
        "participants",
        2,
        |p| {
            p.set("raceNumber", 0.0);
        },
    );
    st.ingest(&parts, 0);
    let status = edit_car(&s.status(), &CAR_STATUS, &STATUS, "carStatusData", 0, |c| {
        c.set("vehicleFIAFlags", 2.0).set("fuelCapacity", 0.0);
    });
    st.ingest(&status, 0);
    let tel = edit_car(
        &s.telemetry(),
        &CAR_TELEMETRY,
        &TELEMETRY,
        "carTelemetryData",
        0,
        |t| {
            t.set_all("tyresPressure", &[0.0; 4]).set("clutch", 50.0);
        },
    );
    st.ingest(&tel, 0);
    let f = st
        .ingest(
            &with_player_lap(&s, |l| {
                l.set("currentLapNum", 0.0).set("carPosition", 0.0);
            }),
            0,
        )
        .unwrap();
    let me = f.player_car().unwrap();
    assert_eq!((me.lap, me.laps_completed, me.position), (None, None, None));
    assert_eq!(me.extra.flags, [Flag::Blue]);
    assert_eq!(f.car(2).unwrap().number, "2", "the slot instead");
    let p = f.player.unwrap();
    assert_eq!(p.fuel_capacity_l, None);
    assert_eq!(p.car.clutch, Some(0.5));
    assert_eq!(p.car.wheels.unwrap().lf.pressure_kpa, None);
}

#[test]
fn the_last_lap_is_the_last_timed_one() {
    let mut s = field();
    // Lap 2 has no time (yet): the sectors are lap 1's.
    s.cars[0].laps_ms = vec![92_000, 0];
    let mut st = State::default();
    let f = run(&mut st, &s).unwrap();
    assert_eq!(
        f.player_car().unwrap().extra.sector_s,
        [Some(30.666), Some(30.666), Some(30.668)]
    );
}

#[test]
fn laps_left_count_from_the_leader() {
    let mut s = field();
    // Ada, in second, is two laps further on than Grace, who leads.
    s.cars[0].lap = 5;
    let mut st = State::default();
    let f = run(&mut st, &s).unwrap();
    assert_eq!(f.session.laps_remaining, Some(8));
}
