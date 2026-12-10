use vr_core::layout::Writer;

use super::*;
use crate::layout::{Parsed, testutil};

/// A race at Spa: the leader (slot 9), the player (slot 4) in another
/// class, and a third car (slot 2) in the leader's class.
fn race() -> Writer<'static> {
    let mut w = testutil::image();
    w.set("SessionType", 2.0)
        .set("SessionPhase", 5.0)
        .set("SessionIteration", 1.0)
        .set("SessionLengthFormat", 1.0)
        .set("Player.GameSimulationTime", 600.0)
        .set("Player.GameSimulationTicks", 240_000.0)
        .set("VehicleInfo.SlotId", 4.0)
        .text("PlayerName", "Me")
        .text("TrackName", "Spa-Francorchamps")
        .text("LayoutName", "Grand Prix")
        .set("TrackId", 1850.0)
        .set("LayoutId", 1851.0)
        .set("LayoutLength", 7000.0)
        .set_all("SectorStartFactors.Sector1", &[0.0])
        .set("SectorStartFactors.Sector2", 0.25)
        .set("SectorStartFactors.Sector3", 0.75)
        .set("NumberOfLaps", 12.0)
        .set("NumCars", 3.0);
    for (i, slot, name, class, place, class_place, laps) in [
        (0, 9, "Leader", 1703, 1, 1, 5),
        (1, 4, "Me", 2922, 2, 1, 5),
        (2, 2, "Third", 1703, 3, 2, 4),
    ] {
        let d = |f: &str| format!("DriverData[{i}].{f}");
        w.text(&d("DriverInfo.Name"), name)
            .set(&d("DriverInfo.SlotId"), slot as f64)
            .set(&d("DriverInfo.CarNumber"), (slot * 11) as f64)
            .set(&d("DriverInfo.ClassId"), class as f64)
            .set(&d("Place"), place as f64)
            .set(&d("PlaceClass"), class_place as f64)
            .set(&d("CompletedLaps"), laps as f64)
            .set(&d("CurrentLapValid"), 1.0)
            .set(&d("LapDistance"), 3500.0)
            .set(&d("LapDistanceFraction"), 0.5)
            .set(&d("CarSpeed"), 60.0)
            .set(&d("FinishStatus"), 0.0);
    }
    w.set("DriverData[1].TimeDeltaFront", 1.5)
        .set("DriverData[2].TimeDeltaFront", 2.25);
    w
}

fn frame_of(w: &Writer<'_>) -> Frame {
    frame_with(w, &mut Tracker::default())
}

fn frame_with(w: &Writer<'_>, t: &mut Tracker) -> Frame {
    let Parsed::Ok(s) = Snapshot::parse(&w.bytes) else {
        panic!("not parsed")
    };
    build_frame(&s, t, 1_700_000_000_000)
}

fn car(f: &Frame, idx: usize) -> &CarState {
    f.car(idx).unwrap_or_else(|| panic!("no car {idx}"))
}

#[test]
fn session_kinds_and_phases() {
    for (v, k) in [
        (0, SessionKind::Practice),
        (1, SessionKind::Qualify),
        (2, SessionKind::Race),
        (3, SessionKind::Warmup),
        (-1, SessionKind::Other),
        (9, SessionKind::Other),
    ] {
        assert_eq!(kind(Some(v)), k, "{v}");
    }
    assert_eq!(kind(None), SessionKind::Other);
    for (v, p) in [
        (1, SessionPhase::GetInCar),
        (2, SessionPhase::Warmup),
        (3, SessionPhase::ParadeLaps),
        (4, SessionPhase::Warmup),
        (5, SessionPhase::Racing),
        (6, SessionPhase::Checkered),
        (7, SessionPhase::CoolDown),
        (-1, SessionPhase::Unknown),
        (0, SessionPhase::Unknown),
    ] {
        assert_eq!(phase(Some(v)), p, "{v}");
    }
}

#[test]
fn the_session() {
    let f = frame_of(&race());
    assert_eq!(f.game, "r3e");
    assert_eq!(f.tick, 240_000);
    assert_eq!(f.timestamp_ms, 1_700_000_000_000);
    let s = &f.session;
    assert_eq!((s.kind, s.phase), (SessionKind::Race, SessionPhase::Racing));
    assert_eq!(s.session_num, 1);
    assert_eq!(s.time_s, 600.0);
    assert_eq!(s.laps_total, Some(12));
    assert_eq!(s.laps_remaining, Some(7), "12 less the leader's 5");
    assert_eq!(s.time_remaining_s, None, "-1: lap race");
    assert_eq!(s.time_total_s, None);
    assert_eq!(s.incident_limit, None);
    assert_eq!(s.flags, []);
    let t = s.track.as_ref().unwrap();
    assert_eq!(t.name, "Spa-Francorchamps");
    assert_eq!(t.config.as_deref(), Some("Grand Prix"));
    assert_eq!(t.length_m, Some(7000.0));
    assert_eq!(t.sectors, [0.0, 0.25, 0.75]);
    assert_eq!(f.weather, None, "RaceRoom tells no weather");

    let mut w = race();
    w.set("DriverData[0].CompletedLaps", 6.0);
    assert_eq!(frame_of(&w).session.laps_remaining, Some(6), "the leader's");

    let mut w = race();
    w.set("SessionTimeDuration", 1800.0)
        .set("SessionTimeRemaining", 0.0)
        .set("MaxIncidentPoints", 25.0)
        .set("NumberOfLaps", -1.0)
        .set("SectorStartFactors.Sector3", 0.2);
    let s = frame_of(&w).session;
    assert_eq!(s.time_total_s, Some(1800.0));
    assert_eq!(s.time_remaining_s, Some(0.0), "0 left is known");
    assert_eq!(s.incident_limit, Some(25));
    assert_eq!((s.laps_total, s.laps_remaining), (None, None));
    assert!(s.track.unwrap().sectors.is_empty(), "out of order");
    w.set("NumberOfLaps", 0.0).set("MaxIncidentPoints", 0.0);
    let s = frame_of(&w).session;
    assert_eq!((s.laps_total, s.laps_remaining), (None, None), "0 laps");
    assert_eq!(s.incident_limit, None, "0: no limit");
}

