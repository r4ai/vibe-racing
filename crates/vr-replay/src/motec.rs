//! MoTeC i2 logs (`.ld`, with the lap beacons of the `.ldx` beside it) as a
//! finite telemetry source: the laps another tool or game logged, kept and
//! analysed as any session.
//!
//! The `.ld` layout is the one i2 reads: a header with the driver, vehicle
//! and venue, then a chain of channel headers, each pointing at its samples
//! (16 or 32-bit integers or 32-bit floats, scaled). Channels are found by
//! their usual i2 names and the names games export (`Ground Speed`,
//! `SPEED`); what is not there stays empty.

use std::collections::VecDeque;
use std::path::Path;
use std::time::Duration;

use vr_core::{
    Capabilities, CarState, CarTelemetry, Flag, Frame, PlayerTelemetry, Poll, SessionKind,
    SessionPhase, SessionState, SourceError, TelemetrySource, TrackInfo, TrackSurface, Tyre, Tyres,
    Wheel, Wheels,
};

/// The id the sessions read from a log carry.
pub const GAME: &str = "motec";
/// Bytes of a channel header.
const META: usize = 124;
/// Channel headers followed at most: a damaged chain must not run forever.
const MAX_CHANNELS: usize = 4096;
const G: f64 = 9.806_65;
/// A first lap this share of a lap of the track long or more is a whole
/// one: the log began on the line.
const FULL_SHARE: f64 = 0.97;
/// The furthest into a lap a place is put: at 1 it would be the line.
const LAST_SHARE: f64 = 0.999_99;

/// A channel of a log: its samples in its own units, `hz` a second.
#[derive(Debug, Clone, PartialEq)]
pub struct LdChannel {
    pub name: String,
    pub short: String,
    pub unit: String,
    pub hz: f64,
    pub values: Vec<f64>,
}

/// What a `.ld` file holds.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Ld {
    pub driver: String,
    pub vehicle: String,
    pub venue: String,
    /// `dd/mm/yyyy` and `hh:mm:ss`, as i2 writes them.
    pub date: String,
    pub time: String,
    pub channels: Vec<LdChannel>,
    /// The channels found so far by [`Ld::channel`], by their names.
    used: std::cell::RefCell<std::collections::BTreeSet<String>>,
}

impl Ld {
    /// The first channel of any of `names` (case and spaces ignored).
    pub fn channel(&self, names: &[&str]) -> Option<&LdChannel> {
        let key = |s: &str| s.trim().to_ascii_lowercase();
        let found = names.iter().find_map(|n| {
            self.channels
                .iter()
                .find(|c| key(&c.name) == key(n) && !c.values.is_empty() && c.hz > 0.0)
        });
        if let Some(c) = found {
            self.used.borrow_mut().insert(c.name.clone());
        }
        found
    }

    /// The channels with samples that no lookup has asked for, in the
    /// log's order, each once.
    pub fn unused(&self) -> Vec<String> {
        let used = self.used.borrow();
        let mut out: Vec<String> = Vec::new();
        for c in &self.channels {
            if !c.values.is_empty() && !used.contains(&c.name) && !out.contains(&c.name) {
                out.push(c.name.clone());
            }
        }
        out
    }

    /// How many channels the lookups found.
    pub fn used(&self) -> usize {
        self.used.borrow().len()
    }

    /// Seconds the log runs: its longest channel.
    pub fn duration_s(&self) -> f64 {
        self.channels
            .iter()
            .filter(|c| c.hz > 0.0)
            .map(|c| c.values.len() as f64 / c.hz)
            .fold(0.0, f64::max)
    }

    /// When the log began (unix ms, UTC), from its date and time.
    pub fn started_ms(&self) -> Option<i64> {
        let d: Vec<i64> = self
            .date
            .split(['/', '-', '.'])
            .map(|p| p.trim().parse().ok())
            .collect::<Option<_>>()?;
        let t: Vec<i64> = self
            .time
            .split(':')
            .map(|p| p.trim().parse().ok())
            .collect::<Option<_>>()?;
        let ([day, month, year], [h, m, s]) = (d.as_slice(), t.as_slice()) else {
            return None;
        };
        let (day, month, year) = (*day, *month, *year);
        if !(1..=31).contains(&day) || !(1..=12).contains(&month) || year < 1970 {
            return None;
        }
        Some(((days_from_civil(year, month, day) * 24 + h) * 60 + m) * 60_000 + s * 1000)
    }
}

/// Days since 1970-01-01 of a date of the proleptic Gregorian calendar.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn format(what: &str) -> SourceError {
    SourceError::Format(format!("not a MoTeC log: {what}"))
}

fn u16_at(b: &[u8], at: usize) -> Result<u16, SourceError> {
    b.get(at..at + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or_else(|| format("cut short"))
}

fn i16_at(b: &[u8], at: usize) -> Result<i16, SourceError> {
    u16_at(b, at).map(|v| v as i16)
}

fn u32_at(b: &[u8], at: usize) -> Result<u32, SourceError> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| format("cut short"))
}

/// A fixed-width text field: up to its first NUL, trimmed.
fn text_at(b: &[u8], at: usize, len: usize) -> String {
    let field = b.get(at..(at + len).min(b.len())).unwrap_or_default();
    let end = field.iter().position(|&c| c == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).trim().to_string()
}

/// Reads a `.ld` file's bytes.
pub fn read_ld(b: &[u8]) -> Result<Ld, SourceError> {
    if u32_at(b, 0)? != 0x40 {
        return Err(format("no header marker"));
    }
    let mut ld = Ld {
        date: text_at(b, 94, 16),
        time: text_at(b, 126, 16),
        driver: text_at(b, 158, 64),
        vehicle: text_at(b, 222, 64),
        venue: text_at(b, 350, 64),
        ..Ld::default()
    };
    let mut at = u32_at(b, 8)? as usize;
    while at != 0 {
        if ld.channels.len() >= MAX_CHANNELS || at + META > b.len() {
            return Err(format("damaged channel list"));
        }
        let next = u32_at(b, at + 4)? as usize;
        let data = u32_at(b, at + 8)? as usize;
        let n = u32_at(b, at + 12)? as usize;
        let (kind, size, hz) = (
            u16_at(b, at + 18)?,
            u16_at(b, at + 20)?,
            u16_at(b, at + 22)?,
        );
        let (shift, mul, scale, dec) = (
            f64::from(i16_at(b, at + 24)?),
            f64::from(i16_at(b, at + 26)?),
            f64::from(i16_at(b, at + 28)?),
            i32::from(i16_at(b, at + 30)?),
        );
        let raw = |i: usize| -> Option<f64> {
            let p = data + i * usize::from(size);
            let s = b.get(p..p + usize::from(size))?;
            Some(match (kind, size) {
                (0x07, 4) => f64::from(f32::from_le_bytes([s[0], s[1], s[2], s[3]])),
                (0x00 | 0x03 | 0x05, 2) => f64::from(i16::from_le_bytes([s[0], s[1]])),
                (0x00 | 0x03 | 0x05, 4) => f64::from(i32::from_le_bytes([s[0], s[1], s[2], s[3]])),
                _ => return None,
            })
        };
        let scale = if scale == 0.0 { 1.0 } else { scale };
        let mul = if mul == 0.0 { 1.0 } else { mul };
        let factor = 10f64.powi(-dec);
        // A kind it cannot read is left empty, not a failure of the log.
        let values = (0..n)
            .map_while(raw)
            .map(|v| (v / scale * factor + shift) * mul)
            .collect();
        ld.channels.push(LdChannel {
            name: text_at(b, at + 32, 32),
            short: text_at(b, at + 64, 8),
            unit: text_at(b, at + 72, 12),
            hz: f64::from(hz),
            values,
        });
        if next == at {
            break;
        }
        at = next;
    }
    Ok(ld)
}

/// The lap beacons of an `.ldx` file: seconds from the start of the log.
pub fn read_beacons(ldx: &str) -> Vec<f64> {
    let mut out: Vec<f64> = ldx
        .split('<')
        .filter(|tag| tag.starts_with("Marker") && tag.contains("ClassName=\"BCN\""))
        .filter_map(|tag| {
            let at = tag.find("Time=\"")? + 6;
            let end = tag[at..].find('"')? + at;
            tag[at..end].trim().parse::<f64>().ok()
        })
        .map(|us| us / 1e6)
        .collect();
    out.sort_by(f64::total_cmp);
    out.dedup();
    out
}

/// A channel read at `t` seconds: the nearest sample at or before it.
fn at(c: Option<&LdChannel>, t: f64) -> Option<f64> {
    let c = c?;
    let i = ((t * c.hz).floor() as usize).min(c.values.len().checked_sub(1)?);
    Some(c.values[i]).filter(|v| v.is_finite())
}

