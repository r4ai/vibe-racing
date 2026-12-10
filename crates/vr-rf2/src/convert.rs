//! The shared ISI structs → normalized [`vr_core::Frame`], the same for both
//! games but for what only LMU fills in.

use std::collections::HashMap;

use serde_json::{Value, json};
use vr_core::layout::View;
use vr_core::{
    CarExtra, CarState, CarTelemetry, Channel, Control, Damage, Flag, Frame, PitState,
    PlayerTelemetry, SessionKind, SessionPhase, SessionState, TrackInfo, TrackSurface, Tyre, Tyres,
    Warning, Weather, Wetness, Wheel, Wheels,
};

use crate::layout::{Flavor, RF2_MAX_MAPPED_IDS, RF2_MAX_VEHICLES, wheels_field};
use crate::snapshot::Parts;
use crate::tracker::Tracker;
use crate::{GAME_LMU, GAME_RF2};

// mSession
const SESSION_PRACTICE_LAST: i32 = 4;
const SESSION_QUALIFY_FIRST: i32 = 5;
const SESSION_QUALIFY_LAST: i32 = 8;
const SESSION_WARMUP: i32 = 9;
const SESSION_RACE_FIRST: i32 = 10;
const SESSION_RACE_LAST: i32 = 13;

// mGamePhase
const PHASE_BEFORE: u8 = 0;
const PHASE_RECON: u8 = 1;
const PHASE_GRID_WALK: u8 = 2;
const PHASE_FORMATION: u8 = 3;
const PHASE_COUNTDOWN: u8 = 4;
const PHASE_GREEN: u8 = 5;
const PHASE_FCY: u8 = 6;
const PHASE_STOPPED: u8 = 7;
const PHASE_OVER: u8 = 8;

// mYellowFlagState
const YELLOW_PENDING: i64 = 1;
const YELLOW_LAST_LAP: i64 = 5;

// mFinishStatus
const FINISHED: i64 = 1;
const DNF: i64 = 2;
const DQ: i64 = 3;

// mPitState
const PIT_REQUEST: i64 = 1;
const PIT_ENTERING: i64 = 2;
const PIT_STOPPED: i64 = 3;

/// mFlag of a blue flag.
const FLAG_BLUE: i64 = 6;
/// mCountLapFlag: lap and time count.
const COUNT_LAP_AND_TIME: i64 = 2;
/// LMU mVehicleClass of the safety car.
const LMU_CLASS_PACE_CAR: i64 = 8;
/// mSurfaceType: grass, dirt, gravel.
const OFF_TRACK_SURFACES: [i64; 3] = [2, 3, 4];
/// Wheels off the asphalt that make the car off track.
const OFF_TRACK_WHEELS: usize = 3;
/// mRearFlapLegalStatus: allowed.
const DRS_ALLOWED: i64 = 2;
/// mDentSeverity is 0 (none) to 2 (worst).
const DENT_MAX: f64 = 2.0;
/// A part come off is at least this much body damage.
const DETACHED_DAMAGE: f64 = 0.75;

const KELVIN: f64 = 273.15;

pub fn game(flavor: Flavor) -> &'static str {
    match flavor {
        Flavor::Lmu => GAME_LMU,
        Flavor::Rf2 => GAME_RF2,
    }
}

fn kind(session: Option<i32>) -> SessionKind {
    match session {
        Some(0..=SESSION_PRACTICE_LAST) => SessionKind::Practice,
        Some(SESSION_QUALIFY_FIRST..=SESSION_QUALIFY_LAST) => SessionKind::Qualify,
        Some(SESSION_WARMUP) => SessionKind::Warmup,
        Some(SESSION_RACE_FIRST..=SESSION_RACE_LAST) => SessionKind::Race,
        _ => SessionKind::Other,
    }
}

fn phase(game_phase: Option<u8>, player_finished: bool) -> SessionPhase {
    match game_phase {
        Some(PHASE_BEFORE) => SessionPhase::GetInCar,
        Some(PHASE_RECON | PHASE_GRID_WALK | PHASE_COUNTDOWN) => SessionPhase::Warmup,
        Some(PHASE_FORMATION) => SessionPhase::ParadeLaps,
        Some(PHASE_GREEN | PHASE_FCY | PHASE_STOPPED) => SessionPhase::Racing,
        Some(PHASE_OVER) if player_finished => SessionPhase::CoolDown,
        Some(PHASE_OVER) => SessionPhase::Checkered,
        _ => SessionPhase::Unknown,
    }
}

/// Flags of the whole field.
fn session_flags(info: &View<'_>, game_phase: Option<u8>) -> Vec<Flag> {
    let mut v = Vec::new();
    match game_phase {
        Some(PHASE_GREEN) => v.push(Flag::Green),
        Some(PHASE_FCY) => v.push(Flag::Caution),
        Some(PHASE_STOPPED) => v.push(Flag::Red),
        Some(PHASE_OVER) => v.push(Flag::Checkered),
        _ => {}
    }
    let yellow = info.i64("mYellowFlagState");
    if yellow.is_some_and(|y| (YELLOW_PENDING..=YELLOW_LAST_LAP).contains(&y)) {
        v.push(Flag::Caution);
    }
    if yellow == Some(YELLOW_LAST_LAP) {
        v.push(Flag::OneLapToGreen);
    }
    if info.arr::<3>("mSectorFlag").contains(&Some(1.0)) {
        v.push(Flag::Yellow);
    }
    v
}

/// Flags shown to one car.
fn car_flags(v: &View<'_>) -> Vec<Flag> {
    let mut out = Vec::new();
    if v.i64("mFlag") == Some(FLAG_BLUE) {
        out.push(Flag::Blue);
    }
    if v.i64("mNumPenalties").is_some_and(|n| n > 0) {
        out.push(Flag::Black);
    }
    if v.i64("mFinishStatus") == Some(DQ) {
        out.push(Flag::Disqualify);
    }
    out
}

fn sorted(mut v: Vec<Flag>) -> Vec<Flag> {
    v.sort_by_key(|f| format!("{f:?}"));
    v.dedup();
    v
}

pub(crate) fn class_id(name: &str) -> i32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in name.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    // Positive and never 0.
    (h % 0x7fff_fffe) as i32 + 1
}

/// `#7` in `"Toyota Gazoo Racing #7:LM"`.
fn car_number(name: &str) -> Option<String> {
    let at = name.find('#')?;
    let digits: String = name[at + 1..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    (!digits.is_empty()).then_some(digits)
}

fn positive(v: Option<f64>) -> Option<f64> {
    v.filter(|x| *x > 0.0)
}

fn finite(v: Option<f64>) -> Option<f64> {
    v.filter(|x| x.is_finite())
}

fn celsius(kelvin: Option<f64>) -> Option<f64> {
    positive(kelvin).map(|k| k - KELVIN)
}

fn norm(v: &View<'_>, path: &str) -> Option<f64> {
    let [x, y, z] = ["x", "y", "z"].map(|c| v.f64(&format!("{path}.{c}")));
    Some((x? * x? + y? * y? + z? * z?).sqrt())
}

/// The left and right edge as outer and inner: swapped on the right wheels.
fn across(i: usize, [left, mid, right]: [Option<f64>; 3]) -> [Option<f64>; 3] {
    if i.is_multiple_of(2) {
        [left, mid, right]
    } else {
        [right, mid, left]
    }
}

/// Sector (0-based) from `mSector` (0 is the last).
fn sector_index(s: i64) -> Option<usize> {
    match s {
        1 => Some(0),
        2 => Some(1),
        0 => Some(2),
        _ => None,
    }
}

fn wetness(w: f64) -> Wetness {
    match w {
        w if w < 0.02 => Wetness::Dry,
        w if w < 0.1 => Wetness::MostlyDry,
        w if w < 0.2 => Wetness::VeryLightlyWet,
        w if w < 0.35 => Wetness::LightlyWet,
        w if w < 0.55 => Wetness::ModeratelyWet,
        w if w < 0.8 => Wetness::VeryWet,
        _ => Wetness::ExtremelyWet,
    }
}

/// LMU `mCloudCoverage`.
fn skies(c: i64) -> &'static str {
    match c {
        0 => "clear",
        1 | 2 => "partly cloudy",
        3 => "mostly cloudy",
        _ => "overcast",
    }
}

fn wheel_views<'a>(t: &View<'a>, flavor: Flavor) -> [Option<View<'a>>; 4] {
    let name = wheels_field(flavor);
    std::array::from_fn(|i| t.sub(&format!("{name}[{i}]")))
}