#[test]
fn a_new_session_or_a_restart() {
    let mut t = Tracker::default();
    let mut w = race();
    let a = frame_with(&w, &mut t).session;
    w.set("Player.GameSimulationTime", 10.0);
    let b = frame_with(&w, &mut t).session;
    assert_eq!(b.session_num, a.session_num);
    assert_ne!(b.uid, a.uid, "restarted");
    w.set("SessionIteration", 2.0);
    let c = frame_with(&w, &mut t).session;
    assert_eq!(c.session_num, a.session_num + 1);
}

#[test]
fn every_car() {
    let f = frame_of(&race());
    assert_eq!(
        f.cars.iter().map(|c| c.idx).collect::<Vec<_>>(),
        [9, 4, 2],
        "slots, in place order"
    );
    assert_eq!(f.player_car_idx, Some(4));
    let me = car(&f, 4);
    assert!(me.is_player);
    assert_eq!(me.number, "44");
    assert_eq!(me.driver, "Me");
    assert_eq!(me.class_id, Some(2922));
    assert_eq!(me.class_name.as_deref(), Some("class 2922"));
    assert_eq!((me.position, me.class_position), (Some(2), Some(1)));
    assert_eq!((me.lap, me.laps_completed), (Some(6), Some(5)));
    assert_eq!(me.lap_dist_pct, Some(0.5));
    assert_eq!(me.surface, TrackSurface::OnTrack);
    assert_eq!(me.extra.speed_mps, Some(60.0));
    assert_eq!(me.extra.lap_invalidated, Some(false));
    assert_eq!(me.extra.retired, Some(false));
    assert_eq!(me.extra.out_reason, None);
    assert_eq!((me.team.as_deref(), me.car_name.as_deref()), (None, None));
    // Gaps: the deltas to the car in front, added up.
    assert_eq!(car(&f, 9).gap_to_leader_s, Some(0.0));
    assert_eq!(me.gap_to_leader_s, Some(1.5));
    assert_eq!(car(&f, 2).gap_to_leader_s, Some(3.75));
    let third = car(&f, 2);
    assert_eq!(third.class_position, Some(2));
    assert!(!third.is_player);

    // Outside a race: no gaps.
    let mut w = race();
    w.set("SessionType", 1.0);
    assert!(
        frame_of(&w)
            .cars
            .iter()
            .all(|c| c.gap_to_leader_s.is_none())
    );
    // A gap unknown in the middle: none after it.
    let mut w = race();
    w.set("DriverData[1].TimeDeltaFront", -1.0);
    let f = frame_of(&w);
    assert_eq!(car(&f, 4).gap_to_leader_s, None);
    assert_eq!(car(&f, 2).gap_to_leader_s, None);
}

#[test]
fn what_the_game_does_not_know_is_none() {
    let mut w = race();
    for f in [
        "DriverInfo.CarNumber",
        "DriverInfo.ClassId",
        "Place",
        "PlaceClass",
        "CompletedLaps",
        "CurrentLapValid",
        "FinishStatus",
        "CarSpeed",
        "LapDistanceFraction",
        "LapDistance",
    ] {
        w.set(&format!("DriverData[2].{f}"), -1.0);
    }
    let f = frame_of(&w);
    let c = car(&f, 2);
    assert_eq!(c.number, "2", "the slot");
    assert_eq!((c.class_id, c.class_name.as_deref()), (None, None));
    assert_eq!((c.position, c.class_position), (None, None));
    assert_eq!(
        (c.lap, c.laps_completed, c.lap_dist_pct),
        (None, None, None)
    );
    assert_eq!(c.extra.lap_invalidated, None);
    assert_eq!((c.extra.retired, c.extra.speed_mps), (None, None));
    assert_eq!((c.last_lap_s, c.best_lap_s), (None, None));
    assert!(c.extra.sector_s.is_empty() && c.extra.best_sector_s.is_empty());
    assert_eq!(c.extra.tyre_compound, None);
    assert_eq!(c.extra.p2p_active, None);
    assert_eq!(c.rating, None);

    // The fraction missing: from the distance.
    let mut w = race();
    w.set("DriverData[2].LapDistanceFraction", -1.0)
        .set("DriverData[2].LapDistance", 1750.0);
    assert_eq!(car(&frame_of(&w), 2).lap_dist_pct, Some(0.25));
}

#[test]
fn laps_and_sectors() {
    let mut w = race();
    // Cumulative, as the game keeps them: 30.5, 60.25 (29.75), 90.0 (29.75).
    for (k, v) in [(1, 30.5), (2, 60.25), (3, 90.0)] {
        w.set(
            &format!("DriverData[2].SectorTimePreviousSelf.Sector{k}"),
            v,
        );
        w.set(
            &format!("DriverData[2].SectorTimeBestSelf.Sector{k}"),
            v - 1.0,
        );
    }
    // This lap: sector 1 done in 31.
    w.set("DriverData[2].SectorTimeCurrentSelf.Sector1", 31.0);
    let f = frame_of(&w);
    let c = car(&f, 2);
    assert_eq!(c.last_lap_s, Some(90.0));
    assert_eq!(c.best_lap_s, Some(89.0));
    assert_eq!(c.extra.sector_s, [Some(31.0), Some(29.75), Some(29.75)]);
    assert_eq!(
        c.extra.best_sector_s,
        [Some(29.5), Some(29.75), Some(29.75)]
    );
    // The player's laps come from the player's own fields.
    w.set("LapTimePreviousSelf", 91.5)
        .set("LapTimeBestSelf", 90.25)
        .set("DriverData[1].SectorTimePreviousSelf.Sector3", 99.0);
    let me = car(&frame_of(&w), 4).clone();
    assert_eq!((me.last_lap_s, me.best_lap_s), (Some(91.5), Some(90.25)));
    // A sector time not above the one before it is not a time.
    w.set("DriverData[2].SectorTimePreviousSelf.Sector3", 60.25);
    assert_eq!(car(&frame_of(&w), 2).extra.sector_s[2], None);
}