/// Metres a second from a speed in `unit`.
fn mps(v: f64, unit: &str) -> f64 {
    match unit.to_ascii_lowercase().as_str() {
        "m/s" => v,
        "mph" => v * 0.447_04,
        _ => v / 3.6,
    }
}

/// A pedal's channel and how it is read: in % or already a share,
/// judged once over the whole log.
struct Pedal<'a> {
    c: &'a LdChannel,
    percent: bool,
}

impl<'a> Pedal<'a> {
    fn new(c: &'a LdChannel) -> Self {
        let full = c
            .values
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .fold(0.0, f64::max);
        Self {
            c,
            percent: c.unit.contains('%') || full > 1.5,
        }
    }

    /// 0 to 1 from a value of the channel.
    fn share(&self, v: f64) -> f64 {
        if self.percent { v / 100.0 } else { v }.clamp(0.0, 1.0)
    }

    /// The share at `t`.
    fn at(&self, t: f64) -> Option<f64> {
        at(Some(self.c), t).map(|v| self.share(v))
    }
}

/// Metres a second squared from an acceleration in G or m/s².
fn accel(v: f64, unit: &str) -> f64 {
    if unit.to_ascii_lowercase().starts_with('g') {
        v * G
    } else {
        v
    }
}

/// Radians from an angle in degrees, unless it says radians.
fn radians(v: f64, unit: &str) -> f64 {
    if unit.to_ascii_lowercase().starts_with("rad") {
        v
    } else {
        v.to_radians()
    }
}

const SPEED: &[&str] = &[
    "Ground Speed",
    "Speed",
    "Vehicle Speed",
    "Corr Speed",
    "Wheel Speed AVG",
];
const THROTTLE: &[&str] = &["Throttle Pos", "Driver Throttle Pos", "Throttle", "TPS"];
const BRAKE: &[&str] = &["Brake Pos", "Brake"];
const CLUTCH: &[&str] = &["Clutch Pos", "Clutch"];
const GEAR: &[&str] = &["Gear"];
const RPM: &[&str] = &["Engine RPM", "RPMS", "RPM"];
const STEER: &[&str] = &["Steered Angle", "SteerAngle", "Steering Angle"];
const LAT: &[&str] = &[
    "G Force Lat",
    "G_LAT",
    "GLAT",
    "CG Accel Lateral",
    "Lateral Acceleration",
];
const LONG: &[&str] = &[
    "G Force Long",
    "G_LON",
    "G_LONG",
    "GLONG",
    "CG Accel Longitudinal",
    "Longitudinal Acceleration",
];
const YAW: &[&str] = &[
    "Yaw Rate",
    "Chassis Yaw Rate",
    "Gyro Yaw Velocity",
    "ROTY",
    "yaw_dps",
];
const SIDEWAYS: &[&str] = &["vel_y_mps"];
const FUEL: &[&str] = &["Fuel Level", "Fuel"];
const WATER: &[&str] = &["Water Temp", "Engine Water Temp", "water_temp_c"];
const OIL: &[&str] = &["Oil Temp", "Engine Oil Temp", "oil_temp_c"];
const OIL_PRESS: &[&str] = &["Oil Pressure", "Engine Oil Pressure", "oil_press_bar"];
const FUEL_PRESS: &[&str] = &["Fuel Pressure", "fuel_press_bar"];
const VOLTS: &[&str] = &["Battery Volts", "Battery Voltage", "voltage"];
const LAP_DIST: &[&str] = &["Lap Distance", "Lap Dist", "LAP_DISTANCE"];
const LAP_NO: &[&str] = &["Lap Number", "LAP_NUMBER"];
const LAP_TIME: &[&str] = &["Lap Time", "LAP_TIME"];

/// The wheels: i2's name for each and the prefix of this tool's own
/// channels (a log written by `vr lab motec`).
const WHEELS: [(&str, &str); 4] = [("FL", "lf"), ("FR", "rf"), ("RL", "lr"), ("RR", "rr")];

/// Kilopascals from a pressure in `unit` (psi, bar or kPa).
fn kpa(v: f64, unit: &str) -> f64 {
    match unit.to_ascii_lowercase().as_str() {
        "psi" => v * 6.894_757,
        "bar" => v * 100.0,
        _ => v,
    }
}

/// Bar from a pressure in `unit` (kPa, psi or bar).
fn bar(v: f64, unit: &str) -> f64 {
    match unit.to_ascii_lowercase().as_str() {
        "kpa" => v / 100.0,
        "psi" => v * 0.068_947_57,
        _ => v,
    }
}

/// Newtons from a load in `unit` (N, kN, kg or lb).
fn newtons(v: f64, unit: &str) -> f64 {
    match unit.to_ascii_lowercase().as_str() {
        "kn" => v * 1000.0,
        "kg" | "kgf" => v * 9.806_65,
        "lb" | "lbf" => v * 4.448_222,
        _ => v,
    }
}

/// Metres (or metres a second) from millimetres, unless it says metres.
fn from_mm(v: f64, unit: &str) -> f64 {
    let u = unit.to_ascii_lowercase();
    if u.starts_with('m') && !u.starts_with("mm") {
        v
    } else {
        v / 1000.0
    }
}

/// One wheel's channels in a log, by any of their names.
struct WheelChannels<'a> {
    speed: Option<&'a LdChannel>,
    pressure: Option<&'a LdChannel>,
    /// Outer, middle, inner.
    temp: [Option<&'a LdChannel>; 3],
    ride: Option<&'a LdChannel>,
    shock: Option<&'a LdChannel>,
    brake: Option<&'a LdChannel>,
    load: Option<&'a LdChannel>,
    camber: Option<&'a LdChannel>,
    travel: Option<&'a LdChannel>,
    brake_temp: Option<&'a LdChannel>,
    core: Option<&'a LdChannel>,
    cold: Option<&'a LdChannel>,
}

impl<'a> WheelChannels<'a> {
    fn of(ld: &'a Ld, (i2, own): (&str, &str)) -> Self {
        let find = |names: Vec<String>| {
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            ld.channel(&names)
        };
        // i2 writes `Tyre Temp FL Outer`; others `Tire Temp Outer FL`.
        let temp = |edge: &str, short: &str| {
            find(vec![
                format!("Tyre Temp {i2} {edge}"),
                format!("Tire Temp {edge} {i2}"),
                format!("{own}_temp_{short}_c"),
            ])
        };
        Self {
            speed: find(vec![
                format!("Wheel Speed {i2}"),
                format!("{own}_speed_kmh"),
            ]),
            pressure: find(vec![
                format!("Tyre Pressure {i2}"),
                format!("Tire Pressure {i2}"),
                format!("{own}_pressure_kpa"),
            ]),
            temp: [
                temp("Outer", "o"),
                temp("Centre", "m")
                    .or_else(|| temp("Center", "m"))
                    .or_else(|| temp("Middle", "m"))
                    .or_else(|| find(vec![format!("Tyre Temp {i2}"), format!("Tire Temp {i2}")])),
                temp("Inner", "i"),
            ],
            ride: find(vec![format!("Ride Height {i2}"), format!("{own}_ride_mm")]),
            shock: find(vec![
                format!("Damper Velocity {i2}"),
                format!("Damper Vel {i2}"),
                format!("{own}_shock_mps"),
            ]),
            brake: find(vec![
                format!("Brake Pressure {i2}"),
                format!("Brake Pres {i2}"),
                format!("{own}_brake_bar"),
                // A circuit's pressure, front or rear, for both its wheels.
                format!("P_{}_BRAKE", &i2[..1]),
            ]),
            load: find(vec![
                format!("Tyre Load {i2}"),
                format!("Wheel Load {i2}"),
                format!("{own}_load_n"),
            ]),
            camber: find(vec![format!("Camber {i2}"), format!("{own}_camber_deg")]),
            travel: find(vec![
                format!("Susp Pos {i2}"),
                format!("Suspension Position {i2}"),
                format!("Damper Pos {i2}"),
                format!("{own}_travel_mm"),
            ]),
            brake_temp: find(vec![
                format!("Brake Temp {i2}"),
                format!("{own}_brake_temp_c"),
            ]),
            core: find(vec![
                format!("Tyre Temp {i2} Core"),
                format!("{own}_core_c"),
            ]),
            cold: find(vec![
                format!("Tyre Pressure {i2} Cold"),
                format!("{own}_cold_kpa"),
            ]),
        }
    }

