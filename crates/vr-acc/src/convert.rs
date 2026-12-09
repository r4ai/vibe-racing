//! ACC's pages and broadcast → normalized [`vr_core::Frame`].

use vr_core::layout::View;
use vr_core::{
    CarExtra, CarState, CarTelemetry, Channel, Control, Damage, Flag, Frame, PenaltyKind, PitState,
    PitWindow, PlayerTelemetry, SessionKind, SessionPhase, SessionState, TrackInfo, TrackSurface,
    Tyre, Tyres, Warning, Weather, Wetness, Wheel, Wheels, WindowUnit,
};

use crate::broadcast::{self, CarSeen, State};
use crate::layout::{GRAPHICS, PHYSICS, STATIC};
use crate::tracker::{Clock, KIND_UNKNOWN, Sample, Tracker};

pub const GAME: &str = "acc";
const G: f64 = 9.806_65;
const KPA_PER_PSI: f64 = 6.894_757;
/// Lap times this long or longer are "none" (the game writes `i32::MAX`).
const MAX_LAP_MS: i64 = 36_000_000;
/// Body damage at which the body is gone, as CrewChief reads the game
/// (the sum of the four sides).
pub const BODY_DESTROYED: f64 = 250.0;
/// `missingMandatoryPits` when the race has no mandatory stop.
const NO_MANDATORY_STOP: i32 = 255;
/// The broadcast's cars count on the lap from the line this close.
const NEAR_LINE: f64 = 0.125;
/// Slower than this (km/h), how long ago it crossed is not worked out.
const MIN_KMH: u16 = 4;

// ACC_STATUS
pub const STATUS_OFF: i32 = 0;
pub const STATUS_REPLAY: i32 = 1;
pub const STATUS_LIVE: i32 = 2;
pub const STATUS_PAUSE: i32 = 3;

// ACC_SESSION_TYPE
const SESSION_RACE: i32 = 2;

// ACC_FLAG_TYPE
const FLAG_BLUE: i32 = 1;
const FLAG_YELLOW: i32 = 2;
const FLAG_BLACK: i32 = 3;
const FLAG_WHITE: i32 = 4;
const FLAG_CHECKERED: i32 = 5;
const FLAG_PENALTY: i32 = 6;
const FLAG_GREEN: i32 = 7;
const FLAG_ORANGE: i32 = 8;

// CarLocationEnum of the broadcast.
const LOCATION_NONE: u8 = 0;
const LOCATION_TRACK: u8 = 1;
const LOCATION_PIT_LANE: u8 = 2;

/// A copy of every page at one moment.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub physics: Vec<u8>,
    pub graphics: Vec<u8>,
    pub statics: Vec<u8>,
}

impl Snapshot {
    pub fn physics(&self) -> View<'_> {
        View::new(&PHYSICS, &self.physics)
    }

    pub fn graphics(&self) -> View<'_> {
        View::new(&GRAPHICS, &self.graphics)
    }

    pub fn statics(&self) -> View<'_> {
        View::new(&STATIC, &self.statics)
    }

    /// Every value of the pages, under its own name.
    pub fn channels(&self) -> Vec<Channel> {
        let mut out = self.physics().channels("physics");
        out.extend(self.graphics().channels("graphics"));
        out.extend(self.statics().channels("static"));
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }
}

/// `graphics.session` → kind.
pub fn session_kind(v: i32) -> SessionKind {
    match v {
        // Hotlap, time attack and hotstint are driving alone, as practice.
        0 | 3 | 4 | 7 => SessionKind::Practice,
        1 | 8 => SessionKind::Qualify,
        SESSION_RACE => SessionKind::Race,
        _ => SessionKind::Other,
    }
}

/// The broadcast's `RaceSessionType` → kind.
pub fn broadcast_kind(v: u8) -> SessionKind {
    match v {
        0 | 11 | 12 => SessionKind::Practice,
        4 | 9 | 13 => SessionKind::Qualify,
        10 => SessionKind::Race,
        _ => SessionKind::Other,
    }
}

fn phase(g: &View<'_>, udp: Option<u8>, race: bool) -> SessionPhase {
    match udp {
        Some(1) => return SessionPhase::GetInCar,
        Some(2) => return SessionPhase::Warmup,
        Some(3) => return SessionPhase::ParadeLaps,
        // Lining up for the start in a race; the countdown otherwise.
        Some(4) if race => return SessionPhase::ParadeLaps,
        Some(4) => return SessionPhase::Warmup,
        Some(5) => return SessionPhase::Racing,
        Some(6) => return SessionPhase::Checkered,
        Some(7 | 8) => return SessionPhase::CoolDown,
        _ => {}
    }
    if g.i32("GlobalChequered") == Some(1) || g.i32("flag") == Some(FLAG_CHECKERED) {
        return SessionPhase::Checkered;
    }
    // On the grid, the lap clock has not started.
    if race && g.i32("completedLaps") == Some(0) && g.i32("iCurrentTime").unwrap_or(0) <= 0 {
        return SessionPhase::Warmup;
    }
    SessionPhase::Racing
}

/// What a penalty asks of the driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Penalty {
    DriveThrough,
    StopAndGo(u8),
    Disqualified,
    /// The best lap is taken away.
    LapRemoved,
    /// Time added after the race.
    PostRaceTime,
}

/// `PenaltyShortcut` → what it asks and why.
pub fn penalty(v: i32) -> Option<(Penalty, &'static str)> {
    use Penalty::*;
    Some(match v {
        1 => (DriveThrough, "cutting"),
        2 => (StopAndGo(10), "cutting"),
        3 => (StopAndGo(20), "cutting"),
        4 => (StopAndGo(30), "cutting"),
        5 => (Disqualified, "cutting"),
        6 => (LapRemoved, "cutting"),
        7 => (DriveThrough, "pit speeding"),
        8 => (StopAndGo(10), "pit speeding"),
        9 => (StopAndGo(20), "pit speeding"),
        10 => (StopAndGo(30), "pit speeding"),
        11 => (Disqualified, "pit speeding"),
        12 => (LapRemoved, "pit speeding"),
        13 => (Disqualified, "ignored mandatory pit"),
        14 => (PostRaceTime, "post race time"),
        15 => (Disqualified, "trolling"),
        16 => (Disqualified, "pit entry"),
        17 => (Disqualified, "pit exit"),
        18 => (Disqualified, "wrong way"),
        19 => (DriveThrough, "ignored driver stint"),
        20 => (Disqualified, "ignored driver stint"),
        21 => (Disqualified, "exceeded driver stint limit"),
        // Not documented; what CrewChief saw for a false start.
        30 => (DriveThrough, "false start"),
        _ => return None,
    })
}

/// The flags of the whole field, and the one shown to the player.
fn flags(g: &View<'_>, phase: SessionPhase) -> (Vec<Flag>, Vec<Flag>) {
    let on = |n: &str| g.i32(n) == Some(1);
    let mut field = Vec::new();
    if on("GlobalYellow") || on("GlobalYellow1") || on("GlobalYellow2") || on("GlobalYellow3") {
        field.push(Flag::Yellow);
    }
    if on("GlobalWhite") {
        field.push(Flag::White);
    }
    if on("GlobalChequered") {
        field.push(Flag::Checkered);
    }
    if on("GlobalRed") {
        field.push(Flag::Red);
    }
    if on("GlobalGreen") {
        field.push(Flag::Green);
    }
    let mut mine = Vec::new();
    match g.i32("flag") {
        Some(FLAG_BLUE) => mine.push(Flag::Blue),
        // Shown to the player: an incident near the car.
        Some(FLAG_YELLOW) => mine.push(Flag::YellowWaving),
        Some(FLAG_BLACK | FLAG_PENALTY) => mine.push(Flag::Black),
        Some(FLAG_WHITE) => mine.push(Flag::White),
        Some(FLAG_CHECKERED) => mine.push(Flag::Checkered),
        Some(FLAG_GREEN) => mine.push(Flag::Green),
        Some(FLAG_ORANGE) => mine.push(Flag::Repair),
        _ => {}
    }
    match g.i32("penalty").and_then(penalty) {
        Some((Penalty::DriveThrough | Penalty::StopAndGo(_), _)) => mine.push(Flag::Black),
        Some((Penalty::Disqualified, _)) => mine.push(Flag::Disqualify),
        _ => {}
    }
    mine.sort();
    mine.dedup();
    let mut all: Vec<Flag> = field.iter().chain(&mine).copied().collect();
    let held = all
        .iter()
        .any(|f| matches!(f, Flag::Yellow | Flag::Checkered | Flag::Red));
    if phase == SessionPhase::Racing && !held {
        all.push(Flag::Green);
    }
    all.sort();
    all.dedup();
    (all, mine)
}

fn lap_s(ms: Option<i64>) -> Option<f64> {
    ms.filter(|ms| (1..MAX_LAP_MS).contains(ms))
        .map(|ms| ms as f64 / 1000.0)
}

fn positive(v: Option<f64>) -> Option<f64> {
    v.filter(|v| *v > 0.0)
}

/// Not zero, which the game writes for "nothing".
fn set(v: Option<f64>) -> Option<f64> {
    v.filter(|v| *v != 0.0)
}

fn at(v: &View<'_>, name: &str, i: usize) -> Option<f64> {
    v.f64(&format!("{name}[{i}]"))
}

/// `sessionTimeLeft` is in milliseconds; negative when there is no limit.
fn time_left(g: &View<'_>) -> Option<f64> {
    g.f64("sessionTimeLeft")
        .filter(|t| *t >= 0.0 && *t < 6.0 * 24.0 * 3_600_000.0)
        .map(|t| t / 1000.0)
}

fn player_name(s: &View<'_>) -> Option<String> {
    let name = [s.text("playerName"), s.text("playerSurname")]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
    (!name.is_empty()).then_some(name)
}

/// The classes ACC runs, by a stable number.
fn class_id(class: &str) -> Option<i32> {
    Some(match class {
        "GT3" => 1,
        "GT4" => 2,
        "GT2" => 3,
        "CUP" => 4,
        "ST" => 5,
        "CHL" => 6,
        "TCX" => 7,
        _ => return None,
    })
}

