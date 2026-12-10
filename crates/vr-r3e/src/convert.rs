//! RaceRoom shared memory → normalized [`vr_core::Frame`].
//!
//! RaceRoom writes -1 for "not available" almost everywhere; such values
//! become `None`, never 0.

use std::collections::HashMap;

use serde_json::{Value, json};
use vr_core::layout::View;
use vr_core::{
    CarExtra, CarState, CarTelemetry, Channel, Control, Damage, Flag, Frame, Penalty, PenaltyKind,
    PitState, PitWindow, PlayerTelemetry, SessionKind, SessionPhase, SessionState, TrackInfo,
    TrackSurface, Tyre, Tyres, Warning, Wheel, Wheels, WindowUnit,
};

use crate::GAME;
use crate::layout::Snapshot;
use crate::tracker::{Key, Tracker};

// r3e_session
const SESSION_PRACTICE: i64 = 0;
const SESSION_QUALIFY: i64 = 1;
const SESSION_RACE: i64 = 2;
const SESSION_WARMUP: i64 = 3;

// r3e_session_phase
const PHASE_GARAGE: i64 = 1;
const PHASE_GRIDWALK: i64 = 2;
const PHASE_FORMATION: i64 = 3;
const PHASE_COUNTDOWN: i64 = 4;
const PHASE_GREEN: i64 = 5;
const PHASE_CHECKERED: i64 = 6;
const PHASE_TERMINATED: i64 = 7;

// r3e_control
const CONTROL_PLAYER: i64 = 0;
const CONTROL_AI: i64 = 1;
const CONTROL_REPLAY: i64 = 3;

// r3e_finish_status
const FINISH_FINISHED: i64 = 1;
const FINISH_DNF: i64 = 2;
const FINISH_DNQ: i64 = 3;
const FINISH_DNS: i64 = 4;
const FINISH_DQ: i64 = 5;

// r3e_pit_window
const WINDOW_DISABLED: i64 = 0;
const WINDOW_CLOSED: i64 = 1;
const WINDOW_OPEN: i64 = 2;
const WINDOW_STOPPED: i64 = 3;
const WINDOW_COMPLETED: i64 = 4;

// r3e_pit_stop_status
const STOP_UNSERVED_TWO: i64 = 0;
const STOP_UNSERVED_FOUR: i64 = 1;
const STOP_SERVED: i64 = 2;

// Pit state
const PIT_REQUESTED: i64 = 1;
const PIT_STOPPED: i64 = 3;

// DriverData.PenaltyType
const PENALTY_DRIVE_THROUGH: i64 = 0;
const PENALTY_STOP_AND_GO: i64 = 1;
const PENALTY_PIT_STOP: i64 = 2;
const PENALTY_TIME: i64 = 3;
const PENALTY_SLOW_DOWN: i64 = 4;
const PENALTY_DISQUALIFY: i64 = 5;

// r3e_session_length_format
const FORMAT_TIME: i64 = 0;
const FORMAT_LAPS: i64 = 1;
const FORMAT_TIME_AND_LAP: i64 = 2;

// r3e_mtrl_type: not a racing surface.
const MTRL_GRASS: i64 = 2;
const MTRL_GRAVEL: i64 = 4;

/// Aids: "currently active".
const AID_ACTIVE: i64 = 5;
/// Damage from which the car wants mending.
const DAMAGE_WARNING: f64 = 0.2;
/// A car in the pit lane slower than this stands in its box.
const STANDING_MPS: f64 = 0.5;
/// Lap times as the game keeps them, in thousandths.
const TIME_STEP: f64 = 1e-4;

const WHEELS: [&str; 4] = ["FrontLeft", "FrontRight", "RearLeft", "RearRight"];

fn nonneg(v: Option<f64>) -> Option<f64> {
    v.filter(|x| *x >= 0.0)
}

fn positive(v: Option<f64>) -> Option<f64> {
    v.filter(|x| *x > 0.0)
}

/// `-1` n/a, `0` no, anything more yes.
fn yes(v: Option<i64>) -> Option<bool> {
    v.filter(|x| *x >= 0).map(|x| x > 0)
}

fn round_time(v: f64) -> f64 {
    (v / TIME_STEP).round() * TIME_STEP
}

fn rpm(rad_s: Option<f64>) -> Option<f64> {
    nonneg(rad_s).map(|r| r * 60.0 / std::f64::consts::TAU)
}

pub fn kind(session: Option<i64>) -> SessionKind {
    match session {
        Some(SESSION_PRACTICE) => SessionKind::Practice,
        Some(SESSION_QUALIFY) => SessionKind::Qualify,
        Some(SESSION_RACE) => SessionKind::Race,
        Some(SESSION_WARMUP) => SessionKind::Warmup,
        _ => SessionKind::Other,
    }
}