    fn any(&self) -> bool {
        self.speed.is_some()
            || self.pressure.is_some()
            || self.temp.iter().any(Option::is_some)
            || self.ride.is_some()
            || self.shock.is_some()
            || self.brake.is_some()
            || self.load.is_some()
            || self.camber.is_some()
            || self.travel.is_some()
            || self.brake_temp.is_some()
            || self.core.is_some()
            || self.cold.is_some()
    }

    /// The wheel and its tyre at `t`.
    fn at(&self, t: f64) -> (Wheel, Tyre) {
        let read = |c: Option<&LdChannel>, f: fn(f64, &str) -> f64| {
            c.and_then(|c| at(Some(c), t).map(|v| f(v, &c.unit)))
        };
        let temp = self.temp.map(|c| at(c, t));
        let pressure = read(self.pressure, kpa);
        let wheel = Wheel {
            speed_mps: read(self.speed, mps),
            pressure_kpa: pressure,
            surface_c: temp,
            ride_height_m: read(self.ride, from_mm),
            shock_mps: read(self.shock, from_mm),
            brake_bar: read(self.brake, bar),
            load_n: read(self.load, newtons),
            camber_rad: read(self.camber, radians),
            travel_m: read(self.travel, from_mm),
            brake_temp_c: at(self.brake_temp, t),
        };
        let tyre = Tyre {
            hot_kpa: pressure,
            cold_kpa: read(self.cold, kpa),
            temp_c: temp,
            core_c: at(self.core, t),
            ..Tyre::default()
        };
        (wheel, tyre)
    }
}

/// Where each lap of a log ends (seconds): its beacons, else where its lap
/// number goes up; the end of the log closes the last.
fn lap_ends(ld: &Ld, beacons: &[f64]) -> Vec<f64> {
    let end = ld.duration_s();
    let mut ends: Vec<f64> = if beacons.is_empty() {
        ld.channel(LAP_NO).map_or_else(Vec::new, |c| {
            c.values
                .windows(2)
                .enumerate()
                .filter(|(_, w)| w[1] > w[0])
                .map(|(i, _)| (i + 1) as f64 / c.hz)
                .collect()
        })
    } else {
        // The beacons tell the laps; the lap channels say the same, so
        // they are not named as left unread.
        let _ = (ld.channel(LAP_NO), ld.channel(LAP_TIME));
        beacons.to_vec()
    };
    ends.retain(|t| *t > 0.0 && *t <= end);
    ends
}

/// A MoTeC log played as a session: one car, its laps closed at the
/// beacons.
pub struct MotecSource {
    frames: VecDeque<Frame>,
    /// How many of the log's channels were read, and the names of those
    /// left: what the log holds that this tool does not take.
    pub read: usize,
    pub unread: Vec<String>,
}

impl MotecSource {
    /// Opens `path` (`.ld`) and the `.ldx` beside it, read `hz` times a
    /// second (at most as often as the log's quickest channel).
    pub fn open(path: &Path, hz: f64) -> Result<Self, SourceError> {
        let ld = read_ld(&std::fs::read(path)?)?;
        let beacons = std::fs::read_to_string(path.with_extension("ldx"))
            .map(|x| read_beacons(&x))
            .unwrap_or_default();
        let started = ld.started_ms().or_else(|| {
            let modified = std::fs::metadata(path).ok()?.modified().ok()?;
            let ms = modified
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_millis();
            i64::try_from(ms).ok()
        });
        Ok(Self::of(&ld, &beacons, hz, started.unwrap_or(0)))
    }