#[test]
fn tyre_compounds() {
    assert_eq!(compound(Some(0), Some(-1)), Some("option"));
    assert_eq!(compound(Some(1), None), Some("prime"));
    assert_eq!(compound(Some(1), Some(4)), Some("hard"), "subtype first");
    for (sub, name) in [
        (0, "primary"),
        (1, "alternate"),
        (2, "soft"),
        (3, "medium"),
        (4, "hard"),
    ] {
        assert_eq!(compound(Some(-1), Some(sub)), Some(name));
    }
    assert_eq!(compound(Some(-1), Some(-1)), None);
    assert_eq!(compound(Some(2), Some(5)), None);
    let mut w = race();
    w.set("DriverData[0].TireSubtypeFront", 2.0)
        .set("DriverData[0].TireSubtypeRear", 3.0)
        .set("DriverData[2].TireSubtypeRear", 4.0)
        .set("TireSubtypeFront", 3.0)
        .set("TireSubtypeRear", 3.0);
    let f = frame_of(&w);
    assert_eq!(
        car(&f, 9).extra.tyre_compound.as_deref(),
        Some("soft/medium")
    );
    assert_eq!(car(&f, 2).extra.tyre_compound.as_deref(), Some("hard"));
    let p = f.player.unwrap();
    assert_eq!(p.car.tyre_compound.as_deref(), Some("medium"));
}

#[test]
fn penalties_and_finish() {
    let mut w = race();
    w.set("DriverData[0].FinishStatus", 1.0)
        .set("DriverData[2].FinishStatus", 2.0)
        .set("DriverData[1].Penalties.DriveThrough", 0.0)
        .set("DriverData[1].PenaltyType", 0.0)
        .set("DriverData[1].PenaltyReason", 1.0)
        .set("Penalties.DriveThrough", 0.0)
        .set("Penalties.TimeDeduction", 5.0);
    let f = frame_of(&w);
    assert_eq!(car(&f, 9).extra.flags, [Flag::Checkered]);
    let third = car(&f, 2);
    assert_eq!(third.extra.retired, Some(true));
    assert_eq!(third.extra.out_reason.as_deref(), Some("DNF"));
    assert_eq!(car(&f, 4).extra.flags, [Flag::Black]);
    assert_eq!(f.session.flags, [Flag::Black], "the player's own flags");
    let p = f.player.unwrap();
    assert_eq!(p.car.pit.planned.as_deref(), Some("drive through"));
    assert_eq!(p.car.penalty_s, Some(5.0));
    let kind = p.car.pit.penalty.map(|p| (p.kind, p.count));
    assert_eq!(kind, Some((PenaltyKind::DriveThrough, 1)));

    for (field, ty, want) in [
        ("StopAndGo", 1.0, "stop and go"),
        ("PitStop", 2.0, "pit stop penalty"),
    ] {
        let mut w = race();
        w.set(&format!("DriverData[1].Penalties.{field}"), 10.0)
            .set("DriverData[1].PenaltyType", ty);
        let f = frame_of(&w);
        assert_eq!(car(&f, 4).extra.flags, [Flag::Black], "{field}");
        let planned = f.player.unwrap().car.pit.planned;
        assert_eq!(planned.as_deref(), Some(want));
    }
    // A slow-down or time penalty is served on track: no pit call.
    let mut w = race();
    w.set("DriverData[1].Penalties.SlowDown", 2.5)
        .set("DriverData[1].PenaltyType", 4.0);
    let f = frame_of(&w);
    assert!(car(&f, 4).extra.flags.is_empty());
    let pit = f.player.unwrap().car.pit;
    assert_eq!(pit.planned, None);
    assert_eq!(pit.penalty.map(|p| p.kind), Some(PenaltyKind::SlowDown));
    // Disqualified.
    let mut w = race();
    w.set("DriverData[1].PenaltyType", 5.0)
        .set("DriverData[2].FinishStatus", 5.0);
    let f = frame_of(&w);
    assert_eq!(car(&f, 4).extra.flags, [Flag::Disqualify]);
    assert_eq!(car(&f, 2).extra.flags, [Flag::Disqualify]);
    assert_eq!(car(&f, 2).extra.out_reason.as_deref(), Some("DQ"));
    for (v, reason) in [(3.0, "DNQ"), (4.0, "DNS")] {
        let mut w = race();
        w.set("DriverData[2].FinishStatus", v);
        let reason_got = car(&frame_of(&w), 2).extra.out_reason.clone();
        assert_eq!(reason_got.as_deref(), Some(reason));
    }
}

#[test]
fn flags() {
    for (field, want) in [
        ("Green", vec![Flag::Green]),
        ("Blue", vec![Flag::Blue]),
        ("Black", vec![Flag::Black]),
        ("Checkered", vec![Flag::Checkered]),
        ("White", vec![Flag::White]),
        ("Yellow", vec![Flag::Yellow, Flag::YellowWaving]),
        ("SectorYellow.Sector2", vec![Flag::Yellow]),
        ("BlackAndWhite", vec![Flag::BlackWhite]),
    ] {
        let mut w = race();
        w.set(&format!("Flags.{field}"), 1.0);
        assert_eq!(frame_of(&w).session.flags, want, "{field}");
        // 0 is off, -1 unknown.
        for off in [0.0, -1.0] {
            w.set(&format!("Flags.{field}"), off);
            assert!(frame_of(&w).session.flags.is_empty(), "{field} {off}");
        }
    }
    // Every black-and-white reason.
    for reason in 1..=4 {
        let mut w = race();
        w.set("Flags.BlackAndWhite", f64::from(reason));
        assert_eq!(frame_of(&w).session.flags, [Flag::BlackWhite]);
    }
    let mut w = race();
    w.set("SessionPhase", 6.0);
    assert_eq!(frame_of(&w).session.flags, [Flag::Checkered]);
    // The start lights.
    let mut w = race();
    w.set("SessionPhase", 4.0).set("StartLights", 0.0);
    assert_eq!(frame_of(&w).session.flags, [Flag::StartReady]);
    for (lights, want) in [
        (1.0, Flag::StartSet),
        (5.0, Flag::StartSet),
        (6.0, Flag::StartGo),
    ] {
        w.set("StartLights", lights);
        assert_eq!(frame_of(&w).session.flags, [want], "{lights}");
    }
    w.set("SessionPhase", 5.0).set("StartLights", 0.0);
    assert!(frame_of(&w).session.flags.is_empty(), "lights off racing");
}

