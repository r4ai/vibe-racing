use std::f64::consts::FRAC_PI_2;

use super::*;
use crate::fake::{self, Car, Gauge, Motion, Npl, Path};
use crate::layout::{isp, tiny};

const T0: i64 = 1_000_000;

fn close(a: Option<f64>, b: f64) -> bool {
    a.is_some_and(|a| (a - b).abs() < 1e-5)
}

/// LFS with InSim: Ada (PLID 1, this computer, TC and ABS in the setup) and
/// Grace (PLID 2, online), a five-lap race at Blackwood.
fn insim_race() -> State {
    let mut st = State::default();
    st.set_insim(true);
    let mut ada = Npl::new(1, "^1Ada ^7L", "11");
    ada.ptype = 0;
    ada.setf = race::SETF_TC_ENABLE | race::SETF_ABS_ENABLE;
    let grace = Npl::new(2, "Grace^vH", "");
    for p in [
        fake::ver(),
        fake::sta(1, 5, 0, "BL1", 2),
        fake::rst(1, 5, 0, "BL1", Path::default(), 0),
        fake::ncn(1, "ada", "^1Ada ^7L"),
        ada.bytes(),
        grace.bytes(),
    ] {
        assert!(st.insim(&p, T0).is_none());
    }
    st
}

fn cars(st: &mut State, now: i64, cars: &[Car]) -> Frame {
    st.insim(&fake::mci(cars), now).expect("a frame")
}

fn two(ada: (u16, u16, u8), grace: (u16, u16, u8)) -> [Car; 2] {
    [
        Car {
            plid: 1,
            node: ada.0,
            lap: ada.1,
            position: ada.2,
            speed_mps: 50.0,
            ..Default::default()
        },
        Car {
            plid: 2,
            node: grace.0,
            lap: grace.1,
            position: grace.2,
            speed_mps: 25.0,
            ..Default::default()
        },
    ]
}

#[test]
fn packets_are_told_apart_by_size_and_header() {
    let og = Gauge::default();
    assert_eq!(classify(&og.bytes()).0, Udp::OutGauge);
    let with_id = Gauge {
        id: Some(3),
        ..Default::default()
    };
    assert_eq!(with_id.bytes().len(), 96);
    assert_eq!(classify(&with_id.bytes()).0, Udp::OutGauge);
    let plain = Motion::default();
    assert_eq!(plain.bytes().len(), 64);
    assert_eq!(classify(&plain.bytes()).0, Udp::OutSim);
    let plain_id = Motion {
        id: Some(1),
        ..Default::default()
    };
    assert_eq!(plain_id.bytes().len(), 68);
    assert_eq!(classify(&plain_id.bytes()).0, Udp::OutSim);
    for (opts, len) in [(0x1ff, 280), (0x1fd, 276), (0xff, 272), (0xfd, 268)] {
        let m = Motion {
            opts,
            ..Default::default()
        };
        let b = m.bytes();
        assert_eq!(b.len(), len);
        let (kind, l) = classify(&b);
        assert_eq!(kind, Udp::OutSim);
        assert_eq!(l.unwrap().size, len);
    }
    // LFST of no size read here, and anything else.
    let mut odd = b"LFST".to_vec();
    odd.resize(100, 0);
    assert_eq!(classify(&odd).0, Udp::Unknown);
    assert_eq!(classify(&[0; 50]).0, Udp::Unknown);
    let mut st = State::default();
    assert!(st.udp(&odd, T0).is_none());
    assert!(st.udp(&[0; 64], T0).is_none(), "OutSim makes no frame");
    assert!(st.extras().is_some(), "but is kept");
}

#[test]
fn outgauge_alone_makes_a_frame_of_the_dashboard() {
    let mut st = State::default();
    let g = Gauge {
        time_ms: 81_250,
        gear: 4,
        clutch: 0.25,
        brake: 0.5,
        oil_pressure: 3.5,
        ..Default::default()
    };
    let f = st.udp(&g.bytes(), T0).unwrap();
    assert_eq!(f.game, "lfs");
    assert_eq!((f.tick, f.timestamp_ms), (1, T0));
    assert_eq!(f.session.time_s, 81.25, "OutGauge's clock");
    assert_eq!(f.session.kind, SessionKind::Other);
    assert_eq!(f.session.phase, SessionPhase::Unknown);
    assert!(f.session.track.is_none() && f.weather.is_none());
    assert!(f.session.flags.is_empty());
    let p = f.player.as_ref().unwrap();
    assert!(p.on_track);
    assert_eq!(p.speed_mps, Some(50.0));
    assert_eq!(p.rpm, Some(6500.0));
    assert_eq!(p.gear, Some(3), "2 is first");
    assert_eq!((p.throttle, p.brake), (Some(1.0), Some(0.5)));
    assert_eq!(p.car.clutch, Some(0.75), "the pedal a quarter down");
    assert_eq!(p.water_temp_c, Some(90.0));
    assert_eq!(p.oil_temp_c, None, "0: not simulated");
    assert_eq!(p.car.oil_press_bar, Some(3.5));
    assert_eq!((p.fuel_l, p.fuel_capacity_l), (None, None));
    assert_eq!(p.current_lap_s, None);
    assert_eq!(p.car.pit, PitState::default());
    assert_eq!(p.car.penalty_s, None);
    assert_eq!(p.car.wheels, None);
    assert_eq!(p.car.long_accel_mps2, None);
    // One car, the player's, as OutGauge names it.
    assert_eq!(f.player_car_idx, Some(1));
    let c = f.player_car().unwrap();
    assert_eq!((c.number.as_str(), c.driver.as_str()), ("1", "Car 1"));
    assert_eq!(c.car_name.as_deref(), Some("FXR"));
    assert!(c.is_player);
    assert_eq!(c.position, None);
    assert_eq!(c.extra.speed_mps, Some(50.0));
    assert_eq!((c.extra.gear, c.extra.rpm), (Some(3), Some(6500.0)));
    assert_eq!(st.capabilities(), Capabilities::default());
    // Reverse and neutral.
    for (gear, want) in [(0, -1), (1, 0)] {
        let f = st
            .udp(
                &Gauge {
                    gear,
                    ..Default::default()
                }
                .bytes(),
                T0,
            )
            .unwrap();
        assert_eq!(f.player.unwrap().gear, Some(want));
    }
    // Nobody viewed: no player car.
    let f = st
        .udp(
            &Gauge {
                plid: 0,
                ..Default::default()
            }
            .bytes(),
            T0,
        )
        .unwrap();
    assert_eq!(f.player_car_idx, None);
    assert!(!f.cars[0].is_player);
    assert_eq!(f.cars[0].idx, 0);
    assert_eq!(f.tick, 4);
}