fn compound(t: &View<'_>) -> Option<String> {
    let front = t.text("mFrontTireCompoundName");
    let rear = t.text("mRearTireCompoundName");
    match (front, rear) {
        (Some(f), Some(r)) if f != r => Some(format!("{f} / {r}")),
        (f, r) => f.or(r),
    }
}

fn off_track(t: &View<'_>, flavor: Flavor) -> bool {
    wheel_views(t, flavor)
        .iter()
        .flatten()
        .filter(|w| {
            w.i64("mSurfaceType")
                .is_some_and(|s| OFF_TRACK_SURFACES.contains(&s))
        })
        .count()
        >= OFF_TRACK_WHEELS
}

fn surface(v: &View<'_>, telem: Option<&View<'_>>, flavor: Flavor) -> TrackSurface {
    let pit = v.i64("mPitState");
    if v.i64("mFinishStatus").is_some_and(|f| f >= DNF) {
        TrackSurface::NotInWorld
    } else if v.bool("mInGarageStall") == Some(true) || pit == Some(PIT_STOPPED) {
        TrackSurface::InPitStall
    } else if pit == Some(PIT_ENTERING) && v.bool("mInPits") != Some(true) {
        TrackSurface::ApproachingPits
    } else if telem.is_some_and(|t| off_track(t, flavor)) {
        TrackSurface::OffTrack
    } else {
        TrackSurface::OnTrack
    }
}

/// The latest time of each sector: this lap's where it has been driven,
/// the last lap's for the rest.
fn sector_times(v: &View<'_>, sector: Option<usize>) -> Vec<Option<f64>> {
    let s1 = positive(v.f64("mLastSector1"));
    let s12 = positive(v.f64("mLastSector2"));
    let lap = positive(v.f64("mLastLapTime"));
    let last = [
        s1,
        s12.zip(s1).and_then(|(b, a)| positive(Some(b - a))),
        lap.zip(s12).and_then(|(b, a)| positive(Some(b - a))),
    ];
    let c1 = positive(v.f64("mCurSector1"));
    let c12 = positive(v.f64("mCurSector2"));
    let cur = [c1, c12.zip(c1).and_then(|(b, a)| positive(Some(b - a)))];
    let done = sector.unwrap_or(0);
    vec![
        if done >= 1 { cur[0] } else { last[0] },
        if done >= 2 { cur[1] } else { last[1] },
        last[2],
    ]
}

fn class_positions(cars: &mut [CarState]) {
    let keys: Vec<(Option<i32>, Option<u32>)> =
        cars.iter().map(|c| (c.class_id, c.position)).collect();
    for c in cars.iter_mut() {
        let Some(me) = c.position else { continue };
        let ahead = keys
            .iter()
            .filter(|(class, pos)| *class == c.class_id && pos.is_some_and(|p| p < me))
            .count();
        c.class_position = Some(ahead as u32 + 1);
    }
}

fn is_pace_car(telem: Option<&View<'_>>) -> bool {
    telem.and_then(|t| t.i64("mVehicleClass")) == Some(LMU_CLASS_PACE_CAR)
}

struct CarCtx<'a> {
    flavor: Flavor,
    length: Option<f64>,
    race: bool,
    telemetry: &'a HashMap<i32, View<'a>>,
}

fn car(v: &View<'_>, cx: &CarCtx<'_>, t: &mut Tracker) -> Option<CarState> {
    let id = v.i32("mID")?;
    let idx = usize::try_from(id).ok()?;
    let telem = cx.telemetry.get(&id);
    if is_pace_car(telem) {
        return None;
    }
    let vehicle = v.text("mVehicleName");
    let class_name = v.text("mVehicleClass");
    let place = v.u32("mPlace").filter(|p| *p > 0);
    let laps = v.i32("mTotalLaps").filter(|l| *l >= 0);
    let pct = v
        .f64("mLapDist")
        .zip(cx.length)
        .map(|(d, len)| (d / len).rem_euclid(1.0));
    let in_pits = v.bool("mInPits") == Some(true);
    let sector = v.i64("mSector").and_then(sector_index);
    if !in_pits && let (Some(s), Some(p)) = (sector, pct) {
        t.sector(id, s, p);
    }
    let times = sector_times(v, sector);
    let best1 = positive(v.f64("mBestSector1"));
    let best2 = positive(v.f64("mBestSector2"))
        .zip(best1)
        .and_then(|(b, a)| positive(Some(b - a)));
    let finish = v.i64("mFinishStatus");
    let lap_invalidated = match cx.flavor {
        Flavor::Lmu => telem.and_then(|t| t.bool("mLapInvalidated")),
        Flavor::Rf2 => v.i64("mCountLapFlag").map(|f| f != COUNT_LAP_AND_TIME),
    };
    let gap = if !cx.race {
        None
    } else if place == Some(1) {
        Some(0.0)
    } else if v.i64("mLapsBehindLeader") == Some(0) {
        v.f64("mTimeBehindLeader").filter(|g| *g >= 0.0)
    } else {
        None
    };
    let number = vehicle
        .as_deref()
        .and_then(car_number)
        .unwrap_or_else(|| id.to_string());
    Some(CarState {
        idx,
        number,
        driver: v.text("mDriverName").unwrap_or_default(),
        team: v.text("mPitGroup"),
        car_name: telem
            .and_then(|t| t.text("mVehicleModel"))
            .or_else(|| vehicle.clone()),
        class_id: class_name.as_deref().map(class_id),
        class_name,
        rating: None,
        is_player: v.bool("mIsPlayer") == Some(true),
        position: place,
        class_position: None,
        lap: laps.map(|l| l + 1),
        laps_completed: laps,
        lap_dist_pct: pct,
        on_pit_road: in_pits,
        surface: surface(v, telem, cx.flavor),
        last_lap_s: positive(v.f64("mLastLapTime")),
        best_lap_s: positive(v.f64("mBestLapTime")),
        gap_to_leader_s: gap,
        est_lap_s: positive(v.f64("mEstimatedLapTime")),
        extra: CarExtra {
            tyre_compound: telem.and_then(compound),
            flags: car_flags(v),
            gear: telem.and_then(|t| t.i32("mGear")),
            rpm: telem.and_then(|t| t.f64("mEngineRPM")),
            speed_mps: norm(v, "mLocalVel"),
            lap_invalidated,
            retired: finish.map(|f| f >= DNF),
            best_sector_s: vec![best1, best2, t.best_s3(id, times[2])],
            sector_s: times,
            grid_position: if cx.race {
                v.u32("mQualification").filter(|q| *q > 0)
            } else {
                None
            },
            out_reason: match finish {
                Some(DNF) => Some("DNF".into()),
                Some(DQ) => Some("DQ".into()),
                _ => None,
            },
            ..Default::default()
        },
    })
}

fn tyre(w: &View<'_>, i: usize) -> Tyre {
    let temps = w.arr::<3>("mTemperature").map(celsius);
    Tyre {
        hot_kpa: positive(w.f64("mPressure")),
        temp_c: across(i, temps),
        tread: [None, w.f64("mWear").map(|x| x.clamp(0.0, 1.0)), None],
        core_c: celsius(w.f64("mTireCarcassTemperature")),
        ..Default::default()
    }
}

fn wheel(w: &View<'_>, i: usize) -> Wheel {
    let radius = w
        .f64("mStaticUndeflectedRadius")
        .filter(|r| *r > 0.0)
        .map(|cm| cm / 100.0);
    Wheel {
        speed_mps: w.f64("mRotation").zip(radius).map(|(r, m)| r.abs() * m),
        pressure_kpa: positive(w.f64("mPressure")),
        surface_c: across(i, w.arr::<3>("mTemperature").map(celsius)),
        ride_height_m: w.f64("mRideHeight"),
        load_n: w.f64("mTireLoad"),
        camber_rad: w.f64("mCamber"),
        travel_m: w.f64("mSuspensionDeflection"),
        brake_temp_c: w.f64("mBrakeTemp"),
        ..Default::default()
    }
}