#[test]
fn the_player_car() {
    let mut w = race();
    let rps = 7000.0 * std::f64::consts::TAU / 60.0;
    w.set("CarSpeed", 55.5)
        .set("EngineRps", rps)
        .set("MaxEngineRps", rps * 8000.0 / 7000.0)
        .set("UpshiftRps", rps * 7500.0 / 7000.0)
        .set("Gear", 4.0)
        .set("Throttle", 0.5)
        .set("ThrottleRaw", 0.75)
        .set("Brake", -1.0)
        .set("BrakeRaw", 0.25)
        .set("ClutchRaw", 0.125)
        .set("SteerInputRaw", 0.5)
        .set("SteerLockDegrees", 16.0)
        .set("SteerWheelRangeDegrees", 540.0)
        .set("FuelLeft", 42.5)
        .set("FuelCapacity", 110.0)
        .set("FuelPerLap", 3.25)
        .set("IncidentPoints", 4.0)
        .set("LapTimeCurrentSelf", 45.5)
        .set("TimeDeltaBestSelf", -0.25)
        .set("EngineWaterTemp", 92.5)
        .set("EngineOilTemp", 105.0)
        .set("EngineOilPressure", 450.0)
        .set("FuelPressure", 300.0)
        .set("Player.LocalAngularVelocity.Y", 0.5)
        .set("Player.LocalAcceleration.X", 12.0)
        .set("Player.LocalAcceleration.Z", 3.0)
        .set("Player.LocalVelocity.Z", -55.0)
        .set("Player.LocalVelocity.X", 1.5)
        .set("AidSettings.Abs", 5.0)
        .set("AidSettings.Tc", 1.0)
        .set("BrakeBias", 0.42)
        .set("TractionControlSetting", 3.0)
        .set("AbsSetting", 2.0)
        .set("EngineMapSetting", 1.0)
        .set("EngineBrakeSetting", 0.0)
        .set("BatterySoC", 62.5)
        .set("DriverData[1].BasePenaltyWeight", 20.0)
        .set("DriverData[1].AidPenaltyWeight", 5.0);
    let f = frame_of(&w);
    let p = f.player.unwrap();
    assert!(p.on_track);
    assert_eq!(p.speed_mps, Some(55.5));
    assert!((p.rpm.unwrap() - 7000.0).abs() < 1e-3, "{:?}", p.rpm);
    assert!((p.car.redline_rpm.unwrap() - 8000.0).abs() < 1e-3);
    assert!((p.car.shift_rpm.unwrap() - 7500.0).abs() < 1e-3);
    assert_eq!(p.gear, Some(4));
    assert_eq!(p.throttle, Some(0.75), "the raw pedal");
    assert_eq!(p.brake, Some(0.25));
    assert_eq!(p.car.clutch, Some(0.875), "1 is engaged");
    let steer = p.car.steering_rad.unwrap();
    assert!(
        (steer + 135f64.to_radians()).abs() < 1e-9,
        "half of the 540° wheel range, not the 16° lock: {steer}"
    );
    assert_eq!(p.fuel_l, Some(42.5));
    assert_eq!(p.fuel_capacity_l, Some(110.0));
    assert_eq!(p.incidents, Some(4));
    assert_eq!(p.current_lap_s, Some(45.5));
    assert_eq!(p.delta_to_best_s, Some(-0.25));
    assert_eq!((p.water_temp_c, p.oil_temp_c), (Some(92.5), Some(105.0)));
    let c = &p.car;
    assert_eq!(c.oil_press_bar, Some(4.5));
    assert_eq!(c.fuel_press_bar, Some(3.0));
    assert_eq!(c.yaw_rate_rps, Some(0.5));
    assert_eq!(c.lat_accel_mps2, Some(12.0));
    assert_eq!(c.long_accel_mps2, Some(-3.0), "+Z is back");
    assert_eq!(c.velocity_x_mps, Some(55.0));
    assert_eq!(c.velocity_y_mps, Some(1.5));
    assert_eq!((c.abs_active, c.tc_active), (Some(true), Some(false)));
    let controls: Vec<(&str, f64)> = c
        .controls
        .iter()
        .map(|c| (c.id.as_str(), c.value))
        .collect();
    assert_eq!(
        controls,
        [
            ("brake_bias", 58.0),
            ("traction_control", 3.0),
            ("abs", 2.0),
            ("engine_map", 1.0),
            ("engine_brake", 0.0),
        ]
    );
    assert_eq!(c.battery_pct, Some(0.625));
    assert_eq!(c.weight_penalty_kg, Some(25.0));
    assert!(c.tyres.live);

    // Gear: -1 reverse, -2 unknown.
    w.set("Gear", -1.0);
    assert_eq!(frame_of(&w).player.unwrap().gear, Some(-1));
    w.set("Gear", -2.0);
    assert_eq!(frame_of(&w).player.unwrap().gear, None);
    // The filtered pedal when the raw one is unknown.
    w.set("ThrottleRaw", -1.0);
    assert_eq!(frame_of(&w).player.unwrap().throttle, Some(0.5));
}