#[test]
fn dash_lights_the_car_has() {
    let bit = |b: u32| 1u32 << b;
    let frame = |st: &mut State, dash: u32, show: u32| {
        st.udp(
            &Gauge {
                dash,
                show,
                ..Default::default()
            }
            .bytes(),
            T0,
        )
        .unwrap()
        .player
        .unwrap()
        .car
    };
    let mut st = State::default();
    let all = bit(3) | bit(8) | bit(11) | bit(4) | bit(10);
    let c = frame(&mut st, all, all);
    assert_eq!(
        c.warnings,
        [Warning::PitLimiter, Warning::OilPressure, Warning::Engine]
    );
    // Without InSim the setup is not known: the TC and ABS lights do not
    // tell whether the aid works or is off.
    assert_eq!((c.tc_active, c.abs_active), (None, None));
    // On but not on this car's dash; on this dash but off.
    assert!(frame(&mut st, 0, all).warnings.is_empty());
    assert!(frame(&mut st, all, 0).warnings.is_empty());
    let c = frame(&mut st, bit(8), bit(8));
    assert_eq!(c.warnings, [Warning::OilPressure]);

    // With the setup: TC and ABS enabled, so the light is the aid working.
    let mut st = insim_race();
    let c = frame(&mut st, all, all);
    assert_eq!((c.tc_active, c.abs_active), (Some(true), Some(true)));
    let c = frame(&mut st, all, 0);
    assert_eq!((c.tc_active, c.abs_active), (Some(false), Some(false)));
    let c = frame(&mut st, 0, all);
    assert_eq!((c.tc_active, c.abs_active), (None, None));
    // Grace's setup has neither: her lights mean switched off.
    let c = st
        .udp(
            &Gauge {
                plid: 2,
                dash: all,
                show: all,
                ..Default::default()
            }
            .bytes(),
            T0,
        )
        .unwrap()
        .player
        .unwrap()
        .car;
    assert_eq!((c.tc_active, c.abs_active), (Some(false), Some(false)));
    // Only TC enabled.
    let mut tc = Npl::new(3, "Tc", "");
    tc.setf = race::SETF_TC_ENABLE;
    st.insim(&tc.bytes(), T0);
    let c = st
        .udp(
            &Gauge {
                plid: 3,
                dash: all,
                show: all,
                ..Default::default()
            }
            .bytes(),
            T0,
        )
        .unwrap()
        .player
        .unwrap()
        .car;
    assert_eq!((c.tc_active, c.abs_active), (Some(true), Some(false)));
}

#[test]
fn outsim_turns_the_world_into_the_car() {
    let mut st = State::default();
    // Facing world Y: forward is +Y, left is -X.
    st.udp(
        &Motion {
            heading: 0.0,
            accel: [-3.0, 2.0, 9.0],
            vel: [1.0, 40.0, 0.0],
            ang_vel: [0.0, 0.0, 0.5],
            ..Default::default()
        }
        .bytes(),
        T0,
    );
    let f = st.udp(&Gauge::default().bytes(), T0).unwrap();
    let c = &f.player.as_ref().unwrap().car;
    assert!(close(c.long_accel_mps2, 2.0), "{c:?}");
    assert!(close(c.lat_accel_mps2, 3.0));
    assert!(close(c.velocity_x_mps, 40.0));
    assert!(close(c.velocity_y_mps, -1.0));
    assert_eq!(c.yaw_rate_rps, Some(0.5));
    assert_eq!(c.wheels, None, "the plain packet has none");
    // A quarter turn anticlockwise: forward is -X, left is -Y.
    st.udp(
        &Motion {
            heading: FRAC_PI_2,
            accel: [-1.0, -4.0, 0.0],
            vel: [-30.0, 2.0, 0.0],
            ..Default::default()
        }
        .bytes(),
        T0,
    );
    let f = st.udp(&Gauge::default().bytes(), T0).unwrap();
    let c = &f.player.as_ref().unwrap().car;
    assert!(close(c.long_accel_mps2, 1.0), "{c:?}");
    assert!(close(c.lat_accel_mps2, 4.0));
    assert!(close(c.velocity_x_mps, 30.0));
    assert!(close(c.velocity_y_mps, -2.0));
    // OutGauge's speed and inputs win over OutSim's.
    let p = f.player.unwrap();
    assert_eq!((p.speed_mps, p.throttle), (Some(50.0), Some(1.0)));
}

#[test]
fn outsim_wheels_in_the_frames_order() {
    let mut st = State::default();
    st.udp(
        &Motion {
            opts: 0x1ff,
            ..Default::default()
        }
        .bytes(),
        T0,
    );
    let f = st.udp(&Gauge::default().bytes(), T0).unwrap();
    let w = f.player.unwrap().car.wheels.unwrap();
    // RL, RR, FL, FR in → LF, RF, LR, RR out.
    let load = [w.lf.load_n, w.rf.load_n, w.lr.load_n, w.rr.load_n];
    assert_eq!(load, [3200.0, 3300.0, 3000.0, 3100.0].map(Some));
    let travel = [w.lf.travel_m, w.rf.travel_m, w.lr.travel_m, w.rr.travel_m];
    let want = [0.03f32, 0.04, 0.01, 0.02].map(|v| Some(f64::from(v)));
    assert_eq!(travel, want);
    // Without the wheels block (0xff has them; 0x7f would not be read).
    let ch = st.extras().unwrap().channels;
    let get = |n: &str| ch.iter().find(|c| c.name == n).map(|c| c.value.clone());
    assert_eq!(get("os.ID"), Some(json!(7)));
    assert_eq!(get("os.CurrentLapDist"), Some(json!(123.0)));
    assert_eq!(get("os.Wheels[0].AirTemp"), Some(json!(60)));
    assert_eq!(get("os.Header"), Some(json!("LFST")));
}

#[test]
fn outsim_without_outgauge_fills_in_from_insim_frames() {
    let mut st = insim_race();
    st.udp(
        &Motion {
            opts: 0x1fd,
            vel: [3.0, 4.0, 12.0],
            gear: 1,
            clutch: 0.25,
            ..Default::default()
        }
        .bytes(),
        T0,
    );
    let f = cars(&mut st, T0, &two((110, 1, 2), (120, 1, 1)));
    let p = f.player.unwrap();
    assert_eq!(p.speed_mps, Some(13.0));
    assert_eq!(p.gear, Some(0), "neutral");
    assert!(close(p.rpm, 600.0 * 60.0 / std::f64::consts::TAU));
    assert_eq!((p.throttle, p.brake), (Some(0.5), Some(0.25)));
    assert_eq!(p.car.clutch, Some(0.75));
    assert_eq!(p.water_temp_c, None);
    // Stale motion is the car's no more.
    let f = cars(&mut st, T0 + STALE_MS, &two((110, 1, 2), (120, 1, 1)));
    assert!(f.player.is_some());
    let f = cars(&mut st, T0 + STALE_MS + 1, &two((110, 1, 2), (120, 1, 1)));
    let p = f.player.unwrap();
    assert_eq!((p.gear, p.rpm, p.car.clutch), (None, None, None));
    assert_eq!(p.speed_mps, Some(50.0), "InSim's");
}

#[test]
fn stale_outgauge_is_dropped() {
    let mut st = insim_race();
    st.udp(&Gauge::default().bytes(), T0);
    // OutGauge is fresh: InSim makes no frame.
    assert!(
        st.insim(&fake::mci(&two((1, 1, 1), (2, 1, 2))), T0 + OG_QUIET_MS)
            .is_none()
    );
    let f = cars(&mut st, T0 + OG_QUIET_MS + 1, &two((1, 1, 1), (2, 1, 2)));
    assert_eq!(f.player.unwrap().speed_mps, Some(50.0));
    let f = cars(&mut st, T0 + STALE_MS, &two((1, 1, 1), (2, 1, 2)));
    assert!(f.player.is_some());
    let f = cars(&mut st, T0 + STALE_MS + 1, &two((1, 1, 1), (2, 1, 2)));
    let p = f.player.as_ref().unwrap();
    assert_eq!(
        (p.rpm, p.gear, p.throttle),
        (None, None, None),
        "no dashboard"
    );
    // Then the player is the one human on this computer.
    assert_eq!(f.player_car_idx, Some(1));
}