fn damage(t: &View<'_>, wheels: &[Option<View<'_>>; 4]) -> Damage {
    let dents = t
        .arr::<8>("mDentSeverity")
        .into_iter()
        .flatten()
        .max_by(f64::total_cmp)
        .map(|d| (d / DENT_MAX).clamp(0.0, 1.0));
    let detached = t.bool("mDetached") == Some(true);
    let wheel_off = wheels.each_ref().map(|w| {
        w.as_ref()
            .and_then(|w| w.bool("mDetached"))
            .filter(|d| *d)
            .map(|_| 1.0)
    });
    let aero = if detached && wheel_off.iter().any(Option::is_some) {
        Some(1.0)
    } else if detached {
        Some(dents.unwrap_or(0.0).max(DETACHED_DAMAGE))
    } else {
        dents
    };
    Damage {
        aero,
        suspension: wheel_off,
        ..Default::default()
    }
}

fn controls(t: &View<'_>, flavor: Flavor) -> Vec<Control> {
    let mut out = Vec::new();
    let mut put = |id: &str, v: Option<f64>| {
        if let Some(v) = v {
            out.push(Control {
                id: id.into(),
                value: (v * 1e4).round() / 1e4,
            });
        }
    };
    put(
        "brake_bias",
        t.f64("mRearBrakeBias")
            .filter(|r| *r > 0.0 && *r < 1.0)
            .map(|r| (1.0 - r) * 100.0),
    );
    if flavor == Flavor::Lmu {
        for (id, value, max) in [
            ("traction_control", "mTC", "mTCMax"),
            ("traction_control_slip", "mTCSlip", "mTCSlipMax"),
            ("traction_control_cut", "mTCCut", "mTCCutMax"),
            ("abs", "mABS", "mABSMax"),
            ("ers_mode", "mMotorMap", "mMotorMapMax"),
            ("brake_migration", "mMigration", "mMigrationMax"),
            ("anti_roll_front", "mFrontAntiSway", "mFrontAntiSwayMax"),
            ("anti_roll_rear", "mRearAntiSway", "mRearAntiSwayMax"),
        ] {
            let has = t.f64(max).is_some_and(|m| m > 0.0);
            put(id, t.f64(value).filter(|_| has));
        }
    }
    out
}

fn warnings(t: &View<'_>, wheels: &[Option<View<'_>>; 4]) -> Vec<Warning> {
    let mut w = Vec::new();
    if t.bool("mOverheating") == Some(true) {
        w.push(Warning::WaterTemp);
    }
    if t.i64("mSpeedLimiter").is_some_and(|l| l > 0) {
        w.push(Warning::PitLimiter);
    }
    let any = |f: &str| wheels.iter().flatten().any(|v| v.bool(f) == Some(true));
    if any("mFlat") {
        w.push(Warning::FlatTyre);
    }
    if t.bool("mDetached") == Some(true) || any("mDetached") {
        w.push(Warning::Damage);
    }
    w
}

fn player(
    p: &Parts<'_>,
    t: &View<'_>,
    me: Option<&View<'_>>,
    time_s: f64,
    tracker: &mut Tracker,
) -> PlayerTelemetry {
    let flavor = p.isi.flavor;
    let wv = wheel_views(t, flavor);
    let tyres: [Tyre; 4] =
        std::array::from_fn(|i| wv[i].as_ref().map_or_else(Tyre::default, |w| tyre(w, i)));
    let wheels: [Wheel; 4] =
        std::array::from_fn(|i| wv[i].as_ref().map_or_else(Wheel::default, |w| wheel(w, i)));
    let [tlf, trf, tlr, trr] = tyres;
    let [wlf, wrf, wlr, wrr] = wheels;
    let fuel = t.f64("mFuel").filter(|f| *f >= 0.0);
    let range = positive(t.f64("mPhysicalSteeringWheelRange"))
        .or_else(|| positive(t.f64("mVisualSteeringWheelRange")));
    let in_stall =
        me.and_then(|v| Some(v.bool("mInGarageStall")? || v.i64("mPitState")? == PIT_STOPPED));
    let hybrid = t.i64("mElectricBoostMotorState").is_some_and(|s| s > 0);
    let battery = match flavor {
        Flavor::Lmu => t.f64("mStateOfCharge").map(|s| s / 100.0),
        Flavor::Rf2 => t.f64("mBatteryChargeFraction"),
    }
    .filter(|_| hybrid)
    .map(|b| b.clamp(0.0, 1.0));
    let drs_status = t.i64("mRearFlapLegalStatus");
    let drs_known = flavor == Flavor::Rf2 && drs_status.is_some_and(|s| s > 0);
    let lap_start = t.f64("mLapStartET");
    PlayerTelemetry {
        on_track: p.info.bool("mInRealtime") == Some(true) && in_stall != Some(true),
        speed_mps: norm(t, "mLocalVel"),
        rpm: t.f64("mEngineRPM"),
        gear: t.i32("mGear"),
        throttle: t.f64("mUnfilteredThrottle"),
        brake: t.f64("mUnfilteredBrake"),
        fuel_l: fuel,
        fuel_capacity_l: positive(t.f64("mFuelCapacity")),
        fuel_use_lph: tracker.fuel_flow(time_s, fuel),
        incidents: None,
        current_lap_s: t
            .f64("mElapsedTime")
            .zip(lap_start)
            .map(|(e, s)| e - s)
            .filter(|l| *l >= 0.0),
        delta_to_best_s: finite(t.f64("mDeltaBest")),
        water_temp_c: t.f64("mEngineWaterTemp"),
        oil_temp_c: t.f64("mEngineOilTemp"),
        car: CarTelemetry {
            clutch: t.f64("mFilteredClutch").map(|c| (1.0 - c).clamp(0.0, 1.0)),
            steering_rad: t
                .f64("mUnfilteredSteering")
                .zip(range)
                .map(|(s, deg)| (-s * deg / 2.0).to_radians()),
            yaw_rate_rps: t.f64("mLocalRot.y").map(|y| -y),
            lat_accel_mps2: t.f64("mLocalAccel.x"),
            long_accel_mps2: t.f64("mLocalAccel.z").map(|z| -z),
            velocity_x_mps: t.f64("mLocalVel.z").map(|z| -z),
            velocity_y_mps: t.f64("mLocalVel.x"),
            abs_active: t.bool("mABSActive"),
            warnings: warnings(t, &wv),
            tyres: Tyres {
                lf: tlf,
                rf: trf,
                lr: tlr,
                rr: trr,
                live: true,
            },
            tyre_compound: compound(t),
            pit: PitState {
                in_stall,
                speed_limit_mps: p
                    .extended
                    .and_then(|e| positive(e.f64("mCurrentPitSpeedLimit"))),
                // Stopped in the box: the crew at work until it leaves.
                service_active: me
                    .and_then(|v| v.i64("mPitState"))
                    .map(|s| s == PIT_STOPPED),
                planned: me
                    .filter(|v| v.i64("mPitState") == Some(PIT_REQUEST))
                    .map(|_| "player requested".into()),
                ..Default::default()
            },
            controls: controls(t, flavor),
            drs_active: drs_known.then(|| t.i64("mRearFlapActivated").is_some_and(|a| a > 0)),
            drs_available: drs_known.then_some(drs_status == Some(DRS_ALLOWED)),
            battery_pct: battery,
            wheels: Some(Wheels {
                lf: wlf,
                rf: wrf,
                lr: wlr,
                rr: wrr,
            }),
            damage: Some(damage(t, &wv)),
            tc_active: t.bool("mTCActive"),
            redline_rpm: positive(t.f64("mEngineMaxRPM")),
            ..Default::default()
        },
    }
}

fn weather(p: &Parts<'_>) -> Weather {
    let i = &p.info;
    Weather {
        air_temp_c: i.f64("mAmbientTemp"),
        track_temp_c: i.f64("mTrackTemp"),
        wetness: i.f64("mAvgPathWetness").filter(|w| *w >= 0.0).map(wetness),
        precipitation: i.f64("mRaining").map(|r| r.clamp(0.0, 1.0)),
        wind_mps: norm(i, "mWind"),
        skies: i.i64("mCloudCoverage").map(|c| skies(c).into()),
        // Five bands from green to saturated: the middle of each.
        rubber: i
            .i64("mTrackGripLevel")
            .filter(|g| (0..=4).contains(g))
            .map(|g| (g as f64 + 0.5) / 5.0),
        ..Default::default()
    }
}