#[test]
fn the_player_car_unknowns() {
    let mut w = race();
    for f in [
        "CarSpeed",
        "EngineRps",
        "Throttle",
        "ThrottleRaw",
        "Brake",
        "BrakeRaw",
        "Clutch",
        "ClutchRaw",
        "FuelLeft",
        "FuelCapacity",
        "EngineWaterTemp",
        "EngineOilTemp",
        "EngineOilPressure",
        "AidSettings.Abs",
        "AidSettings.Tc",
    ] {
        w.set(f, -1.0);
    }
    let p = frame_of(&w).player.unwrap();
    assert_eq!((p.speed_mps, p.rpm), (None, None));
    assert_eq!((p.throttle, p.brake, p.car.clutch), (None, None, None));
    assert_eq!((p.fuel_l, p.fuel_capacity_l), (None, None));
    assert_eq!((p.water_temp_c, p.oil_temp_c), (None, None));
    assert_eq!(p.car.oil_press_bar, None);
    assert_eq!((p.car.abs_active, p.car.tc_active), (None, None));
    assert_eq!(
        (p.incidents, p.current_lap_s, p.delta_to_best_s),
        (None, None, None)
    );
    assert!(p.car.controls.is_empty(), "every setting -1");
    assert_eq!((p.car.p2p_count, p.car.p2p_active), (None, None));
    assert_eq!((p.car.drs_active, p.car.drs_available), (None, None));
    assert_eq!(p.car.battery_pct, None);
    assert_eq!(p.car.steering_rad, None, "no wheel range");
    assert_eq!(p.car.penalty_s, None);
    assert_eq!(p.car.weight_penalty_kg, Some(0.0), "0 kg is known");
    assert_eq!(p.car.damage, Some(Damage::default()), "-1: damage off");
    assert!(p.car.warnings.is_empty());
    // 0 is destroyed.
    w.set("CarDamage.Engine", 0.0);
    let d = frame_of(&w).player.unwrap().car.damage.unwrap();
    assert_eq!((d.engine, d.aero), (Some(1.0), None));
}

#[test]
fn tyres_wheels_and_damage() {
    let mut w = race();
    for (i, wheel) in WHEELS.iter().enumerate() {
        let n = i as f64;
        w.set(&format!("TirePressure.{wheel}"), 180.0 + n)
            .set(&format!("TireWear.{wheel}"), 1.0 - n / 8.0)
            .set(&format!("TireSpeed.{wheel}"), 50.0 + n)
            .set(&format!("TireLoad.{wheel}"), 3000.0 + n)
            .set(&format!("TireTemp.{wheel}.CurrentTemp.Left"), 80.0 + n)
            .set(&format!("TireTemp.{wheel}.CurrentTemp.Center"), 85.0 + n)
            .set(&format!("TireTemp.{wheel}.CurrentTemp.Right"), 90.0 + n)
            .set(&format!("BrakeTemp.{wheel}.CurrentTemp"), 400.0 + n)
            .set(&format!("Player.RideHeight.{wheel}"), 0.05)
            .set(&format!("Player.Camber.{wheel}"), -0.05)
            .set(&format!("Player.SuspensionVelocity.{wheel}"), 0.25)
            .set(&format!("Player.SuspensionDeflection.{wheel}"), 0.03);
    }
    w.set("CarDamage.Engine", 0.75)
        .set("CarDamage.Aerodynamics", 0.5)
        .set("CarDamage.Suspension", 1.0)
        .set("CarDamage.Transmission", 1.0);
    let c = frame_of(&w).player.unwrap().car;
    let lf = &c.tyres.lf;
    assert_eq!(lf.hot_kpa, Some(180.0));
    assert_eq!(
        lf.temp_c,
        [Some(80.0), Some(85.0), Some(90.0)],
        "left side out"
    );
    assert_eq!(
        c.tyres.rf.temp_c,
        [Some(91.0), Some(86.0), Some(81.0)],
        "right tyre: its right edge is the outer"
    );
    assert_eq!(c.tyres.rr.tread, [None, Some(0.625), None]);
    assert_eq!(c.tyres.rf.tread, [None, Some(0.875), None]);
    assert_eq!(lf.core_c, None, "RaceRoom has no core temperature");
    let wh = c.wheels.unwrap();
    assert_eq!(wh.rr.pressure_kpa, Some(183.0));
    assert_eq!(wh.lr.speed_mps, Some(52.0));
    assert_eq!(wh.lf.load_n, Some(3000.0));
    assert_eq!(wh.rf.brake_temp_c, Some(401.0));
    assert_eq!(wh.rf.surface_c, c.tyres.rf.temp_c);
    assert_eq!(wh.lf.ride_height_m, Some(0.05));
    assert_eq!(wh.lf.camber_rad, Some(-0.05));
    assert_eq!(wh.lf.shock_mps, Some(0.25));
    assert_eq!(wh.lf.travel_m, Some(0.03));
    assert_eq!(wh.lf.brake_bar, None, "the game gives kN");
    let d = c.damage.unwrap();
    assert_eq!(d.engine, Some(0.25));
    assert_eq!(d.aero, Some(0.5));
    assert_eq!(d.suspension, [Some(0.0); 4]);
    assert_eq!(d.front, None);
    assert_eq!(c.warnings, [Warning::Damage]);

    // The warning at its threshold: 0.2 damage warns, below does not.
    let mut w = race();
    for p in ["Engine", "Aerodynamics", "Suspension", "Transmission"] {
        w.set(&format!("CarDamage.{p}"), 1.0);
    }
    w.set("CarDamage.Transmission", 0.75);
    assert_eq!(frame_of(&w).player.unwrap().car.warnings, [Warning::Damage]);
    w.set("CarDamage.Transmission", 0.8125);
    assert!(frame_of(&w).player.unwrap().car.warnings.is_empty());
    // A whole car, fully known.
    let d = frame_of(&w).player.unwrap().car.damage.unwrap();
    assert_eq!(d.worst(), Some(0.0));
}