#[test]
fn every_car_from_insim() {
    let mut st = insim_race();
    assert_eq!(st.capabilities(), {
        let mut c = Capabilities::ALL;
        c.fuel = false;
        c.incidents = false;
        c
    });
    let f = cars(&mut st, T0, &two((110, 2, 2), (5, 3, 1)));
    assert_eq!(f.cars.len(), 2);
    assert_eq!(f.player_car_idx, Some(1), "the one human here");
    let ada = f.car(1).unwrap();
    assert_eq!(ada.driver, "Ada L");
    assert_eq!(ada.number, "11", "the plate");
    assert_eq!(ada.car_name.as_deref(), Some("FXR"));
    assert_eq!(ada.extra.tyre_compound.as_deref(), Some("R2"));
    assert!(ada.is_player);
    assert_eq!((ada.position, ada.class_position), (Some(2), Some(2)));
    assert_eq!((ada.lap, ada.laps_completed), (Some(2), Some(1)));
    assert_eq!(ada.lap_dist_pct, Some(0.25), "node 110, finish 10, of 400");
    assert_eq!(ada.extra.speed_mps, Some(50.0));
    assert_eq!(ada.surface, TrackSurface::OnTrack);
    assert!(!ada.on_pit_road);
    let grace = f.car(2).unwrap();
    assert_eq!(grace.driver, "Grace|H");
    assert_eq!(grace.number, "2", "no plate: the PLID");
    assert!(!grace.is_player);
    assert_eq!(grace.lap_dist_pct, Some(0.9875), "before the line");
    assert_eq!(grace.extra.speed_mps, Some(25.0));
    // The session.
    let s = &f.session;
    assert_eq!(s.kind, SessionKind::Race);
    assert_eq!(s.phase, SessionPhase::Racing);
    assert_eq!(s.laps_total, Some(5));
    assert_eq!(s.laps_remaining, Some(3), "the leader has done two");
    let t = s.track.as_ref().unwrap();
    assert_eq!(
        (t.name.as_str(), t.config.as_deref()),
        ("Blackwood", Some("1"))
    );
    assert_eq!(t.length_m, None);
    assert_eq!(t.sectors, [0.0, 0.25, 0.5, 0.75]);
    let w = f.weather.unwrap();
    assert_eq!(w.wetness, Some(Wetness::Dry));
    assert_eq!(w.precipitation, Some(0.0));
    assert_eq!(w.wind_mps, None);
    // No OutGauge, no OutSim: of the player's car only what InSim knows.
    let p = f.player.as_ref().unwrap();
    assert!(p.on_track);
    assert_eq!(p.speed_mps, Some(50.0), "from the car's MCI");
    assert_eq!((p.rpm, p.gear, p.throttle), (None, None, None));
    assert_eq!(p.car.pit.in_stall, Some(false));
    assert_eq!(p.car.penalty_s, Some(0.0));
    assert!(p.car.wheels.is_none() && p.car.warnings.is_empty());
    st.insim(&fake::pen(1, 0, penalty::DT, 4), T0);
    let f = cars(&mut st, T0, &two((110, 2, 2), (5, 3, 1)));
    let pen = f.player.unwrap().car.pit.penalty.unwrap();
    assert_eq!(pen.kind, PenaltyKind::DriveThrough);
    // Two humans here: the viewed car is the player's.
    let mut also = Npl::new(3, "Local", "");
    also.ptype = 0;
    st.insim(&also.bytes(), T0);
    let f = cars(&mut st, T0, &two((110, 2, 2), (5, 3, 1)));
    assert_eq!(f.player_car_idx, Some(2), "STA ViewPLID");
    // An AI on this computer is not the player.
    let mut ai = Npl::new(3, "AI 1", "");
    ai.ptype = 2;
    st.insim(&ai.bytes(), T0);
    let f = cars(&mut st, T0, &two((110, 2, 2), (5, 3, 1)));
    assert_eq!(f.player_car_idx, Some(1));
}

#[test]
fn a_closed_insim_no_longer_speaks_for_the_race() {
    let mut st = insim_race();
    assert_eq!(
        cars(&mut st, T0, &two((110, 2, 2), (5, 3, 1))).cars.len(),
        2
    );
    let og = Gauge::default().bytes();
    assert_eq!(st.udp(&og, T0 + 10).unwrap().cars.len(), 2);
    st.set_insim(false);
    let f = st.udp(&og, T0 + 20).unwrap();
    assert!(f.cars.len() <= 1, "{:?}", f.cars);
    assert!(f.session.track.is_none());
    // Open again: what it tells now, not what the last one did.
    st.set_insim(true);
    let f = st.udp(&og, T0 + 30).unwrap();
    assert!(f.car(2).is_none(), "Grace is not told yet");
    assert!(f.session.track.is_none());
}

#[test]
fn players_come_and_go() {
    let mut st = insim_race();
    // A join request (NumP 0) is not a player.
    let mut req = Npl::new(9, "Wants in", "").bytes();
    req[73] = 0;
    st.insim(&req, T0);
    assert!(!st.race.players.contains_key(&9));
    // To the garage: out of the world until it leaves the pits again.
    st.insim(&fake::tiny(isp::PLP, 0, 2), T0);
    let f = cars(&mut st, T0, &two((110, 2, 2), (5, 3, 1)));
    assert_eq!(f.car(2).unwrap().surface, TrackSurface::NotInWorld);
    st.insim(&Npl::new(2, "Grace", "").bytes(), T0);
    let f = cars(&mut st, T0, &two((110, 2, 2), (5, 3, 1)));
    assert_eq!(f.car(2).unwrap().surface, TrackSurface::OnTrack);
    // Renamed through her connection, then a driver swap.
    st.insim(
        &fake::insim(
            isp::CPR,
            &layout::CPR,
            &[("UCID", 2.0)],
            &[("PName", "^3Grace H"), ("Plate", "GH")],
        ),
        T0,
    );
    let f = cars(&mut st, T0, &two((110, 2, 2), (5, 3, 1)));
    assert_eq!(
        (
            f.car(2).unwrap().driver.as_str(),
            f.car(2).unwrap().number.as_str()
        ),
        ("Grace H", "GH")
    );
    st.insim(
        &fake::insim(
            isp::TOC,
            &layout::TOC,
            &[("PLID", 2.0), ("OldUCID", 2.0), ("NewUCID", 1.0)],
            &[],
        ),
        T0,
    );
    let f = cars(&mut st, T0, &two((110, 2, 2), (5, 3, 1)));
    assert_eq!(f.car(2).unwrap().driver, "Ada L", "connection 1's name");
    assert_eq!(st.race.players[&2].ucid, 1);
    // The connection leaves; a rename of an unknown connection changes no car.
    st.insim(
        &fake::insim(isp::CNL, &layout::CNL, &[("UCID", 1.0)], &[]),
        T0,
    );
    st.insim(
        &fake::insim(
            isp::TOC,
            &layout::TOC,
            &[("PLID", 1.0), ("NewUCID", 1.0)],
            &[],
        ),
        T0,
    );
    assert_eq!(st.race.players[&1].name, "Ada L", "no name to take");
    st.insim(
        &fake::insim(isp::CPR, &layout::CPR, &[("UCID", 7.0)], &[("PName", "X")]),
        T0,
    );
    assert_eq!(st.race.players[&1].name, "Ada L");
    // Leaves the race; everyone is cleared.
    st.insim(&fake::tiny(isp::PLL, 0, 2), T0);
    assert_eq!(st.race.players.keys().copied().collect::<Vec<_>>(), [1]);
    st.insim(&fake::tiny(isp::TINY, 0, tiny::CLR), T0);
    assert!(st.race.players.is_empty());
    // Positions of players not known are passed over.
    let f = cars(&mut st, T0, &two((110, 2, 2), (5, 3, 1)));
    assert!(f.cars.is_empty());
}