/// The sample as normalized telemetry.
pub fn build_frame(p: &Parts<'_>, t: &mut Tracker, tick: u64, timestamp_ms: i64) -> Frame {
    let flavor = p.isi.flavor;
    let info = &p.info;
    let session = info.i32("mSession");
    let track = info.text("mTrackName");
    let et = info.f64("mCurrentET");
    let game_phase = info.i64("mGamePhase").and_then(|g| u8::try_from(g).ok());
    let m = t.begin(game(flavor), session, track.clone(), et, game_phase);
    let kind = kind(session);
    let length = positive(info.f64("mLapDist"));
    let telem_time = p.player_telem.and_then(|v| v.f64("mElapsedTime"));
    let time_s = match (et, telem_time) {
        (Some(a), Some(b)) => a.max(b),
        (a, b) => a.or(b).unwrap_or(0.0),
    };
    let cx = CarCtx {
        flavor,
        length,
        race: kind == SessionKind::Race,
        telemetry: &p.telemetry,
    };
    let mut cars: Vec<CarState> = p.vehicles.iter().filter_map(|v| car(v, &cx, t)).collect();
    class_positions(&mut cars);
    let me = p
        .vehicles
        .iter()
        .find(|v| v.bool("mIsPlayer") == Some(true));
    let player_idx = me
        .and_then(|v| v.i32("mID"))
        .and_then(|id| usize::try_from(id).ok())
        .filter(|i| cars.iter().any(|c| c.idx == *i));
    let player_finished = me.and_then(|v| v.i64("mFinishStatus")) == Some(FINISHED);
    let mut flags = session_flags(info, m.phase);
    if let Some(v) = me {
        flags.extend(car_flags(v));
    }
    let leader_laps = cars
        .iter()
        .find(|c| c.position == Some(1))
        .and_then(|c| c.laps_completed);
    let laps_total = info.i32("mMaxLaps").filter(|l| (1..10_000).contains(l));
    let end = positive(info.f64("mEndET"));
    let remaining = positive(info.f64("mSessionTimeRemaining"))
        .or_else(|| end.zip(et).map(|(e, now)| (e - now).max(0.0)));
    let time_of_day = positive(info.f64("mTimeOfDay")).or_else(|| match flavor {
        Flavor::Rf2 => info
            .f64("mStartET")
            .zip(et)
            .map(|(s, now)| (s + now).rem_euclid(86_400.0)),
        Flavor::Lmu => None,
    });
    let player = p
        .player_telem
        .as_ref()
        .map(|tv| player(p, tv, me, time_s, t));
    Frame {
        game: game(flavor).into(),
        tick,
        timestamp_ms,
        session: SessionState {
            session_num: m.session_num,
            kind,
            phase: phase(m.phase, player_finished),
            time_s,
            time_remaining_s: remaining,
            laps_remaining: laps_total
                .zip(leader_laps)
                .map(|(total, done)| (total - done).max(0)),
            laps_total,
            flags: sorted(flags),
            track: track.map(|name| TrackInfo {
                name,
                config: None,
                length_m: length,
                sectors: t.sector_starts(),
            }),
            uid: Some(m.uid),
            time_total_s: end,
            time_of_day_s: time_of_day,
            pace_mode: None,
            incident_limit: None,
            cautions: None,
            caution_laps: None,
        },
        player_car_idx: player_idx,
        player,
        cars,
        weather: Some(weather(p)),
    }
}