fn tyre(p: &View<'_>, i: usize) -> Tyre {
    Tyre {
        cold_kpa: None,
        hot_kpa: positive(at(p, "wheelsPressure", i)).map(|psi| psi * KPA_PER_PSI),
        // ACC leaves the temperatures across the tread at 0.
        temp_c: ["tyreTempO", "tyreTempM", "tyreTempI"].map(|n| set(at(p, n, i))),
        // Nor does it tell the wear.
        tread: [None; 3],
        distance_m: None,
        core_c: set(at(p, "tyreCoreTemperature", i)),
        grip: None,
    }
}

fn wheel(p: &View<'_>, s: &View<'_>, i: usize, shock: Option<f64>) -> Wheel {
    let pressure = positive(at(p, "wheelsPressure", i)).map(|psi| psi * KPA_PER_PSI);
    Wheel {
        speed_mps: at(p, "wheelAngularSpeed", i)
            .zip(positive(at(s, "tyreRadius", i)))
            .map(|(w, r)| w.abs() * r),
        pressure_kpa: pressure,
        surface_c: ["tyreTempO", "tyreTempM", "tyreTempI"].map(|n| set(at(p, n, i))),
        ride_height_m: set(at(p, "rideHeight", i / 2)),
        shock_mps: shock,
        brake_bar: None,
        load_n: set(at(p, "wheelLoad", i)),
        camber_rad: set(at(p, "camberRAD", i)),
        travel_m: at(p, "suspensionTravel", i),
        brake_temp_c: set(at(p, "brakeTemp", i)),
    }
}

fn share(v: Option<f64>) -> Option<f64> {
    v.map(|v| v.clamp(0.0, 1.0))
}

/// The body by sides and as a whole, and each wheel's suspension.
fn damage(p: &View<'_>) -> Option<Damage> {
    let sides = [0, 1, 2, 3].map(|i| at(p, "carDamage", i));
    let [front, rear, left, right] = sides.map(|d| share(d.map(|d| d / BODY_DESTROYED)));
    front.is_some().then(|| Damage {
        front,
        rear,
        left,
        right,
        aero: share(
            sides
                .iter()
                .copied()
                .sum::<Option<f64>>()
                .map(|d| d / BODY_DESTROYED),
        ),
        suspension: p.arr::<4>("suspensionDamage").map(share),
        ..Default::default()
    })
}

fn controls(p: &View<'_>, g: &View<'_>) -> Vec<Control> {
    let round = |v: f64| (v * 1e4).round() / 1e4;
    [
        (
            "brake_bias",
            positive(p.f64("brakeBias")).map(|b| b * 100.0),
        ),
        ("traction_control", g.f64("TC")),
        ("traction_control2", g.f64("TCCut")),
        ("abs", g.f64("ABS")),
        // Counted from 0; the car shows map 1 first.
        ("engine_map", g.f64("EngineMap").map(|m| m + 1.0)),
    ]
    .into_iter()
    .filter_map(|(id, v)| {
        Some(Control {
            id: id.into(),
            value: round(v?),
        })
    })
    .collect()
}

/// The mandatory stop's window. The game tells its length right but not
/// where it lies: it is in the middle of the race (as CrewChief reads it).
fn pit_window(s: &View<'_>, total_s: Option<f64>) -> Option<PitWindow> {
    let (from, to) = (s.f64("PitWindowStart")?, s.f64("PitWindowEnd")?);
    let length = (to - from) / 60_000.0;
    let total = total_s? / 60.0;
    (length > 0.0 && total > length).then(|| {
        let from = (total - length) / 2.0;
        PitWindow {
            from,
            to: from + length,
            unit: WindowUnit::Minute,
        }
    })
}

/// Whether the race's mandatory stop is made, when it has one.
fn mandatory_done(g: &View<'_>, race: bool) -> Option<bool> {
    let missing = g.i32("missingMandatoryPits")?;
    let done = g.i32("mandatoryPitDone") == Some(1);
    (race && (0..NO_MANDATORY_STOP).contains(&missing) && (missing > 0 || done))
        .then_some(missing == 0)
}

fn tyre_compound(g: &View<'_>, s: &View<'_>) -> Option<String> {
    let named = if g.i32("rainTyres") == Some(1) {
        s.text("wetTyresName")
    } else {
        s.text("dryTyresName")
    };
    named.or_else(|| g.text("tyreCompound"))
}

fn wetness(grip: Option<i32>, udp: Option<u8>) -> Option<Wetness> {
    Some(match grip {
        Some(0..=2) => Wetness::Dry,
        Some(3) => Wetness::MostlyDry,
        Some(4) => Wetness::LightlyWet,
        Some(5) => Wetness::VeryWet,
        Some(6) => Wetness::ExtremelyWet,
        _ => match udp? {
            0 => Wetness::Dry,
            1 => Wetness::MostlyDry,
            2 => Wetness::VeryLightlyWet,
            3 | 4 => Wetness::LightlyWet,
            5 | 6 => Wetness::ModeratelyWet,
            7 | 8 => Wetness::VeryWet,
            _ => Wetness::ExtremelyWet,
        },
    })
}

fn skies(tenths: u8) -> &'static str {
    match tenths {
        0..=1 => "clear",
        2..=4 => "partly cloudy",
        5..=7 => "mostly cloudy",
        _ => "overcast",
    }
}

fn weather(p: &View<'_>, g: &View<'_>, udp: Option<&broadcast::RealtimeUpdate>) -> Weather {
    let grip = g.i32("trackGripStatus");
    let wind = g.f64("windSpeed").filter(|w| *w >= 0.0);
    Weather {
        air_temp_c: set(p.f64("airTemp")).or(udp.map(|u| f64::from(u.ambient_temp))),
        track_temp_c: set(p.f64("roadTemp")).or(udp.map(|u| f64::from(u.track_temp))),
        wetness: wetness(grip, udp.map(|u| u.wetness)),
        precipitation: g
            .f64("rainIntensity")
            .map(|r| (r / 5.0).clamp(0.0, 1.0))
            .or(udp.map(|u| (f64::from(u.rain_level) / 10.0).clamp(0.0, 1.0))),
        wind_mps: wind,
        wind_dir_deg: g
            .f64("windDirection")
            .filter(|_| wind.is_some_and(|w| w > 0.0))
            .map(|d| d.to_degrees().rem_euclid(360.0)),
        skies: udp.map(|u| skies(u.clouds).to_string()),
        // The dry track's grip bands: green, fast, optimum.
        rubber: match grip {
            Some(0) => Some(1.0 / 6.0),
            Some(1) => Some(0.5),
            Some(2) => Some(5.0 / 6.0),
            _ => None,
        },
        ..Default::default()
    }
}

/// Where in the world each car of the page is: car id → (x, z).
/// Cars the graphics page has room for.
const PAGE_CARS: i32 = 60;

fn coordinates(g: &View<'_>) -> Vec<(usize, f64, f64)> {
    let n = g.i32("activeCars").unwrap_or(0).clamp(0, PAGE_CARS) as usize;
    (0..n)
        .filter_map(|i| {
            let id = usize::try_from(g.i32(&format!("carID[{i}]"))?).ok()?;
            let x = g.f64(&format!("carCoordinates[{}]", 3 * i))?;
            let z = g.f64(&format!("carCoordinates[{}]", 3 * i + 2))?;
            Some((id, x, z))
        })
        .collect()
}

fn surface(location: u8) -> TrackSurface {
    match location {
        LOCATION_NONE => TrackSurface::NotInWorld,
        LOCATION_TRACK => TrackSurface::OnTrack,
        _ => TrackSurface::ApproachingPits,
    }
}

fn splits(l: &broadcast::Lap) -> Vec<Option<f64>> {
    l.splits_ms
        .iter()
        .map(|s| lap_s(s.map(i64::from)))
        .collect()
}

/// What the broadcast tells of any car, the player's too.
struct Told {
    number: String,
    driver: Option<String>,
    team: Option<String>,
    car_name: Option<String>,
    class_name: Option<String>,
    license: Option<String>,
}

fn told(udp: &State, id: u16, driver_index: Option<u16>) -> Option<Told> {
    let e = udp.entries.get(&id)?;
    let d = udp.driver(id, driver_index);
    let model = broadcast::car_model(e.model);
    Some(Told {
        number: e.race_number.to_string(),
        driver: d.map(broadcast::Driver::name).filter(|n| !n.is_empty()),
        team: Some(e.team.trim().to_string()).filter(|t| !t.is_empty()),
        car_name: model.map(|m| m.0.to_string()),
        class_name: model.map(|m| m.1.to_string()),
        license: d
            .and_then(broadcast::Driver::category_name)
            .map(String::from),
    })
}

/// Another car, from the broadcast.
fn broadcast_car(
    seen: &CarSeen,
    udp: &State,
    tracker: &mut Tracker,
    time_s: f64,
    length_m: Option<f64>,
    race: bool,
) -> CarState {
    let c = &seen.update;
    let idx = usize::from(c.car_index);
    let (laps, pct) = tracker.line(idx, i32::from(c.laps), f64::from(c.spline).clamp(0.0, 1.0));
    let speed = f64::from(c.kmh) / 3.6;
    // Seen this long after it crossed the line.
    let ago = length_m
        .filter(|_| pct < NEAR_LINE && c.kmh >= MIN_KMH)
        .map_or(0.0, |l| pct * l / speed);
    let gap = tracker.gap(idx, laps, time_s, ago);
    let last = splits(&c.last);
    let best_splits = splits(&c.best);
    let best_sector_s = tracker.best_sectors(idx, &[&last, &best_splits]);
    let t = told(udp, c.car_index, Some(c.driver_index));
    let position = (c.position > 0).then_some(u32::from(c.position));
    CarState {
        idx,
        number: t
            .as_ref()
            .map_or_else(|| idx.to_string(), |t| t.number.clone()),
        driver: t
            .as_ref()
            .and_then(|t| t.driver.clone())
            .unwrap_or_else(|| format!("Car {idx}")),
        team: t.as_ref().and_then(|t| t.team.clone()),
        car_name: t.as_ref().and_then(|t| t.car_name.clone()),
        class_id: t
            .as_ref()
            .and_then(|t| t.class_name.as_deref())
            .and_then(class_id),
        class_name: t.as_ref().and_then(|t| t.class_name.clone()),
        rating: None,
        is_player: false,
        position,
        class_position: None,
        lap: Some(laps + 1),
        laps_completed: Some(laps),
        lap_dist_pct: Some(pct),
        on_pit_road: c.location >= LOCATION_PIT_LANE,
        surface: surface(c.location),
        last_lap_s: lap_s(c.last.time_ms.map(i64::from)),
        best_lap_s: lap_s(c.best.time_ms.map(i64::from)),
        gap_to_leader_s: leader_gap(gap, race, position),
        est_lap_s: None,
        extra: CarExtra {
            gear: Some(c.gear),
            speed_mps: Some(speed),
            lap_invalidated: Some(c.current.invalid),
            sector_s: if last.iter().any(Option::is_some) {
                last
            } else {
                Vec::new()
            },
            best_sector_s: if best_sector_s.iter().any(Option::is_some) {
                best_sector_s
            } else {
                Vec::new()
            },
            license: t.and_then(|t| t.license),
            ..Default::default()
        },
    }
}