#[test]
fn warnings_and_surface() {
    let mut w = race();
    w.set("PitLimiter", 1.0)
        .set("DriverData[1].EngineState", 1.0);
    for i in 0..3 {
        w.set(&format!("TireOnMtrl.{}", WHEELS[i]), [2.0, 3.0, 4.0][i]);
    }
    w.set("TireOnMtrl.RearRight", 1.0);
    let f = frame_of(&w);
    assert_eq!(
        f.player.as_ref().unwrap().car.warnings,
        [Warning::Stalled, Warning::PitLimiter]
    );
    assert_eq!(car(&f, 4).surface, TrackSurface::OffTrack);
    // Two wheels off is still on track.
    w.set("TireOnMtrl.RearLeft", 5.0);
    assert_eq!(car(&frame_of(&w), 4).surface, TrackSurface::OnTrack);
    // Running engine; in the menus nothing is stalled.
    w.set("DriverData[1].EngineState", 3.0)
        .set("PitLimiter", 0.0);
    assert!(frame_of(&w).player.unwrap().car.warnings.is_empty());
    let mut w = race();
    w.set("GameInMenus", 1.0)
        .set("DriverData[1].EngineState", 0.0);
    let p = frame_of(&w).player.unwrap();
    assert!(!p.on_track);
    assert!(p.car.warnings.is_empty());
    for (field, v) in [
        ("GamePlayerInGarage", 1.0),
        ("SessionPhase", 1.0),
        ("ControlType", 2.0),
    ] {
        let mut w = race();
        w.set(field, v);
        assert!(!frame_of(&w).player.unwrap().on_track, "{field}");
    }
    let mut w = race();
    w.set("ControlType", 1.0);
    assert!(frame_of(&w).player.unwrap().on_track, "AI drives the car");
}

#[test]
fn the_pits() {
    let mut w = race();
    w.set("SessionLengthFormat", 0.0)
        .set("SessionTimeDuration", 3600.0)
        .set("PitWindowStatus", 2.0)
        .set("PitWindowStart", 20.0)
        .set("PitWindowEnd", 40.0)
        .set("SessionPitSpeedLimit", 22.2)
        .set("PitState", 3.0)
        .set("PitAction", 8.0 + 16.0)
        .set("PitMenuState.Fuel", 1.0)
        .set("PitMenuState.FrontTires", 1.0)
        .set("PitMenuState.RearTires", 0.0)
        .set("PitMenuState.Body", 1.0)
        .set("PitMenuState.Driverchange", -1.0)
        .set("DriverData[1].PitStopStatus", 1.0)
        .set("DriverData[1].InPitlane", 1.0)
        .set("DriverData[1].CarSpeed", 0.0)
        .set("InPitlane", 1.0);
    let f = frame_of(&w);
    let me = car(&f, 4);
    assert!(me.on_pit_road);
    assert_eq!(me.surface, TrackSurface::InPitStall);
    let p = f.player.unwrap().car.pit;
    assert_eq!(p.open, Some(true));
    assert_eq!(p.in_stall, Some(true));
    assert_eq!(p.service_active, Some(true));
    assert!((p.speed_limit_mps.unwrap() - 22.2).abs() < 1e-5);
    assert_eq!(p.requested, ["fuel", "lf tyre", "rf tyre", "body repair"]);
    assert_eq!(
        p.window,
        Some(PitWindow {
            from: 20.0,
            to: 40.0,
            unit: WindowUnit::Minute
        })
    );
    assert_eq!(p.mandatory_done, Some(false));
    assert_eq!(p.planned.as_deref(), Some("mandatory"));

    // Every pit window status.
    for (status, open, done) in [
        (0.0, None, None),
        (1.0, Some(false), Some(false)),
        (2.0, Some(true), Some(false)),
        (3.0, Some(true), Some(false)),
        (4.0, Some(true), Some(true)),
        (-1.0, None, None),
    ] {
        let mut w = race();
        w.set("PitWindowStatus", status)
            .set("PitWindowStart", 5.0)
            .set("PitWindowEnd", 8.0);
        let p = frame_of(&w).player.unwrap().car.pit;
        assert_eq!((p.open, p.mandatory_done), (open, done), "{status}");
        assert_eq!(p.window.is_some(), status > 0.0, "{status}");
        if let Some(win) = p.window {
            assert_eq!(win.unit, WindowUnit::Lap);
        }
    }
    // The car's own status first: served.
    let mut w = race();
    w.set("PitWindowStatus", 2.0)
        .set("DriverData[1].PitStopStatus", 2.0);
    let p = frame_of(&w).player.unwrap().car.pit;
    assert_eq!(p.mandatory_done, Some(true));
    assert_eq!(p.planned, None);
    // A stop asked for.
    let mut w = race();
    w.set("PitState", 1.0).set("PitAction", 0.0);
    let p = frame_of(&w).player.unwrap().car.pit;
    assert_eq!(p.planned.as_deref(), Some("player requested"));
    assert_eq!((p.in_stall, p.service_active), (Some(false), Some(false)));
    // Every menu item.
    let mut w = race();
    for f in [
        "Penalty",
        "Driverchange",
        "Fuel",
        "FrontTires",
        "RearTires",
        "Body",
        "FrontWing",
        "RearWing",
        "Suspension",
    ] {
        w.set(&format!("PitMenuState.{f}"), 1.0);
    }
    assert_eq!(
        frame_of(&w).player.unwrap().car.pit.requested,
        [
            "penalty",
            "driver change",
            "fuel",
            "lf tyre",
            "rf tyre",
            "lr tyre",
            "rr tyre",
            "body repair",
            "front wing",
            "rear wing",
            "suspension repair"
        ]
    );
    // Another car crawling down the pit lane is not in its box.
    let mut w = race();
    w.set("DriverData[2].InPitlane", 1.0)
        .set("DriverData[2].CarSpeed", 0.5);
    let c = car(&frame_of(&w), 2).clone();
    assert!(c.on_pit_road);
    assert_eq!(c.surface, TrackSurface::OnTrack);
    w.set("DriverData[2].CarSpeed", 0.25);
    assert_eq!(car(&frame_of(&w), 2).surface, TrackSurface::InPitStall);
}