pub fn phase(p: Option<i64>) -> SessionPhase {
    match p {
        Some(PHASE_GARAGE) => SessionPhase::GetInCar,
        Some(PHASE_GRIDWALK | PHASE_COUNTDOWN) => SessionPhase::Warmup,
        Some(PHASE_FORMATION) => SessionPhase::ParadeLaps,
        Some(PHASE_GREEN) => SessionPhase::Racing,
        Some(PHASE_CHECKERED) => SessionPhase::Checkered,
        Some(PHASE_TERMINATED) => SessionPhase::CoolDown,
        _ => SessionPhase::Unknown,
    }
}

/// Whether a session is being driven (not the menus before one, not a
/// replay).
pub fn in_session(s: &Snapshot<'_>) -> bool {
    let h = &s.head;
    h.i64("GameInReplay") != Some(1)
        && h.i64("ControlType") != Some(CONTROL_REPLAY)
        && h.i64("SessionType").is_some_and(|t| t >= 0)
        && h.f64("Player.GameSimulationTime").is_some_and(|t| t > 0.0)
        && h.i64("VehicleInfo.SlotId").is_some_and(|s| s >= 0)
}

pub fn key(s: &Snapshot<'_>) -> Key {
    let g = |n: &str| s.head.i64(n).unwrap_or(-1);
    Key {
        kind: g("SessionType"),
        iteration: g("SessionIteration"),
        event: g("EventIndex"),
        track: g("TrackId"),
        layout: g("LayoutId"),
    }
}

/// Times kept cumulative (`Sector2` is sectors 1 and 2) as the time of each
/// sector.
fn splits(v: &View<'_>, path: &str) -> [Option<f64>; 3] {
    let at = |k: usize| positive(v.f64(&format!("{path}.Sector{k}")));
    let c = [at(1), at(2), at(3)];
    let part = |a: Option<f64>, b: Option<f64>| {
        b.zip(a)
            .map(|(b, a)| round_time(b - a))
            .filter(|t| *t > 0.0)
    };
    [c[0].map(round_time), part(c[0], c[1]), part(c[1], c[2])]
}

fn some_sectors(v: [Option<f64>; 3]) -> Vec<Option<f64>> {
    if v.iter().any(Option::is_some) {
        v.to_vec()
    } else {
        Vec::new()
    }
}

/// The latest time of each sector: this lap's where driven, else the last
/// lap's.
fn latest_sectors(d: &View<'_>) -> Vec<Option<f64>> {
    let now = splits(d, "SectorTimeCurrentSelf");
    let before = splits(d, "SectorTimePreviousSelf");
    some_sectors(std::array::from_fn(|k| now[k].or(before[k])))
}

/// `r3e_tire_subtype`, else `r3e_tire_type`.
fn compound(ty: Option<i64>, sub: Option<i64>) -> Option<&'static str> {
    Some(match sub {
        Some(0) => "primary",
        Some(1) => "alternate",
        Some(2) => "soft",
        Some(3) => "medium",
        Some(4) => "hard",
        _ => match ty? {
            0 => "option",
            1 => "prime",
            _ => return None,
        },
    })
}

fn compounds(v: &View<'_>) -> Option<String> {
    let front = compound(v.i64("TireTypeFront"), v.i64("TireSubtypeFront"));
    let rear = compound(v.i64("TireTypeRear"), v.i64("TireSubtypeRear"));
    match (front, rear) {
        (Some(f), Some(r)) if f != r => Some(format!("{f}/{r}")),
        (Some(t), _) | (None, Some(t)) => Some(t.to_string()),
        (None, None) => None,
    }
}

/// Penalties waiting to be served, by `CutTrackPenalties` (-1 none).
fn pending(v: &View<'_>, name: &str) -> bool {
    v.f64(&format!("Penalties.{name}"))
        .is_some_and(|t| t >= 0.0)
}