    /// The frames of `ld`, its laps ended at `beacons`.
    pub fn of(ld: &Ld, beacons: &[f64], hz: f64, started_ms: i64) -> Self {
        let fastest = ld.channels.iter().map(|c| c.hz).fold(0.0, f64::max);
        let hz = hz.min(fastest).max(1.0);
        let duration = ld.duration_s();
        let ends = lap_ends(ld, beacons);
        let c = |names: &'static [&'static str]| ld.channel(names);
        let (speed, dist) = (c(SPEED), c(LAP_DIST));
        let (gps_lat, gps_long) = (c(&["GPS Latitude"]), c(&["GPS Longitude"]));
        // One sample past the end, so a lap ended by the last beacon is
        // closed too.
        let last = ends.last().copied().unwrap_or(0.0).max(duration);
        let n = (last * hz).ceil() as usize + 2;
        let times: Vec<f64> = (0..n).map(|i| i as f64 / hz).collect();
        // The lap each sample is in, and the metres into it: the log's own
        // lap distance, else the speed added up from the lap's start.
        let lap_of = |t: f64| ends.iter().filter(|e| **e <= t).count();
        let mut along: Vec<f64> = (0..n).map(|i| at(dist, times[i]).unwrap_or(0.0)).collect();
        let mut run = 0.0;
        for i in 1..n {
            // The way covered since the sample before, at its speed; from
            // nothing again on the line.
            let v = speed.and_then(|s| at(Some(s), times[i - 1]).map(|v| mps(v, &s.unit)));
            run += v.unwrap_or(0.0) / hz;
            if lap_of(times[i]) != lap_of(times[i - 1]) {
                run = 0.0;
            }
            // Past the end of the log its distance only holds: the speed
            // carries the samples that close the last lap.
            along[i] = at(dist, times[i])
                .filter(|_| times[i] < duration)
                .unwrap_or(run);
        }
        // How far each lap ran; a lap of the track is the middle of those
        // closed at both ends, else the longest stretch driven.
        let laps = ends.len() + 1;
        let mut ran = vec![0.0_f64; laps];
        for (i, &t) in times.iter().enumerate() {
            let k = lap_of(t);
            ran[k] = ran[k].max(along[i]);
        }
        let mut closed: Vec<f64> = ran[1..ends.len().max(1)].to_vec();
        if closed.is_empty() {
            closed = vec![ran.iter().copied().fold(0.0, f64::max)];
        }
        closed.sort_by(f64::total_cmp);
        let length = closed[closed.len() / 2].max(1.0);
        // The log began on the line when its first lap is a whole one: a
        // lap closed by a beacon as long as the others.
        let first_full = !ends.is_empty() && ran[0] >= length * FULL_SHARE;
        // Each whole lap over its own length, so every lap is lined up from
        // line to line; the rest over a lap of the track.
        let whole = |k: usize| k < ends.len() && (k > 0 || first_full);
        let share_of = |k: usize, m: f64| {
            let of = if whole(k) { ran[k].max(1.0) } else { length };
            (m / of).clamp(0.0, LAST_SHARE)
        };
        // Heading off the GPS where there is no yaw rate: the line driven.
        let heading = |t: f64| -> Option<f64> {
            let (la, lo) = (gps_lat?, gps_long?);
            let dt = 1.0 / hz;
            let (y0, x0) = (at(Some(la), t)?, at(Some(lo), t)?);
            let (y1, x1) = (at(Some(la), t + dt)?, at(Some(lo), t + dt)?);
            let (dx, dy) = ((x1 - x0) * y0.to_radians().cos(), y1 - y0);
            (dx.abs() + dy.abs() > 0.0).then(|| dy.atan2(dx))
        };
        let wheels = WHEELS.map(|w| WheelChannels::of(ld, w));
        let has_wheels = wheels.iter().any(WheelChannels::any);
        // A log of the brake pressure and not the pedal: the front
        // circuit's pressure over its highest is the pedal.
        let circuit = wheels[0].brake.or(wheels[1].brake);
        let peak = circuit.map_or(0.0, |c| {
            c.values
                .iter()
                .copied()
                .filter(|v| v.is_finite())
                .fold(0.0, f64::max)
        });
        let pressed = |t: f64| {
            at(circuit, t)
                .filter(|_| peak > 0.0)
                .map(|p| (p / peak).clamp(0.0, 1.0))
        };
        // Each channel looked up once, not at every sample.
        let (rpm, gear, fuel) = (c(RPM), c(GEAR), c(FUEL));
        let (throttle, brake, clutch) = (
            c(THROTTLE).map(Pedal::new),
            c(BRAKE).map(Pedal::new),
            c(CLUTCH).map(Pedal::new),
        );
        let (yaw_c, steer, lat, long, sideways) = (c(YAW), c(STEER), c(LAT), c(LONG), c(SIDEWAYS));
        let (water, oil, oil_press, fuel_press, volts) =
            (c(WATER), c(OIL), c(OIL_PRESS), c(FUEL_PRESS), c(VOLTS));
        let in_bar =
            |p: Option<&LdChannel>, t: f64| p.and_then(|p| at(Some(p), t).map(|v| bar(v, &p.unit)));
        let mut frames = VecDeque::with_capacity(n);
        let mut last_heading: Option<f64> = None;
        for (i, &t) in times.iter().enumerate() {
            let done = lap_of(t);
            let start = if done == 0 { 0.0 } else { ends[done - 1] };
            let last_lap_s =
                (done > 0).then(|| ends[done - 1] - if done > 1 { ends[done - 2] } else { 0.0 });
            let v = speed.and_then(|s| at(Some(s), t).map(|v| mps(v, &s.unit)));
            let yaw = yaw_c
                .and_then(|y| at(Some(y), t).map(|r| radians(r, &y.unit)))
                .or_else(|| {
                    let h = heading(t)?;
                    let was = last_heading.replace(h)?;
                    // The turn the short way round, -π to π.
                    let d = h - was;
                    Some(d.sin().atan2(d.cos()) * hz)
                });
            let pedal = |p: &Option<Pedal>| p.as_ref().and_then(|p| p.at(t));
            let car = CarState {
                idx: 0,
                number: String::new(),
                driver: ld.driver.clone(),
                team: None,
                car_name: Some(ld.vehicle.clone()).filter(|s| !s.is_empty()),
                class_name: None,
                class_id: None,
                rating: None,
                is_player: true,
                position: Some(1),
                class_position: Some(1),
                lap: Some(done as i32 + 1),
                laps_completed: Some(done as i32),
                lap_dist_pct: Some(share_of(done, along[i])),
                on_pit_road: false,
                surface: TrackSurface::OnTrack,
                last_lap_s,
                best_lap_s: None,
                gap_to_leader_s: Some(0.0),
                est_lap_s: None,
                extra: Default::default(),
            };
            frames.push_back(Frame {
                game: GAME.into(),
                tick: i as u64,
                timestamp_ms: started_ms + (t * 1000.0) as i64,
                session: SessionState {
                    session_num: 0,
                    kind: SessionKind::Practice,
                    phase: SessionPhase::Racing,
                    time_s: t,
                    time_remaining_s: None,
                    laps_remaining: None,
                    laps_total: None,
                    flags: vec![Flag::Green],
                    track: Some(TrackInfo {
                        name: if ld.venue.is_empty() {
                            "MoTeC".into()
                        } else {
                            ld.venue.clone()
                        },
                        config: None,
                        length_m: Some(length),
                        sectors: Vec::new(),
                    }),
                    uid: None,
                    time_total_s: None,
                    time_of_day_s: None,
                    pace_mode: None,
                    incident_limit: None,
                    cautions: None,
                    caution_laps: None,
                },
                player_car_idx: Some(0),
                player: Some(PlayerTelemetry {
                    on_track: true,
                    speed_mps: v,
                    rpm: at(rpm, t),
                    gear: at(gear, t).map(|g| g.round() as i32),
                    throttle: pedal(&throttle),
                    brake: pedal(&brake).or_else(|| pressed(t)),
                    fuel_l: at(fuel, t),
                    current_lap_s: Some(t - start),
                    water_temp_c: at(water, t),
                    oil_temp_c: at(oil, t),
                    car: CarTelemetry {
                        clutch: pedal(&clutch),
                        steering_rad: steer
                            .and_then(|s| at(Some(s), t).map(|a| radians(a, &s.unit))),
                        lat_accel_mps2: lat.and_then(|a| at(Some(a), t).map(|g| accel(g, &a.unit))),
                        long_accel_mps2: long
                            .and_then(|a| at(Some(a), t).map(|g| accel(g, &a.unit))),
                        yaw_rate_rps: yaw,
                        velocity_x_mps: v,
                        velocity_y_mps: sideways
                            .and_then(|s| at(Some(s), t).map(|v| mps(v, &s.unit))),
                        wheels: has_wheels.then(|| {
                            let [lf, rf, lr, rr] = wheels.each_ref().map(|w| w.at(t).0);
                            Wheels { lf, rf, lr, rr }
                        }),
                        tyres: if has_wheels {
                            let [lf, rf, lr, rr] = wheels.each_ref().map(|w| w.at(t).1);
                            Tyres {
                                lf,
                                rf,
                                lr,
                                rr,
                                live: true,
                            }
                        } else {
                            Tyres::default()
                        },
                        oil_press_bar: in_bar(oil_press, t),
                        fuel_press_bar: in_bar(fuel_press, t),
                        voltage: at(volts, t),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                cars: vec![car],
                weather: None,
            });
        }
        // On the line a moment before the log, so the first lap is kept
        // as the others are, from the line.
        if let Some(first) = frames.front().filter(|_| first_full) {
            let mut lead = first.clone();
            lead.session.time_s -= 1.0 / hz;
            lead.timestamp_ms -= (1000.0 / hz) as i64;
            if let Some(car) = lead.cars.first_mut() {
                car.lap_dist_pct = Some(LAST_SHARE);
            }
            frames.push_front(lead);
        }
        Self {
            frames,
            read: ld.used(),
            unread: ld.unused(),
        }
    }
}

impl TelemetrySource for MotecSource {
    fn game(&self) -> &str {
        GAME
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            multi_car: false,
            gaps: false,
            fuel: true,
            incidents: false,
            weather: false,
            flags: false,
        }
    }

    fn poll(&mut self, _timeout: Duration) -> Result<Poll, SourceError> {
        Ok(self
            .frames
            .pop_front()
            .map_or(Poll::Disconnected, |f| Poll::Frame(Box::new(f))))
    }

    fn reconnectable(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A channel header: where its data is, its kind and scaling, names.
    struct Spec<'a> {
        name: &'a str,
        unit: &'a str,
        hz: u16,
        kind: u16,
        size: u16,
        /// shift, mul, scale, dec
        scaling: [i16; 4],
        raw: Vec<u8>,
        n: u32,
    }

    /// A small `.ld`: the header fields read, then the chained channels.
    fn ld_bytes(specs: &[Spec]) -> Vec<u8> {
        let head = 1762;
        let meta = head;
        let mut b = vec![0u8; meta + META * specs.len()];
        let put = |b: &mut Vec<u8>, at: usize, bytes: &[u8]| {
            b[at..at + bytes.len()].copy_from_slice(bytes)
        };
        put(&mut b, 0, &0x40u32.to_le_bytes());
        put(&mut b, 8, &(meta as u32).to_le_bytes());
        put(&mut b, 94, b"22/11/2026");
        put(&mut b, 126, b"08:07:40");
        put(&mut b, 158, b"Driver");
        put(&mut b, 222, b"Car");
        put(&mut b, 350, b"Track");
        let mut data = b.len();
        let mut tail = Vec::new();
        for (i, s) in specs.iter().enumerate() {
            let at = meta + META * i;
            let next = if i + 1 == specs.len() { 0 } else { at + META };
            put(&mut b, at + 4, &(next as u32).to_le_bytes());
            put(&mut b, at + 8, &(data as u32).to_le_bytes());
            put(&mut b, at + 12, &s.n.to_le_bytes());
            put(&mut b, at + 18, &s.kind.to_le_bytes());
            put(&mut b, at + 20, &s.size.to_le_bytes());
            put(&mut b, at + 22, &s.hz.to_le_bytes());
            for (k, v) in s.scaling.iter().enumerate() {
                put(&mut b, at + 24 + 2 * k, &v.to_le_bytes());
            }
            put(&mut b, at + 32, s.name.as_bytes());
            put(&mut b, at + 64, b"x");
            put(&mut b, at + 72, s.unit.as_bytes());
            data += s.raw.len();
            tail.extend_from_slice(&s.raw);
        }
        b.extend(tail);
        b
    }

    fn floats(name: &'static str, unit: &'static str, hz: u16, v: &[f32]) -> Spec<'static> {
        Spec {
            name,
            unit,
            hz,
            kind: 0x07,
            size: 4,
            scaling: [0, 1, 1, 0],
            raw: v.iter().flat_map(|x| x.to_le_bytes()).collect(),
            n: v.len() as u32,
        }
    }