/// A car the broadcast does not tell: where it is, from the map of the
/// lap the player has driven.
fn placed_car(idx: usize, x: f64, z: f64, tracker: &Tracker) -> CarState {
    CarState {
        idx,
        number: idx.to_string(),
        driver: format!("Car {idx}"),
        team: None,
        car_name: None,
        class_name: None,
        class_id: None,
        rating: None,
        is_player: false,
        position: None,
        class_position: None,
        lap: None,
        laps_completed: None,
        lap_dist_pct: tracker.place(x, z),
        on_pit_road: false,
        surface: TrackSurface::OnTrack,
        last_lap_s: None,
        best_lap_s: None,
        gap_to_leader_s: None,
        est_lap_s: None,
        extra: CarExtra::default(),
    }
}

/// The gap to the leader, when it measures one: zero only for the leader,
/// since a car alone on the tracker is always first over its own line.
fn leader_gap(gap: Option<f64>, race: bool, position: Option<u32>) -> Option<f64> {
    let position = position.filter(|_| race)?;
    gap.filter(|g| *g > 0.0 || position == 1)
}

/// Positions within each class, by overall position; none unless every
/// placed car's class is known and the standings run 1, 2, 3… unbroken.
fn class_positions(cars: &mut [CarState]) {
    let mut order: Vec<usize> = (0..cars.len())
        .filter(|i| cars[*i].position.is_some())
        .collect();
    order.sort_by_key(|i| cars[*i].position);
    let unbroken = order
        .iter()
        .zip(1..)
        .all(|(i, n)| cars[*i].position == Some(n));
    if !unbroken || order.iter().any(|i| cars[*i].class_name.is_none()) {
        return;
    }
    let mut seen: Vec<(Option<String>, u32)> = Vec::new();
    for i in order {
        let class = cars[i].class_name.clone();
        let n = match seen.iter_mut().find(|(c, _)| *c == class) {
            Some((_, n)) => {
                *n += 1;
                *n
            }
            None => {
                seen.push((class, 1));
                1
            }
        };
        cars[i].class_position = Some(n);
    }
}

pub fn build_frame(
    snap: &Snapshot,
    udp: Option<&State>,
    tracker: &mut Tracker,
    tick: u64,
    now_ms: i64,
) -> Frame {
    let (p, g, s) = (snap.physics(), snap.graphics(), snap.statics());
    let session = udp.and_then(|u| u.session.as_ref());
    let raw_kind = tracker.kind(g.i32("session"), now_ms);
    let kind = match (raw_kind, session) {
        (KIND_UNKNOWN, Some(u)) => broadcast_kind(u.session_type),
        (k, _) => session_kind(k),
    };
    let race = kind == SessionKind::Race;
    let time_left_s = time_left(&g);
    let Clock {
        session_num,
        uid,
        time_s,
    } = tracker.advance(&Sample {
        now_ms,
        kind: raw_kind,
        event: format!(
            "{}@{}",
            s.text("carModel").unwrap_or_default(),
            s.text("track").unwrap_or_default()
        ),
        session_index: g.i32("sessionIndex"),
        broadcast_index: session.map(|u| (u.event_index, u.session_index)),
        completed_laps: g.i32("completedLaps").unwrap_or(0),
        distance_m: g.f64("distanceTraveled").unwrap_or(0.0),
        time_left_s,
        session_time_s: session.map(|u| f64::from(u.session_time_ms) / 1000.0),
    });
    let phase = phase(&g, session.map(|u| u.phase), race);
    let (session_flags, my_flags) = flags(&g, phase);
    let length_m = udp
        .and_then(|u| u.track.as_ref())
        .map(|t| f64::from(t.meters))
        .filter(|m| *m > 0.0);
    let time_total_s = session
        .map(|u| f64::from(u.session_time_ms) + f64::from(u.session_end_time_ms))
        .filter(|t| *t > 0.0)
        .map(|t| t / 1000.0);

    // The player, from the pages.
    let me = g
        .i32("playerCarID")
        .and_then(|i| usize::try_from(i).ok())
        .unwrap_or(0);
    let my_udp = udp.and_then(|u| u16::try_from(me).ok().and_then(|id| u.live_car(id, now_ms)));
    let my_told = udp.and_then(|u| {
        let id = u16::try_from(me).ok()?;
        told(u, id, my_udp.map(|c| c.update.driver_index))
    });
    let laps = g.i32("completedLaps").filter(|l| *l >= 0);
    let pct = g
        .f64("normalizedCarPosition")
        .filter(|p| (0.0..=1.0).contains(p));
    let in_stall = g.i32("isInPit") == Some(1);
    let in_lane = g.i32("isInPitLane") == Some(1);
    let coords = coordinates(&g);
    if let (Some(&(_, x, z)), Some(pct), false) =
        (coords.iter().find(|c| c.0 == me), pct, in_lane || in_stall)
    {
        tracker.learn_map(x, z, pct);
    }
    let position = my_udp
        .map(|c| u32::from(c.update.position))
        .filter(|p| *p > 0)
        .or_else(|| g.i32("position").filter(|p| *p > 0).map(|p| p as u32));
    let my_gap = laps.and_then(|l| tracker.gap(me, l, time_s, 0.0));
    let my_last_splits = my_udp.map(|c| splits(&c.update.last)).unwrap_or_default();
    let my_best_splits = my_udp.map(|c| splits(&c.update.best)).unwrap_or_default();
    let my_best_sectors = tracker.best_sectors(me, &[&my_last_splits, &my_best_splits]);
    let compound = tyre_compound(&g, &s);
    let player_car = CarState {
        idx: me,
        number: my_told
            .as_ref()
            .map_or_else(|| me.to_string(), |t| t.number.clone()),
        driver: player_name(&s)
            .or_else(|| my_told.as_ref().and_then(|t| t.driver.clone()))
            .or_else(|| s.text("playerNick"))
            .unwrap_or_else(|| "Player".into()),
        team: my_told.as_ref().and_then(|t| t.team.clone()),
        car_name: my_told
            .as_ref()
            .and_then(|t| t.car_name.clone())
            .or_else(|| s.text("carModel")),
        class_id: my_told
            .as_ref()
            .and_then(|t| t.class_name.as_deref())
            .and_then(class_id),
        class_name: my_told.as_ref().and_then(|t| t.class_name.clone()),
        rating: None,
        is_player: true,
        position,
        class_position: None,
        lap: laps.map(|l| l + 1),
        laps_completed: laps,
        lap_dist_pct: pct,
        on_pit_road: in_lane || in_stall,
        surface: if in_stall {
            TrackSurface::InPitStall
        } else if in_lane {
            TrackSurface::ApproachingPits
        } else {
            TrackSurface::OnTrack
        },
        last_lap_s: lap_s(g.i64("iLastTime")),
        best_lap_s: lap_s(g.i64("iBestTime")),
        gap_to_leader_s: leader_gap(my_gap, race, position),
        est_lap_s: None,
        extra: CarExtra {
            tyre_compound: compound.clone(),
            flags: my_flags,
            gear: p.i32("gear").map(|g| g - 1),
            rpm: p.f64("rpms").filter(|r| *r >= 0.0),
            speed_mps: p.f64("speedKmh").map(|v| v / 3.6),
            lap_invalidated: g.i32("isValidLap").map(|v| v == 0),
            sector_s: if my_last_splits.iter().any(Option::is_some) {
                my_last_splits
            } else {
                Vec::new()
            },
            best_sector_s: if my_best_sectors.iter().any(Option::is_some) {
                my_best_sectors
            } else {
                Vec::new()
            },
            license: my_told.and_then(|t| t.license),
            ..Default::default()
        },
    };

    // Every other car: from the broadcast when it tells them, else placed
    // on the lap by where it is.
    // The page's list says who has left only while it has room for all.
    let on_page: Vec<usize> = coords.iter().map(|c| c.0).collect();
    let page_lists_all = !on_page.is_empty() && g.i32("activeCars") < Some(PAGE_CARS);
    let mut cars = vec![player_car];
    if let Some(u) = udp {
        for seen in u.live_cars(now_ms) {
            let idx = usize::from(seen.update.car_index);
            if idx == me || (page_lists_all && !on_page.contains(&idx)) {
                continue;
            }
            cars.push(broadcast_car(seen, u, tracker, time_s, length_m, race));
        }
    }
    for &(idx, x, z) in &coords {
        if !cars.iter().any(|c| c.idx == idx) {
            cars.push(placed_car(idx, x, z, tracker));
        }
    }
    class_positions(&mut cars);

    let laps_total = g.i32("numberOfLaps").filter(|l| (1..10_000).contains(l));
    let laps_remaining = laps_total
        .filter(|_| race)
        .zip(laps)
        .map(|(t, c)| (t - c).max(0));
    let sectors = tracker.sectors(
        s.i32("sectorCount").unwrap_or(0),
        g.i32("currentSectorIndex").unwrap_or(0),
        // Nowhere, when not told: never a boundary.
        pct.unwrap_or(f64::NAN),
    );
    let car = car_telemetry(snap, tracker, time_s, race, time_total_s, compound);
    let car = CarTelemetry {
        delta_to_session_best_s: my_udp.map(|c| f64::from(c.update.delta_ms) / 1000.0),
        ..car
    };
    let fuel_l = p.f64("fuel");
    let best = cars[0].best_lap_s;
    let delta = g.f64("iDeltaLapTime").map(|d| {
        let sign = if g.i32("isDeltaPositive") == Some(1) {
            1.0
        } else {
            -1.0
        };
        sign * d.abs() / 1000.0
    });
    let player = PlayerTelemetry {
        on_track: g.i32("status") == Some(STATUS_LIVE),
        speed_mps: p.f64("speedKmh").map(|v| v / 3.6),
        rpm: p.f64("rpms"),
        gear: p.i32("gear").map(|g| g - 1),
        throttle: p.f64("gas"),
        brake: p.f64("brake"),
        fuel_l,
        fuel_capacity_l: positive(s.f64("maxFuel")),
        fuel_use_lph: tracker.fuel_flow(time_s, fuel_l),
        incidents: None,
        current_lap_s: g
            .i64("iCurrentTime")
            .filter(|ms| (0..MAX_LAP_MS).contains(ms))
            .map(|ms| ms as f64 / 1000.0),
        delta_to_best_s: best.and(delta),
        water_temp_c: set(p.f64("waterTemp")),
        oil_temp_c: None,
        car,
    };

    Frame {
        game: GAME.into(),
        tick,
        timestamp_ms: now_ms,
        session: SessionState {
            session_num,
            kind,
            phase,
            time_s,
            time_remaining_s: time_left_s,
            laps_remaining,
            laps_total,
            flags: session_flags,
            track: s.text("track").map(|name| TrackInfo {
                name,
                config: None,
                length_m,
                sectors,
            }),
            uid: Some(uid),
            time_total_s,
            time_of_day_s: g
                .f64("Clock")
                .filter(|c| *c > 0.0)
                .or(session.map(|u| f64::from(u.time_of_day_ms) / 1000.0)),
            pace_mode: None,
            incident_limit: None,
            cautions: None,
            caution_laps: None,
        },
        player_car_idx: Some(me),
        player: Some(player),
        cars,
        weather: Some(weather(&p, &g, session)),
    }
}