#[test]
fn sessions_and_their_lengths() {
    let kind = |sta: Option<Vec<u8>>, rst: Option<Vec<u8>>| {
        let mut r = Race::default();
        for p in sta.into_iter().chain(rst) {
            r.ingest(&p, T0);
        }
        (r.kind(), r.laps_total(), r.time_total_s())
    };
    let rst = |laps, mins| Some(fake::rst(1, laps, mins, "SO1", Path::default(), 0));
    assert_eq!(kind(None, None), (SessionKind::Other, None, None));
    assert_eq!(kind(None, rst(0, 0)), (SessionKind::Practice, None, None));
    assert_eq!(
        kind(None, rst(0, 20)),
        (SessionKind::Qualify, None, Some(1200.0))
    );
    assert_eq!(kind(None, rst(5, 0)), (SessionKind::Race, Some(5), None));
    assert_eq!(kind(None, rst(99, 0)), (SessionKind::Race, Some(99), None));
    assert_eq!(
        kind(None, rst(100, 0)),
        (SessionKind::Race, Some(100), None)
    );
    assert_eq!(
        kind(None, rst(150, 0)),
        (SessionKind::Race, Some(600), None)
    );
    assert_eq!(
        kind(None, rst(190, 0)),
        (SessionKind::Race, Some(1000), None)
    );
    assert_eq!(
        kind(None, rst(191, 0)),
        (SessionKind::Race, None, Some(3600.0))
    );
    assert_eq!(
        kind(None, rst(238, 0)),
        (SessionKind::Race, None, Some(48.0 * 3600.0))
    );
    assert_eq!(kind(None, rst(239, 0)), (SessionKind::Race, None, None));
    // Qualifying under way before a race: its minutes, not the race's length.
    let quali = |laps| Some(fake::sta(2, laps, 15, "SO1", 2));
    assert_eq!(
        kind(quali(5), rst(5, 15)),
        (SessionKind::Qualify, Some(5), Some(900.0))
    );
    assert_eq!(
        kind(quali(191), rst(191, 15)),
        (SessionKind::Qualify, None, Some(900.0))
    );
    assert_eq!(
        kind(Some(fake::sta(2, 5, 0, "SO1", 2)), rst(5, 0)),
        (SessionKind::Qualify, Some(5), None)
    );
    assert_eq!(kind(None, rst(255, 0)), (SessionKind::Other, None, None));
    // From the state when no race start was seen; qualifying says so.
    assert_eq!(
        kind(Some(fake::sta(1, 3, 0, "SO1", 0)), None),
        (SessionKind::Race, Some(3), None)
    );
    assert_eq!(
        kind(Some(fake::sta(2, 0, 15, "SO1", 0)), rst(0, 15)),
        (SessionKind::Qualify, None, Some(900.0))
    );
    assert_eq!(
        kind(Some(fake::sta(2, 7, 0, "SO1", 0)), None).0,
        SessionKind::Qualify
    );
}

#[test]
fn race_clock_and_what_is_left() {
    let mut st = State::default();
    st.set_insim(true);
    st.insim(&fake::rst(0, 0, 20, "AS3", Path::default(), 0), T0);
    st.insim(&Npl::new(1, "Q", "").bytes(), T0);
    // The start sets the clock to 0.
    let f = cars(
        &mut st,
        T0 + 1500,
        &[Car {
            plid: 1,
            ..Default::default()
        }],
    );
    assert_eq!(f.session.time_s, 1.5);
    st.insim(&fake::rtp(600_000), T0 + 2000);
    let f = cars(
        &mut st,
        T0 + 2250,
        &[Car {
            plid: 1,
            ..Default::default()
        }],
    );
    assert_eq!(f.session.time_s, 600.25);
    assert_eq!(f.session.time_total_s, Some(1200.0));
    assert_eq!(f.session.time_remaining_s, Some(599.75));
    assert_eq!(f.session.kind, SessionKind::Qualify);
    assert_eq!(f.session.laps_total, None, "only races count laps");
    assert_eq!(f.car(1).unwrap().gap_to_leader_s, None);
    assert_eq!(f.session.phase, SessionPhase::Unknown, "no state yet");
    // A wall clock behind the reply does not run the clock back.
    let f = cars(
        &mut st,
        T0,
        &[Car {
            plid: 1,
            ..Default::default()
        }],
    );
    assert_eq!(f.session.time_s, 600.0);
    // Past the end: nothing left, not less.
    st.insim(&fake::rtp(1_300_000), T0);
    let f = cars(
        &mut st,
        T0,
        &[Car {
            plid: 1,
            ..Default::default()
        }],
    );
    assert_eq!(f.session.time_remaining_s, Some(0.0));
    // Other SMALL packets are not the clock.
    let mut other = fake::rtp(5);
    other[3] = 1;
    st.insim(&other, T0);
    assert_eq!(st.race.time_s(T0), Some(1300.0));
}

#[test]
fn a_new_start_is_a_new_session() {
    let mut st = insim_race();
    assert_eq!(st.race.session_num, 0);
    st.insim(&fake::lap(1, 90_000, 90_000, 1, 0, 0), T0);
    st.insim(&fake::flg(1, true, 1), T0);
    // The reply to our request is not a start.
    st.insim(&fake::rst(1, 5, 0, "BL1", Path::default(), 0), T0);
    assert_eq!(st.race.session_num, 0);
    assert_eq!(st.race.players[&1].laps_done, Some(1));
    st.insim(&fake::rst(0, 5, 0, "BL1", Path::default(), 0), T0);
    assert_eq!(st.race.session_num, 1);
    let ada = &st.race.players[&1];
    assert_eq!(
        (ada.laps_done, ada.last_lap_ms, ada.blue),
        (None, None, false)
    );
    assert_eq!(ada.name, "Ada L", "the driver stays");
    assert_eq!(ada.setf, race::SETF_TC_ENABLE | race::SETF_ABS_ENABLE);
    // The first start seen leaves the number alone.
    let mut r = Race::default();
    r.ingest(&fake::rst(0, 5, 0, "BL1", Path::default(), 0), T0);
    assert_eq!(r.session_num, 0);
}

#[test]
fn laps_sectors_and_bests() {
    let mut st = insim_race();
    for p in [
        fake::spx(1, 1, 30_000, 30_000),
        fake::spx(1, 2, 61_000, 61_000),
        fake::spx(1, 3, 80_000, 80_000),
        fake::lap(1, 92_000, 92_000, 1, 0, 0),
    ] {
        st.insim(&p, T0);
    }
    let f = cars(&mut st, T0 + 1000, &two((20, 2, 1), (5, 1, 2)));
    let ada = f.car(1).unwrap();
    assert_eq!(ada.last_lap_s, Some(92.0));
    assert_eq!(ada.best_lap_s, Some(92.0));
    assert_eq!(ada.extra.best_lap_num, Some(1));
    let s = |v: [f64; 4]| v.map(Some).to_vec();
    assert_eq!(ada.extra.sector_s, s([30.0, 31.0, 19.0, 12.0]));
    assert_eq!(ada.extra.best_sector_s, s([30.0, 31.0, 19.0, 12.0]));
    assert_eq!(ada.laps_completed, Some(1));
    // A slower lap with a faster first sector; the second split missed.
    for p in [
        fake::spx(1, 1, 28_000, 120_000),
        fake::spx(1, 3, 79_000, 171_000),
        fake::lap(1, 93_000, 185_000, 2, 0, 0),
    ] {
        st.insim(&p, T0);
    }
    let f = cars(&mut st, T0 + 1000, &two((20, 3, 1), (5, 1, 2)));
    let ada = f.car(1).unwrap();
    assert_eq!(ada.last_lap_s, Some(93.0));
    assert_eq!(ada.best_lap_s, Some(92.0));
    assert_eq!(ada.extra.best_lap_num, Some(1));
    assert_eq!(
        ada.extra.sector_s,
        [Some(28.0), None, None, Some(14.0)],
        "no second split: neither sector 2 nor 3"
    );
    assert_eq!(ada.extra.best_sector_s, s([28.0, 31.0, 19.0, 12.0]));
    // A faster lap is the best and its number.
    st.insim(&fake::lap(1, 91_000, 276_000, 3, 0, 0), T0);
    let ada = &st.race.players[&1];
    assert_eq!((ada.best_lap_ms, ada.best_lap_num), (Some(91_000), Some(3)));
    assert_eq!(ada.sector_s[3], None, "no split this lap");
    // A lap of no time (0) is no time; splits beyond 3 are not read.
    st.insim(&fake::lap(1, 0, 300_000, 4, 0, 0), T0);
    st.insim(&fake::spx(1, 4, 1000, 301_000), T0);
    st.insim(&fake::spx(1, 0, 1000, 301_000), T0);
    let ada = &st.race.players[&1];
    assert_eq!((ada.last_lap_ms, ada.laps_done), (None, Some(4)));
    assert!(ada.split_ms.is_empty());
    assert_eq!(ada.best_lap_ms, Some(91_000));
}