#[test]
fn push_to_pass_and_drs() {
    let mut w = race();
    w.set("PushToPass.Available", 1.0)
        .set("PushToPass.Engaged", 1.0)
        .set("PushToPass.AmountLeft", 7.0)
        .set("Drs.Equipped", 1.0)
        .set("Drs.Available", 1.0)
        .set("Drs.Engaged", 0.0)
        .set("DriverData[0].PtpState", 1.0)
        .set("DriverData[2].PtpState", 0.0);
    let f = frame_of(&w);
    let c = &f.player.as_ref().unwrap().car;
    assert_eq!((c.p2p_count, c.p2p_active), (Some(7), Some(true)));
    assert_eq!((c.drs_active, c.drs_available), (Some(false), Some(true)));
    assert_eq!(car(&f, 9).extra.p2p_active, Some(true));
    assert_eq!(car(&f, 2).extra.p2p_active, Some(false));
    // The total, where the session limits it, goes before the amount.
    w.set("PtPNumActivationsTotal", 12.0)
        .set("PushToPass.Available", 2.0);
    let c = frame_of(&w).player.unwrap().car;
    assert_eq!(c.p2p_count, Some(12));
    // No system: nothing, whatever the other fields say.
    w.set("PushToPass.Available", 0.0).set("Drs.Equipped", 0.0);
    let c = frame_of(&w).player.unwrap().car;
    assert_eq!((c.p2p_count, c.p2p_active), (None, None));
    assert_eq!((c.drs_active, c.drs_available), (None, None));
}

#[test]
fn the_player_is_found_by_slot_then_name_then_user() {
    let mut w = race();
    w.set("VehicleInfo.SlotId", 2.0);
    assert_eq!(frame_of(&w).player_car_idx, Some(2));
    // No car in that slot: by name.
    w.set("VehicleInfo.SlotId", 50.0);
    assert_eq!(frame_of(&w).player_car_idx, Some(4));
    // Nor by name: by user id.
    w.text("PlayerName", "Someone")
        .set("VehicleInfo.UserId", 77.0)
        .set("DriverData[0].DriverInfo.UserId", 77.0);
    assert_eq!(frame_of(&w).player_car_idx, Some(9));
    w.set("VehicleInfo.UserId", 78.0);
    let f = frame_of(&w);
    assert_eq!(f.player_car_idx, None);
    assert!(!f.player.unwrap().on_track);
}

#[test]
fn empty_and_doubled_slots() {
    let mut w = race();
    // A listed car with no name and no place is an empty slot.
    w.set("NumCars", 4.0);
    let f = frame_of(&w);
    assert_eq!(f.cars.len(), 3);
    // The same slot twice (hotlap ghosts): once.
    w.text("DriverData[3].DriverInfo.Name", "Me again")
        .set("DriverData[3].DriverInfo.SlotId", 4.0)
        .set("DriverData[3].Place", 4.0);
    let f = frame_of(&w);
    assert_eq!(f.cars.len(), 3);
    assert_eq!(car(&f, 4).driver, "Me");
    // A slot unknown: the place in the list.
    w.set("DriverData[3].DriverInfo.SlotId", -1.0);
    assert_eq!(car(&frame_of(&w), 3).driver, "Me again");
}

#[test]
fn ratings() {
    let mut w = race();
    w.set("DriverData[0].DriverInfo.Rating", 1834.6)
        .set("DriverData[0].DriverInfo.Reputation", 72.25);
    let f = frame_of(&w);
    let c = car(&f, 9);
    assert_eq!(c.rating, Some(1835));
    assert_eq!(c.extra.license.as_deref(), Some("reputation 72.2"));
    assert_eq!(car(&f, 4).rating, None, "0: no rating");
}

#[test]
fn fuel_flow_from_the_level() {
    let mut t = Tracker::default();
    let mut w = race();
    w.set("FuelLeft", 50.0);
    assert_eq!(frame_with(&w, &mut t).player.unwrap().fuel_use_lph, None);
    w.set("Player.GameSimulationTime", 602.0)
        .set("FuelLeft", 49.98);
    let lph = frame_with(&w, &mut t).player.unwrap().fuel_use_lph.unwrap();
    // 0.02 L in 2 s: 36 L/h (f32 levels).
    assert!((lph - 36.0).abs() < 0.01, "{lph}");
}