fn car_telemetry(
    snap: &Snapshot,
    tracker: &mut Tracker,
    time_s: f64,
    race: bool,
    total_s: Option<f64>,
    compound: Option<String>,
) -> CarTelemetry {
    let (p, g, s) = (snap.physics(), snap.graphics(), snap.statics());
    let on = |v: &View<'_>, n: &str| v.i32(n).map(|v| v != 0);
    let mut warnings = Vec::new();
    if on(&p, "pitLimiterOn") == Some(true) {
        warnings.push(Warning::PitLimiter);
    }
    if on(&p, "ignitionOn") == Some(true) && on(&p, "isEngineRunning") == Some(false) {
        warnings.push(Warning::Stalled);
    }
    let damage = damage(&p);
    if damage.as_ref().is_some_and(|d| !d.hurt().is_empty()) {
        warnings.push(Warning::Damage);
    }
    let shock = tracker.shock(p.arr("suspensionTravel"), time_s);
    let penalty = g.i32("penalty").and_then(penalty);
    let requested_kpa = ["LF", "RF", "LR", "RR"]
        .map(|c| positive(g.f64(&format!("mfdTyrePressure{c}"))).map(|psi| psi * KPA_PER_PSI));
    // Not told: the steering angle (the game gives the -1..1 input without
    // the lock), oil, the tyre wear.
    CarTelemetry {
        // The pedal is pressed at 1, when the clutch is open.
        clutch: p.f64("clutch").map(|c| (1.0 - c).clamp(0.0, 1.0)),
        // Left-handed axes (x right, y up, z forward): left is negative x.
        yaw_rate_rps: at(&p, "localAngularVel", 1).map(|r| -r),
        lat_accel_mps2: at(&p, "accG", 0).map(|a| -a * G),
        long_accel_mps2: at(&p, "accG", 2).map(|a| a * G),
        velocity_x_mps: at(&p, "localVelocity", 2),
        velocity_y_mps: at(&p, "localVelocity", 0).map(|v| -v),
        abs_active: on(&p, "absInAction"),
        tc_active: on(&p, "tcinAction"),
        warnings,
        redline_rpm: positive(s.f64("maxRpm")),
        tyres: Tyres {
            lf: tyre(&p, 0),
            rf: tyre(&p, 1),
            lr: tyre(&p, 2),
            rr: tyre(&p, 3),
            live: true,
        },
        tyre_compound: compound,
        pit: PitState {
            in_stall: on(&g, "isInPit"),
            requested_fuel_l: g.f64("mfdFuelToAdd").filter(|f| *f >= 0.0),
            requested_kpa,
            planned: penalty.and_then(|(p, _)| match p {
                Penalty::DriveThrough => Some("drive through".to_string()),
                Penalty::StopAndGo(s) => Some(format!("stop and go {s} s")),
                _ => None,
            }),
            window: race.then(|| pit_window(&s, total_s)).flatten(),
            mandatory_done: mandatory_done(&g, race),
            penalty: penalty.and_then(|(p, _)| {
                let (kind, seconds) = match p {
                    Penalty::DriveThrough => (PenaltyKind::DriveThrough, None),
                    Penalty::StopAndGo(s) => (PenaltyKind::StopGo, Some(f64::from(s))),
                    Penalty::PostRaceTime => (PenaltyKind::Time, positive(g.f64("penaltyTime"))),
                    Penalty::Disqualified | Penalty::LapRemoved => return None,
                };
                Some(vr_core::Penalty {
                    kind,
                    count: 1,
                    seconds,
                    laps_left: None,
                })
            }),
            ..Default::default()
        },
        controls: controls(&p, &g),
        wheels: Some(Wheels {
            lf: wheel(&p, &s, 0, shock[0]),
            rf: wheel(&p, &s, 1, shock[1]),
            lr: wheel(&p, &s, 2, shock[2]),
            rr: wheel(&p, &s, 3, shock[3]),
        }),
        damage,
        penalty_s: positive(g.f64("penaltyTime")),
        ffb: p.f64("finalFF").map(|f| f.abs().min(1.0)),
        ..Default::default()
    }
}

#[cfg(test)]
pub(crate) mod testutil {
    use vr_core::layout::Writer;

    use super::*;

    /// The player (car 5) on lap 3 of a race at Monza, third.
    pub fn pages() -> (Writer<'static>, Writer<'static>, Writer<'static>) {
        let mut p = Writer::new(&PHYSICS);
        p.set("packetId", 100.0)
            .set("gas", 0.75)
            .set("brake", 0.0)
            .set("fuel", 31.5)
            .set("gear", 4.0)
            .set("rpms", 7200.0)
            .set("steerAngle", -0.1)
            .set("speedKmh", 180.0)
            .set_all("accG", &[0.5, 1.0, -0.25])
            .set_all("wheelsPressure", &[27.5, 27.5, 26.0, 26.0])
            .set_all("wheelAngularSpeed", &[150.0, 150.0, -160.0, 160.0])
            .set_all("tyreCoreTemperature", &[85.0, 86.0, 80.0, 81.0])
            .set_all("suspensionTravel", &[0.02, 0.02, 0.03, 0.03])
            .set("tc", 0.12)
            .set_all("carDamage", &[25.0, 0.0, 0.0, 0.0, 25.0])
            .set("airTemp", 24.0)
            .set("roadTemp", 32.0)
            .set_all("localAngularVel", &[0.0, 0.2, 0.0])
            .set("finalFF", -0.4)
            .set_all("brakeTemp", &[400.0, 410.0, 300.0, 0.0])
            .set("clutch", 0.0)
            .set("brakeBias", 0.58)
            .set_all("localVelocity", &[-1.0, 0.0, 49.5])
            .set("tcinAction", 1.0)
            .set_all("suspensionDamage", &[0.0, 0.3, 0.0, 1.5])
            .set_all("tyreTemp", &[85.0, 86.0, 80.0, 81.0])
            .set("waterTemp", 88.0)
            .set_all("padLife", &[28.0, 28.1, 28.5, 28.6])
            .set_all("discLife", &[32.0, 32.0, 31.9, 31.9])
            .set("ignitionOn", 1.0)
            .set("isEngineRunning", 1.0);
        let mut g = Writer::new(&GRAPHICS);
        g.set("packetId", 50.0)
            .set("status", f64::from(STATUS_LIVE))
            .set("session", 2.0)
            .text("lastTime", "1:48.250")
            .set("completedLaps", 2.0)
            .set("position", 3.0)
            .set("iCurrentTime", 30_500.0)
            .set("iLastTime", 108_250.0)
            .set("iBestTime", 107_900.0)
            .set("sessionTimeLeft", 1_500_000.0)
            .set("distanceTraveled", 12_000.0)
            .set("currentSectorIndex", 0.0)
            .text("tyreCompound", "dry_compound")
            .set("normalizedCarPosition", 0.3)
            .set("activeCars", 3.0)
            .set_all("carID", &[1.0, 5.0, 9.0])
            .set_all("carCoordinates", &[10.0, 1.0, 20.0, 30.0, 1.0, 40.0])
            .set_all("carCoordinates[6]", &[-50.0, 0.0, 60.0])
            .set("playerCarID", 5.0)
            .set("isInPitLane", 0.0)
            .set("mandatoryPitDone", 0.0)
            .set("missingMandatoryPits", 1.0)
            .set("windSpeed", 5.0)
            .set("windDirection", std::f64::consts::FRAC_PI_2)
            .set("TC", 3.0)
            .set("TCCut", 2.0)
            .set("EngineMap", 0.0)
            .set("ABS", 4.0)
            .set("fuelXLap", 2.9)
            .set("sessionIndex", 2.0)
            .set("iDeltaLapTime", 350.0)
            .set("isDeltaPositive", 1.0)
            .set("isValidLap", 1.0)
            .set("Clock", 50_400.0)
            .set("mfdFuelToAdd", 40.0)
            .set_all("mfdTyrePressureLF", &[27.0])
            .set("mfdTyrePressureRF", 27.1)
            .set("mfdTyrePressureLR", 26.5)
            .set("mfdTyrePressureRR", 26.6)
            .set("trackGripStatus", 2.0)
            .set("rainIntensity", 1.0)
            .set("rainIntensityIn10min", 2.0)
            .set("rainIntensityIn30min", 4.0)
            .set("currentTyreSet", 2.0)
            .set("gapAhead", 1_250.0)
            .set("gapBehind", 2_500.0);
        let mut s = Writer::new(&STATIC);
        s.text("smVersion", "1.9")
            .text("acVersion", "1.9")
            .set("numberOfSessions", 3.0)
            .set("numCars", 3.0)
            .text("carModel", "bmw_m4_gt3")
            .text("track", "monza")
            .text("playerName", "Ada")
            .text("playerSurname", "Lovelace")
            .set("sectorCount", 3.0)
            .set("maxRpm", 7500.0)
            .set("maxFuel", 120.0)
            .set("PitWindowStart", 600_000.0)
            .set("PitWindowEnd", 1_200_000.0)
            .set("isOnline", 0.0)
            .text("dryTyresName", "DHF2023")
            .text("wetTyresName", "WH2023");
        (p, g, s)
    }