#[test]
fn sectors_without_standard_timing() {
    // No splits: one sector, the lap.
    let mut st = State::default();
    let path = Path {
        timing: 0x40,
        ..Default::default()
    };
    st.insim(&fake::rst(0, 5, 0, "BL1", path, 0), T0);
    st.insim(&Npl::new(1, "A", "").bytes(), T0);
    st.insim(&fake::lap(1, 60_000, 60_000, 1, 0, 0), T0);
    assert_eq!(st.race.players[&1].sector_s, [Some(60.0)]);
    assert!(st.race.sectors().is_empty(), "no split lines");
    // Two splits.
    let two = Path {
        timing: 0x42,
        ..Default::default()
    };
    st.insim(&fake::rst(0, 5, 0, "BL1", two, 0), T0);
    assert_eq!(st.race.sectors(), [0.0, 0.25, 0.5]);
    st.insim(&fake::spx(1, 1, 20_000, 20_000), T0);
    st.insim(&fake::spx(1, 2, 45_000, 45_000), T0);
    st.insim(&fake::lap(1, 70_000, 70_000, 1, 0, 0), T0);
    assert_eq!(
        st.race.players[&1].sector_s,
        [Some(20.0), Some(25.0), Some(25.0)]
    );
    // Custom timing (user checkpoints): splits from what comes.
    let custom = Path {
        timing: 0x81,
        ..Default::default()
    };
    st.insim(&fake::rst(0, 5, 0, "BL1", custom, 0), T0);
    assert_eq!(st.race.splits(), None);
    assert!(st.race.sectors().is_empty());
    st.insim(&fake::spx(1, 1, 33_000, 33_000), T0);
    st.insim(&fake::lap(1, 80_000, 80_000, 1, 0, 0), T0);
    assert_eq!(st.race.players[&1].sector_s, [Some(33.0), Some(47.0)]);
    // Split lines out of order or past the path: no sectors.
    let bad = Path {
        splits: [210, 110, 310],
        ..Default::default()
    };
    st.insim(&fake::rst(0, 5, 0, "BL1", bad, 0), T0);
    assert!(st.race.sectors().is_empty());
    let past = Path {
        splits: [110, 210, 900],
        ..Default::default()
    };
    st.insim(&fake::rst(0, 5, 0, "BL1", past, 0), T0);
    assert!(st.race.sectors().is_empty());
    let on_line = Path {
        splits: [10, 210, 310],
        ..Default::default()
    };
    st.insim(&fake::rst(0, 5, 0, "BL1", on_line, 0), T0);
    assert!(st.race.sectors().is_empty());
}

#[test]
fn node_positions_around_the_lap() {
    let mut r = Race::default();
    assert_eq!(r.lap_pct(5), None, "no path yet");
    r.ingest(&fake::rst(0, 5, 0, "BL1", Path::default(), 0), T0);
    assert_eq!(r.lap_pct(10), Some(0.0));
    assert_eq!(r.lap_pct(110), Some(0.25));
    assert_eq!(r.lap_pct(9), Some(399.0 / 400.0));
    assert_eq!(r.lap_pct(399), Some(389.0 / 400.0));
    assert_eq!(r.lap_pct(400), None, "past the last node");
    let empty = Path {
        nodes: 0,
        ..Default::default()
    };
    r.ingest(&fake::rst(0, 5, 0, "BL1", empty, 0), T0);
    assert_eq!(r.lap_pct(0), None);
}

#[test]
fn gaps_from_the_timing_lines() {
    let mut st = insim_race();
    // Grace leads. Split 1 of lap 1: Ada 1.5 s behind.
    st.insim(&fake::spx(2, 1, 30_000, 30_000), T0);
    let f = cars(&mut st, T0, &two((100, 1, 2), (120, 1, 1)));
    assert_eq!(f.car(2).unwrap().gap_to_leader_s, Some(0.0));
    assert_eq!(f.car(1).unwrap().gap_to_leader_s, None, "no line yet");
    st.insim(&fake::spx(1, 1, 31_500, 31_500), T0);
    let f = cars(&mut st, T0, &two((120, 1, 2), (200, 1, 1)));
    assert_eq!(f.car(1).unwrap().gap_to_leader_s, Some(1.5));
    // The leader crossing the line changes nothing until Ada does.
    st.insim(&fake::lap(2, 90_000, 90_000, 1, 0, 0), T0);
    let f = cars(&mut st, T0, &two((390, 1, 2), (12, 2, 1)));
    assert_eq!(f.car(1).unwrap().gap_to_leader_s, Some(1.5));
    st.insim(&fake::lap(1, 92_250, 92_250, 1, 0, 0), T0);
    let f = cars(&mut st, T0, &two((12, 2, 2), (40, 2, 1)));
    assert_eq!(f.car(1).unwrap().gap_to_leader_s, Some(2.25));
    // Split 1 of lap 2, counted from the laps done.
    st.insim(&fake::spx(2, 1, 29_000, 119_000), T0);
    st.insim(&fake::spx(1, 1, 30_000, 122_250), T0);
    assert_eq!(st.race.players[&1].crossings.get(&5), Some(&122_250));
    let f = cars(&mut st, T0, &two((120, 2, 2), (130, 2, 1)));
    assert_eq!(f.car(1).unwrap().gap_to_leader_s, Some(3.25));
    // Ada takes the lead: she is at 0, Grace behind at the line both crossed.
    st.insim(&fake::spx(2, 2, 61_000, 151_000), T0);
    st.insim(&fake::spx(1, 2, 58_000, 150_250), T0);
    let f = cars(&mut st, T0, &two((220, 2, 1), (215, 2, 2)));
    assert_eq!(f.car(1).unwrap().gap_to_leader_s, Some(0.0));
    assert_eq!(f.car(2).unwrap().gap_to_leader_s, Some(0.75));
    // Before the leader at a line: no gap (the order is about to change).
    let f = cars(&mut st, T0, &two((220, 2, 2), (215, 2, 1)));
    assert_eq!(f.car(1).unwrap().gap_to_leader_s, None);
    // No leader: no gaps.
    let f = cars(&mut st, T0, &two((220, 2, 0), (215, 2, 0)));
    assert_eq!(f.car(1).unwrap().position, None);
    assert_eq!(f.car(2).unwrap().gap_to_leader_s, None);
    // Not a race: no gaps.
    st.insim(&fake::rst(1, 0, 10, "BL1", Path::default(), 0), T0);
    let f = cars(&mut st, T0, &two((220, 2, 1), (215, 2, 2)));
    assert_eq!(f.car(1).unwrap().gap_to_leader_s, None);
}