    #[test]
    fn channels_read_back_scaled() {
        let shorts = Spec {
            name: "Brake Temp",
            unit: "C",
            hz: 10,
            kind: 0x03,
            size: 2,
            // (raw / 2 × 10^-1 + 5) × 3
            scaling: [5, 3, 2, 1],
            raw: [100i16, -20].iter().flat_map(|x| x.to_le_bytes()).collect(),
            n: 2,
        };
        let longs = Spec {
            name: "Odometer",
            unit: "m",
            hz: 1,
            kind: 0x05,
            size: 4,
            // Zero scale and mul read as one.
            scaling: [0, 0, 0, 0],
            raw: 70_000i32.to_le_bytes().to_vec(),
            n: 1,
        };
        let odd = Spec {
            name: "Half",
            unit: "",
            hz: 1,
            kind: 0x07,
            size: 2,
            scaling: [0, 1, 1, 0],
            raw: vec![0, 0],
            n: 1,
        };
        let b = ld_bytes(&[
            floats("Ground Speed", "km/h", 50, &[1.5, 3.0]),
            shorts,
            longs,
            odd,
        ]);
        let ld = read_ld(&b).unwrap();
        assert_eq!(
            (ld.driver.as_str(), ld.vehicle.as_str(), ld.venue.as_str()),
            ("Driver", "Car", "Track")
        );
        assert_eq!(
            (ld.date.as_str(), ld.time.as_str()),
            ("22/11/2026", "08:07:40")
        );
        let c = &ld.channels;
        assert_eq!(c.len(), 4);
        assert_eq!(
            (c[0].name.as_str(), c[0].short.as_str(), c[0].unit.as_str()),
            ("Ground Speed", "x", "km/h")
        );
        assert_eq!((c[0].hz, c[0].values.clone()), (50.0, vec![1.5, 3.0]));
        assert_eq!(
            c[1].values,
            [
                (100.0 / 2.0 * 0.1 + 5.0) * 3.0,
                (-20.0 / 2.0 * 0.1 + 5.0) * 3.0
            ]
        );
        assert_eq!(c[2].values, [70_000.0]);
        assert!(c[3].values.is_empty(), "a kind it cannot read is empty");
        assert_eq!(ld.duration_s(), 1.0, "the longest: one at 1 Hz");
        assert_eq!(ld.channel(&["ground speed"]).map(|c| c.hz), Some(50.0));
        assert_eq!(
            ld.channel(&["Half", "Odometer"]).map(|c| c.name.as_str()),
            Some("Odometer")
        );
        assert!(ld.channel(&["Gear"]).is_none());
        // A channel with no rate is never read, nor timed.
        let mut ld = ld;
        ld.channels.push(channel("Gear", "", 0.0, vec![3.0; 5]));
        assert!(ld.channel(&["Gear"]).is_none());
        assert_eq!(ld.duration_s(), 1.0);
    }

    #[test]
    fn a_file_that_is_not_a_log_is_refused() {
        assert!(read_ld(&[0u8; 8]).is_err());
        assert!(read_ld(&[]).is_err());
        let mut b = ld_bytes(&[floats("Speed", "km/h", 1, &[1.0])]);
        b.truncate(1762 + 50);
        assert!(read_ld(&b).is_err(), "a channel header cut short");
        // A chain pointing back at itself ends.
        let mut b = ld_bytes(&[floats("Speed", "km/h", 1, &[1.0])]);
        b[1762 + 4..1762 + 8].copy_from_slice(&1762u32.to_le_bytes());
        assert_eq!(read_ld(&b).unwrap().channels.len(), 1);
    }

    #[test]
    fn the_start_is_read_off_the_date_and_time() {
        let ld = |date: &str, time: &str| Ld {
            date: date.into(),
            time: time.into(),
            ..Ld::default()
        };
        // 2026-11-22 08:07:40 UTC.
        assert_eq!(
            ld("22/11/2026", "08:07:40").started_ms(),
            Some(1_795_334_860_000)
        );
        assert_eq!(ld("01/01/1970", "00:00:01").started_ms(), Some(1000));
        assert_eq!(
            ld("29/02/2024", "00:00:00").started_ms(),
            Some(1_709_164_800_000)
        );
        assert_eq!(
            ld("31/12/2025", "23:59:59").started_ms(),
            Some(1_767_225_599_000)
        );
        assert_eq!(ld("1-3-2000", "0:0:0").started_ms(), Some(951_868_800_000));
        for (d, t) in [
            ("", "08:07:40"),
            ("22/11", "08:07:40"),
            ("32/11/2026", "0:0:0"),
            ("0/11/2026", "0:0:0"),
            ("1/13/2026", "0:0:0"),
            ("1/0/2026", "0:0:0"),
            ("1/1/1969", "0:0:0"),
            ("1/1/2026", "8:07"),
        ] {
            assert_eq!(ld(d, t).started_ms(), None, "{d} {t}");
        }
    }

    #[test]
    fn beacons_are_the_bcn_markers_in_seconds() {
        let x = r#"<?xml version="1.0"?><LDXFile><Layers><Layer><MarkerBlock><MarkerGroup Name="Beacons" Index="3">
<Marker Version="100" ClassName="BCN" Name="Manual.2" Flags="77" Time="180500000.00"/>
<Marker Version="100" ClassName="BCN" Name="Manual.1" Flags="77" Time="90250000.00"/>
<Marker Version="100" ClassName="BCN" Name="Manual.1" Flags="77" Time="90250000.00"/>
<Marker Version="100" ClassName="SPLT" Name="S1" Time="30000000"/>
<Marker Version="100" ClassName="BCN" Name="Bad" Time="x"/>
</MarkerGroup></MarkerBlock></Layer></Layers></LDXFile>"#;
        assert_eq!(read_beacons(x), [90.25, 180.5]);
        assert!(read_beacons("").is_empty());
    }

    #[test]
    fn units_are_turned_into_the_frames_own() {
        assert_eq!(mps(36.0, "km/h"), 10.0);
        assert_eq!(mps(36.0, "kph"), 10.0);
        assert_eq!(mps(10.0, "M/S"), 10.0);
        assert_eq!(mps(10.0, "mph"), 4.4704);
        assert_eq!(accel(2.0, "G"), 2.0 * G);
        assert_eq!(accel(2.0, "m/s/s"), 2.0);
        assert_eq!(radians(180.0, "deg"), std::f64::consts::PI);
        assert_eq!(radians(1.5, "rad"), 1.5);
        let pct = floats("Throttle Pos", "%", 1, &[0.0, 100.0]);
        let c = LdChannel {
            name: pct.name.into(),
            short: String::new(),
            unit: "%".into(),
            hz: 1.0,
            values: vec![0.0, 100.0],
        };
        assert_eq!(Pedal::new(&c).share(50.0), 0.5);
        assert_eq!(Pedal::new(&c).share(150.0), 1.0);
        let unitless = LdChannel {
            unit: String::new(),
            ..c.clone()
        };
        assert_eq!(
            Pedal::new(&unitless).share(50.0),
            0.5,
            "over 1.5 at most: percent"
        );
        let one = LdChannel {
            unit: String::new(),
            values: vec![0.0, 1.0, f64::NAN],
            ..c
        };
        assert_eq!(
            Pedal::new(&one).share(0.25),
            0.25,
            "1 at most: already a share"
        );
        assert_eq!(Pedal::new(&one).share(-0.5), 0.0);
    }

    fn channel(name: &str, unit: &str, hz: f64, values: Vec<f64>) -> LdChannel {
        LdChannel {
            name: name.into(),
            short: String::new(),
            unit: unit.into(),
            hz,
            values,
        }
    }

    #[test]
    fn a_sample_is_the_one_at_or_before() {
        let c = channel("x", "", 2.0, vec![1.0, 2.0, f64::NAN]);
        assert_eq!(at(Some(&c), 0.0), Some(1.0));
        assert_eq!(at(Some(&c), 0.49), Some(1.0));
        assert_eq!(at(Some(&c), 0.5), Some(2.0));
        assert_eq!(at(Some(&c), 1.0), None, "not a number");
        assert_eq!(at(Some(&c), 9.0), None, "held at the last");
        let short = channel("x", "", 2.0, vec![1.0, 2.0]);
        assert_eq!(at(Some(&short), 9.0), Some(2.0));
        assert_eq!(at(Some(&channel("x", "", 2.0, vec![])), 0.0), None);
        assert_eq!(at(None, 0.0), None);
    }

    /// A log of `laps` laps of 10 s at 100 m/s (1 km each) at 10 Hz, after
    /// `lead` seconds of out lap.
    fn laps_log(laps: usize, lead: f64) -> (Ld, Vec<f64>) {
        let n = ((laps as f64 * 10.0 + lead) * 10.0) as usize;
        let ld = Ld {
            vehicle: "GT3".into(),
            venue: "Ring".into(),
            date: "01/01/1970".into(),
            time: "00:00:00".into(),
            channels: vec![
                channel("Ground Speed", "km/h", 10.0, vec![360.0; n]),
                channel("Throttle Pos", "%", 10.0, vec![80.0; n]),
                channel("Gear", "", 10.0, vec![3.9; n]),
                channel("G Force Lat", "G", 10.0, vec![1.0; n]),
                channel("Steered Angle", "deg", 10.0, vec![90.0; n]),
                channel("Yaw Rate", "deg/s", 10.0, vec![18.0; n]),
                channel("Engine RPM", "rpm", 10.0, vec![7000.0; n]),
                channel("Fuel Level", "l", 10.0, vec![40.0; n]),
                channel("Clutch Pos", "%", 10.0, vec![0.0; n]),
                channel("G Force Long", "m/s/s", 10.0, vec![-3.0; n]),
            ],
            ..Ld::default()
        };
        let beacons = (0..=laps)
            .map(|k| lead + k as f64 * 10.0)
            .filter(|t| *t > 0.0)
            .collect();
        (ld, beacons)
    }