    pub fn snap(p: &Writer<'_>, g: &Writer<'_>, s: &Writer<'_>) -> Snapshot {
        Snapshot {
            physics: p.bytes.clone(),
            graphics: g.bytes.clone(),
            statics: s.bytes.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::*;
    use super::*;
    use crate::broadcast::testutil::{car, entry, lap, session};
    use crate::broadcast::{Inbound, TrackData};

    fn close(a: Option<f64>, b: f64) -> bool {
        a.is_some_and(|a| (a - b).abs() < 1e-6)
    }

    fn frame(p: &vr_core::layout::Writer<'_>, g: &vr_core::layout::Writer<'_>) -> Frame {
        let (_, _, s) = pages();
        build_frame(&snap(p, g, &s), None, &mut Tracker::default(), 7, 1_000)
    }

    #[test]
    fn the_players_car_from_the_pages_alone() {
        let (p, g, s) = pages();
        let mut t = Tracker::default();
        let f = build_frame(&snap(&p, &g, &s), None, &mut t, 7, 1_000);
        assert_eq!((f.game.as_str(), f.tick, f.timestamp_ms), ("acc", 7, 1_000));
        let ss = &f.session;
        assert_eq!(
            (ss.kind, ss.phase),
            (SessionKind::Race, SessionPhase::Racing)
        );
        assert_eq!((ss.session_num, ss.uid, ss.time_s), (0, Some(0), 0.0));
        assert_eq!(ss.time_remaining_s, Some(1500.0));
        assert_eq!((ss.laps_total, ss.laps_remaining), (None, None), "timed");
        assert_eq!(ss.time_total_s, None, "only the broadcast tells");
        assert_eq!(ss.time_of_day_s, Some(50_400.0));
        assert_eq!(ss.flags, [Flag::Green]);
        let track = ss.track.as_ref().unwrap();
        assert_eq!((track.name.as_str(), track.length_m), ("monza", None));
        assert!(track.sectors.is_empty(), "not learned yet");
        assert_eq!(f.player_car_idx, Some(5));

        let me = f.player_car().unwrap();
        assert_eq!(me.idx, 5);
        assert_eq!(
            (me.number.as_str(), me.driver.as_str()),
            ("5", "Ada Lovelace")
        );
        assert_eq!(me.car_name.as_deref(), Some("bmw_m4_gt3"));
        // No classes nor other cars told: P3 overall, class place unknown.
        assert_eq!((me.position, me.class_position), (Some(3), None));
        assert_eq!((me.lap, me.laps_completed), (Some(3), Some(2)));
        assert_eq!(me.lap_dist_pct, Some(0.30000001192092896));
        assert_eq!((me.on_pit_road, me.surface), (false, TrackSurface::OnTrack));
        assert_eq!((me.last_lap_s, me.best_lap_s), (Some(108.25), Some(107.9)));
        assert_eq!(me.gap_to_leader_s, None);
        assert_eq!(me.extra.tyre_compound.as_deref(), Some("DHF2023"));
        assert_eq!((me.extra.gear, me.extra.rpm), (Some(3), Some(7200.0)));
        assert_eq!(me.extra.lap_invalidated, Some(false));
        assert!(me.extra.flags.is_empty());

        // The others, where the pages put them: nothing learned of the lap.
        assert_eq!(f.cars.len(), 3);
        let other = f.car(1).unwrap();
        assert_eq!((other.driver.as_str(), other.lap_dist_pct), ("Car 1", None));
        assert_eq!(other.laps_completed, None);

        let pl = f.player.as_ref().unwrap();
        assert!(pl.on_track);
        assert_eq!(pl.speed_mps, Some(50.0));
        assert_eq!((pl.gear, pl.rpm), (Some(3), Some(7200.0)));
        assert_eq!((pl.throttle, pl.brake), (Some(0.75), Some(0.0)));
        assert_eq!((pl.fuel_l, pl.fuel_capacity_l), (Some(31.5), Some(120.0)));
        assert_eq!(pl.fuel_use_lph, None, "not yet");
        assert_eq!(pl.current_lap_s, Some(30.5));
        assert_eq!(pl.delta_to_best_s, Some(0.35));
        assert_eq!((pl.water_temp_c, pl.oil_temp_c), (Some(88.0), None));

        let c = &pl.car;
        assert_eq!(c.clutch, Some(1.0));
        assert!(close(c.yaw_rate_rps, -0.2));
        assert!(close(c.lat_accel_mps2, -0.5 * G));
        assert!(close(c.long_accel_mps2, -0.25 * G));
        assert!(close(c.velocity_x_mps, 49.5));
        assert!(close(c.velocity_y_mps, 1.0));
        assert_eq!((c.abs_active, c.tc_active), (Some(false), Some(true)));
        assert_eq!(c.steering_rad, None);
        assert_eq!(c.redline_rpm, Some(7500.0));
        assert!(close(c.ffb, 0.4));
        assert_eq!(c.warnings, [Warning::Damage]);
        let lf = &c.tyres.lf;
        assert!(close(lf.hot_kpa, 27.5 * KPA_PER_PSI));
        assert_eq!(
            (lf.core_c, lf.temp_c, lf.tread),
            (Some(85.0), [None; 3], [None; 3])
        );
        assert!(c.tyres.live);
        assert_eq!(c.tyre_compound.as_deref(), Some("DHF2023"));
        let w = c.wheels.as_ref().unwrap();
        assert_eq!(w.lf.brake_temp_c, Some(400.0));
        assert_eq!(w.rr.brake_temp_c, None, "0 is not told");
        assert_eq!(w.lf.speed_mps, None, "no tyre radius in ACC");
        assert!(close(w.lr.travel_m, 0.03));
        assert_eq!(w.lf.ride_height_m, None);
        let d = c.damage.as_ref().unwrap();
        assert_eq!((d.front, d.rear), (Some(0.1), Some(0.0)));
        assert_eq!(d.aero, Some(0.1));
        assert_eq!(d.suspension[1].map(|v| (v * 1e6).round() / 1e6), Some(0.3));
        assert_eq!(d.suspension[3], Some(1.0), "clamped");
        assert_eq!(d.engine, None);
        let ids: Vec<(&str, f64)> = c
            .controls
            .iter()
            .map(|c| (c.id.as_str(), c.value))
            .collect();
        assert_eq!(
            ids,
            [
                ("brake_bias", 58.0),
                ("traction_control", 3.0),
                ("traction_control2", 2.0),
                ("abs", 4.0),
                ("engine_map", 1.0)
            ]
        );
        let pit = &c.pit;
        assert_eq!(pit.in_stall, Some(false));
        assert_eq!(pit.requested_fuel_l, Some(40.0));
        assert!(close(pit.requested_kpa[0], 27.0 * KPA_PER_PSI));
        assert_eq!(pit.mandatory_done, Some(false));
        assert_eq!(pit.window, None, "the race's length is not known");
        assert_eq!(pit.planned, None);
        assert_eq!(c.penalty_s, None);

        let wx = f.weather.as_ref().unwrap();
        assert_eq!((wx.air_temp_c, wx.track_temp_c), (Some(24.0), Some(32.0)));
        assert_eq!(wx.wetness, Some(Wetness::Dry));
        assert_eq!(wx.precipitation, Some(0.2));
        assert_eq!(wx.wind_mps, Some(5.0));
        assert_eq!(wx.wind_dir_deg.map(|d| (d * 1e4).round() / 1e4), Some(90.0));
        assert_eq!(wx.rubber, Some(5.0 / 6.0));
        assert_eq!(wx.skies, None);
    }

    #[test]
    fn session_kinds_and_phases() {
        let kinds: Vec<SessionKind> = (-1..=9).map(session_kind).collect();
        use SessionKind::*;
        assert_eq!(
            kinds,
            [
                Other, Practice, Qualify, Race, Practice, Practice, Other, Other, Practice,
                Qualify, Other
            ]
        );
        let b: Vec<SessionKind> = [0, 4, 9, 10, 11, 12, 13, 14].map(broadcast_kind).to_vec();
        assert_eq!(
            b,
            [
                Practice, Qualify, Qualify, Race, Practice, Practice, Qualify, Other
            ]
        );

        let (_, g, _) = pages();
        let v = g.view();
        let phases: Vec<SessionPhase> = (0..=9).map(|u| phase(&v, Some(u), true)).collect();
        use SessionPhase::{Checkered, CoolDown, GetInCar, ParadeLaps, Racing, Warmup};
        assert_eq!(
            phases,
            [
                Racing, GetInCar, Warmup, ParadeLaps, ParadeLaps, Racing, Checkered, CoolDown,
                CoolDown, Racing
            ]
        );
        assert_eq!(phase(&v, Some(4), false), Warmup, "the countdown");
        let mut g = g;
        g.set("completedLaps", 0.0).set("iCurrentTime", 0.0);
        assert_eq!(phase(&g.view(), None, true), Warmup, "on the grid");
        assert_eq!(phase(&g.view(), None, false), Racing);
        g.set("GlobalChequered", 1.0);
        assert_eq!(phase(&g.view(), None, true), Checkered);
    }

    #[test]
    fn every_penalty_by_number() {
        use Penalty::*;
        let all: Vec<Option<(Penalty, &str)>> = (0..=31).map(penalty).collect();
        let mut want = vec![None; 32];
        for (base, why) in [(1, "cutting"), (7, "pit speeding")] {
            for (i, p) in [
                DriveThrough,
                StopAndGo(10),
                StopAndGo(20),
                StopAndGo(30),
                Disqualified,
                LapRemoved,
            ]
            .into_iter()
            .enumerate()
            {
                want[base + i] = Some((p, why));
            }
        }
        want[13] = Some((Disqualified, "ignored mandatory pit"));
        want[14] = Some((PostRaceTime, "post race time"));
        want[15] = Some((Disqualified, "trolling"));
        want[16] = Some((Disqualified, "pit entry"));
        want[17] = Some((Disqualified, "pit exit"));
        want[18] = Some((Disqualified, "wrong way"));
        want[19] = Some((DriveThrough, "ignored driver stint"));
        want[20] = Some((Disqualified, "ignored driver stint"));
        want[21] = Some((Disqualified, "exceeded driver stint limit"));
        want[30] = Some((DriveThrough, "false start"));
        assert_eq!(all, want);
    }

    #[test]
    fn any_sector_yellow_is_a_yellow() {
        for n in [
            "GlobalYellow",
            "GlobalYellow1",
            "GlobalYellow2",
            "GlobalYellow3",
        ] {
            let (_, mut g, _) = pages();
            g.set(n, 1.0);
            let (field, _) = flags(&g.view(), SessionPhase::Racing);
            assert_eq!(field, [Flag::Yellow], "{n}");
        }
        let (_, g, _) = pages();
        assert_eq!(flags(&g.view(), SessionPhase::Racing).0, [Flag::Green]);
    }

    #[test]
    fn the_broadcast_says_racing_over_the_page() {
        let (_, mut g, _) = pages();
        g.set("GlobalChequered", 1.0);
        assert_eq!(phase(&g.view(), Some(5), true), SessionPhase::Racing);
        assert_eq!(phase(&g.view(), Some(0), true), SessionPhase::Checkered);
    }

    #[test]
    fn time_left_up_to_six_days() {
        let (_, mut g, _) = pages();
        let left = |g: &mut vr_core::layout::Writer<'_>, ms: f64| {
            g.set("sessionTimeLeft", ms);
            time_left(&g.view())
        };
        assert_eq!(left(&mut g, 0.0), Some(0.0));
        assert_eq!(left(&mut g, -1.0), None, "no limit");
        assert_eq!(left(&mut g, 500_000_000.0), Some(500_000.0));
        // The last f32 below six days, and six days.
        assert_eq!(left(&mut g, 518_399_968.0), Some(518_399.968));
        assert_eq!(left(&mut g, 518_400_000.0), None);
    }

    #[test]
    fn every_class_by_number() {
        let ids: Vec<Option<i32>> = ["GT3", "GT4", "GT2", "CUP", "ST", "CHL", "TCX", "LMP"]
            .map(class_id)
            .to_vec();
        assert_eq!(
            ids,
            [
                Some(1),
                Some(2),
                Some(3),
                Some(4),
                Some(5),
                Some(6),
                Some(7),
                None
            ]
        );
    }

    #[test]
    fn wheels_where_the_game_tells() {
        let (mut p, _, mut s) = pages();
        s.set_all("tyreRadius", &[0.34, 0.34, 0.35, 0.35]);
        p.set_all("rideHeight", &[0.05, 0.07])
            .set_all("carDamage", &[25.0, 50.0, 75.0, 100.0, 0.0]);
        let (pv, sv) = (p.view(), s.view());
        let w = |i| wheel(&pv, &sv, i, None);
        let speed: Vec<Option<f64>> = (0..4)
            .map(|i| w(i).speed_mps.map(|v| (v * 1e4).round() / 1e4))
            .collect();
        assert_eq!(speed, [Some(51.0), Some(51.0), Some(56.0), Some(56.0)]);
        let ride: Vec<Option<f64>> = (0..4)
            .map(|i| w(i).ride_height_m.map(|v| (v * 1e6).round() / 1e6))
            .collect();
        assert_eq!(ride, [Some(0.05), Some(0.05), Some(0.07), Some(0.07)]);
        assert_eq!(
            w(2).pressure_kpa.map(|v| (v * 1e6).round() / 1e6),
            Some((26.0 * KPA_PER_PSI * 1e6).round() / 1e6)
        );
        let d = damage(&pv).unwrap();
        assert_eq!(
            (d.front, d.rear, d.left, d.right, d.aero),
            (Some(0.1), Some(0.2), Some(0.3), Some(0.4), Some(1.0))
        );
    }

    #[test]
    fn weather_from_the_broadcast_without_the_pages() {
        let mut u = session(10, 5);
        u.rain_level = 3;
        u.wetness = 2;
        u.clouds = 8;
        let none: [u8; 0] = [];
        let (p, g) = (View::new(&PHYSICS, &none), View::new(&GRAPHICS, &none));
        let wx = weather(&p, &g, Some(&u));
        assert_eq!((wx.air_temp_c, wx.track_temp_c), (Some(22.0), Some(30.0)));
        assert_eq!(wx.precipitation, Some(0.3));
        assert_eq!(wx.wetness, Some(Wetness::VeryLightlyWet));
        assert_eq!(wx.skies.as_deref(), Some("overcast"));
        assert_eq!((wx.wind_mps, wx.rubber), (None, None));
        assert_eq!(weather(&p, &g, None).precipitation, None);
        // The dry grip bands.
        let (p, mut g, _) = pages();
        let rubber: Vec<Option<f64>> = (0..=3)
            .map(|grip| {
                g.set("trackGripStatus", f64::from(grip));
                weather(&p.view(), &g.view(), None).rubber
            })
            .collect();
        assert_eq!(rubber, [Some(1.0 / 6.0), Some(0.5), Some(5.0 / 6.0), None]);
    }

    #[test]
    fn flags_and_penalties() {
        let (p, mut g, _) = pages();
        g.set("flag", f64::from(FLAG_BLUE))
            .set("GlobalYellow2", 1.0);
        let f = frame(&p, &g);
        assert_eq!(
            f.session.flags,
            [Flag::Yellow, Flag::Blue],
            "no green under yellow"
        );
        assert_eq!(f.player_car().unwrap().extra.flags, [Flag::Blue]);
        let all = |flag: i32| {
            let mut g = g.clone_writer();
            g.set("GlobalYellow2", 0.0).set("flag", f64::from(flag));
            frame(&p, &g).player_car().unwrap().extra.flags.clone()
        };
        assert_eq!(all(FLAG_YELLOW), [Flag::YellowWaving]);
        assert_eq!(all(FLAG_BLACK), [Flag::Black]);
        assert_eq!(all(FLAG_PENALTY), [Flag::Black]);
        assert_eq!(all(FLAG_WHITE), [Flag::White]);
        assert_eq!(all(FLAG_CHECKERED), [Flag::Checkered]);
        assert_eq!(all(FLAG_GREEN), [Flag::Green]);
        assert_eq!(all(FLAG_ORANGE), [Flag::Repair]);
        assert_eq!(all(0), []);
        assert_eq!(all(99), []);

        let mut g = g.clone_writer();
        g.set("flag", 0.0)
            .set("GlobalYellow2", 0.0)
            .set("GlobalWhite", 1.0)
            .set("GlobalRed", 1.0)
            .set("penalty", 9.0)
            .set("penaltyTime", 20.0);
        let f = frame(&p, &g);
        assert_eq!(f.session.flags, [Flag::Red, Flag::White, Flag::Black]);
        let c = &f.player.as_ref().unwrap().car;
        assert_eq!(c.pit.planned.as_deref(), Some("stop and go 20 s"));
        assert_eq!(c.penalty_s, Some(20.0));
        let serve = |c: &vr_core::CarTelemetry| c.pit.penalty.map(|p| (p.kind, p.seconds));
        assert_eq!(serve(c), Some((PenaltyKind::StopGo, Some(20.0))));
        g.set("penalty", 1.0);
        let c = frame(&p, &g).player.unwrap().car;
        assert_eq!(c.pit.planned.as_deref(), Some("drive through"));
        assert_eq!(serve(&c), Some((PenaltyKind::DriveThrough, None)));
        g.set("penalty", 14.0).set("penaltyTime", 5.0);
        let c = frame(&p, &g).player.unwrap().car;
        assert_eq!(serve(&c), Some((PenaltyKind::Time, Some(5.0))));
        g.set("penalty", 6.0);
        assert_eq!(
            serve(&frame(&p, &g).player.unwrap().car),
            None,
            "lap removed"
        );
        g.set("penalty", 13.0);
        let f = frame(&p, &g);
        assert_eq!(f.player_car().unwrap().extra.flags, [Flag::Disqualify]);
        assert_eq!(f.player.as_ref().unwrap().car.pit.planned, None);
        assert_eq!(f.player.unwrap().car.pit.penalty, None, "disqualified");
        assert_eq!(penalty(30), Some((Penalty::DriveThrough, "false start")));
        assert_eq!(penalty(6), Some((Penalty::LapRemoved, "cutting")));
        assert_eq!(penalty(14), Some((Penalty::PostRaceTime, "post race time")));
        assert_eq!(penalty(0), None);
        assert_eq!(penalty(22), None);
    }

    trait CloneWriter {
        fn clone_writer(&self) -> vr_core::layout::Writer<'static>;
    }

    impl CloneWriter for vr_core::layout::Writer<'static> {
        fn clone_writer(&self) -> vr_core::layout::Writer<'static> {
            vr_core::layout::Writer {
                layout: self.layout,
                bytes: self.bytes.clone(),
            }
        }
    }

    #[test]
    fn pits_and_the_mandatory_stop() {
        let (p, mut g, _) = pages();
        let pit = |g: &vr_core::layout::Writer<'_>| frame(&p, g).player.unwrap().car.pit;
        assert_eq!(pit(&g).mandatory_done, Some(false));
        g.set("missingMandatoryPits", 0.0)
            .set("mandatoryPitDone", 1.0);
        assert_eq!(pit(&g).mandatory_done, Some(true));
        g.set("mandatoryPitDone", 0.0);
        assert_eq!(pit(&g).mandatory_done, None, "none to make");
        g.set("missingMandatoryPits", 255.0)
            .set("mandatoryPitDone", 1.0);
        assert_eq!(pit(&g).mandatory_done, None, "255: no mandatory stop");
        g.set("missingMandatoryPits", 254.0);
        assert_eq!(pit(&g).mandatory_done, Some(false));
        g.set("session", 0.0);
        assert_eq!(pit(&g).mandatory_done, None, "practice");

        let (p, mut g, _) = pages();
        g.set("isInPitLane", 1.0);
        let f = frame(&p, &g);
        let me = f.player_car().unwrap();
        assert_eq!(
            (me.on_pit_road, me.surface),
            (true, TrackSurface::ApproachingPits)
        );
        g.set("isInPit", 1.0);
        let f = frame(&p, &g);
        let me = f.player_car().unwrap();
        assert_eq!(
            (me.on_pit_road, me.surface),
            (true, TrackSurface::InPitStall)
        );
        assert_eq!(f.player.unwrap().car.pit.in_stall, Some(true));

        let (mut p, g, _) = pages();
        p.set("pitLimiterOn", 1.0).set("isEngineRunning", 0.0);
        p.set_all("carDamage", &[0.0; 5])
            .set_all("suspensionDamage", &[0.0; 4]);
        let w = frame(&p, &g).player.unwrap().car.warnings;
        assert_eq!(w, [Warning::PitLimiter, Warning::Stalled]);

        // The window: its length in the middle of the race.
        let s = pages().2;
        assert_eq!(
            pit_window(&s.view(), Some(3600.0)),
            Some(PitWindow {
                from: 25.0,
                to: 35.0,
                unit: WindowUnit::Minute
            })
        );
        assert_eq!(pit_window(&s.view(), Some(600.0)), None, "shorter than it");
        assert_eq!(pit_window(&s.view(), None), None);
        let mut s = s;
        s.set("PitWindowEnd", 600_000.0);
        assert_eq!(pit_window(&s.view(), Some(3600.0)), None, "no window");
    }

    #[test]
    fn weather_and_wetness() {
        assert_eq!(
            wetness(Some(1), Some(10)),
            Some(Wetness::Dry),
            "the page first"
        );
        let grip: Vec<Option<Wetness>> = (0..=7).map(|g| wetness(Some(g), None)).collect();
        use Wetness::*;
        assert_eq!(
            grip,
            [
                Some(Dry),
                Some(Dry),
                Some(Dry),
                Some(MostlyDry),
                Some(LightlyWet),
                Some(VeryWet),
                Some(ExtremelyWet),
                None
            ]
        );
        let udp: Vec<Option<Wetness>> = (0..=10).map(|w| wetness(None, Some(w))).collect();
        assert_eq!(
            udp,
            [
                Some(Dry),
                Some(MostlyDry),
                Some(VeryLightlyWet),
                Some(LightlyWet),
                Some(LightlyWet),
                Some(ModeratelyWet),
                Some(ModeratelyWet),
                Some(VeryWet),
                Some(VeryWet),
                Some(ExtremelyWet),
                Some(ExtremelyWet)
            ]
        );
        assert_eq!(wetness(None, None), None);
        let sk: Vec<&str> = [0, 1, 2, 4, 5, 7, 8, 10].map(skies).to_vec();
        assert_eq!(
            sk,
            [
                "clear",
                "clear",
                "partly cloudy",
                "partly cloudy",
                "mostly cloudy",
                "mostly cloudy",
                "overcast",
                "overcast"
            ]
        );
        // Calm: no direction.
        let (p, mut g, _) = pages();
        g.set("windSpeed", 0.0)
            .set("trackGripStatus", 5.0)
            .set("rainIntensity", 5.0);
        let wx = frame(&p, &g).weather.unwrap();
        assert_eq!((wx.wind_mps, wx.wind_dir_deg), (Some(0.0), None));
        assert_eq!(
            (wx.wetness, wx.precipitation, wx.rubber),
            (Some(VeryWet), Some(1.0), None)
        );
    }

    fn udp_state() -> State {
        let mut st = State::default();
        st.apply(
            Inbound::Registration {
                connection_id: 1,
                success: true,
                readonly: false,
                error: String::new(),
            },
            0,
        );
        st.apply(Inbound::Realtime(session(10, 5)), 0);
        st.apply(
            Inbound::Track(TrackData {
                name: "Monza Circuit".into(),
                meters: 5793,
                ..TrackData::default()
            }),
            0,
        );
        st.apply(
            Inbound::EntryList {
                connection_id: 1,
                cars: vec![1, 5, 9, 12],
            },
            0,
        );
        st.apply(Inbound::Entry(entry(1, 7, "Grace", "Hopper", 2)), 0);
        st.apply(Inbound::Entry(entry(5, 46, "Ada", "Lovelace", 30)), 0);
        st.apply(Inbound::Entry(entry(9, 22, "Alan", "Turing", 53)), 0);
        let mut leader = car(1, 1, 2, 0.45);
        leader.last = lap(1, Some(107_500), &[30_000, 40_000, 37_500]);
        leader.best = lap(1, Some(107_000), &[29_900, 39_800, 37_300]);
        leader.delta_ms = -200;
        st.apply(Inbound::Car(leader), 1_000);
        let mut me = car(5, 2, 2, 0.30);
        me.delta_ms = 350;
        me.last = lap(5, Some(108_250), &[30_500, 40_250, 37_500]);
        st.apply(Inbound::Car(me), 1_000);
        let mut gt4 = car(9, 3, 2, 0.1);
        gt4.location = 2;
        gt4.current.invalid = true;
        st.apply(Inbound::Car(gt4), 1_000);
        // Not on the page's list of cars: left out.
        st.apply(Inbound::Car(car(12, 4, 1, 0.9)), 1_000);
        st
    }

    fn seen(idx: u16, position: u16, laps: u16, spline: f32, kmh: u16) -> CarSeen {
        let mut c = car(idx, position, laps, spline);
        c.kmh = kmh;
        CarSeen {
            update: c,
            at_ms: 0,
        }
    }

    /// Car 9 crosses the line 2 s after car 1 did; seen at `spline`.
    fn crossing_gap(spline: f32, kmh: u16) -> Option<f64> {
        let st = udp_state();
        let mut t = Tracker::default();
        let l = Some(4000.0);
        broadcast_car(&seen(1, 1, 2, 0.95, 200), &st, &mut t, 0.0, l, true);
        broadcast_car(&seen(1, 1, 3, 0.0, 200), &st, &mut t, 10.0, l, true);
        broadcast_car(&seen(9, 2, 2, 0.95, kmh), &st, &mut t, 0.0, l, true);
        broadcast_car(&seen(9, 2, 3, spline, kmh), &st, &mut t, 12.0, l, true).gap_to_leader_s
    }

    #[test]
    fn crossings_seen_late_are_put_back() {
        // 0.0625 of 4 km at 180 km/h: crossed 5 s before it was seen.
        // First over the line after all, yet placed second: no gap to stand by.
        assert_eq!(crossing_gap(0.0625, 180), None, "first after all");
        assert_eq!(crossing_gap(0.03125, 180), None);
        // 0.015625 of 4 km at 180 km/h is 1.25 s.
        let g = crossing_gap(0.015625, 180).unwrap();
        assert!((g - 0.75).abs() < 1e-9, "{g}");
        // From 0.125 on, or slower than 4 km/h, taken as seen.
        assert_eq!(crossing_gap(0.125, 180), Some(2.0));
        assert_eq!(crossing_gap(0.015625, 3), Some(2.0));
        // At 4 km/h, 62.5 m took 56 s.
        assert_eq!(crossing_gap(0.015625, 4), None);
        let g = crossing_gap(0.0001, 4).unwrap();
        assert!(
            (g - (2.0 - 0.0001_f32 as f64 * 4000.0 * 0.9)).abs() < 1e-6,
            "{g}"
        );
    }

    #[test]
    fn broadcast_cars_at_the_edges() {
        let st = udp_state();
        let mut t = Tracker::default();
        let c = broadcast_car(&seen(9, 0, 2, 0.5, 100), &st, &mut t, 0.0, None, true);
        assert_eq!(c.position, None, "0 is no position");
        assert_eq!(c.extra.license.as_deref(), Some("Gold"));
        // Outside a race no gap.
        let mut t = Tracker::default();
        broadcast_car(&seen(9, 2, 2, 0.5, 100), &st, &mut t, 0.0, None, false);
        let c = broadcast_car(&seen(9, 2, 3, 0.5, 100), &st, &mut t, 5.0, None, false);
        assert_eq!(c.gap_to_leader_s, None);
        let surfaces: Vec<TrackSurface> = (0..=4).map(surface).collect();
        use TrackSurface::*;
        assert_eq!(
            surfaces,
            [
                NotInWorld,
                OnTrack,
                ApproachingPits,
                ApproachingPits,
                ApproachingPits
            ]
        );
    }

    #[test]
    fn a_stale_broadcast_gives_way_to_the_pages() {
        let (p, g, s) = pages();
        let st = udp_state();
        let mut t = Tracker::default();
        // Told 2nd at 1 s, and fresh up to 10 s after.
        let at = 1_000 + crate::broadcast::CAR_STALE_MS;
        let f = build_frame(&snap(&p, &g, &s), Some(&st), &mut t, 1, at);
        assert_eq!(f.player_car().unwrap().position, Some(2));
        let f = build_frame(&snap(&p, &g, &s), Some(&st), &mut t, 2, at + 1);
        let me = f.player_car().unwrap();
        assert_eq!(me.position, Some(3), "the page's");
        assert_eq!(f.player.unwrap().car.delta_to_session_best_s, None);
    }

    fn placed(position: Option<u32>, class: Option<&str>) -> CarState {
        let mut c = placed_car(0, 0.0, 0.0, &Tracker::default());
        c.position = position;
        c.class_name = class.map(str::to_string);
        c
    }

    #[test]
    fn class_places_only_from_whole_standings() {
        let places = |mut cars: Vec<CarState>| {
            class_positions(&mut cars);
            cars.iter().map(|c| c.class_position).collect::<Vec<_>>()
        };
        let (gt3, gt4) = (Some("GT3"), Some("GT4"));
        assert_eq!(
            places(vec![
                placed(Some(2), gt4),
                placed(Some(1), gt3),
                placed(None, None)
            ]),
            vec![Some(1), Some(1), None]
        );
        // P2 missing: no class place can be told.
        assert_eq!(
            places(vec![placed(Some(1), gt3), placed(Some(3), gt3)]),
            vec![None, None]
        );
        // A placed car of no known class: none either.
        assert_eq!(
            places(vec![placed(Some(1), gt3), placed(Some(2), None)]),
            vec![None, None]
        );
        // Alone at P3: unknown, not first.
        assert_eq!(places(vec![placed(Some(3), gt3)]), vec![None]);
    }

    #[test]
    fn a_full_page_does_not_say_who_has_left() {
        let (p, mut g, s) = pages();
        let st = udp_state();
        let mut t = Tracker::default();
        for (n, want) in [(59.0, false), (60.0, true)] {
            let mut ids = vec![1.0, 5.0, 9.0];
            ids.extend((100..156).map(f64::from));
            g.set("activeCars", n).set_all("carID", &ids);
            let f = build_frame(&snap(&p, &g, &s), Some(&st), &mut t, 1, 1_000);
            assert_eq!(f.car(12).is_some(), want, "{n} cars on the page");
        }
    }

    #[test]
    fn the_player_at_the_edges() {
        let (mut p, mut g, s) = pages();
        let mut st = udp_state();
        // No track length, no total time: none.
        st.track = Some(TrackData::default());
        let rt = st.session.as_mut().unwrap();
        rt.session_time_ms = 0.0;
        rt.session_end_time_ms = 0.0;
        rt.time_of_day_ms = 36_000_000.0;
        // The broadcast tells no position: the page's.
        let mut me = st.cars.get(&5).unwrap().clone();
        me.update.position = 0;
        st.cars.insert(5, me);
        g.set("Clock", 0.0)
            .set("numberOfLaps", 20.0)
            .set("isDeltaPositive", 0.0);
        p.set("clutch", 0.25);
        let mut t = Tracker::default();
        let f = build_frame(&snap(&p, &g, &s), Some(&st), &mut t, 1, 1_000);
        let ss = &f.session;
        assert_eq!(ss.track.as_ref().unwrap().length_m, None);
        assert_eq!(ss.time_total_s, None);
        assert_eq!(ss.time_of_day_s, Some(36_000.0), "the broadcast's");
        assert_eq!((ss.laps_total, ss.laps_remaining), (Some(20), Some(18)));
        let me = f.player_car().unwrap();
        assert_eq!(me.position, Some(3));
        assert_eq!(me.extra.speed_mps, Some(50.0));
        let pl = f.player.unwrap();
        assert_eq!(pl.delta_to_best_s, Some(-0.35));
        assert_eq!(pl.car.clutch, Some(0.75));
        g.set("position", 0.0);
        let f = build_frame(&snap(&p, &g, &s), Some(&st), &mut t, 2, 1_100);
        assert_eq!(f.player_car().unwrap().position, None);
    }

    #[test]
    fn the_players_gap_only_in_a_race() {
        // Alone on the tracker it is always first over its own line: a
        // measured zero only for the leader.
        for (session, position, want) in [(2.0, 1.0, Some(0.0)), (2.0, 3.0, None), (0.0, 1.0, None)]
        {
            let (p, mut g, s) = pages();
            g.set("session", session).set("position", position);
            let mut t = Tracker::default();
            build_frame(&snap(&p, &g, &s), None, &mut t, 1, 1_000);
            g.set("completedLaps", 3.0)
                .set("normalizedCarPosition", 0.01);
            let f = build_frame(&snap(&p, &g, &s), None, &mut t, 2, 1_100);
            assert_eq!(
                f.player_car().unwrap().gap_to_leader_s,
                want,
                "{session} P{position}"
            );
        }
    }

    #[test]
    fn no_map_is_learned_in_the_pit_lane() {
        let (p, mut g, s) = pages();
        g.set("isInPitLane", 1.0);
        let mut t = Tracker::default();
        for i in 1..=100 {
            let x = f64::from(i) * 10.0;
            g.set("carCoordinates[3]", x)
                .set("carCoordinates[5]", 0.0)
                .set("normalizedCarPosition", x / 1000.0);
            build_frame(&snap(&p, &g, &s), None, &mut t, 1, 1_000);
        }
        assert_eq!(t.place(500.0, 0.0), None);
    }

    #[test]
    fn every_car_from_the_broadcast() {
        let (p, g, s) = pages();
        let st = udp_state();
        let mut t = Tracker::default();
        let f = build_frame(&snap(&p, &g, &s), Some(&st), &mut t, 1, 1_000);
        assert_eq!(
            f.cars.len(),
            3,
            "{:?}",
            f.cars.iter().map(|c| c.idx).collect::<Vec<_>>()
        );
        let ss = &f.session;
        assert_eq!(ss.time_total_s, Some(1800.0));
        assert_eq!(ss.time_s, 60.0, "the broadcast's clock");
        assert_eq!(ss.track.as_ref().unwrap().length_m, Some(5793.0));
        let me = f.player_car().unwrap();
        assert_eq!(
            (me.number.as_str(), me.driver.as_str(), me.team.as_deref()),
            ("46", "Ada Lovelace", Some("Team 46"))
        );
        assert_eq!(me.car_name.as_deref(), Some("BMW M4 GT3"));
        assert_eq!(
            (me.class_name.as_deref(), me.class_id),
            (Some("GT3"), Some(1))
        );
        assert_eq!((me.position, me.class_position), (Some(2), Some(2)));
        assert_eq!(me.extra.license.as_deref(), Some("Gold"));
        assert_eq!(me.extra.sector_s, [Some(30.5), Some(40.25), Some(37.5)]);
        assert_eq!(
            me.extra.best_sector_s,
            [Some(30.5), Some(40.25), Some(37.5)]
        );
        let c = &f.player.as_ref().unwrap().car;
        assert_eq!(c.delta_to_session_best_s, Some(0.35));
        assert_eq!(c.pit.window.map(|w| (w.from, w.to)), Some((10.0, 20.0)));

        let leader = f.car(1).unwrap();
        assert_eq!(
            (leader.number.as_str(), leader.driver.as_str()),
            ("7", "Grace Hopper")
        );
        assert_eq!(leader.car_name.as_deref(), Some("Ferrari 488 GT3"));
        assert_eq!((leader.position, leader.class_position), (Some(1), Some(1)));
        assert_eq!((leader.lap, leader.laps_completed), (Some(3), Some(2)));
        assert!(close(leader.lap_dist_pct, 0.45));
        assert_eq!(
            (leader.last_lap_s, leader.best_lap_s),
            (Some(107.5), Some(107.0))
        );
        assert_eq!(
            leader.extra.best_sector_s,
            [Some(29.9), Some(39.8), Some(37.3)]
        );
        assert_eq!(
            (leader.extra.gear, leader.extra.lap_invalidated),
            (Some(4), Some(false))
        );
        assert!(close(leader.extra.speed_mps, 200.0 / 3.6));
        assert_eq!(
            (leader.on_pit_road, leader.surface),
            (false, TrackSurface::OnTrack)
        );

        let gt4 = f.car(9).unwrap();
        assert_eq!(
            (gt4.class_name.as_deref(), gt4.class_id),
            (Some("GT4"), Some(2))
        );
        assert_eq!((gt4.position, gt4.class_position), (Some(3), Some(1)));
        assert_eq!(
            (gt4.on_pit_road, gt4.surface),
            (true, TrackSurface::ApproachingPits)
        );
        assert_eq!(gt4.extra.lap_invalidated, Some(true));
        assert!(gt4.extra.sector_s.is_empty());
        assert!(f.car(12).is_none());

        // Stale cars drop out; then the pages' cars stand in.
        let f = build_frame(&snap(&p, &g, &s), Some(&st), &mut t, 2, 20_000);
        let other = f.car(1).unwrap();
        assert_eq!(other.driver, "Car 1");
        assert_eq!(f.cars.len(), 3);
    }

    #[test]
    fn the_lap_learned_places_cars_without_the_broadcast() {
        let (p, mut g, s) = pages();
        let mut t = Tracker::default();
        // The player drives along x; the page puts it at slot 1.
        for i in 1..=100 {
            let x = f64::from(i) * 10.0;
            g.set("carCoordinates[3]", x)
                .set("carCoordinates[5]", 0.0)
                .set("normalizedCarPosition", x / 1000.0);
            build_frame(&snap(&p, &g, &s), None, &mut t, 1, 1_000);
        }
        g.set_all("carCoordinates", &[505.0, 0.0, 4.0]);
        let f = build_frame(&snap(&p, &g, &s), None, &mut t, 1, 1_000);
        assert_eq!(f.car(1).unwrap().lap_dist_pct, Some(0.5));
        assert_eq!(f.car(9).unwrap().lap_dist_pct, None, "far from the lap");
    }

    #[test]
    fn channels_name_every_value() {
        let (p, g, s) = pages();
        let ch = snap(&p, &g, &s).channels();
        let get = |n: &str| ch.iter().find(|c| c.name == n).map(|c| c.value.clone());
        assert_eq!(
            get("physics.padLife"),
            Some(serde_json::json!([28.0, 28.1, 28.5, 28.6]))
        );
        assert_eq!(
            get("graphics.rainIntensityIn30min"),
            Some(serde_json::json!(4))
        );
        assert_eq!(get("graphics.gapAhead"), Some(serde_json::json!(1250)));
        assert_eq!(
            get("static.wetTyresName"),
            Some(serde_json::json!("WH2023"))
        );
        assert_eq!(
            ch.iter()
                .find(|c| c.name == "physics.padLife")
                .unwrap()
                .unit,
            "mm"
        );
        assert_eq!(
            ch.len(),
            PHYSICS.fields.len() + GRAPHICS.fields.len() + STATIC.fields.len()
        );
        assert!(ch.windows(2).all(|w| w[0].name < w[1].name), "sorted");
    }
}