#[test]
fn old_timing_lines_are_let_go() {
    let mut st = insim_race();
    for lap in 1..=150u16 {
        let t = u32::from(lap) * 1000;
        st.insim(&fake::lap(1, 1000, t, lap, 0, 0), T0);
        for k in 1..=3 {
            st.insim(&fake::spx(1, k, 250, t + 250 * u32::from(k)), T0);
        }
    }
    let c = &st.race.players[&1].crossings;
    assert_eq!(c.len(), 400);
    assert_eq!(c.last_key_value(), Some((&603, &150_750)));
    assert_eq!(c.first_key_value(), Some((&204, &51_000)));
}

#[test]
fn pit_lane_and_pit_stops() {
    let mut st = insim_race();
    st.udp(&Gauge::default().bytes(), T0);
    let frame = |st: &mut State| st.udp(&Gauge::default().bytes(), T0).unwrap();
    let f = frame(&mut st);
    let pit = &f.player.as_ref().unwrap().car.pit;
    assert_eq!(
        (pit.in_stall, pit.service_active),
        (Some(false), Some(false))
    );
    assert_eq!(pit.mandatory_done, None, "no stop required");
    st.insim(&fake::pla(1, 1), T0);
    let f = frame(&mut st);
    let me = f.player_car().unwrap();
    assert!(me.on_pit_road);
    assert_eq!(me.surface, TrackSurface::ApproachingPits);
    st.insim(&fake::pit(1, 3, 1, [2, 2, 255, 255]), T0);
    let f = frame(&mut st);
    let me = f.player_car().unwrap();
    assert_eq!(me.surface, TrackSurface::InPitStall);
    assert!(me.on_pit_road);
    assert_eq!(
        me.extra.tyre_compound.as_deref(),
        Some("R2 front, R3 rear"),
        "new rears, the fronts kept"
    );
    let p = f.player.as_ref().unwrap();
    assert_eq!(p.car.pit.in_stall, Some(true));
    assert_eq!(p.car.pit.service_active, Some(true));
    assert_eq!(p.car.tyre_compound.as_deref(), Some("R2 front, R3 rear"));
    st.insim(&fake::psf(1, 23_400), T0);
    let f = frame(&mut st);
    let me = f.player_car().unwrap();
    assert_eq!(me.surface, TrackSurface::ApproachingPits);
    assert_eq!(st.race.players[&1].last_stop_ms, Some(23_400));
    assert_eq!(st.race.players[&1].num_stops, 1);
    st.insim(&fake::pla(1, 0), T0);
    let f = frame(&mut st);
    let me = f.player_car().unwrap();
    assert!(!me.on_pit_road);
    assert_eq!(me.surface, TrackSurface::OnTrack);
    // Exiting clears a stop still open (a car reset in the box).
    st.insim(&fake::pit(1, 3, 2, [255; 4]), T0);
    st.insim(&fake::pla(1, 0), T0);
    assert!(!st.race.players[&1].in_stall);
    // A stop with no pit lane fact first still is in the pit lane.
    st.insim(&fake::pit(2, 3, 1, [255; 4]), T0);
    assert_eq!(st.race.players[&2].pit_lane, Some(1));
    // Stops of unknown players are ignored.
    st.insim(&fake::pit(9, 3, 1, [255; 4]), T0);
    st.insim(&fake::psf(9, 1), T0);
    st.insim(&fake::pla(9, 1), T0);
    assert!(!st.race.players.contains_key(&9));
}

#[test]
fn a_required_stop() {
    let mut st = insim_race();
    st.insim(&fake::rst(0, 5, 0, "BL1", Path::default(), 64), T0);
    let pit = |st: &mut State| {
        st.udp(&Gauge::default().bytes(), T0)
            .unwrap()
            .player
            .unwrap()
            .car
            .pit
    };
    assert_eq!(pit(&mut st).mandatory_done, Some(false));
    st.insim(&fake::lap(1, 90_000, 90_000, 1, 1, 0), T0);
    assert_eq!(pit(&mut st).mandatory_done, Some(true));
}

#[test]
fn penalties() {
    let mut st = insim_race();
    let car = |st: &mut State| {
        st.udp(&Gauge::default().bytes(), T0)
            .unwrap()
            .player
            .unwrap()
            .car
    };
    let c = car(&mut st);
    assert_eq!((c.pit.planned, c.penalty_s), (None, Some(0.0)));
    assert_eq!(c.pit.penalty, None);
    let (dt, sg) = (Some(PenaltyKind::DriveThrough), Some(PenaltyKind::StopGo));
    for (pen, planned, kind, secs) in [
        (penalty::DT, Some("drive through"), dt, 0.0),
        (penalty::DT_VALID, Some("drive through"), dt, 0.0),
        (penalty::SG, Some("stop and go"), sg, 0.0),
        (penalty::SG_VALID, Some("stop and go"), sg, 0.0),
        (penalty::S30, None, None, 30.0),
        (penalty::S45, None, None, 45.0),
        (0, None, None, 0.0),
    ] {
        st.insim(&fake::pen(1, 0, pen, 4), T0);
        let c = car(&mut st);
        assert_eq!(c.pit.planned.as_deref(), planned, "{pen}");
        assert_eq!(c.pit.penalty.as_ref().map(|p| p.kind), kind, "{pen}");
        assert_eq!(c.penalty_s, Some(secs), "{pen}");
    }
    // The penalty also comes with each lap and split.
    st.insim(&fake::lap(1, 90_000, 90_000, 1, 0, penalty::S30), T0);
    assert_eq!(car(&mut st).penalty_s, Some(30.0));
    st.insim(
        &fake::insim(
            isp::SPX,
            &layout::SPX,
            &[
                ("PLID", 1.0),
                ("Split", 1.0),
                ("Penalty", 3.0),
                ("NumStops", 2.0),
            ],
            &[],
        ),
        T0,
    );
    assert_eq!(car(&mut st).pit.planned.as_deref(), Some("stop and go"));
    assert_eq!(st.race.players[&1].num_stops, 2);
    // Logged for the extras.
    let info = st.extras().unwrap().info.unwrap();
    let events = info["insim"]["events"].as_array().unwrap();
    assert_eq!(events.len(), 7);
    assert_eq!(events[0]["event"], "penalty");
    assert_eq!(events[0]["packet"]["NewPen"], 1);
    assert_eq!(events[0]["packet"]["Reason"], 4);
    assert!(events[0]["packet"].get("Size").is_none());
}

#[test]
fn the_log_keeps_the_latest() {
    let mut st = insim_race();
    for i in 0..40u8 {
        st.insim(&fake::tiny(isp::CRS, 0, i), T0);
    }
    let info = st.extras().unwrap().info.unwrap();
    let events = info["insim"]["events"].as_array().unwrap();
    assert_eq!(events.len(), 32);
    assert_eq!(events[0]["packet"]["PLID"], 8);
    assert_eq!(events[31]["packet"]["PLID"], 39);
    assert_eq!(events[31]["event"], "car reset");
}