    fn drain(mut s: MotecSource) -> Vec<Frame> {
        let mut out = Vec::new();
        while let Ok(Poll::Frame(f)) = s.poll(Duration::ZERO) {
            out.push(*f);
        }
        out
    }

    #[test]
    fn laps_close_at_the_beacons() {
        let (ld, beacons) = laps_log(2, 0.0);
        let f = drain(MotecSource::of(&ld, &beacons, 100.0, 5_000));
        // 10 Hz at most; a sample on the line before the log and two past
        // the last beacon.
        assert_eq!(f.len(), 1 + 202);
        let car = |i: usize| &f[i].cars[0];
        assert_eq!(f[0].session.time_s, -0.1, "the line, before the log");
        assert_eq!(f[0].timestamp_ms, 4_900);
        assert_eq!(car(0).lap_dist_pct, Some(LAST_SHARE));
        assert_eq!(f[1].session.time_s, 0.0);
        assert_eq!(f[1].timestamp_ms, 5_000);
        assert_eq!(
            (car(1).lap, car(1).laps_completed, car(1).last_lap_s),
            (Some(1), Some(0), None)
        );
        assert_eq!(car(1).lap_dist_pct, Some(0.0));
        // Half way: 50 of 100 samples, each 10 m on.
        let mid = &f[51];
        assert_eq!(mid.session.time_s, 5.0);
        assert!(
            (mid.cars[0].lap_dist_pct.unwrap() - 0.5).abs() < 0.011,
            "{:?}",
            mid.cars[0].lap_dist_pct
        );
        // Over the line at 10 s.
        let over = &f[101];
        assert_eq!(over.session.time_s, 10.0);
        assert_eq!(
            (
                over.cars[0].lap,
                over.cars[0].laps_completed,
                over.cars[0].last_lap_s
            ),
            (Some(2), Some(1), Some(10.0))
        );
        assert_eq!(over.cars[0].lap_dist_pct, Some(0.0));
        let end = f.last().unwrap();
        assert_eq!(
            (end.cars[0].laps_completed, end.cars[0].last_lap_s),
            (Some(2), Some(10.0))
        );
        let p = mid.player.as_ref().unwrap();
        assert_eq!(p.speed_mps, Some(100.0));
        assert_eq!(p.throttle, Some(0.8));
        assert_eq!(p.gear, Some(4));
        assert_eq!(p.current_lap_s, Some(5.0));
        assert_eq!(over.player.as_ref().unwrap().current_lap_s, Some(0.0));
        assert_eq!(p.car.lat_accel_mps2, Some(G));
        assert_eq!(p.car.steering_rad, Some(std::f64::consts::FRAC_PI_2));
        assert_eq!(p.car.yaw_rate_rps, Some(18f64.to_radians()));
        assert_eq!(p.car.velocity_x_mps, Some(100.0));
        assert_eq!(p.brake, None, "not logged");
        assert_eq!(
            (p.rpm, p.fuel_l, p.car.clutch),
            (Some(7000.0), Some(40.0), Some(0.0))
        );
        assert_eq!(p.car.long_accel_mps2, Some(-3.0));
        let s = &mid.session;
        assert_eq!(
            s.track.as_ref().map(|t| (t.name.as_str(), t.length_m)),
            Some(("Ring", Some(990.0)))
        );
        assert_eq!(mid.cars[0].car_name.as_deref(), Some("GT3"));
        assert_eq!(f[0].game, GAME);
    }

    #[test]
    fn a_log_begun_off_the_line_starts_with_an_out_lap() {
        let (ld, beacons) = laps_log(2, 4.0);
        let f = drain(MotecSource::of(&ld, &beacons, 10.0, 0));
        assert_eq!(f[0].session.time_s, 0.0, "no sample put on the line");
        assert_eq!(f[0].cars[0].laps_completed, Some(0));
        // The out lap over a lap of the track: 400 m of 990.
        let before = &f[39].cars[0];
        assert!(
            (before.lap_dist_pct.unwrap() - 390.0 / 990.0).abs() < 1e-9,
            "{:?}",
            before.lap_dist_pct
        );
        assert_eq!(f[40].cars[0].laps_completed, Some(1));
        assert_eq!(f[40].cars[0].last_lap_s, Some(4.0));
        assert_eq!(f[140].cars[0].last_lap_s, Some(10.0));
    }

    #[test]
    fn without_beacons_the_lap_number_closes_the_laps() {
        let (mut ld, _) = laps_log(2, 0.0);
        let mut lap = vec![1.0; 100];
        lap.extend(vec![2.0; 100]);
        ld.channels.push(channel("Lap Number", "", 10.0, lap));
        assert_eq!(lap_ends(&ld, &[]), [10.0]);
        assert_eq!(
            lap_ends(&ld, &[0.0, 5.0, 25.0]),
            [5.0],
            "inside the log only"
        );
        ld.channels.pop();
        assert!(lap_ends(&ld, &[]).is_empty());
        let f = drain(MotecSource::of(&ld, &[], 10.0, 0));
        assert_eq!(
            f.last().unwrap().cars[0].laps_completed,
            Some(0),
            "one lap, never closed"
        );
    }

    #[test]
    fn the_log_s_own_lap_distance_lines_the_laps_up() {
        let (mut ld, beacons) = laps_log(2, 0.0);
        // A lap read 0 to 980.1 m, not as the speed would add it up.
        let d: Vec<f64> = (0..200)
            .map(|i| f64::from(i % 100).powi(2) / 10.0)
            .collect();
        ld.channels.push(channel("Lap Distance", "m", 10.0, d));
        let f = drain(MotecSource::of(&ld, &beacons, 10.0, 0));
        assert_eq!(f[51].cars[0].lap_dist_pct, Some(250.0 / 980.1));
        // At the log's end the lap just begun is not held at its last.
        assert_eq!(f[201].session.time_s, 20.0);
        assert_eq!(f[201].cars[0].lap_dist_pct, Some(0.0));
        // Past the log the distance is the speed's again: the last lap closes.
        assert_eq!(f.last().unwrap().cars[0].lap_dist_pct, Some(10.0 / 980.1));
    }

    #[test]
    fn the_gps_turns_into_a_yaw_rate() {
        // Due east, then due north, then due west: a quarter turn in a
        // sample, twice.
        let ld = Ld {
            channels: vec![
                channel("Ground Speed", "m/s", 2.0, vec![10.0; 5]),
                channel("GPS Latitude", "deg", 2.0, vec![0.0, 0.0, 0.0, 1e-4, 1e-4]),
                channel(
                    "GPS Longitude",
                    "deg",
                    2.0,
                    vec![0.0, 1e-4, 2e-4, 2e-4, 1e-4],
                ),
            ],
            ..Ld::default()
        };
        let f = drain(MotecSource::of(&ld, &[], 2.0, 0));
        let yaw: Vec<Option<f64>> = f
            .iter()
            .map(|f| f.player.as_ref().unwrap().car.yaw_rate_rps)
            .collect();
        // Each heading is to the next fix: east, east, north, west, then
        // none.
        assert_eq!(yaw[0], None, "a heading, nothing to turn from yet");
        assert_eq!(yaw[1], Some(0.0));
        // A quarter turn in half a second, left; the second from north.
        assert_eq!(yaw[2], Some(std::f64::consts::PI));
        assert_eq!(yaw[3], Some(std::f64::consts::PI));
        assert_eq!(yaw[4], None, "no fix after the last");
        let p = f[0].player.as_ref().unwrap();
        assert_eq!(p.speed_mps, Some(10.0));
        assert!(p.on_track);
        // A frame every half second.
        assert_eq!(f[3].timestamp_ms - f[0].timestamp_ms, 1500);
        // West to south-west is left too, across the back of the circle.
        let ld = Ld {
            channels: vec![
                channel("GPS Latitude", "deg", 1.0, vec![0.0, 0.0, -1e-4]),
                channel("GPS Longitude", "deg", 1.0, vec![2e-4, 1e-4, 0.0]),
            ],
            ..Ld::default()
        };
        let f = drain(MotecSource::of(&ld, &[], 1.0, 0));
        let turn = f[1].player.as_ref().unwrap().car.yaw_rate_rps.unwrap();
        assert!((turn - std::f64::consts::FRAC_PI_4).abs() < 1e-9, "{turn}");
    }