/// One channel per field of `views`, its values across them in an array.
fn columns(prefix: &str, views: &[View<'_>]) -> Vec<Channel> {
    let mut out: Vec<Channel> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for (i, v) in views.iter().enumerate() {
        for c in v.channels(prefix) {
            let k = *at.entry(c.name.clone()).or_insert_with(|| {
                out.push(Channel {
                    value: Value::Array(vec![Value::Null; views.len()]),
                    ..c.clone()
                });
                out.len() - 1
            });
            if let Value::Array(a) = &mut out[k].value {
                a[i] = c.value;
            }
        }
    }
    out
}

/// Every field the game shared, under its own name.
pub fn channels(p: &Parts<'_>) -> Vec<Channel> {
    let mut out = p.info.channels("scoringInfo");
    if let Some(t) = &p.player_telem {
        out.extend(t.channels("telemInfo"));
    }
    let me = p
        .vehicles
        .iter()
        .find(|v| v.bool("mIsPlayer") == Some(true));
    if let Some(v) = me {
        out.extend(v.channels("vehScoringInfo"));
    }
    out.extend(columns("vehicles", &p.vehicles));
    if let Some(g) = &p.generic {
        out.extend(g.channels("generic"));
    }
    if let Some(r) = &p.rules
        && let Some(tr) = r.sub("mTrackRules")
    {
        out.extend(tr.channels("rules.mTrackRules"));
        let count = |field: &str| {
            tr.i64(field)
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(0)
                .min(RF2_MAX_VEHICLES)
        };
        for (field, array) in [
            ("mNumParticipants", "mParticipants"),
            ("mNumActions", "mActions"),
        ] {
            let views: Vec<View<'_>> = (0..count(field))
                .filter_map(|i| r.sub(&format!("{array}[{i}]")))
                .collect();
            out.extend(columns(&format!("rules.{array}"), &views));
        }
    }
    if let Some(e) = &p.extended {
        out.extend(e.channels("extended"));
        let slot = me
            .and_then(|v| v.i32("mID"))
            .and_then(|id| usize::try_from(id).ok())
            .map(|id| id % RF2_MAX_MAPPED_IDS);
        if let Some(d) = slot.and_then(|s| e.sub(&format!("mTrackedDamages[{s}]"))) {
            out.extend(d.channels("extended.mTrackedDamages[player]"));
        }
    }
    if let Some(v) = &p.pit_info {
        out.extend(v.channels("pitInfo"));
    }
    if let Some(v) = &p.weather {
        out.extend(v.channels("weather"));
    }
    out
}

/// The game's own description of the session, for `Extras.info`.
pub fn info(p: &Parts<'_>) -> Value {
    let i = &p.info;
    let mut classes: Vec<String> = Vec::new();
    let cars: Vec<Value> = p
        .vehicles
        .iter()
        .map(|v| {
            let id = v.i32("mID");
            let t = id.and_then(|id| p.telemetry.get(&id));
            let class = v.text("mVehicleClass");
            if let Some(c) = &class
                && !classes.contains(c)
            {
                classes.push(c.clone());
            }
            let name = v.text("mVehicleName");
            json!({
                "id": id,
                "driver": v.text("mDriverName"),
                "vehicle": name,
                "number": name.as_deref().and_then(car_number),
                "model": t.and_then(|t| t.text("mVehicleModel")),
                "class": class,
                "team": v.text("mPitGroup"),
                "file": v.text("mVehFilename"),
                "steam_id": v.f64("mSteamID"),
                "upgrade_pack": v.text("mUpgradePack"),
                "control": v.i64("mControl"),
                "is_player": v.bool("mIsPlayer"),
                "pace_car": is_pace_car(t),
            })
        })
        .collect();
    let mut out = json!({
        "game": game(p.isi.flavor),
        "track": i.text("mTrackName"),
        "track_length_m": i.f64("mLapDist"),
        "session": i.i64("mSession"),
        "max_laps": i.i64("mMaxLaps"),
        "end_et_s": i.f64("mEndET"),
        "player_name": i.text("mPlayerName"),
        "player_file": i.text("mPlrFileName"),
        "server": i.text("mServerName"),
        "game_mode": i.i64("mGameMode"),
        "max_players": i.i64("mMaxPlayers"),
        "fixed_setup": i.bool("mIsFixedSetup"),
        "track_limits_steps_per_penalty": i.i64("mTrackLimitsStepsPerPenalty"),
        "track_limits_steps_per_point": i.i64("mTrackLimitsStepsPerPoint"),
        "classes": classes,
        "cars": cars,
    });
    if let Some(g) = &p.generic {
        out["game_version"] = json!(g.i64("gameVersion"));
    }
    if let Some(paths) = &p.paths {
        out["paths"] = Value::Object(paths.object());
    }
    if let Some(s) = &p.stream {
        out["results_stream"] = json!(s);
    }
    if let Some(e) = &p.extended {
        out["plugin_version"] = json!(e.text("mVersion"));
        if let Some(ph) = e.sub("mPhysics") {
            out["physics"] = Value::Object(ph.object());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::testutil::Image;

    const ME: usize = 1;

    /// Three cars at Spa in a race, the player second; two classes.
    fn race(flavor: Flavor) -> Image {
        let mut img = Image::new(flavor);
        let i = &mut img.info;
        i.text("mTrackName", "Spa-Francorchamps");
        i.set("mSession", 10.0);
        i.set("mCurrentET", 600.0);
        i.set("mEndET", 3600.0);
        i.set("mMaxLaps", 2_147_483_647.0);
        i.set("mLapDist", 7000.0);
        i.set("mGamePhase", 5.0);
        i.set("mYellowFlagState", 0.0);
        i.set("mInRealtime", 1.0);
        i.set("mAmbientTemp", 18.5);
        i.set("mTrackTemp", 24.0);
        i.set("mRaining", 0.0);
        i.set("mAvgPathWetness", 0.0);
        i.set("mStartET", 50_400.0);
        i.set("mWind.x", 3.0);
        i.set("mWind.z", 4.0);
        for (id, name, place, class) in [
            (10, "Toyota Gazoo Racing #7:LM", 1, "Hypercar"),
            (11, "Ferrari AF Corse #51", 2, "Hypercar"),
            (12, "Manthey #92", 3, "GT3"),
        ] {
            let k = img.add(id);
            let s = &mut img.car(k).scoring;
            s.text("mDriverName", &format!("Driver {id}"));
            s.text("mVehicleName", name);
            s.text("mVehicleClass", class);
            s.text("mPitGroup", &format!("Team {id}"));
            s.set("mPlace", f64::from(place));
            s.set("mTotalLaps", 5.0);
            s.set("mLapDist", 3500.0);
            s.set("mSector", 2.0);
            s.set("mLastLapTime", 120.0);
            s.set("mBestLapTime", 119.5);
            s.set("mLastSector1", 30.0);
            s.set("mLastSector2", 75.0);
            s.set("mBestSector1", 29.5);
            s.set("mBestSector2", 74.0);
            s.set("mCurSector1", 31.0);
            s.set("mCurSector2", -1.0);
            s.set("mTimeBehindLeader", f64::from(place - 1) * 2.5);
            s.set("mEstimatedLapTime", 121.0);
            s.set("mQualification", f64::from(4 - place));
            s.set("mCountLapFlag", 2.0);
            s.set("mLocalVel.z", -60.0);
            let t = &mut img.car(k).telem;
            t.set("mGear", 5.0);
            t.set("mEngineRPM", 7000.0);
            t.text("mFrontTireCompoundName", "Medium");
            t.text("mRearTireCompoundName", "Medium");
        }
        img.player = Some(ME);
        let t = &mut img.car(ME).telem;
        t.set("mElapsedTime", 600.02);
        t.set("mLapStartET", 540.0);
        t.set("mFuel", 40.0);
        t.set("mFuelCapacity", 90.0);
        t.set("mLocalVel.z", -50.0);
        t.set("mLocalVel.x", 1.0);
        t.set("mLocalAccel.x", 3.0);
        t.set("mLocalAccel.z", 4.0);
        t.set("mLocalRot.y", 0.2);
        t.set("mUnfilteredThrottle", 0.8);
        t.set("mUnfilteredBrake", 0.1);
        t.set("mFilteredClutch", 0.25);
        t.set("mUnfilteredSteering", 0.5);
        t.set("mPhysicalSteeringWheelRange", 540.0);
        t.set("mRearBrakeBias", 0.455);
        t.set("mEngineWaterTemp", 90.0);
        t.set("mEngineOilTemp", 100.0);
        t.set("mEngineMaxRPM", 8500.0);
        t.set("mDeltaBest", -0.3);
        let wheels = wheels_field(flavor);
        for w in 0..4 {
            let at = |f: &str| format!("{wheels}[{w}].{f}");
            t.set_all(&at("mTemperature"), &[353.15, 363.15, 373.15]);
            t.set(&at("mTireCarcassTemperature"), 368.15);
            t.set(&at("mPressure"), 180.0);
            t.set(&at("mWear"), 0.9);
            t.set(&at("mBrakeTemp"), 450.0);
            t.set(&at("mRideHeight"), 0.05);
            t.set(&at("mSuspensionDeflection"), 0.02);
            t.set(&at("mTireLoad"), 4000.0);
            t.set(&at("mCamber"), -0.05);
            t.set(&at("mRotation"), -100.0);
            t.set(&at("mStaticUndeflectedRadius"), 34.0);
        }
        img
    }

    fn frame(img: &Image, t: &mut Tracker) -> Frame {
        let snap = img.snapshot();
        build_frame(&snap.parts().unwrap(), t, 3, 1_000)
    }

    fn both() -> [Flavor; 2] {
        [Flavor::Lmu, Flavor::Rf2]
    }

    #[test]
    fn session_and_cars() {
        for flavor in both() {
            let f = frame(&race(flavor), &mut Tracker::default());
            assert_eq!(f.game, game(flavor));
            assert_eq!((f.tick, f.timestamp_ms), (3, 1_000));
            let s = &f.session;
            assert_eq!(s.kind, SessionKind::Race);
            assert_eq!(s.phase, SessionPhase::Racing);
            assert_eq!(s.flags, vec![Flag::Green]);
            assert_eq!(s.time_s, 600.02, "the fresher telemetry clock");
            assert_eq!(s.time_total_s, Some(3600.0));
            assert_eq!(s.time_remaining_s, Some(3000.0));
            assert_eq!((s.laps_total, s.laps_remaining), (None, None));
            let track = s.track.as_ref().unwrap();
            assert_eq!(track.name, "Spa-Francorchamps");
            assert_eq!(track.length_m, Some(7000.0));
            assert_eq!(s.session_num, 1);
            assert!(s.uid.is_some());
            assert_eq!(f.cars.len(), 3);
            assert_eq!(f.player_car_idx, Some(11));
            let me = f.player_car().unwrap();
            assert!(me.is_player);
            assert_eq!(me.number, "51");
            assert_eq!(me.driver, "Driver 11");
            assert_eq!(me.team.as_deref(), Some("Team 11"));
            assert_eq!(me.car_name.as_deref(), Some("Ferrari AF Corse #51"));
            assert_eq!(me.class_name.as_deref(), Some("Hypercar"));
            assert_eq!(me.class_id, Some(class_id("Hypercar")));
            assert_eq!((me.position, me.class_position), (Some(2), Some(2)));
            assert_eq!((me.lap, me.laps_completed), (Some(6), Some(5)));
            assert_eq!(me.lap_dist_pct, Some(0.5));
            assert_eq!(me.gap_to_leader_s, Some(2.5));
            assert_eq!(me.last_lap_s, Some(120.0));
            assert_eq!(me.best_lap_s, Some(119.5));
            assert_eq!(me.est_lap_s, Some(121.0));
            assert_eq!(me.surface, TrackSurface::OnTrack);
            let x = &me.extra;
            // In sector 2: this lap's first sector, the last lap's others.
            assert_eq!(x.sector_s, vec![Some(31.0), Some(45.0), Some(45.0)]);
            assert_eq!(x.best_sector_s, vec![Some(29.5), Some(44.5), Some(45.0)]);
            assert_eq!(x.tyre_compound.as_deref(), Some("Medium"));
            assert_eq!((x.gear, x.rpm), (Some(5), Some(7000.0)));
            assert_eq!(x.grid_position, Some(2));
            assert_eq!(x.lap_invalidated, Some(false));
            assert_eq!(x.retired, Some(false));
            assert_eq!(f.car(10).unwrap().gap_to_leader_s, Some(0.0));
            assert_eq!(f.car(10).unwrap().number, "7");
            assert_eq!(f.car(10).unwrap().extra.speed_mps, Some(60.0));
            let gt3 = f.car(12).unwrap();
            assert_eq!((gt3.position, gt3.class_position), (Some(3), Some(1)));
            let w = f.weather.unwrap();
            assert_eq!((w.air_temp_c, w.track_temp_c), (Some(18.5), Some(24.0)));
            assert_eq!(w.wetness, Some(Wetness::Dry));
            assert_eq!(w.wind_mps, Some(5.0));
            assert_eq!(w.precipitation, Some(0.0));
        }
    }

    #[test]
    fn what_only_one_game_tells() {
        let mut img = race(Flavor::Lmu);
        img.info.set("mSessionTimeRemaining", 2990.0);
        img.info.set("mTimeOfDay", 43_200.0);
        img.info.set("mTrackGripLevel", 3.0);
        img.info.set("mCloudCoverage", 2.0);
        img.car(ME).telem.text("mVehicleModel", "Ferrari 499P");
        img.car(ME).telem.set("mLapInvalidated", 1.0);
        let f = frame(&img, &mut Tracker::default());
        assert_eq!(f.session.time_remaining_s, Some(2990.0));
        assert_eq!(f.session.time_of_day_s, Some(43_200.0));
        let me = f.player_car().unwrap();
        assert_eq!(me.car_name.as_deref(), Some("Ferrari 499P"));
        assert_eq!(me.extra.lap_invalidated, Some(true));
        let w = f.weather.unwrap();
        assert_eq!(w.rubber, Some(0.7));
        assert_eq!(w.skies.as_deref(), Some("partly cloudy"));

        let mut img = race(Flavor::Rf2);
        img.car(ME).scoring.set("mCountLapFlag", 1.0);
        let f = frame(&img, &mut Tracker::default());
        // The event starts at 14:00; ten minutes in.
        assert_eq!(f.session.time_of_day_s, Some(51_000.0));
        assert_eq!(f.player_car().unwrap().extra.lap_invalidated, Some(true));
        let w = f.weather.unwrap();
        assert_eq!((w.rubber, w.skies), (None, None), "reserved in rFactor 2");
    }

    #[test]
    fn player_telemetry() {
        for flavor in both() {
            let f = frame(&race(flavor), &mut Tracker::default());
            let p = f.player.unwrap();
            assert!(p.on_track);
            assert_eq!(p.speed_mps, Some(50.00999900019995_f64));
            assert_eq!((p.throttle, p.brake), (Some(0.8), Some(0.1)));
            assert_eq!((p.fuel_l, p.fuel_capacity_l), (Some(40.0), Some(90.0)));
            assert_eq!(p.current_lap_s, Some(600.02 - 540.0));
            assert_eq!(p.delta_to_best_s, Some(-0.3));
            assert_eq!((p.water_temp_c, p.oil_temp_c), (Some(90.0), Some(100.0)));
            let c = &p.car;
            assert_eq!(c.clutch, Some(0.75));
            assert_eq!(c.steering_rad, Some((-135.0f64).to_radians()));
            assert_eq!(c.yaw_rate_rps, Some(-0.2));
            assert_eq!(
                (c.lat_accel_mps2, c.long_accel_mps2),
                (Some(3.0), Some(-4.0))
            );
            assert_eq!(
                (c.velocity_x_mps, c.velocity_y_mps),
                (Some(50.0), Some(1.0))
            );
            assert_eq!(c.redline_rpm, Some(8500.0));
            assert_eq!(c.controls[0].id, "brake_bias");
            assert_eq!(c.controls[0].value, 54.5);
            assert_eq!(c.controls.len(), 1, "no LMU aid has a range here");
            let lf = &c.tyres.lf;
            assert!(c.tyres.live);
            assert_eq!(lf.hot_kpa, Some(180.0));
            let near = |a: Option<f64>, b: f64| (a.unwrap() - b).abs() < 1e-9;
            assert!(near(lf.temp_c[0], 80.0) && near(lf.temp_c[2], 100.0));
            // The right tyres' outer edge is their right.
            assert!(near(c.tyres.rf.temp_c[0], 100.0) && near(c.tyres.rf.temp_c[2], 80.0));
            assert!(near(lf.core_c, 95.0));
            assert_eq!(lf.tread, [None, Some(0.9), None]);
            let w = c.wheels.as_ref().unwrap();
            assert_eq!(w.lf.speed_mps, Some(34.0));
            assert_eq!(w.lf.brake_temp_c, Some(450.0));
            assert_eq!(
                (w.lf.ride_height_m, w.lf.travel_m),
                (Some(0.05), Some(0.02))
            );
            assert_eq!((w.lf.load_n, w.lf.camber_rad), (Some(4000.0), Some(-0.05)));
            let d = c.damage.as_ref().unwrap();
            assert_eq!((d.aero, d.suspension), (Some(0.0), [None; 4]));
            assert!(c.warnings.is_empty());
            assert_eq!(c.battery_pct, None, "not a hybrid");
            assert_eq!((c.drs_active, c.drs_available), (None, None));
            assert_eq!(c.pit.in_stall, Some(false));
        }
    }

    #[test]
    fn lmu_aids_hybrid_and_energy() {
        let mut img = race(Flavor::Lmu);
        let t = &mut img.car(ME).telem;
        for (n, v) in [
            ("mTC", 3.0),
            ("mTCMax", 11.0),
            ("mABS", 2.0),
            ("mABSMax", 0.0),
            ("mMotorMap", 4.0),
            ("mMotorMapMax", 6.0),
            ("mMigration", 1.0),
            ("mMigrationMax", 5.0),
        ] {
            t.set(n, v);
        }
        t.set("mElectricBoostMotorState", 2.0);
        t.set("mStateOfCharge", 64.0);
        t.set("mTCActive", 1.0);
        t.set("mABSActive", 0.0);
        let f = frame(&img, &mut Tracker::default());
        let c = f.player.unwrap().car;
        let ids: Vec<(&str, f64)> = c
            .controls
            .iter()
            .map(|c| (c.id.as_str(), c.value))
            .collect();
        assert_eq!(
            ids,
            [
                ("brake_bias", 54.5),
                ("traction_control", 3.0),
                ("ers_mode", 4.0),
                ("brake_migration", 1.0)
            ]
        );
        assert_eq!(c.battery_pct, Some(0.64));
        assert_eq!((c.tc_active, c.abs_active), (Some(true), Some(false)));

        let mut img = race(Flavor::Rf2);
        let t = &mut img.car(ME).telem;
        t.set("mElectricBoostMotorState", 1.0);
        t.set("mBatteryChargeFraction", 0.5);
        t.set("mRearFlapLegalStatus", 2.0);
        t.set("mRearFlapActivated", 1.0);
        let c = frame(&img, &mut Tracker::default()).player.unwrap().car;
        assert_eq!(c.battery_pct, Some(0.5));
        assert_eq!((c.drs_active, c.drs_available), (Some(true), Some(true)));
        assert_eq!(c.tc_active, None);
    }

    #[test]
    fn damage_and_warnings() {
        for flavor in both() {
            let mut img = race(flavor);
            let wheels = wheels_field(flavor);
            let t = &mut img.car(ME).telem;
            t.set("mDentSeverity[3]", 1.0);
            t.set("mOverheating", 1.0);
            t.set("mSpeedLimiter", 1.0);
            t.set(&format!("{wheels}[1].mFlat"), 1.0);
            let c = frame(&img, &mut Tracker::default()).player.unwrap().car;
            assert_eq!(c.damage.as_ref().unwrap().aero, Some(0.5));
            assert_eq!(
                c.warnings,
                [Warning::WaterTemp, Warning::PitLimiter, Warning::FlatTyre]
            );
            let t = &mut img.car(ME).telem;
            t.set("mDetached", 1.0);
            let c = frame(&img, &mut Tracker::default()).player.unwrap().car;
            assert_eq!(c.damage.as_ref().unwrap().aero, Some(DETACHED_DAMAGE));
            assert!(c.warnings.contains(&Warning::Damage));
            let t = &mut img.car(ME).telem;
            t.set(&format!("{wheels}[2].mDetached"), 1.0);
            let c = frame(&img, &mut Tracker::default()).player.unwrap().car;
            let d = c.damage.unwrap();
            assert_eq!(d.aero, Some(1.0));
            assert_eq!(d.suspension, [None, None, Some(1.0), None]);
        }
    }

    #[test]
    fn flags_of_the_field_and_the_player() {
        for flavor in both() {
            let mut img = race(flavor);
            img.info.set("mGamePhase", 6.0);
            img.info.set("mYellowFlagState", 5.0);
            img.info.set_all("mSectorFlag", &[0.0, 1.0, 0.0]);
            img.car(ME).scoring.set("mFlag", 6.0);
            img.car(ME).scoring.set("mNumPenalties", 1.0);
            let f = frame(&img, &mut Tracker::default());
            assert_eq!(
                f.session.flags,
                sorted(vec![
                    Flag::Caution,
                    Flag::OneLapToGreen,
                    Flag::Yellow,
                    Flag::Blue,
                    Flag::Black
                ])
            );
            assert_eq!(f.session.phase, SessionPhase::Racing);
            assert_eq!(
                f.player_car().unwrap().extra.flags,
                [Flag::Blue, Flag::Black]
            );
            // Pending is a caution too; resuming (6) is not.
            img.info.set("mGamePhase", 5.0);
            img.info.set("mYellowFlagState", 1.0);
            img.info.set_all("mSectorFlag", &[0.0, 0.0, 0.0]);
            img.car(ME).scoring.set("mFlag", 0.0);
            img.car(ME).scoring.set("mNumPenalties", 0.0);
            let f = frame(&img, &mut Tracker::default());
            assert_eq!(f.session.flags, [Flag::Caution, Flag::Green]);
            img.info.set("mYellowFlagState", 6.0);
            let f = frame(&img, &mut Tracker::default());
            assert_eq!(f.session.flags, [Flag::Green]);
            // The full course yellow phase alone is a caution.
            img.info.set("mYellowFlagState", 0.0);
            img.info.set("mGamePhase", 6.0);
            let f = frame(&img, &mut Tracker::default());
            assert_eq!(f.session.flags, [Flag::Caution]);
            img.info.set("mGamePhase", 7.0);
            let f = frame(&img, &mut Tracker::default());
            assert_eq!(f.session.flags, [Flag::Red]);
            img.info.set("mGamePhase", 8.0);
            img.car(ME).scoring.set("mFinishStatus", 3.0);
            let f = frame(&img, &mut Tracker::default());
            assert_eq!(f.session.flags, [Flag::Checkered, Flag::Disqualify]);
            assert_eq!(f.session.phase, SessionPhase::Checkered);
            let me = f.player_car().unwrap();
            assert_eq!(me.surface, TrackSurface::NotInWorld);
            assert_eq!(me.extra.out_reason.as_deref(), Some("DQ"));
            assert_eq!(me.extra.retired, Some(true));
            img.car(ME).scoring.set("mFinishStatus", 1.0);
            let f = frame(&img, &mut Tracker::default());
            assert_eq!(f.session.phase, SessionPhase::CoolDown);
            assert_eq!(f.player_car().unwrap().extra.retired, Some(false));
        }
    }

    #[test]
    fn phases_and_kinds() {
        assert_eq!(phase(Some(0), false), SessionPhase::GetInCar);
        for p in [1, 2, 4] {
            assert_eq!(phase(Some(p), false), SessionPhase::Warmup);
        }
        assert_eq!(phase(Some(3), false), SessionPhase::ParadeLaps);
        assert_eq!(phase(Some(9), false), SessionPhase::Unknown);
        assert_eq!(phase(None, false), SessionPhase::Unknown);
        assert_eq!(kind(Some(0)), SessionKind::Practice);
        assert_eq!(kind(Some(4)), SessionKind::Practice);
        assert_eq!(kind(Some(5)), SessionKind::Qualify);
        assert_eq!(kind(Some(8)), SessionKind::Qualify);
        assert_eq!(kind(Some(9)), SessionKind::Warmup);
        assert_eq!(kind(Some(10)), SessionKind::Race);
        assert_eq!(kind(Some(13)), SessionKind::Race);
        assert_eq!(kind(Some(14)), SessionKind::Other);
        assert_eq!(kind(Some(-1)), SessionKind::Other);
        // Paused: the phase before.
        let mut img = race(Flavor::Lmu);
        let mut t = Tracker::default();
        frame(&img, &mut t);
        img.info.set("mGamePhase", 9.0);
        assert_eq!(frame(&img, &mut t).session.phase, SessionPhase::Racing);
    }

    #[test]
    fn vector_lengths() {
        let mut w = vr_core::layout::Writer::new(&crate::layout::VEC3);
        w.set("x", 3.0).set("y", 4.0).set("z", -12.0);
        let mut o = vr_core::layout::Writer::new(&crate::layout::LMU_SCORING_INFO);
        o.bytes("mWind", &w.bytes);
        assert_eq!(norm(&o.view(), "mWind"), Some(13.0));
        assert_eq!(norm(&o.view(), "mTrackName"), None);
    }

    #[test]
    fn wetness_bands() {
        for (w, want) in [
            (0.0, Wetness::Dry),
            (0.02, Wetness::MostlyDry),
            (0.1, Wetness::VeryLightlyWet),
            (0.2, Wetness::LightlyWet),
            (0.35, Wetness::ModeratelyWet),
            (0.55, Wetness::VeryWet),
            (0.8, Wetness::ExtremelyWet),
        ] {
            assert_eq!(wetness(w), want, "{w}");
            if w > 0.0 {
                assert_ne!(wetness(w - 1e-9), want, "{w}");
            }
        }
        assert_eq!(skies(0), "clear");
        assert_eq!(skies(1), "partly cloudy");
        assert_eq!(skies(3), "mostly cloudy");
        assert_eq!(skies(4), "overcast");
        assert_eq!(skies(10), "overcast");
    }

    #[test]
    fn pits_surfaces_and_laps() {
        for flavor in both() {
            let mut img = race(flavor);
            img.info.set("mMaxLaps", 20.0);
            img.car(0).scoring.set("mTotalLaps", 7.0);
            img.car(ME).scoring.set("mInPits", 1.0);
            img.car(ME).scoring.set("mPitState", 3.0);
            img.car(ME).scoring.set("mLapsBehindLeader", 1.0);
            img.car(2).scoring.set("mPitState", 2.0);
            img.car(2).scoring.set("mPlace", 0.0);
            let f = frame(&img, &mut Tracker::default());
            assert_eq!(
                (f.session.laps_total, f.session.laps_remaining),
                (Some(20), Some(13))
            );
            let me = f.player_car().unwrap();
            assert!(me.on_pit_road);
            assert_eq!(me.surface, TrackSurface::InPitStall);
            assert_eq!(me.gap_to_leader_s, None, "a lap down");
            let p = f.player.as_ref().unwrap();
            assert!(!p.on_track);
            assert_eq!(p.car.pit.in_stall, Some(true));
            assert_eq!(p.car.pit.service_active, Some(true));
            let other = f.car(12).unwrap();
            assert_eq!(other.surface, TrackSurface::ApproachingPits);
            assert_eq!((other.position, other.class_position), (None, None));

            img.car(ME).scoring.set("mPitState", 1.0);
            img.car(ME).scoring.set("mInPits", 0.0);
            let wheels = wheels_field(flavor);
            for w in 0..3 {
                img.car(ME)
                    .telem
                    .set(&format!("{wheels}[{w}].mSurfaceType"), 2.0 + f64::from(w));
            }
            let f = frame(&img, &mut Tracker::default());
            assert_eq!(f.player_car().unwrap().surface, TrackSurface::OffTrack);
            let pit = f.player.unwrap().car.pit;
            assert_eq!(pit.planned.as_deref(), Some("player requested"));
            assert_eq!(pit.service_active, Some(false), "requested, not stopped");
            // Two wheels in the grass are still on track.
            img.car(ME)
                .telem
                .set(&format!("{wheels}[2].mSurfaceType"), 5.0);
            let f = frame(&img, &mut Tracker::default());
            assert_eq!(f.player_car().unwrap().surface, TrackSurface::OnTrack);
        }
    }

    #[test]
    fn the_pace_car_and_practice() {
        let mut img = race(Flavor::Lmu);
        img.car(2).telem.set("mVehicleClass", 8.0);
        img.info.set("mSession", 1.0);
        let f = frame(&img, &mut Tracker::default());
        assert_eq!(f.cars.len(), 2);
        assert_eq!(f.session.kind, SessionKind::Practice);
        let me = f.player_car().unwrap();
        assert_eq!(me.gap_to_leader_s, None, "race only");
        assert_eq!(me.extra.grid_position, None, "race only");
        let p = info(&img.snapshot().parts().unwrap());
        assert_eq!(p["cars"][2]["pace_car"], true);
        assert_eq!(p["classes"], json!(["Hypercar", "GT3"]));
    }

    #[test]
    fn numbers_and_classes() {
        assert_eq!(car_number("Toyota #7:LM").as_deref(), Some("7"));
        assert_eq!(car_number("#123"), Some("123".into()));
        assert_eq!(car_number("No number #"), None);
        assert_eq!(car_number("Plain"), None);
        assert_eq!(class_id("GT3"), 1_812_731_170);
        assert_ne!(class_id("Hypercar"), class_id("GT3"));
        assert_eq!(sector_index(3), None);
        let mut img = race(Flavor::Rf2);
        img.car(0).scoring.text("mVehicleName", "Unnumbered");
        let f = frame(&img, &mut Tracker::default());
        assert_eq!(f.car(10).unwrap().number, "10", "the slot id");
    }

    #[test]
    fn sector_times_follow_the_lap() {
        let mut img = race(Flavor::Lmu);
        let s = &mut img.car(ME).scoring;
        s.set("mSector", 0.0);
        s.set("mCurSector2", 77.0);
        let f = frame(&img, &mut Tracker::default());
        assert_eq!(
            f.player_car().unwrap().extra.sector_s,
            vec![Some(31.0), Some(46.0), Some(45.0)]
        );
        let s = &mut img.car(ME).scoring;
        s.set("mSector", 1.0);
        s.set("mLastSector1", -1.0);
        let f = frame(&img, &mut Tracker::default());
        assert_eq!(
            f.player_car().unwrap().extra.sector_s,
            vec![None, None, Some(45.0)]
        );
    }

    #[test]
    fn no_player_no_player_telemetry() {
        let mut img = race(Flavor::Rf2);
        img.player = None;
        let f = frame(&img, &mut Tracker::default());
        assert_eq!((f.player_car_idx, f.player), (None, None));
        assert!(f.cars.iter().all(|c| !c.is_player));
    }

    #[test]
    fn every_field_as_a_channel() {
        let img = race(Flavor::Lmu);
        let snap = img.snapshot();
        let p = snap.parts().unwrap();
        let ch = channels(&p);
        let value = |n: &str| ch.iter().find(|c| c.name == n).map(|c| c.value.clone());
        assert_eq!(
            value("scoringInfo.mTrackName"),
            Some(json!("Spa-Francorchamps"))
        );
        assert_eq!(value("telemInfo.mFuel"), Some(json!(40.0)));
        assert_eq!(value("telemInfo.mWheels[0].mPressure"), Some(json!(180.0)));
        assert_eq!(value("vehScoringInfo.mPlace"), Some(json!(2)));
        assert_eq!(value("vehicles.mPlace"), Some(json!([1, 2, 3])));
        assert_eq!(
            value("vehicles.mLocalVel.z"),
            Some(json!([-60.0, -60.0, -60.0]))
        );
        assert!(value("generic.gameVersion").is_some());
        let u = ch.iter().find(|c| c.name == "telemInfo.mFuel").unwrap();
        assert_eq!(u.unit, "L");
        let names: std::collections::HashSet<&str> = ch.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names.len(), ch.len(), "no name twice");

        let mut img = race(Flavor::Rf2);
        let mut rules = vr_core::layout::Writer::new(&crate::layout::RF2_RULES);
        rules.set("mTrackRules.mNumParticipants", 2.0);
        rules.set("mParticipants[1].mPlace", 4.0);
        rules.set("mTrackRules.mNumActions", 1.0);
        let mut ext = vr_core::layout::Writer::new(&crate::layout::RF2_EXTENDED);
        ext.text("mVersion", "3.7.15.1");
        ext.set("mCurrentPitSpeedLimit", 22.2);
        ext.set("mTrackedDamages[11].mMaxImpactMagnitude", 1500.0);
        ext.set("mPhysics.mTractionControl", 2.0);
        img.rf2_extra.rules = rules.bytes;
        img.rf2_extra.extended = ext.bytes;
        img.rf2_extra.pit_info = vr_core::layout::Writer::new(&crate::layout::RF2_PIT_INFO).bytes;
        img.rf2_extra.weather = vr_core::layout::Writer::new(&crate::layout::RF2_WEATHER).bytes;
        let snap = img.snapshot();
        let p = snap.parts().unwrap();
        let ch = channels(&p);
        let value = |n: &str| ch.iter().find(|c| c.name == n).map(|c| c.value.clone());
        assert_eq!(value("telemInfo.mWheel[0].mPressure"), Some(json!(180.0)));
        assert_eq!(value("rules.mParticipants.mPlace"), Some(json!([0, 4])));
        assert_eq!(value("rules.mActions.mID"), Some(json!([0])));
        assert_eq!(value("extended.mVersion"), Some(json!("3.7.15.1")));
        assert_eq!(
            value("extended.mTrackedDamages[player].mMaxImpactMagnitude"),
            Some(json!(1500.0))
        );
        assert!(value("pitInfo.mPitMenu.mCategoryIndex").is_some());
        assert!(value("weather.mWeatherInfo.mCloudiness").is_some());
        assert_eq!(value("vehicles.mSteamID"), None, "LMU only");
        let f = build_frame(&p, &mut Tracker::default(), 0, 0);
        let limit = f.player.unwrap().car.pit.speed_limit_mps.unwrap();
        assert!((limit - 22.2).abs() < 1e-5, "{limit}");
        let i = info(&p);
        assert_eq!(i["plugin_version"], "3.7.15.1");
        assert_eq!(i["physics"]["mTractionControl"], 2);
        assert_eq!(i["cars"][1]["number"], "51");
    }

    #[test]
    fn lmu_info() {
        let img = race(Flavor::Lmu);
        let snap = img.snapshot();
        let i = info(&snap.parts().unwrap());
        assert_eq!(i["game"], "lmu");
        assert_eq!(i["track"], "Spa-Francorchamps");
        assert_eq!(i["track_length_m"], 7000.0);
        assert_eq!(i["session"], 10);
        assert_eq!(i["cars"][1]["driver"], "Driver 11");
        assert_eq!(i["cars"][1]["is_player"], true);
        assert!(i["paths"].is_object());
        assert_eq!(i["game_version"], 0);
        assert!(i.get("results_stream").is_none(), "empty");
    }

    #[test]
    fn sectors_and_best_s3_through_the_tracker() {
        let mut img = race(Flavor::Rf2);
        let mut t = Tracker::default();
        for (lap, (sector, dist)) in [(1, 100.0), (2, 2100.0), (0, 4900.0)]
            .into_iter()
            .cycle()
            .take(7)
            .enumerate()
        {
            let s = &mut img.car(ME).scoring;
            s.set("mSector", f64::from(sector));
            s.set("mLapDist", dist);
            s.set("mLastLapTime", 120.0 - lap as f64);
            frame(&img, &mut t);
        }
        let f = frame(&img, &mut t);
        let starts = f.session.track.clone().unwrap().sectors;
        assert_eq!(starts, vec![0.0, 0.3, 0.7]);
        // S3 is the lap less S1+S2: the best of the laps seen.
        assert_eq!(f.player_car().unwrap().extra.best_sector_s[2], Some(39.0));
    }

    #[test]
    fn edges_of_what_counts() {
        for flavor in both() {
            let mut img = race(flavor);
            let wheels = wheels_field(flavor);
            img.car(ME).telem.text("mFrontTireCompoundName", "Soft");
            img.car(ME)
                .telem
                .set(&format!("{wheels}[0].mStaticUndeflectedRadius"), 0.0);
            img.car(ME).telem.set("mRearFlapLegalStatus", 1.0);
            img.car(0).scoring.set("mQualification", 0.0);
            img.car(0).scoring.set("mFinishStatus", 2.0);
            let f = frame(&img, &mut Tracker::default());
            let me = f.player_car().unwrap();
            assert_eq!(me.extra.tyre_compound.as_deref(), Some("Soft / Medium"));
            let leader = f.car(10).unwrap();
            assert_eq!(leader.extra.grid_position, None, "no qualifying place");
            assert_eq!(leader.extra.out_reason.as_deref(), Some("DNF"));
            let c = f.player.unwrap().car;
            assert_eq!(c.tyre_compound.as_deref(), Some("Soft / Medium"));
            let w = c.wheels.unwrap();
            assert_eq!(w.lf.speed_mps, None, "no radius");
            assert_eq!(w.rf.pressure_kpa, Some(180.0));
            let near = |a: Option<f64>, b: f64| (a.unwrap() - b).abs() < 1e-9;
            assert!(near(w.lf.surface_c[0], 80.0) && near(w.rf.surface_c[0], 100.0));
            if flavor == Flavor::Rf2 {
                assert_eq!((c.drs_active, c.drs_available), (Some(false), Some(false)));
            }
        }
    }

    #[test]
    fn brake_bias_only_between_the_ends() {
        let bias = |rear: f64| {
            let mut img = race(Flavor::Rf2);
            img.car(ME).telem.set("mRearBrakeBias", rear);
            let c = frame(&img, &mut Tracker::default()).player.unwrap().car;
            c.controls
                .iter()
                .find(|c| c.id == "brake_bias")
                .map(|c| c.value)
        };
        assert_eq!(bias(0.0), None);
        assert_eq!(bias(1.0), None);
        assert_eq!(bias(1.5), None);
        assert_eq!(bias(0.5), Some(50.0));
    }

    #[test]
    fn a_player_in_the_pace_car_is_no_car() {
        let mut img = race(Flavor::Lmu);
        img.car(ME).telem.set("mVehicleClass", 8.0);
        let f = frame(&img, &mut Tracker::default());
        assert_eq!(f.player_car_idx, None);
        assert_eq!(f.cars.len(), 2);
    }
}