/// What the car is due in for, penalties first.
fn penalty_stop(d: &View<'_>) -> Option<&'static str> {
    let ty = d.i64("PenaltyType");
    if pending(d, "DriveThrough") || ty == Some(PENALTY_DRIVE_THROUGH) {
        Some("drive through")
    } else if pending(d, "StopAndGo") || ty == Some(PENALTY_STOP_AND_GO) {
        Some("stop and go")
    } else if pending(d, "PitStop") || ty == Some(PENALTY_PIT_STOP) {
        Some("pit stop penalty")
    } else {
        None
    }
}

/// The penalty the car has to serve, by its time or by its type, the
/// heaviest first.
fn to_serve(d: &View<'_>) -> Option<Penalty> {
    let ty = d.i64("PenaltyType");
    [
        (
            "DriveThrough",
            PENALTY_DRIVE_THROUGH,
            PenaltyKind::DriveThrough,
        ),
        ("StopAndGo", PENALTY_STOP_AND_GO, PenaltyKind::StopGo),
        ("PitStop", PENALTY_PIT_STOP, PenaltyKind::StopGo),
        ("TimeDeduction", PENALTY_TIME, PenaltyKind::Time),
        ("SlowDown", PENALTY_SLOW_DOWN, PenaltyKind::SlowDown),
    ]
    .into_iter()
    .find(|(name, t, _)| pending(d, name) || ty == Some(*t))
    .map(|(_, _, kind)| Penalty {
        kind,
        count: 1,
        seconds: None,
        laps_left: None,
    })
}

/// Flags shown to one car.
fn car_flags(d: &View<'_>) -> Vec<Flag> {
    let mut f = Vec::new();
    if penalty_stop(d).is_some() {
        f.push(Flag::Black);
    }
    if d.i64("PenaltyType") == Some(PENALTY_DISQUALIFY) {
        f.push(Flag::Disqualify);
    }
    match d.i64("FinishStatus") {
        Some(FINISH_FINISHED) => f.push(Flag::Checkered),
        Some(FINISH_DQ) => f.push(Flag::Disqualify),
        _ => {}
    }
    sorted(f)
}

fn sorted(mut v: Vec<Flag>) -> Vec<Flag> {
    v.sort();
    v.dedup();
    v
}

fn out_reason(status: Option<i64>) -> Option<String> {
    Some(
        match status? {
            FINISH_DNF => "DNF",
            FINISH_DNQ => "DNQ",
            FINISH_DNS => "DNS",
            FINISH_DQ => "DQ",
            _ => return None,
        }
        .to_string(),
    )
}

/// One car the game lists.
#[derive(Clone, Copy)]
struct Listed<'a> {
    /// `CarState::idx`: the game's slot.
    idx: usize,
    /// Where in `DriverData`.
    at: usize,
    d: View<'a>,
}

/// The cars the game lists, in place order, each slot once.
fn listed<'a>(s: &Snapshot<'a>) -> Vec<Listed<'a>> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for i in 0..s.num_cars() {
        let Some(d) = s.driver(i) else { continue };
        let named = d.text("DriverInfo.Name").is_some();
        if !named && !d.i64("Place").is_some_and(|p| p > 0) {
            continue;
        }
        let idx = d
            .i64("DriverInfo.SlotId")
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or(i);
        if seen.insert(idx) {
            out.push(Listed { idx, at: i, d });
        }
    }
    out
}