    #[test]
    fn the_source_ends_and_does_not_reopen() {
        let (ld, beacons) = laps_log(1, 0.0);
        let mut s = MotecSource::of(&ld, &beacons, 10.0, 0);
        assert_eq!(s.game(), GAME);
        assert!(!s.reconnectable());
        assert!(!s.capabilities().multi_car && s.capabilities().fuel);
        while let Ok(Poll::Frame(_)) = s.poll(Duration::ZERO) {}
        assert!(matches!(s.poll(Duration::ZERO), Ok(Poll::Disconnected)));
    }

    #[test]
    fn a_log_is_opened_with_the_beacons_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let speed: Vec<f32> = vec![360.0; 200];
        let b = ld_bytes(&[floats("Ground Speed", "km/h", 10, &speed)]);
        let path = dir.path().join("run.ld");
        std::fs::write(&path, &b).unwrap();
        let beacon = |us: u64| format!(r#"<Marker ClassName="BCN" Time="{us}"/>"#);
        std::fs::write(
            dir.path().join("run.ldx"),
            format!("{}{}", beacon(10_000_000), beacon(20_000_000)),
        )
        .unwrap();
        let f = drain(MotecSource::open(&path, 10.0).unwrap());
        // From the line: two laps of 10 s, read off the head's date.
        let last = f.last().unwrap();
        assert_eq!(last.cars[0].laps_completed, Some(2));
        assert_eq!(f[1].timestamp_ms, 1_795_334_860_000);
        // Without its date the file's own time is the start; without the
        // .ldx there are no laps.
        let mut b = b;
        b[94..110].fill(0);
        std::fs::write(&path, &b).unwrap();
        std::fs::remove_file(dir.path().join("run.ldx")).unwrap();
        let f = drain(MotecSource::open(&path, 10.0).unwrap());
        assert_eq!(f.last().unwrap().cars[0].laps_completed, Some(0));
        let made = std::fs::metadata(&path).unwrap().modified().unwrap();
        let ms = made
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        assert_eq!(f[0].timestamp_ms, ms);
        assert!(MotecSource::open(&dir.path().join("none.ld"), 10.0).is_err());
    }

    #[test]
    fn what_the_log_holds_that_is_not_read_is_named() {
        let ld = Ld {
            channels: vec![
                channel("Ground Speed", "km/h", 1.0, vec![36.0; 3]),
                channel("Gearbox Temp", "C", 1.0, vec![90.0; 3]),
                channel("Throttle Pos", "%", 1.0, vec![50.0; 3]),
                channel("Gearbox Temp", "C", 1.0, vec![91.0; 3]),
                channel("Fuel Flow", "l/h", 1.0, vec![]),
            ],
            ..Ld::default()
        };
        let s = MotecSource::of(&ld, &[], 1.0, 0);
        assert_eq!(s.read, 2);
        assert_eq!(s.unread, ["Gearbox Temp"], "once, and not the empty one");
        // Two names of one channel are one read.
        assert!(ld.channel(&["ground speed"]).is_some());
        assert!(ld.channel(&["nothing"]).is_none());
        assert_eq!(ld.used(), 2);
    }

    #[test]
    fn without_a_pedal_the_front_brake_pressure_is_the_pedal() {
        let log = |front: &str, rear: Vec<f64>| Ld {
            channels: vec![
                channel("Ground Speed", "km/h", 1.0, vec![36.0; 4]),
                channel(front, "bar", 1.0, vec![0.0, 20.0, 80.0, -5.0]),
                channel("P_R_BRAKE", "bar", 1.0, rear),
            ],
            ..Ld::default()
        };
        let pedal = |ld: &Ld| -> Vec<Option<f64>> {
            drain(MotecSource::of(ld, &[], 1.0, 0))
                .iter()
                .take(4)
                .map(|f| f.player.as_ref().unwrap().brake)
                .collect()
        };
        assert_eq!(
            pedal(&log("P_F_BRAKE", vec![50.0; 4])),
            [Some(0.0), Some(0.25), Some(1.0), Some(0.0)]
        );
        assert_eq!(
            pedal(&log("Brake Pressure FR", vec![50.0; 4])),
            [Some(0.0), Some(0.25), Some(1.0), Some(0.0)],
            "either front wheel"
        );
        // The rear circuit is not the pedal; nor a pressure never above 0.
        assert_eq!(pedal(&log("Oil Pressure", vec![50.0; 4])), [None; 4]);
        let mut flat = log("P_F_BRAKE", vec![50.0; 4]);
        flat.channels[1].values = vec![0.0; 4];
        assert_eq!(pedal(&flat), [None; 4]);
        // A pedal logged is the pedal.
        let mut both = log("P_F_BRAKE", vec![50.0; 4]);
        both.channels
            .push(channel("Brake Pos", "%", 1.0, vec![10.0; 4]));
        assert_eq!(pedal(&both), [Some(0.1); 4]);
    }