#[test]
fn every_field_is_a_channel() {
    let mut w = race();
    w.set("FuelPerLap", 3.25)
        .set("DriverData[1].NumPitstops", 2.0);
    let Parsed::Ok(s) = Snapshot::parse(&w.bytes) else {
        panic!()
    };
    let ch = channels(&s);
    let get = |n: &str| {
        ch.iter()
            .find(|c| c.name == n)
            .unwrap_or_else(|| panic!("{n}"))
    };
    assert_eq!(get("FuelPerLap").value, json!(3.25));
    assert_eq!(get("FuelPerLap").unit, "L");
    assert_eq!(get("TireTemp.FrontLeft.CurrentTemp.Left").unit, "°C");
    assert_eq!(get("Flags.SectorYellow.Sector1").value, json!(0));
    assert_eq!(get("DriverData[1].NumPitstops").value, json!(2));
    assert_eq!(get("DriverData[*].NumPitstops").value, json!([0, 2, 0]));
    assert_eq!(
        get("DriverData[*].DriverInfo.Name").value,
        json!(["Leader", "Me", "Third"])
    );
    assert_eq!(
        get("DriverData[*].Position.X")
            .value
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert!(ch.iter().all(|c| !c.name.contains("Unused")));
    assert!(ch.iter().all(|c| !c.name.starts_with("DriverData[0]")));
    // Each name once.
    let mut names: Vec<&str> = ch.iter().map(|c| c.name.as_str()).collect();
    names.sort_unstable();
    let n = names.len();
    names.dedup();
    assert_eq!(names.len(), n);

    let i = info(&s);
    assert_eq!(i["version"], "3.5");
    assert_eq!(i["layout"], "Grand Prix");
    assert_eq!(i["track_id"], 1850);
    assert_eq!(i["session_type"], 2);
    assert_eq!(i["race_session_laps"], json!([0, 0, 0]));
    assert_eq!(i["player"], "Me");
    assert_eq!(i["drivers"].as_array().unwrap().len(), 3);
    assert_eq!(i["drivers"][2]["class_id"], 1703);
    assert_eq!(i["drivers"][1]["number"], 44);
}

#[test]
fn fewer_laps_is_a_restart() {
    // The player's own count, then the car's when that is missing.
    for (field, other) in [
        ("CompletedLaps", "DriverData[1].CompletedLaps"),
        ("DriverData[1].CompletedLaps", "CompletedLaps"),
    ] {
        let mut t = Tracker::default();
        let mut w = race();
        w.set(field, 5.0)
            .set(other, if field == "CompletedLaps" { 5.0 } else { -1.0 });
        let a = frame_with(&w, &mut t).session;
        w.set(field, 3.0).set("Player.GameSimulationTime", 601.0);
        let b = frame_with(&w, &mut t).session;
        assert_eq!(b.session_num, a.session_num, "{field}");
        assert_ne!(b.uid, a.uid, "{field}");
    }
}

#[test]
fn a_penalty_by_its_time_or_by_its_type() {
    for (field, ty, want) in [
        ("DriveThrough", 0.0, "drive through"),
        ("StopAndGo", 1.0, "stop and go"),
        ("PitStop", 2.0, "pit stop penalty"),
    ] {
        // The time alone.
        let mut w = race();
        w.set(&format!("DriverData[1].Penalties.{field}"), 0.0);
        let planned = frame_of(&w).player.unwrap().car.pit.planned;
        assert_eq!(planned.as_deref(), Some(want), "{field} by time");
        // The type alone.
        let mut w = race();
        w.set("DriverData[1].PenaltyType", ty);
        let planned = frame_of(&w).player.unwrap().car.pit.planned;
        assert_eq!(planned.as_deref(), Some(want), "{field} by type");
    }
    // Served on track: no stop, but still a penalty to serve.
    for (field, ty, kind) in [
        ("TimeDeduction", 3.0, PenaltyKind::Time),
        ("SlowDown", 4.0, PenaltyKind::SlowDown),
    ] {
        let mut w = race();
        w.set(&format!("DriverData[1].Penalties.{field}"), 0.0);
        let by_time = frame_of(&w).player.unwrap().car.pit.penalty;
        assert_eq!(by_time.map(|p| p.kind), Some(kind), "{field} by time");
        let mut w = race();
        w.set("DriverData[1].PenaltyType", ty);
        let by_type = frame_of(&w).player.unwrap().car.pit.penalty;
        assert_eq!(by_type.map(|p| p.kind), Some(kind), "{field} by type");
    }
    assert_eq!(frame_of(&race()).player.unwrap().car.pit.penalty, None);
}

#[test]
fn zero_places_and_ids_are_unknown() {
    let mut w = race();
    w.set("DriverData[2].Place", 0.0)
        .set("DriverData[2].PlaceClass", 0.0)
        .set("DriverData[2].DriverInfo.ClassId", 0.0);
    let f = frame_of(&w);
    let c = car(&f, 2);
    assert_eq!((c.position, c.class_position), (None, None));
    assert_eq!((c.class_id, c.class_name.as_deref()), (None, None));
    // The leader and the player keep their gaps.
    assert_eq!(car(&f, 9).gap_to_leader_s, Some(0.0));
    assert_eq!(car(&f, 4).gap_to_leader_s, Some(1.5));
    assert_eq!(c.gap_to_leader_s, None);

    // A car with no name but a place is listed.
    let mut w = race();
    w.set("NumCars", 4.0)
        .set("DriverData[3].DriverInfo.SlotId", 7.0)
        .set("DriverData[3].Place", 4.0);
    let f = frame_of(&w);
    assert_eq!(f.cars.len(), 4);
    assert_eq!(car(&f, 7).driver, "");
    // Nor a place: not listed.
    w.set("DriverData[3].Place", 0.0);
    assert_eq!(frame_of(&w).cars.len(), 3);

    // User id 0 is nobody.
    let mut w = race();
    w.set("VehicleInfo.SlotId", 50.0)
        .text("PlayerName", "Someone")
        .set("VehicleInfo.UserId", 0.0)
        .set("DriverData[0].DriverInfo.UserId", 0.0);
    assert_eq!(frame_of(&w).player_car_idx, None);
}

#[test]
fn the_window_unit() {
    for (format, duration, unit) in [
        (0.0, -1.0, WindowUnit::Minute),
        (1.0, 3600.0, WindowUnit::Lap),
        (2.0, -1.0, WindowUnit::Minute),
        (-1.0, 3600.0, WindowUnit::Minute),
        (-1.0, 0.0, WindowUnit::Lap),
    ] {
        let mut w = race();
        w.set("SessionLengthFormat", format)
            .set("SessionTimeDuration", duration)
            .set("PitWindowStatus", 1.0)
            .set("PitWindowStart", 5.0)
            .set("PitWindowEnd", 8.0);
        let win = frame_of(&w).player.unwrap().car.pit.window.unwrap();
        assert_eq!(win.unit, unit, "{format} {duration}");
    }
}

#[test]
fn the_cars_stop_status_goes_first() {
    for status in [0.0, 1.0] {
        let mut w = race();
        w.set("PitWindowStatus", 4.0)
            .set("DriverData[1].PitStopStatus", status);
        let p = frame_of(&w).player.unwrap().car.pit;
        assert_eq!(p.mandatory_done, Some(false), "{status}");
    }
}

#[test]
fn service_only_while_stopped_with_work() {
    for (state, action, active) in [(3.0, 0.0, false), (3.0, 1.0, true), (1.0, 8.0, false)] {
        let mut w = race();
        w.set("PitState", state).set("PitAction", action);
        let p = frame_of(&w).player.unwrap().car.pit;
        assert_eq!(p.service_active, Some(active), "{state} {action}");
    }
}

#[test]
fn sectors_must_rise_below_one() {
    for (s2, s3, ok) in [
        (0.25, 0.75, true),
        (0.5, 0.5, false),
        (0.25, 1.0, false),
        (0.0, 0.5, false),
    ] {
        let mut w = race();
        w.set("SectorStartFactors.Sector2", s2)
            .set("SectorStartFactors.Sector3", s3);
        let t = frame_of(&w).session.track.unwrap();
        assert_eq!(!t.sectors.is_empty(), ok, "{s2} {s3}");
    }
}