/// The player's entry in `DriverData`, by slot, else by name or user id.
fn player_of(s: &Snapshot<'_>, cars: &[Listed<'_>]) -> Option<usize> {
    let h = &s.head;
    let slot = h.i64("VehicleInfo.SlotId").filter(|v| *v >= 0);
    let name = h.text("PlayerName");
    let user = h.i64("VehicleInfo.UserId").filter(|v| *v > 0);
    let by = |f: &dyn Fn(&View<'_>) -> bool| cars.iter().position(|c| f(&c.d));
    slot.and_then(|sl| by(&|d| d.i64("DriverInfo.SlotId") == Some(sl)))
        .or_else(|| {
            name.as_ref()
                .and_then(|n| by(&|d| d.text("DriverInfo.Name").as_ref() == Some(n)))
        })
        .or_else(|| user.and_then(|u| by(&|d| d.i64("DriverInfo.UserId") == Some(u))))
}

/// Time behind the leader: the gaps to the car in front, added up in place
/// order.
fn gaps(cars: &[Listed<'_>]) -> HashMap<usize, f64> {
    let mut order: Vec<(i64, usize, &View<'_>)> = cars
        .iter()
        .filter_map(|c| Some((c.d.i64("Place").filter(|p| *p > 0)?, c.idx, &c.d)))
        .collect();
    order.sort_by_key(|(p, _, _)| *p);
    let mut out = HashMap::new();
    let mut sum = Some(0.0);
    for (n, (place, idx, d)) in order.iter().enumerate() {
        if n == 0 {
            sum = (*place == 1).then_some(0.0);
        } else {
            sum = sum
                .zip(nonneg(d.f64("TimeDeltaFront")))
                .map(|(a, b)| round_time(a + b));
        }
        if let Some(g) = sum {
            out.insert(*idx, g);
        }
    }
    out
}

fn car_state(
    s: &Snapshot<'_>,
    idx: usize,
    d: &View<'_>,
    is_player: bool,
    gap: Option<f64>,
) -> CarState {
    let h = &s.head;
    let length = positive(h.f64("LayoutLength"));
    let laps = d.i64("CompletedLaps").filter(|l| *l >= 0);
    let pct = d
        .f64("LapDistanceFraction")
        .filter(|f| (0.0..=1.0).contains(f))
        .or_else(|| {
            nonneg(d.f64("LapDistance"))
                .zip(length)
                .map(|(m, l)| (m / l).clamp(0.0, 1.0))
        });
    let pit = d.i64("InPitlane") == Some(1);
    let speed = nonneg(d.f64("CarSpeed"));
    let in_box = (is_player && h.i64("PitState") == Some(PIT_STOPPED))
        || (pit && speed.is_some_and(|v| v < STANDING_MPS));
    let surface = if in_box {
        TrackSurface::InPitStall
    } else {
        TrackSurface::OnTrack
    };
    let class_id = d.i32("DriverInfo.ClassId").filter(|c| *c > 0);
    let number = d
        .i64("DriverInfo.CarNumber")
        .filter(|n| *n >= 0)
        .map_or_else(|| idx.to_string(), |n| n.to_string());
    let status = d.i64("FinishStatus");
    let race = h.i64("SessionType") == Some(SESSION_RACE);
    let (last, best) = if is_player {
        (
            positive(h.f64("LapTimePreviousSelf")),
            positive(h.f64("LapTimeBestSelf")),
        )
    } else {
        (None, None)
    };
    CarState {
        idx,
        number,
        driver: d.text("DriverInfo.Name").unwrap_or_default(),
        team: None,
        car_name: None,
        class_name: class_id.map(|c| format!("class {c}")),
        class_id,
        rating: positive(d.f64("DriverInfo.Rating")).map(|r| r.round() as i32),
        is_player,
        position: d.u32("Place").filter(|p| *p > 0),
        class_position: d.u32("PlaceClass").filter(|p| *p > 0),
        lap: laps.map(|l| l as i32 + 1),
        laps_completed: laps.map(|l| l as i32),
        lap_dist_pct: pct,
        on_pit_road: pit,
        surface,
        last_lap_s: last
            .or_else(|| positive(d.f64("SectorTimePreviousSelf.Sector3")))
            .map(round_time),
        best_lap_s: best
            .or_else(|| positive(d.f64("SectorTimeBestSelf.Sector3")))
            .map(round_time),
        gap_to_leader_s: gap.filter(|_| race),
        est_lap_s: None,
        extra: CarExtra {
            tyre_compound: compounds(d),
            p2p_active: yes(d.i64("PtpState")),
            flags: car_flags(d),
            speed_mps: speed,
            lap_invalidated: d.i64("CurrentLapValid").filter(|v| *v >= 0).map(|v| v == 0),
            retired: status
                .filter(|v| *v >= 0)
                .map(|v| (FINISH_DNF..=FINISH_DQ).contains(&v)),
            out_reason: out_reason(status),
            sector_s: latest_sectors(d),
            best_sector_s: some_sectors(splits(d, "SectorTimeBestSelf")),
            license: positive(d.f64("DriverInfo.Reputation")).map(|r| format!("reputation {r:.1}")),
            ..Default::default()
        },
    }
}

/// Temperatures of a tyre as outer, middle, inner: RaceRoom gives left,
/// centre, right, so the right-hand tyres turn round.
fn across(i: usize, t: [Option<f64>; 3]) -> [Option<f64>; 3] {
    if i.is_multiple_of(2) {
        t
    } else {
        [t[2], t[1], t[0]]
    }
}

fn tyre_temps(h: &View<'_>, i: usize) -> [Option<f64>; 3] {
    let w = WHEELS[i];
    across(
        i,
        ["Left", "Center", "Right"]
            .map(|p| nonneg(h.f64(&format!("TireTemp.{w}.CurrentTemp.{p}")))),
    )
}

fn wheel_value(h: &View<'_>, path: &str, i: usize) -> Option<f64> {
    h.f64(&format!("{path}.{}", WHEELS[i]))
}

fn tyre(h: &View<'_>, i: usize) -> Tyre {
    Tyre {
        hot_kpa: positive(wheel_value(h, "TirePressure", i)),
        temp_c: tyre_temps(h, i),
        tread: [
            None,
            nonneg(wheel_value(h, "TireWear", i)).map(|w| w.clamp(0.0, 1.0)),
            None,
        ],
        ..Default::default()
    }
}

fn wheel(h: &View<'_>, i: usize) -> Wheel {
    Wheel {
        speed_mps: wheel_value(h, "TireSpeed", i).map(f64::abs),
        pressure_kpa: positive(wheel_value(h, "TirePressure", i)),
        surface_c: tyre_temps(h, i),
        ride_height_m: wheel_value(h, "Player.RideHeight", i),
        shock_mps: wheel_value(h, "Player.SuspensionVelocity", i),
        load_n: nonneg(wheel_value(h, "TireLoad", i)),
        camber_rad: wheel_value(h, "Player.Camber", i),
        travel_m: wheel_value(h, "Player.SuspensionDeflection", i),
        brake_temp_c: nonneg(h.f64(&format!("BrakeTemp.{}.CurrentTemp", WHEELS[i]))),
        ..Default::default()
    }
}

/// `CarDamage` counts down from 1 (whole) to 0.
fn damage(h: &View<'_>) -> (Damage, Option<f64>) {
    let hurt =
        |n: &str| nonneg(h.f64(&format!("CarDamage.{n}"))).map(|v| (1.0 - v).clamp(0.0, 1.0));
    let suspension = hurt("Suspension");
    (
        Damage {
            engine: hurt("Engine"),
            aero: hurt("Aerodynamics"),
            suspension: [suspension; 4],
            ..Default::default()
        },
        hurt("Transmission"),
    )
}

fn controls(h: &View<'_>) -> Vec<Control> {
    let mut out = Vec::new();
    let mut put = |id: &str, v: Option<f64>| {
        if let Some(v) = v {
            out.push(Control {
                id: id.into(),
                value: (v * 1e4).round() / 1e4,
            });
        }
    };
    // The header: "biased towards the back wheels (0.3 = 30 %)".
    put(
        "brake_bias",
        h.f64("BrakeBias")
            .filter(|b| (0.0..=1.0).contains(b))
            .map(|b| (1.0 - b) * 100.0),
    );
    put("traction_control", nonneg(h.f64("TractionControlSetting")));
    put("abs", nonneg(h.f64("AbsSetting")));
    put("engine_map", nonneg(h.f64("EngineMapSetting")));
    put("engine_brake", nonneg(h.f64("EngineBrakeSetting")));
    out
}

fn requested(h: &View<'_>) -> Vec<String> {
    let mut out = Vec::new();
    for (field, items) in [
        ("Penalty", &["penalty"][..]),
        ("Driverchange", &["driver change"]),
        ("Fuel", &["fuel"]),
        ("FrontTires", &["lf tyre", "rf tyre"]),
        ("RearTires", &["lr tyre", "rr tyre"]),
        ("Body", &["body repair"]),
        ("FrontWing", &["front wing"]),
        ("RearWing", &["rear wing"]),
        ("Suspension", &["suspension repair"]),
    ] {
        if h.i64(&format!("PitMenuState.{field}")) == Some(1) {
            out.extend(items.iter().map(|s| s.to_string()));
        }
    }
    out
}

fn window_unit(h: &View<'_>) -> WindowUnit {
    match h.i64("SessionLengthFormat") {
        Some(FORMAT_TIME | FORMAT_TIME_AND_LAP) => WindowUnit::Minute,
        Some(FORMAT_LAPS) => WindowUnit::Lap,
        _ if positive(h.f64("SessionTimeDuration")).is_some() => WindowUnit::Minute,
        _ => WindowUnit::Lap,
    }
}

fn pit(h: &View<'_>, me: Option<&View<'_>>) -> PitState {
    let status = h.i64("PitWindowStatus");
    let state = h.i64("PitState").filter(|s| *s >= 0);
    let from = h.i64("PitWindowStart").filter(|v| *v >= 0);
    let to = h.i64("PitWindowEnd").filter(|v| *v >= 0);
    let mandatory_done = match me.and_then(|d| d.i64("PitStopStatus")) {
        Some(STOP_SERVED) => Some(true),
        Some(STOP_UNSERVED_TWO | STOP_UNSERVED_FOUR) => Some(false),
        _ => match status {
            Some(WINDOW_COMPLETED) => Some(true),
            Some(WINDOW_CLOSED | WINDOW_OPEN | WINDOW_STOPPED) => Some(false),
            _ => None,
        },
    };
    let planned = me
        .and_then(penalty_stop)
        .or_else(|| (state == Some(PIT_REQUESTED)).then_some("player requested"))
        .or_else(|| {
            (status == Some(WINDOW_OPEN) && mandatory_done == Some(false)).then_some("mandatory")
        });
    PitState {
        open: match status {
            Some(WINDOW_CLOSED) => Some(false),
            Some(WINDOW_OPEN | WINDOW_STOPPED | WINDOW_COMPLETED) => Some(true),
            _ => None,
        },
        in_stall: state.map(|s| s == PIT_STOPPED),
        service_active: state
            .zip(h.i64("PitAction").filter(|a| *a >= 0))
            .map(|(s, a)| s == PIT_STOPPED && a > 0),
        speed_limit_mps: positive(h.f64("SessionPitSpeedLimit")),
        requested: requested(h),
        planned: planned.map(str::to_string),
        window: from
            .zip(to)
            .filter(|(f, t)| t >= f && status.is_some_and(|s| s > WINDOW_DISABLED))
            .map(|(f, t)| PitWindow {
                from: f as f64,
                to: t as f64,
                unit: window_unit(h),
            }),
        mandatory_done,
        penalty: me.and_then(to_serve),
        ..Default::default()
    }
}

/// Flags for everybody or for the player, from `Flags` and the lights.
fn session_flags(h: &View<'_>, mine: &[Flag]) -> Vec<Flag> {
    let mut f = mine.to_vec();
    let on = |n: &str| h.i64(&format!("Flags.{n}")) == Some(1);
    for (name, flag) in [
        ("Green", Flag::Green),
        ("Blue", Flag::Blue),
        ("Black", Flag::Black),
        ("Checkered", Flag::Checkered),
        ("White", Flag::White),
    ] {
        if on(name) {
            f.push(flag);
        }
    }
    if on("Yellow") {
        f.extend([Flag::Yellow, Flag::YellowWaving]);
    }
    if (1..=3).any(|k| on(&format!("SectorYellow.Sector{k}"))) {
        f.push(Flag::Yellow);
    }
    if h.i64("Flags.BlackAndWhite").is_some_and(|v| v > 0) {
        f.push(Flag::BlackWhite);
    }
    if h.i64("SessionPhase") == Some(PHASE_CHECKERED) {
        f.push(Flag::Checkered);
    }
    match h.i64("StartLights") {
        Some(1..=5) => f.push(Flag::StartSet),
        Some(6) => f.push(Flag::StartGo),
        Some(0) if h.i64("SessionPhase") == Some(PHASE_COUNTDOWN) => f.push(Flag::StartReady),
        _ => {}
    }
    sorted(f)
}

fn track(h: &View<'_>) -> Option<TrackInfo> {
    let starts: Vec<f64> = (1..=3)
        .filter_map(|k| h.f64(&format!("SectorStartFactors.Sector{k}")))
        .collect();
    let valid = starts.len() == 3
        && starts[0] == 0.0
        && starts.windows(2).all(|w| w[0] < w[1])
        && starts[2] < 1.0;
    Some(TrackInfo {
        name: h.text("TrackName")?,
        config: h.text("LayoutName"),
        length_m: positive(h.f64("LayoutLength")),
        sectors: if valid { starts } else { Vec::new() },
    })
}

/// Three wheels or more on grass, dirt or gravel.
fn off_track(h: &View<'_>) -> bool {
    (0..4)
        .filter(|i| {
            wheel_value(h, "TireOnMtrl", *i)
                .is_some_and(|m| (MTRL_GRASS as f64..=MTRL_GRAVEL as f64).contains(&m))
        })
        .count()
        >= 3
}

fn player(
    s: &Snapshot<'_>,
    me: Option<&View<'_>>,
    on_track: bool,
    fuel_use_lph: Option<f64>,
) -> PlayerTelemetry {
    let h = &s.head;
    let pedal = |raw: &str, filtered: &str| {
        nonneg(h.f64(raw))
            .or_else(|| nonneg(h.f64(filtered)))
            .map(|v| v.clamp(0.0, 1.0))
    };
    let (damage, transmission) = damage(h);
    let mut warnings = Vec::new();
    let mut warn = |on: bool, w: Warning| {
        if on {
            warnings.push(w);
        }
    };
    warn(h.i64("PitLimiter") == Some(1), Warning::PitLimiter);
    warn(
        on_track
            && me
                .and_then(|d| d.i64("EngineState"))
                .is_some_and(|e| e == 0 || e == 1),
        Warning::Stalled,
    );
    warn(
        [damage.worst(), transmission]
            .into_iter()
            .flatten()
            .any(|d| d >= DAMAGE_WARNING),
        Warning::Damage,
    );
    warnings.sort();
    let aid = |n: &str| {
        h.i64(&format!("AidSettings.{n}"))
            .filter(|v| *v >= 0)
            .map(|v| v == AID_ACTIVE)
    };
    let ptp = h.i64("PushToPass.Available").filter(|a| *a >= 1);
    let drs = h.i64("Drs.Equipped").filter(|e| *e == 1);
    // Degrees from full left to full right at the steering wheel; the steer
    // lock is the road-wheel angle and would understate the input.
    let half_range = h
        .f64("SteerWheelRangeDegrees")
        .filter(|d| *d > 0.0)
        .map(|d| d / 2.0);
    let weight: Vec<f64> = me
        .map(|d| {
            ["BasePenaltyWeight", "AidPenaltyWeight"]
                .iter()
                .filter_map(|n| nonneg(d.f64(n)))
                .collect()
        })
        .unwrap_or_default();
    let car = CarTelemetry {
        clutch: nonneg(h.f64("ClutchRaw"))
            .or_else(|| nonneg(h.f64("Clutch")))
            .map(|c| 1.0 - c.clamp(0.0, 1.0)),
        // Raw input -1 (left) .. 1 (right), turned into the steering wheel
        // angle, positive to the left.
        steering_rad: h
            .f64("SteerInputRaw")
            .zip(half_range)
            .map(|(r, l)| -r * l.to_radians()),
        // Local axes: +X left, +Y up, +Z back.
        yaw_rate_rps: h.f64("Player.LocalAngularVelocity.Y"),
        lat_accel_mps2: h.f64("Player.LocalAcceleration.X"),
        long_accel_mps2: h.f64("Player.LocalAcceleration.Z").map(|v| -v),
        velocity_x_mps: h.f64("Player.LocalVelocity.Z").map(|v| -v),
        velocity_y_mps: h.f64("Player.LocalVelocity.X"),
        abs_active: aid("Abs"),
        tc_active: aid("Tc"),
        oil_press_bar: positive(h.f64("EngineOilPressure")).map(|k| k / 100.0),
        fuel_press_bar: positive(h.f64("FuelPressure")).map(|k| k / 100.0),
        warnings,
        shift_rpm: rpm(positive(h.f64("UpshiftRps"))),
        redline_rpm: rpm(positive(h.f64("MaxEngineRps"))),
        tyres: Tyres {
            lf: tyre(h, 0),
            rf: tyre(h, 1),
            lr: tyre(h, 2),
            rr: tyre(h, 3),
            live: true,
        },
        tyre_compound: compounds(h),
        pit: pit(h, me),
        controls: controls(h),
        p2p_count: ptp.and_then(|_| {
            h.i32("PtPNumActivationsTotal")
                .filter(|n| *n >= 0)
                .or_else(|| h.i32("PushToPass.AmountLeft").filter(|n| *n >= 0))
        }),
        p2p_active: ptp.and_then(|_| yes(h.i64("PushToPass.Engaged"))),
        drs_active: drs.and_then(|_| yes(h.i64("Drs.Engaged"))),
        drs_available: drs.and_then(|_| yes(h.i64("Drs.Available"))),
        battery_pct: nonneg(h.f64("BatterySoC")).map(|b| (b / 100.0).clamp(0.0, 1.0)),
        weight_penalty_kg: (!weight.is_empty()).then(|| weight.iter().sum()),
        wheels: Some(Wheels {
            lf: wheel(h, 0),
            rf: wheel(h, 1),
            lr: wheel(h, 2),
            rr: wheel(h, 3),
        }),
        damage: Some(damage),
        penalty_s: positive(h.f64("Penalties.TimeDeduction")),
        ..Default::default()
    };
    PlayerTelemetry {
        on_track,
        speed_mps: nonneg(h.f64("CarSpeed")),
        rpm: rpm(h.f64("EngineRps")),
        gear: h.i32("Gear").filter(|g| *g >= -1),
        throttle: pedal("ThrottleRaw", "Throttle"),
        brake: pedal("BrakeRaw", "Brake"),
        fuel_l: nonneg(h.f64("FuelLeft")),
        fuel_capacity_l: positive(h.f64("FuelCapacity")),
        fuel_use_lph,
        incidents: h.i32("IncidentPoints").filter(|v| *v >= 0),
        current_lap_s: nonneg(h.f64("LapTimeCurrentSelf")),
        delta_to_best_s: h.f64("TimeDeltaBestSelf").filter(|d| *d > -1000.0),
        water_temp_c: nonneg(h.f64("EngineWaterTemp")),
        oil_temp_c: nonneg(h.f64("EngineOilTemp")),
        car,
    }
}

/// The sample as normalized telemetry.
pub fn build_frame(s: &Snapshot<'_>, t: &mut Tracker, timestamp_ms: i64) -> Frame {
    let h = &s.head;
    let time_s = h.f64("Player.GameSimulationTime").unwrap_or(0.0);
    let cars = listed(s);
    let me = player_of(s, &cars);
    let my_view = me.map(|i| cars[i].d);
    let m = t.begin(
        key(s),
        time_s,
        h.i64("CompletedLaps").filter(|l| *l >= 0).or_else(|| {
            my_view
                .and_then(|d| d.i64("CompletedLaps"))
                .filter(|l| *l >= 0)
        }),
    );
    let gaps = gaps(&cars);
    let mut states: Vec<CarState> = cars
        .iter()
        .enumerate()
        .map(|(n, c)| car_state(s, c.idx, &c.d, Some(n) == me, gaps.get(&c.idx).copied()))
        .collect();
    states.sort_by_key(|c| (c.position.unwrap_or(u32::MAX), c.idx));
    let player_idx = me.map(|i| cars[i].idx);

    let session_phase = h.i64("SessionPhase");
    let on_track = player_idx.is_some()
        && h.i64("GameInMenus") != Some(1)
        && h.i64("GamePlayerInGarage") != Some(1)
        && session_phase != Some(PHASE_GARAGE)
        && matches!(h.i64("ControlType"), Some(CONTROL_PLAYER | CONTROL_AI));
    if let Some(c) = states.iter_mut().find(|c| c.is_player)
        && off_track(h)
        && !c.on_pit_road
    {
        c.surface = TrackSurface::OffTrack;
    }
    let fuel = nonneg(h.f64("FuelLeft")).filter(|_| on_track);
    let fuel_use_lph = t.fuel_flow(time_s, fuel);
    let player = player(s, my_view.as_ref(), on_track, fuel_use_lph);

    let mine = states
        .iter()
        .find(|c| c.is_player)
        .map(|c| c.extra.flags.clone())
        .unwrap_or_default();
    let laps_total = h.i32("NumberOfLaps").filter(|l| *l > 0);
    let leader_laps = states
        .iter()
        .filter(|c| c.position == Some(1))
        .find_map(|c| c.laps_completed);
    Frame {
        game: GAME.into(),
        tick: h
            .i64("Player.GameSimulationTicks")
            .and_then(|v| u64::try_from(v).ok())
            .unwrap_or(0),
        timestamp_ms,
        session: SessionState {
            session_num: m.session_num,
            kind: kind(h.i64("SessionType")),
            phase: phase(session_phase),
            time_s,
            time_remaining_s: nonneg(h.f64("SessionTimeRemaining")),
            laps_remaining: laps_total
                .zip(leader_laps)
                .map(|(total, done)| (total - done).max(0)),
            laps_total,
            flags: session_flags(h, &mine),
            track: track(h),
            uid: Some(m.uid),
            time_total_s: positive(h.f64("SessionTimeDuration")),
            time_of_day_s: None,
            pace_mode: None,
            incident_limit: h.i32("MaxIncidentPoints").filter(|v| *v > 0),
            cautions: None,
            caution_laps: None,
        },
        player_car_idx: player_idx,
        player: Some(player),
        cars: states,
        weather: None,
    }
}

/// Every field under its own name: the head, the player's `DriverData[i]`,
/// and every field of every car as one array (`DriverData[*].Place`), in
/// place order.
pub fn channels(s: &Snapshot<'_>) -> Vec<Channel> {
    let mut out = s.head.channels("");
    let cars = listed(s);
    if let Some(p) = player_of(s, &cars) {
        let c = &cars[p];
        out.extend(c.d.channels(&format!("DriverData[{}]", c.at)));
    }
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut all: Vec<Channel> = Vec::new();
    for i in 0..s.num_cars() {
        let Some(d) = s.driver(i) else { continue };
        for c in d.channels("DriverData[*]") {
            let at = *index.entry(c.name.clone()).or_insert_with(|| {
                all.push(Channel {
                    value: Value::Array(Vec::new()),
                    ..c.clone()
                });
                all.len() - 1
            });
            if let Value::Array(v) = &mut all[at].value {
                v.push(c.value);
            }
        }
    }
    out.extend(all);
    out
}

/// The game's own description of the session, for `Extras.info`.
pub fn info(s: &Snapshot<'_>) -> Value {
    let h = &s.head;
    let drivers: Vec<Value> = listed(s)
        .iter()
        .map(|c| {
            let (idx, d) = (c.idx, &c.d);
            let g = |n: &str| d.i64(&format!("DriverInfo.{n}"));
            json!({
                "slot": idx,
                "name": d.text("DriverInfo.Name"),
                "number": g("CarNumber"),
                "class_id": g("ClassId"),
                "model_id": g("ModelId"),
                "team_id": g("TeamId"),
                "livery_id": g("LiveryId"),
                "manufacturer_id": g("ManufacturerId"),
                "user_id": g("UserId"),
                "class_performance_index": g("ClassPerformanceIndex"),
                "engine_type": g("EngineType"),
                "rating": d.f64("DriverInfo.Rating"),
                "reputation": d.f64("DriverInfo.Reputation"),
            })
        })
        .collect();
    let race =
        |n: &str| -> Vec<Option<i64>> { (1..=3).map(|k| h.i64(&format!("{n}.Race{k}"))).collect() };
    json!({
        "version": format!("{}.{}", h.i64("VersionMajor").unwrap_or(0), s.minor),
        "game_mode": h.i64("GameMode"),
        "track": h.text("TrackName"),
        "layout": h.text("LayoutName"),
        "track_id": h.i64("TrackId"),
        "layout_id": h.i64("LayoutId"),
        "layout_length_m": h.f64("LayoutLength"),
        "event_index": h.i64("EventIndex"),
        "session_type": h.i64("SessionType"),
        "session_iteration": h.i64("SessionIteration"),
        "session_length_format": h.i64("SessionLengthFormat"),
        "race_session_laps": race("RaceSessionLaps"),
        "race_session_minutes": race("RaceSessionMinutes"),
        "number_of_laps": h.i64("NumberOfLaps"),
        "max_incident_points": h.i64("MaxIncidentPoints"),
        "tire_wear": h.i64("TireWearActive"),
        "fuel_use": h.i64("FuelUseActive"),
        "player": h.text("PlayerName"),
        "vehicle": {
            "class_id": h.i64("VehicleInfo.ClassId"),
            "model_id": h.i64("VehicleInfo.ModelId"),
            "slot": h.i64("VehicleInfo.SlotId"),
            "user_id": h.i64("VehicleInfo.UserId"),
        },
        "drivers": drivers,
    })
}

#[cfg(test)]
mod tests;