    #[test]
    fn the_wheels_are_read_by_i2_s_names_or_this_tool_s() {
        assert_eq!(kpa(2.0, "bar"), 200.0);
        assert_eq!(kpa(10.0, "psi"), 68.94757);
        assert_eq!(kpa(180.0, "kPa"), 180.0);
        assert_eq!(bar(500.0, "kPa"), 5.0);
        assert_eq!(bar(100.0, "psi"), 6.894757);
        assert_eq!(bar(40.0, "bar"), 40.0);
        assert_eq!(from_mm(50.0, "mm"), 0.05);
        assert_eq!(from_mm(50.0, "mm/s"), 0.05);
        assert_eq!(from_mm(0.05, "m"), 0.05);
        assert_eq!(from_mm(0.05, "M/S"), 0.05);
        assert_eq!(from_mm(50.0, ""), 0.05);
        assert_eq!(newtons(2.0, "kN"), 2000.0);
        assert_eq!(newtons(100.0, "kg"), 980.665);
        assert_eq!(newtons(100.0, "lbf"), 444.8222);
        assert_eq!(newtons(3000.0, "N"), 3000.0);
        let ld = Ld {
            channels: vec![
                channel("Ground Speed", "km/h", 1.0, vec![36.0; 3]),
                channel("Wheel Speed FL", "km/h", 1.0, vec![36.0; 3]),
                channel("Tyre Pressure FL", "psi", 1.0, vec![10.0; 3]),
                channel("Tyre Temp FL Outer", "C", 1.0, vec![80.0; 3]),
                channel("Tyre Temp FL Center", "C", 1.0, vec![85.0; 3]),
                channel("Tyre Temp FL Inner", "C", 1.0, vec![90.0; 3]),
                channel("Ride Height FL", "mm", 1.0, vec![50.0; 3]),
                channel("Damper Vel FL", "mm/s", 1.0, vec![-20.0; 3]),
                channel("Brake Pressure FL", "bar", 1.0, vec![40.0; 3]),
                channel("rr_brake_bar", "bar", 1.0, vec![20.0; 3]),
                channel("P_R_BRAKE", "bar", 1.0, vec![15.0; 3]),
                // As `vr lab motec` writes them.
                channel("rr_speed_kmh", "km/h", 1.0, vec![72.0; 3]),
                channel("rr_pressure_kpa", "kPa", 1.0, vec![190.0; 3]),
                channel("rr_temp_m_c", "C", 1.0, vec![88.0; 3]),
                channel("rr_ride_mm", "mm", 1.0, vec![70.0; 3]),
                channel("rr_shock_mps", "m/s", 1.0, vec![0.1; 3]),
                channel("Tyre Temp RL", "C", 1.0, vec![77.0; 3]),
                // As other loggers name them.
                channel("Tire Temp Outer FR", "C", 1.0, vec![70.0; 3]),
                channel("Tire Temp Middle FR", "C", 1.0, vec![75.0; 3]),
                channel("Tire Pressure FR", "kPa", 1.0, vec![170.0; 3]),
                channel("vel_y_mps", "m/s", 1.0, vec![1.5; 3]),
                channel("yaw_dps", "deg/s", 1.0, vec![180.0; 3]),
                channel("Tyre Load FL", "kN", 1.0, vec![4.0; 3]),
                channel("rr_load_n", "N", 1.0, vec![3500.0; 3]),
                channel("Camber FL", "deg", 1.0, vec![-180.0; 3]),
                channel("rr_camber_deg", "rad", 1.0, vec![-0.05; 3]),
                channel("Susp Pos FL", "mm", 1.0, vec![25.0; 3]),
                channel("rr_travel_mm", "mm", 1.0, vec![30.0; 3]),
                channel("Brake Temp FL", "C", 1.0, vec![450.0; 3]),
                channel("rr_brake_temp_c", "C", 1.0, vec![380.0; 3]),
                channel("Tyre Temp FL Core", "C", 1.0, vec![95.0; 3]),
                channel("rr_core_c", "C", 1.0, vec![92.0; 3]),
                channel("Tyre Pressure FL Cold", "bar", 1.0, vec![1.6; 3]),
                channel("rr_cold_kpa", "kPa", 1.0, vec![165.0; 3]),
                channel("Water Temp", "C", 1.0, vec![88.0; 3]),
                channel("oil_temp_c", "C", 1.0, vec![105.0; 3]),
                channel("Oil Pressure", "kPa", 1.0, vec![450.0; 3]),
                channel("fuel_press_bar", "bar", 1.0, vec![5.0; 3]),
                channel("Battery Volts", "V", 1.0, vec![13.5; 3]),
            ],
            ..Ld::default()
        };
        let f = drain(MotecSource::of(&ld, &[], 1.0, 0));
        let p = f[0].player.as_ref().unwrap();
        assert_eq!((p.water_temp_c, p.oil_temp_c), (Some(88.0), Some(105.0)));
        assert_eq!(
            (p.car.oil_press_bar, p.car.fuel_press_bar, p.car.voltage),
            (Some(4.5), Some(5.0), Some(13.5))
        );
        let w = p.car.wheels.as_ref().unwrap();
        assert_eq!((w.lf.load_n, w.rr.load_n), (Some(4000.0), Some(3500.0)));
        assert_eq!(
            (w.lf.camber_rad, w.rr.camber_rad),
            (Some(-std::f64::consts::PI), Some(-0.05))
        );
        assert_eq!((w.lf.travel_m, w.rr.travel_m), (Some(0.025), Some(0.03)));
        assert_eq!(
            (w.lf.brake_temp_c, w.rr.brake_temp_c),
            (Some(450.0), Some(380.0))
        );
        let t = &p.car.tyres;
        assert_eq!((t.lf.core_c, t.rr.core_c), (Some(95.0), Some(92.0)));
        assert_eq!((t.lf.cold_kpa, t.rr.cold_kpa), (Some(160.0), Some(165.0)));
        let car = &f[0].player.as_ref().unwrap().car;
        let w = car.wheels.as_ref().unwrap();
        assert_eq!(w.lf.speed_mps, Some(10.0));
        assert_eq!(w.lf.pressure_kpa, Some(68.94757));
        assert_eq!(w.lf.surface_c, [Some(80.0), Some(85.0), Some(90.0)]);
        assert_eq!(w.lf.ride_height_m, Some(0.05));
        assert_eq!(w.lf.shock_mps, Some(-0.02));
        assert_eq!((w.lf.brake_bar, w.rr.brake_bar), (Some(40.0), Some(20.0)));
        assert_eq!(w.lr.brake_bar, Some(15.0), "the rear circuit's");
        assert_eq!(w.rr.speed_mps, Some(20.0));
        assert_eq!(w.rr.pressure_kpa, Some(190.0));
        assert_eq!(w.rr.surface_c, [None, Some(88.0), None]);
        assert_eq!(w.rr.ride_height_m, Some(0.07));
        assert_eq!(w.rr.shock_mps, Some(0.1));
        assert_eq!(
            w.lr.surface_c,
            [None, Some(77.0), None],
            "one reading: the middle"
        );
        assert_eq!(w.rf.surface_c, [Some(70.0), Some(75.0), None]);
        assert_eq!(w.rf.pressure_kpa, Some(170.0));
        assert_eq!(car.velocity_y_mps, Some(1.5));
        assert_eq!(car.yaw_rate_rps, Some(std::f64::consts::PI));
        assert!(car.tyres.live);
        assert_eq!(car.tyres.lf.hot_kpa, Some(68.94757));
        assert_eq!(car.tyres.lf.temp_c, [Some(80.0), Some(85.0), Some(90.0)]);
        assert_eq!(car.tyres.rr.temp_c[1], Some(88.0));
        // A log with no wheel channels tells nothing of them.
        let (bare, beacons) = laps_log(1, 0.0);
        let f = drain(MotecSource::of(&bare, &beacons, 10.0, 0));
        let car = &f[0].player.as_ref().unwrap().car;
        assert!(car.wheels.is_none());
        assert_eq!(car.tyres, Tyres::default());
        // Any one of them is enough to tell the wheels.
        for name in [
            "Wheel Speed RR",
            "Tyre Pressure RR",
            "Tyre Temp RR",
            "Ride Height RR",
            "Damper Vel RR",
            "Brake Pressure RR",
            "Tyre Load RR",
            "Camber RR",
            "Susp Pos RR",
            "Brake Temp RR",
            "Tyre Temp RR Core",
            "Tyre Pressure RR Cold",
        ] {
            let mut ld = bare.clone();
            ld.channels.push(channel(name, "", 10.0, vec![1.0; 10]));
            let f = drain(MotecSource::of(&ld, &beacons, 10.0, 0));
            let car = &f[1].player.as_ref().unwrap().car;
            // The core and the cold pressure are the tyre's.
            let told = car
                .wheels
                .as_ref()
                .is_some_and(|w| w.rr != Wheel::default())
                || car.wheels.is_some() && car.tyres.rr != Tyre::default();
            assert!(told, "{name}");
        }
    }

    #[test]
    fn fields_and_headers_end_where_they_say() {
        assert_eq!(text_at(b"abcdef", 1, 2), "bc");
        assert_eq!(text_at(b"ab", 1, 9), "b", "cut at the end of the file");
        // A header that ends with the file, its data empty, is read.
        let mut empty = floats("Speed", "km/h", 1, &[]);
        empty.n = 0;
        let b = ld_bytes(&[empty]);
        assert_eq!(b.len(), 1762 + META);
        assert_eq!(read_ld(&b).unwrap().channels.len(), 1);
        // 1.5 at most: a share, not a percent.
        let c = channel("Throttle", "", 1.0, vec![0.0, 1.5]);
        assert_eq!(Pedal::new(&c).share(0.5), 0.5);
    }

    #[test]
    fn the_way_is_added_up_at_the_speed_before() {
        // Standing, then 10 m a second.
        let ld = Ld {
            channels: vec![channel(
                "Ground Speed",
                "m/s",
                1.0,
                vec![0.0, 10.0, 10.0, 10.0],
            )],
            ..Ld::default()
        };
        let f = drain(MotecSource::of(&ld, &[], 1.0, 0));
        let pct: Vec<f64> = f.iter().map(|f| f.cars[0].lap_dist_pct.unwrap()).collect();
        // 0, 0, 10, 20, 30, 40 m of the longest, 40 m.
        assert_eq!(pct[..4], [0.0, 0.0, 0.25, 0.5]);
    }

    #[test]
    fn a_lap_is_lined_up_over_its_own_length() {
        // An out lap of 4 s, then three of 10 s; the second whole lap at
        // 90 m/s, the others at 100.
        let (mut ld, beacons) = laps_log(3, 4.0);
        for (i, v) in ld.channels[0].values.iter_mut().enumerate() {
            if (140..240).contains(&i) {
                *v = 324.0;
            }
        }
        let f = drain(MotecSource::of(&ld, &beacons, 10.0, 0));
        // Half way round the slow lap: 450 m of its own 891.
        let mid = &f[190].cars[0];
        assert_eq!(mid.laps_completed, Some(2));
        assert!(
            (mid.lap_dist_pct.unwrap() - 450.0 / 891.0).abs() < 1e-9,
            "{:?}",
            mid.lap_dist_pct
        );
    }

    #[test]
    fn east_is_shrunk_towards_the_pole() {
        // At 60° north a degree east is half as long: north-east here.
        let ld = Ld {
            channels: vec![
                channel("Ground Speed", "m/s", 1.0, vec![10.0; 4]),
                channel(
                    "GPS Latitude",
                    "deg",
                    1.0,
                    vec![60.0, 60.0, 60.00005, 60.00005],
                ),
                channel("GPS Longitude", "deg", 1.0, vec![0.0, 1e-4, 2e-4, 2e-4]),
            ],
            ..Ld::default()
        };
        let f = drain(MotecSource::of(&ld, &[], 1.0, 0));
        let yaw = f[1].player.as_ref().unwrap().car.yaw_rate_rps.unwrap();
        assert!((yaw - std::f64::consts::FRAC_PI_4).abs() < 1e-5, "{yaw}");
    }
}