#[test]
fn flags() {
    let mut st = insim_race();
    let f = cars(&mut st, T0, &two((1, 1, 2), (2, 1, 1)));
    assert!(f.session.flags.is_empty());
    // Blue to Ada (the player): hers and the session's.
    st.insim(&fake::flg(1, true, 1), T0);
    let f = cars(&mut st, T0, &two((1, 1, 2), (2, 1, 1)));
    assert_eq!(f.session.flags, [Flag::Blue]);
    assert_eq!(f.car(1).unwrap().extra.flags, [Flag::Blue]);
    assert!(f.car(2).unwrap().extra.flags.is_empty());
    // Grace causing a yellow: the session's.
    st.insim(&fake::flg(2, true, 2), T0);
    let f = cars(&mut st, T0, &two((1, 1, 2), (2, 1, 1)));
    assert_eq!(f.session.flags, [Flag::Yellow, Flag::Blue]);
    assert!(f.car(2).unwrap().extra.flags.is_empty());
    st.insim(&fake::flg(1, false, 1), T0);
    st.insim(&fake::flg(2, false, 2), T0);
    st.insim(&fake::flg(2, true, 3), T0);
    let f = cars(&mut st, T0, &two((1, 1, 2), (2, 1, 1)));
    assert!(f.session.flags.is_empty());
    // The same from the cars' info bits; a blue for Grace is hers alone.
    let mut c = two((1, 1, 2), (2, 1, 1));
    c[0].info = cci::YELLOW;
    c[1].info = cci::BLUE;
    let f = cars(&mut st, T0, &c);
    assert_eq!(f.session.flags, [Flag::Yellow]);
    assert_eq!(f.car(2).unwrap().extra.flags, [Flag::Blue]);
    c[0].info = cci::BLUE;
    c[1].info = 0;
    let f = cars(&mut st, T0, &c);
    assert_eq!(f.session.flags, [Flag::Blue]);
    // Off the path, retired.
    c[0].info = cci::OOB;
    c[1].info = cci::RETIRED;
    let f = cars(&mut st, T0, &c);
    assert_eq!(f.car(1).unwrap().surface, TrackSurface::OffTrack);
    let grace = f.car(2).unwrap();
    assert_eq!(grace.extra.retired, Some(true));
    assert_eq!(grace.extra.out_reason.as_deref(), Some("retired"));
    assert_eq!(f.car(1).unwrap().extra.retired, None);
    assert_eq!(f.car(1).unwrap().extra.out_reason, None);
    // Flags of unknown players are ignored.
    st.insim(&fake::flg(9, true, 1), T0);
}

#[test]
fn finish_results_and_the_end() {
    let mut st = insim_race();
    st.insim(&fake::reo(&[2, 1, 9]), T0);
    let f = cars(&mut st, T0, &two((1, 5, 2), (2, 6, 1)));
    assert_eq!(f.car(2).unwrap().extra.grid_position, Some(1));
    assert_eq!(f.car(1).unwrap().extra.grid_position, Some(2));
    assert_eq!(f.session.phase, SessionPhase::Racing);
    st.insim(&fake::fin(2, 450_000, 89_000, 5, 2), T0);
    let f = cars(&mut st, T0, &two((1, 5, 2), (2, 7, 1)));
    assert_eq!(f.session.phase, SessionPhase::Checkered);
    assert_eq!(f.session.flags, [Flag::Checkered]);
    assert_eq!(f.session.laps_remaining, Some(0), "never below 0");
    // Results: Ada disqualified for not pitting.
    st.insim(&fake::res(2, "^2Grace", 0, 88_500, 2), T0);
    st.insim(&fake::res(1, "Ada", 1, 91_000, 64 | 2), T0);
    st.insim(&fake::res(0, "Gone", 255, 1000, 2), T0);
    let f = cars(&mut st, T0, &two((1, 5, 2), (2, 6, 1)));
    let grace = f.car(2).unwrap();
    assert_eq!(grace.best_lap_s, Some(88.5), "the result's best");
    assert_eq!(grace.extra.out_reason, None);
    let ada = f.car(1).unwrap();
    assert_eq!(ada.best_lap_s, Some(91.0));
    assert_eq!(ada.extra.out_reason.as_deref(), Some("disqualified"));
    let info = st.extras().unwrap().info.unwrap();
    let results = info["insim"]["results"].as_array().unwrap();
    assert_eq!(results.len(), 2, "255: not in the table");
    assert_eq!(results[0]["PName"], "Grace");
    assert_eq!(results[0]["BTime"], 88_500);
    // A slower best in the result keeps the faster lap.
    st.insim(&fake::lap(1, 90_000, 90_000, 1, 0, 0), T0);
    st.insim(&fake::res(1, "Ada", 1, 95_000, 2), T0);
    assert_eq!(st.race.players[&1].best_lap_ms, Some(90_000));
    // Not a race: finishing is no chequered flag.
    st.insim(&fake::rst(1, 0, 10, "BL1", Path::default(), 0), T0);
    let f = cars(&mut st, T0, &two((1, 5, 2), (2, 6, 1)));
    assert_eq!(f.session.phase, SessionPhase::Racing);
    // Back to the setup screen.
    st.insim(&fake::tiny(isp::TINY, 0, tiny::REN), T0);
    let f = cars(&mut st, T0, &two((1, 5, 2), (2, 6, 1)));
    assert_eq!(f.session.phase, SessionPhase::CoolDown);
    // Out of the game.
    let mut menu = fake::sta(1, 5, 0, "BL1", 2);
    menu[8] = 0;
    let mut st = insim_race();
    st.insim(&menu, T0);
    let f = cars(&mut st, T0, &two((1, 5, 2), (2, 6, 1)));
    assert_eq!(f.session.phase, SessionPhase::Unknown);
    let idle = fake::sta(0, 5, 0, "BL1", 2);
    st.insim(&idle, T0);
    assert_eq!(st.race.in_game(), Some(false));
}

#[test]
fn current_lap_from_the_race_clock() {
    let mut st = insim_race();
    st.insim(&fake::rtp(100_000), T0);
    let cur = |st: &mut State, now| {
        st.udp(&Gauge::default().bytes(), now)
            .unwrap()
            .player
            .unwrap()
            .current_lap_s
    };
    assert_eq!(cur(&mut st, T0), None, "the line not crossed yet");
    // The second lap done: its line is the eighth timing line.
    st.insim(&fake::lap(1, 90_000, 92_000, 2, 0, 0), T0);
    assert_eq!(cur(&mut st, T0 + 500), Some(8.5));
    // A crossing after the clock (it lags): no time below 0.
    st.insim(&fake::lap(1, 9_000, 101_000, 3, 0, 0), T0);
    assert_eq!(cur(&mut st, T0), None);
    // Without the clock, no current lap.
    let mut st = insim_race();
    st.insim(&fake::lap(1, 90_000, 92_000, 1, 0, 0), T0);
    assert_eq!(cur(&mut st, T0), None);
}

#[test]
fn nlp_positions_make_frames_too() {
    let mut st = insim_race();
    let f = st
        .insim(&fake::nlp(&two((110, 2, 2), (300, 2, 1))), T0)
        .unwrap();
    let ada = f.car(1).unwrap();
    assert_eq!(
        (ada.position, ada.lap, ada.lap_dist_pct),
        (Some(2), Some(2), Some(0.25))
    );
    assert_eq!(ada.extra.speed_mps, None, "NLP has no speed");
    // An MCI set split over packets: only the last makes a frame.
    let mut first = fake::mci(&two((1, 1, 1), (2, 1, 2)));
    first[4 + 6] = 0;
    first[4 + 28 + 6] = 0;
    assert!(st.insim(&first, T0).is_none());
    // Truncated packets read what they hold.
    let mut short = fake::mci(&two((1, 1, 1), (2, 1, 2)));
    short.truncate(4 + 28);
    assert!(st.insim(&short, T0).is_none(), "the last car is cut off");
    let mut short = fake::nlp(&two((1, 1, 1), (2, 1, 2)));
    short.truncate(8);
    assert!(st.insim(&short, T0).is_some());
    // Unknown packet types and garbage are ignored.
    assert!(st.insim(&[1, 200, 0, 0], T0).is_none());
    assert!(st.insim(&[1], T0).is_none());
    assert!(st.insim(&[], T0).is_none());
}

#[test]
fn extras_name_everything() {
    let mut st = State::default();
    assert!(st.extras().is_none(), "nothing yet");
    st.udp(
        &Gauge {
            dash: (1 << 3) | (1 << 17),
            show: 1 << 3,
            ..Default::default()
        }
        .bytes(),
        T0,
    );
    let ex = st.extras().unwrap();
    assert!(ex.info.is_none(), "no InSim");
    let get = |n: &str| ex.channels.iter().find(|c| c.name == n);
    assert_eq!(get("og.Speed").unwrap().value, json!(50.0));
    assert_eq!(get("og.Speed").unwrap().unit, "m/s");
    assert_eq!(get("og.Car").unwrap().value, json!("FXR"));
    assert_eq!(get("og.Display1").unwrap().value, json!("Fuel 50%"));
    assert_eq!(get("og.Fuel").unwrap().value, json!(0.5));
    assert_eq!(get("og.light.pit_speed").unwrap().value, json!(true));
    assert_eq!(get("og.light.neutral").unwrap().value, json!(false));
    assert!(get("og.light.shift").is_none(), "not on this dash");
    assert!(get("og.ID").is_none(), "not sent");
    let lights = ex
        .channels
        .iter()
        .filter(|c| c.name.starts_with("og.light."))
        .count();
    assert_eq!(lights, 2);

    let mut st = insim_race();
    st.insim(&fake::rtp(1000), T0);
    let info = st.extras().unwrap().info.unwrap();
    let insim = &info["insim"];
    assert_eq!(insim["version"]["Version"], "0.8C");
    assert_eq!(insim["state"]["Track"], "BL1");
    assert_eq!(insim["race_start"]["NumNodes"], 400);
    assert_eq!(insim["connections"][0]["PName"], "Ada L");
    assert_eq!(insim["connections"][0]["UName"], "ada");
    assert_eq!(insim["players"].as_array().unwrap().len(), 2);
    assert_eq!(insim["players"][1]["PName"], "Grace|H");
    assert_eq!(insim["players"][1]["remote"], true);
    assert_eq!(insim["players"][0]["ai"], false);
    assert_eq!(insim["players"][0]["Fuel"], Value::Null, "/showfuel off");
    assert_eq!(info["weather"], json!({"Weather": 1, "Wind": 2}));
    // Players alone, before the session is told.
    let mut st = State::default();
    st.insim(&Npl::new(1, "A", "").bytes(), T0);
    let info = st.extras().unwrap().info.unwrap();
    assert_eq!(info["insim"]["players"][0]["PLID"], 1);
    assert!(info.get("weather").is_none());
}

#[test]
fn the_clock_without_the_race_time() {
    // No race time from InSim: OutSim's clock, then OutGauge's.
    let mut st = State::default();
    st.insim(&Npl::new(1, "A", "").bytes(), T0);
    st.udp(
        &Motion {
            time_ms: 2500,
            ..Default::default()
        }
        .bytes(),
        T0,
    );
    let f = st
        .insim(
            &fake::mci(&[Car {
                plid: 1,
                ..Default::default()
            }]),
            T0,
        )
        .unwrap();
    assert_eq!(f.session.time_s, 2.5);
    let f = st
        .udp(
            &Gauge {
                time_ms: 3500,
                ..Default::default()
            }
            .bytes(),
            T0,
        )
        .unwrap();
    assert_eq!(f.session.time_s, 3.5);
}

#[test]
fn each_unserved_penalty_disqualifies() {
    for (confirm, out) in [
        (2, None),
        (4, Some("disqualified")),
        (8, Some("disqualified")),
        (64, Some("disqualified")),
        (16 | 32, None),
    ] {
        let mut st = insim_race();
        st.insim(&fake::fin(2, 400_000, 80_000, 5, confirm), T0);
        let f = cars(&mut st, T0, &two((110, 5, 2), (120, 6, 1)));
        assert_eq!(
            f.car(2).unwrap().extra.out_reason.as_deref(),
            out,
            "{confirm}"
        );
    }
}

#[test]
fn a_restart_keeps_who_is_in_which_car() {
    let mut st = State::default();
    let mut kim = Npl::new(3, "Kim", "K");
    kim.ucid = 9;
    kim.ptype = 4;
    kim.flags = 8;
    kim.car = "XRT".into();
    kim.tyres = [2, 2, 3, 3];
    kim.setf = race::SETF_ABS_ENABLE;
    kim.fuel = 40;
    st.insim(&kim.bytes(), T0);
    st.insim(&fake::tiny(isp::PLP, 0, 3), T0);
    st.insim(&fake::lap(3, 80_000, 80_000, 1, 1, 0), T0);
    st.insim(&fake::rst(0, 5, 0, "BL1", Path::default(), 0), T0);
    let pl = &st.race.players[&3];
    assert_eq!((pl.ucid, pl.ptype, pl.flags), (9, 4, 8));
    assert_eq!(pl.name, "Kim");
    assert_eq!(pl.plate.as_deref(), Some("K"));
    assert_eq!(pl.car.as_deref(), Some("XRT"));
    assert_eq!(pl.tyres, [2, 2, 3, 3]);
    assert_eq!(pl.setf, race::SETF_ABS_ENABLE);
    assert_eq!(pl.fuel_pct, Some(40));
    assert!(pl.in_garage, "still in the garage");
    // The timing is gone.
    assert_eq!(
        (pl.laps_done, pl.last_lap_ms, pl.num_stops),
        (None, None, 0)
    );
}

#[test]
fn connections_leave() {
    let mut st = insim_race();
    let conns = |st: &State| {
        st.extras().unwrap().info.unwrap()["insim"]["connections"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(conns(&st), 1);
    st.insim(
        &fake::insim(isp::CNL, &layout::CNL, &[("UCID", 1.0)], &[]),
        T0,
    );
    assert_eq!(conns(&st), 0);
}

#[test]
fn bests_from_results_and_the_first_of_equal_laps() {
    let mut st = insim_race();
    st.insim(&fake::lap(2, 80_000, 80_000, 1, 0, 0), T0);
    st.insim(&fake::lap(2, 80_000, 160_000, 2, 0, 0), T0);
    let pl = &st.race.players[&2];
    assert_eq!((pl.best_lap_ms, pl.best_lap_num), (Some(80_000), Some(1)));
    // A slower best in the results changes nothing; a faster one counts.
    st.insim(&fake::res(2, "Grace", 0, 81_000, 2), T0);
    assert_eq!(st.race.players[&2].best_lap_ms, Some(80_000));
    st.insim(&fake::res(2, "Grace", 0, 79_000, 2), T0);
    assert_eq!(st.race.players[&2].best_lap_ms, Some(79_000));
}

#[test]
fn a_new_lap_keeps_the_sectors_not_yet_driven() {
    let mut st = insim_race();
    for p in [
        fake::spx(2, 1, 20_000, 20_000),
        fake::spx(2, 2, 45_000, 45_000),
        fake::spx(2, 3, 65_000, 65_000),
        fake::lap(2, 80_000, 80_000, 1, 0, 0),
    ] {
        st.insim(&p, T0);
    }
    let sectors = |st: &State| st.race.players[&2].sector_s.clone();
    assert_eq!(
        sectors(&st),
        [Some(20.0), Some(25.0), Some(20.0), Some(15.0)]
    );
    st.insim(&fake::spx(2, 1, 21_000, 101_000), T0);
    assert_eq!(
        sectors(&st),
        [Some(21.0), Some(25.0), Some(20.0), Some(15.0)]
    );
}

#[test]
fn the_state_alone_is_insim() {
    let mut st = State::default();
    st.insim(&fake::sta(1, 5, 0, "BL1", 0), T0);
    let info = st.extras().unwrap().info.unwrap();
    assert_eq!(info["insim"]["state"]["Track"], "BL1");
}
