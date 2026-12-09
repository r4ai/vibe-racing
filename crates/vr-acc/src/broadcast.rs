//! ACC's broadcasting API: every car's place, laps, lap times and drivers,
//! sent over UDP to clients that register with the password of
//! `Documents\Assetto Corsa Competizione\Config\broadcasting.json`.
//!
//! The protocol (version 4, little-endian, text as a `u16` length and
//! UTF-8) is Kunos' broadcasting SDK, as `ksBroadcastingNetwork` reads it.
//! The game sends a realtime update of the session and one per car at the
//! interval the client asks for, the entry list and track data on request.

use std::collections::{BTreeMap, VecDeque};
use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use vr_core::SourceError;

pub const PROTOCOL_VERSION: u8 = 4;
pub const DEFAULT_PORT: u16 = 9000;
pub const DEFAULT_PASSWORD: &str = "asd";
/// How often the game sends the realtime updates.
pub const INTERVAL_MS: i32 = 100;

// Outbound message types.
const REGISTER: u8 = 1;
const UNREGISTER: u8 = 9;
const REQUEST_ENTRY_LIST: u8 = 10;
const REQUEST_TRACK_DATA: u8 = 11;

// Inbound message types.
const REGISTRATION_RESULT: u8 = 1;
const REALTIME_UPDATE: u8 = 2;
const REALTIME_CAR_UPDATE: u8 = 3;
const ENTRY_LIST: u8 = 4;
const TRACK_DATA: u8 = 5;
const ENTRY_LIST_CAR: u8 = 6;
const BROADCASTING_EVENT: u8 = 7;

/// "No value" in lap times and splits.
const NONE_MS: i32 = i32::MAX;
/// Cars not heard of for this long have left.
pub const CAR_STALE_MS: i64 = 10_000;
/// Events kept for the extras.
const EVENTS_KEPT: usize = 32;

/// Little-endian reading of a message.
struct Reader<'a> {
    b: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.b.len() < n {
            return None;
        }
        let (head, rest) = self.b.split_at(n);
        self.b = rest;
        Some(head)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    fn i32(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn f32(&mut self) -> Option<f32> {
        Some(f32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn string(&mut self) -> Option<String> {
        let n = usize::from(self.u16()?);
        Some(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
}

/// Writing of a message, for the client's requests and for fake games.
#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
    fn u8(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }

    fn u16(&mut self, v: u16) -> &mut Self {
        self.0.extend(v.to_le_bytes());
        self
    }

    fn i32(&mut self, v: i32) -> &mut Self {
        self.0.extend(v.to_le_bytes());
        self
    }

    fn f32(&mut self, v: f32) -> &mut Self {
        self.0.extend(v.to_le_bytes());
        self
    }

    fn string(&mut self, s: &str) -> &mut Self {
        let b = s.as_bytes();
        let n = b.len().min(usize::from(u16::MAX));
        self.u16(n as u16);
        self.0.extend(&b[..n]);
        self
    }

    fn ms(&mut self, v: Option<i32>) -> &mut Self {
        self.i32(v.unwrap_or(NONE_MS))
    }
}

/// One lap of a car: the best, the last or the current.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Lap {
    pub time_ms: Option<i32>,
    pub car_index: u16,
    pub driver_index: u16,
    /// Sector times; `None` for a sector not driven yet.
    pub splits_ms: Vec<Option<i32>>,
    pub invalid: bool,
    pub valid_for_best: bool,
    pub outlap: bool,
    pub inlap: bool,
}

impl Lap {
    fn read(r: &mut Reader<'_>) -> Option<Self> {
        let ms = |v: i32| (v != NONE_MS).then_some(v);
        let time_ms = ms(r.i32()?);
        let car_index = r.u16()?;
        let driver_index = r.u16()?;
        let n = r.u8()?;
        let mut splits_ms = Vec::with_capacity(usize::from(n));
        for _ in 0..n {
            splits_ms.push(ms(r.i32()?));
        }
        Some(Self {
            time_ms,
            car_index,
            driver_index,
            splits_ms,
            invalid: r.u8()? > 0,
            valid_for_best: r.u8()? > 0,
            outlap: r.u8()? > 0,
            inlap: r.u8()? > 0,
        })
    }

    fn write(&self, o: &mut Out) {
        o.ms(self.time_ms)
            .u16(self.car_index)
            .u16(self.driver_index)
            .u8(self.splits_ms.len().min(255) as u8);
        for s in self.splits_ms.iter().take(255) {
            o.ms(*s);
        }
        o.u8(self.invalid.into())
            .u8(self.valid_for_best.into())
            .u8(self.outlap.into())
            .u8(self.inlap.into());
    }

    pub fn json(&self) -> Value {
        json!({
            "laptimeMS": self.time_ms,
            "carIndex": self.car_index,
            "driverIndex": self.driver_index,
            "splits": self.splits_ms,
            "isInvalid": self.invalid,
            "isValidForBest": self.valid_for_best,
            "isOutlap": self.outlap,
            "isInlap": self.inlap,
        })
    }
}

/// The session, at the interval asked for.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RealtimeUpdate {
    pub event_index: u16,
    pub session_index: u16,
    /// `RaceSessionType`: 0 practice, 4 qualifying, 9 superpole, 10 race,
    /// 11 hotlap, 12 hotstint, 13 hotlap superpole, 14 replay.
    pub session_type: u8,
    /// `SessionPhase`: 0 none, 1 starting, 2 pre-formation, 3 formation lap,
    /// 4 pre-session, 5 session, 6 session over, 7 post-session, 8 result UI.
    pub phase: u8,
    pub session_time_ms: f32,
    /// Time left in the session.
    pub session_end_time_ms: f32,
    pub focused_car_index: i32,
    pub camera_set: String,
    pub camera: String,
    pub hud_page: String,
    /// Replay session time and time left, while a replay plays.
    pub replay: Option<(f32, f32)>,
    pub time_of_day_ms: f32,
    /// °C.
    pub ambient_temp: u8,
    pub track_temp: u8,
    /// Tenths: 0..10.
    pub clouds: u8,
    pub rain_level: u8,
    pub wetness: u8,
    pub best_session_lap: Lap,
}

impl RealtimeUpdate {
    fn read(r: &mut Reader<'_>) -> Option<Self> {
        let event_index = r.u16()?;
        let session_index = r.u16()?;
        let session_type = r.u8()?;
        let phase = r.u8()?;
        let session_time_ms = r.f32()?;
        let session_end_time_ms = r.f32()?;
        let focused_car_index = r.i32()?;
        let camera_set = r.string()?;
        let camera = r.string()?;
        let hud_page = r.string()?;
        let replay = if r.u8()? > 0 {
            Some((r.f32()?, r.f32()?))
        } else {
            None
        };
        Some(Self {
            event_index,
            session_index,
            session_type,
            phase,
            session_time_ms,
            session_end_time_ms,
            focused_car_index,
            camera_set,
            camera,
            hud_page,
            replay,
            time_of_day_ms: r.f32()?,
            ambient_temp: r.u8()?,
            track_temp: r.u8()?,
            clouds: r.u8()?,
            rain_level: r.u8()?,
            wetness: r.u8()?,
            best_session_lap: Lap::read(r)?,
        })
    }

    fn write(&self, o: &mut Out) {
        o.u16(self.event_index)
            .u16(self.session_index)
            .u8(self.session_type)
            .u8(self.phase)
            .f32(self.session_time_ms)
            .f32(self.session_end_time_ms)
            .i32(self.focused_car_index)
            .string(&self.camera_set)
            .string(&self.camera)
            .string(&self.hud_page);
        match self.replay {
            Some((t, left)) => o.u8(1).f32(t).f32(left),
            None => o.u8(0),
        };
        o.f32(self.time_of_day_ms)
            .u8(self.ambient_temp)
            .u8(self.track_temp)
            .u8(self.clouds)
            .u8(self.rain_level)
            .u8(self.wetness);
        self.best_session_lap.write(o);
    }

    pub fn json(&self) -> Value {
        json!({
            "eventIndex": self.event_index,
            "sessionIndex": self.session_index,
            "sessionType": self.session_type,
            "phase": self.phase,
            "sessionTime": self.session_time_ms,
            "sessionEndTime": self.session_end_time_ms,
            "focusedCarIndex": self.focused_car_index,
            "activeCameraSet": self.camera_set,
            "activeCamera": self.camera,
            "currentHudPage": self.hud_page,
            "isReplayPlaying": self.replay.is_some(),
            "replaySessionTime": self.replay.map(|r| r.0),
            "replayRemainingTime": self.replay.map(|r| r.1),
            "timeOfDay": self.time_of_day_ms,
            "ambientTemp": self.ambient_temp,
            "trackTemp": self.track_temp,
            "clouds": f64::from(self.clouds) / 10.0,
            "rainLevel": f64::from(self.rain_level) / 10.0,
            "wetness": f64::from(self.wetness) / 10.0,
            "bestSessionLap": self.best_session_lap.json(),
        })
    }
}

/// One car, at the interval asked for.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CarUpdate {
    pub car_index: u16,
    pub driver_index: u16,
    pub driver_count: u8,
    /// -1 reverse, 0 neutral, 1 first.
    pub gear: i32,
    pub world_x: f32,
    pub world_y: f32,
    pub yaw: f32,
    /// `CarLocationEnum`: 0 none, 1 track, 2 pit lane, 3 pit entry, 4 pit exit.
    pub location: u8,
    pub kmh: u16,
    /// Official position, from 1.
    pub position: u16,
    pub cup_position: u16,
    /// Always 0.
    pub track_position: u16,
    /// 0..1 around the lap.
    pub spline: f32,
    pub laps: u16,
    /// Against the best lap of the session.
    pub delta_ms: i32,
    pub best: Lap,
    pub last: Lap,
    pub current: Lap,
}

impl CarUpdate {
    fn read(r: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            car_index: r.u16()?,
            driver_index: r.u16()?,
            driver_count: r.u8()?,
            gear: i32::from(r.u8()?) - 2,
            world_x: r.f32()?,
            world_y: r.f32()?,
            yaw: r.f32()?,
            location: r.u8()?,
            kmh: r.u16()?,
            position: r.u16()?,
            cup_position: r.u16()?,
            track_position: r.u16()?,
            spline: r.f32()?,
            laps: r.u16()?,
            delta_ms: r.i32()?,
            best: Lap::read(r)?,
            last: Lap::read(r)?,
            current: Lap::read(r)?,
        })
    }

    fn write(&self, o: &mut Out) {
        o.u16(self.car_index)
            .u16(self.driver_index)
            .u8(self.driver_count)
            .u8((self.gear + 2).clamp(0, 255) as u8)
            .f32(self.world_x)
            .f32(self.world_y)
            .f32(self.yaw)
            .u8(self.location)
            .u16(self.kmh)
            .u16(self.position)
            .u16(self.cup_position)
            .u16(self.track_position)
            .f32(self.spline)
            .u16(self.laps)
            .i32(self.delta_ms);
        self.best.write(o);
        self.last.write(o);
        self.current.write(o);
    }

    pub fn json(&self) -> Value {
        json!({
            "carIndex": self.car_index,
            "driverIndex": self.driver_index,
            "driverCount": self.driver_count,
            "gear": self.gear,
            "worldPosX": self.world_x,
            "worldPosY": self.world_y,
            "yaw": self.yaw,
            "carLocation": self.location,
            "kmh": self.kmh,
            "position": self.position,
            "cupPosition": self.cup_position,
            "trackPosition": self.track_position,
            "splinePosition": self.spline,
            "laps": self.laps,
            "delta": self.delta_ms,
            "bestSessionLap": self.best.json(),
            "lastLap": self.last.json(),
            "currentLap": self.current.json(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Driver {
    pub first_name: String,
    pub last_name: String,
    pub short_name: String,
    /// 0 bronze, 1 silver, 2 gold, 3 platinum.
    pub category: u8,
    pub nationality: u16,
}

impl Driver {
    pub fn name(&self) -> String {
        let full = format!("{} {}", self.first_name.trim(), self.last_name.trim());
        let full = full.trim();
        if full.is_empty() {
            self.short_name.trim().to_string()
        } else {
            full.to_string()
        }
    }

    pub fn category_name(&self) -> Option<&'static str> {
        Some(match self.category {
            0 => "Bronze",
            1 => "Silver",
            2 => "Gold",
            3 => "Platinum",
            _ => return None,
        })
    }
}

/// One car of the entry list.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CarEntry {
    pub car_index: u16,
    /// The car model, see [`car_model`].
    pub model: u8,
    pub team: String,
    pub race_number: i32,
    /// 0 overall / pro, 1 pro-am, 2 am, 3 silver, 4 national.
    pub cup_category: u8,
    pub current_driver: u8,
    pub nationality: u16,
    pub drivers: Vec<Driver>,
}

impl CarEntry {
    fn read(r: &mut Reader<'_>) -> Option<Self> {
        let car_index = r.u16()?;
        let model = r.u8()?;
        let team = r.string()?;
        let race_number = r.i32()?;
        let cup_category = r.u8()?;
        let current_driver = r.u8()?;
        let nationality = r.u16()?;
        let n = r.u8()?;
        let mut drivers = Vec::with_capacity(usize::from(n));
        for _ in 0..n {
            drivers.push(Driver {
                first_name: r.string()?,
                last_name: r.string()?,
                short_name: r.string()?,
                category: r.u8()?,
                nationality: r.u16()?,
            });
        }
        Some(Self {
            car_index,
            model,
            team,
            race_number,
            cup_category,
            current_driver,
            nationality,
            drivers,
        })
    }

    fn write(&self, o: &mut Out) {
        o.u16(self.car_index)
            .u8(self.model)
            .string(&self.team)
            .i32(self.race_number)
            .u8(self.cup_category)
            .u8(self.current_driver)
            .u16(self.nationality)
            .u8(self.drivers.len().min(255) as u8);
        for d in self.drivers.iter().take(255) {
            o.string(&d.first_name)
                .string(&d.last_name)
                .string(&d.short_name)
                .u8(d.category)
                .u16(d.nationality);
        }
    }

    pub fn cup_name(&self) -> Option<&'static str> {
        Some(match self.cup_category {
            0 => "Pro",
            1 => "Pro-Am",
            2 => "Am",
            3 => "Silver",
            4 => "National",
            _ => return None,
        })
    }

    pub fn json(&self) -> Value {
        let model = car_model(self.model);
        json!({
            "carIndex": self.car_index,
            "carModelType": self.model,
            "carModel": model.map(|m| m.0),
            "carClass": model.map(|m| m.1),
            "teamName": self.team,
            "raceNumber": self.race_number,
            "cupCategory": self.cup_category,
            "cup": self.cup_name(),
            "currentDriverIndex": self.current_driver,
            "nationality": self.nationality,
            "drivers": self.drivers.iter().map(|d| json!({
                "firstName": d.first_name,
                "lastName": d.last_name,
                "shortName": d.short_name,
                "category": d.category,
                "nationality": d.nationality,
            })).collect::<Vec<_>>(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrackData {
    pub connection_id: i32,
    pub name: String,
    pub id: i32,
    pub meters: i32,
    pub camera_sets: Vec<(String, Vec<String>)>,
    pub hud_pages: Vec<String>,
}

impl TrackData {
    fn read(r: &mut Reader<'_>) -> Option<Self> {
        let connection_id = r.i32()?;
        let name = r.string()?;
        let id = r.i32()?;
        let meters = r.i32()?;
        let mut camera_sets = Vec::new();
        for _ in 0..r.u8()? {
            let set = r.string()?;
            let mut cams = Vec::new();
            for _ in 0..r.u8()? {
                cams.push(r.string()?);
            }
            camera_sets.push((set, cams));
        }
        let mut hud_pages = Vec::new();
        for _ in 0..r.u8()? {
            hud_pages.push(r.string()?);
        }
        Some(Self {
            connection_id,
            name,
            id,
            meters,
            camera_sets,
            hud_pages,
        })
    }

    fn write(&self, o: &mut Out) {
        o.i32(self.connection_id)
            .string(&self.name)
            .i32(self.id)
            .i32(self.meters)
            .u8(self.camera_sets.len().min(255) as u8);
        for (set, cams) in self.camera_sets.iter().take(255) {
            o.string(set).u8(cams.len().min(255) as u8);
            for c in cams.iter().take(255) {
                o.string(c);
            }
        }
        o.u8(self.hud_pages.len().min(255) as u8);
        for p in self.hud_pages.iter().take(255) {
            o.string(p);
        }
    }

    pub fn json(&self) -> Value {
        json!({
            "trackName": self.name,
            "trackId": self.id,
            "trackMeters": self.meters,
            "cameraSets": self.camera_sets.iter()
                .map(|(s, c)| (s.clone(), json!(c)))
                .collect::<serde_json::Map<_, _>>(),
            "hudPages": self.hud_pages,
        })
    }
}

/// Something that happened: a lap, a best lap, an accident, a penalty.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Event {
    /// 1 green flag, 2 session over, 3 penalty message, 4 accident,
    /// 5 lap completed, 6 best session lap, 7 best personal lap.
    pub kind: u8,
    pub msg: String,
    pub time_ms: i32,
    pub car_id: i32,
}

impl Event {
    pub fn json(&self) -> Value {
        json!({
            "type": self.kind,
            "msg": self.msg,
            "timeMs": self.time_ms,
            "carId": self.car_id,
        })
    }
}

/// A message from the game.
#[derive(Debug, Clone, PartialEq)]
pub enum Inbound {
    Registration {
        connection_id: i32,
        success: bool,
        readonly: bool,
        error: String,
    },
    Realtime(RealtimeUpdate),
    Car(CarUpdate),
    /// The cars of the entry list; their details follow one by one.
    EntryList {
        connection_id: i32,
        cars: Vec<u16>,
    },
    Track(TrackData),
    Entry(CarEntry),
    Event(Event),
}

impl Inbound {
    /// `None` for an unknown or cut message.
    pub fn parse(b: &[u8]) -> Option<Self> {
        let mut r = Reader { b };
        Some(match r.u8()? {
            REGISTRATION_RESULT => Self::Registration {
                connection_id: r.i32()?,
                success: r.u8()? > 0,
                readonly: r.u8()? == 0,
                error: r.string()?,
            },
            REALTIME_UPDATE => Self::Realtime(RealtimeUpdate::read(&mut r)?),
            REALTIME_CAR_UPDATE => Self::Car(CarUpdate::read(&mut r)?),
            ENTRY_LIST => {
                let connection_id = r.i32()?;
                let n = r.u16()?;
                let mut cars = Vec::with_capacity(usize::from(n));
                for _ in 0..n {
                    cars.push(r.u16()?);
                }
                Self::EntryList {
                    connection_id,
                    cars,
                }
            }
            TRACK_DATA => Self::Track(TrackData::read(&mut r)?),
            ENTRY_LIST_CAR => Self::Entry(CarEntry::read(&mut r)?),
            BROADCASTING_EVENT => Self::Event(Event {
                kind: r.u8()?,
                msg: r.string()?,
                time_ms: r.i32()?,
                car_id: r.i32()?,
            }),
            _ => return None,
        })
    }

    /// As the game sends it: for fake games and tests.
    pub fn encode(&self) -> Vec<u8> {
        let mut o = Out::default();
        match self {
            Self::Registration {
                connection_id,
                success,
                readonly,
                error,
            } => {
                o.u8(REGISTRATION_RESULT)
                    .i32(*connection_id)
                    .u8((*success).into())
                    .u8((!*readonly).into())
                    .string(error);
            }
            Self::Realtime(u) => {
                o.u8(REALTIME_UPDATE);
                u.write(&mut o);
            }
            Self::Car(c) => {
                o.u8(REALTIME_CAR_UPDATE);
                c.write(&mut o);
            }
            Self::EntryList {
                connection_id,
                cars,
            } => {
                o.u8(ENTRY_LIST)
                    .i32(*connection_id)
                    .u16(cars.len().min(usize::from(u16::MAX)) as u16);
                for c in cars {
                    o.u16(*c);
                }
            }
            Self::Track(t) => {
                o.u8(TRACK_DATA);
                t.write(&mut o);
            }
            Self::Entry(e) => {
                o.u8(ENTRY_LIST_CAR);
                e.write(&mut o);
            }
            Self::Event(e) => {
                o.u8(BROADCASTING_EVENT)
                    .u8(e.kind)
                    .string(&e.msg)
                    .i32(e.time_ms)
                    .i32(e.car_id);
            }
        }
        o.0
    }
}

/// `REGISTER_COMMAND_APPLICATION`.
pub fn register(name: &str, password: &str, interval_ms: i32, command_password: &str) -> Vec<u8> {
    let mut o = Out::default();
    o.u8(REGISTER)
        .u8(PROTOCOL_VERSION)
        .string(name)
        .string(password)
        .i32(interval_ms)
        .string(command_password);
    o.0
}

fn with_connection(kind: u8, connection_id: i32) -> Vec<u8> {
    let mut o = Out::default();
    o.u8(kind).i32(connection_id);
    o.0
}

pub fn request_entry_list(connection_id: i32) -> Vec<u8> {
    with_connection(REQUEST_ENTRY_LIST, connection_id)
}

pub fn request_track_data(connection_id: i32) -> Vec<u8> {
    with_connection(REQUEST_TRACK_DATA, connection_id)
}

pub fn unregister(connection_id: i32) -> Vec<u8> {
    with_connection(UNREGISTER, connection_id)
}

/// The car models by `carModelType`: name and class.
pub fn car_model(id: u8) -> Option<(&'static str, &'static str)> {
    Some(match id {
        0 => ("Porsche 991 GT3 R", "GT3"),
        1 => ("Mercedes-AMG GT3", "GT3"),
        2 => ("Ferrari 488 GT3", "GT3"),
        3 => ("Audi R8 LMS", "GT3"),
        4 => ("Lamborghini Huracan GT3", "GT3"),
        5 => ("McLaren 650S GT3", "GT3"),
        6 => ("Nissan GT-R Nismo GT3 2018", "GT3"),
        7 => ("BMW M6 GT3", "GT3"),
        8 => ("Bentley Continental GT3 2018", "GT3"),
        9 => ("Porsche 991 II GT3 Cup", "CUP"),
        10 => ("Nissan GT-R Nismo GT3 2015", "GT3"),
        11 => ("Bentley Continental GT3 2015", "GT3"),
        12 => ("AMR V12 Vantage GT3", "GT3"),
        13 => ("Reiter Engineering R-EX GT3", "GT3"),
        14 => ("Emil Frey Jaguar G3", "GT3"),
        15 => ("Lexus RC F GT3", "GT3"),
        16 => ("Lamborghini Huracan GT3 Evo", "GT3"),
        17 => ("Honda NSX GT3", "GT3"),
        18 => ("Lamborghini Huracan Super Trofeo", "ST"),
        19 => ("Audi R8 LMS Evo", "GT3"),
        20 => ("AMR V8 Vantage GT3", "GT3"),
        21 => ("Honda NSX GT3 Evo", "GT3"),
        22 => ("McLaren 720S GT3", "GT3"),
        23 => ("Porsche 911 II GT3 R", "GT3"),
        24 => ("Ferrari 488 GT3 Evo", "GT3"),
        25 => ("Mercedes-AMG GT3 2020", "GT3"),
        26 => ("BMW M2 CS Racing", "TCX"),
        27 => ("Ferrari 488 Challenge Evo", "CHL"),
        28 => ("Porsche 992 GT3 Cup", "CUP"),
        29 => ("Lamborghini Huracan Super Trofeo EVO2", "ST"),
        30 => ("BMW M4 GT3", "GT3"),
        31 => ("Audi R8 LMS GT3 Evo II", "GT3"),
        32 => ("Ferrari 296 GT3", "GT3"),
        33 => ("Lamborghini Huracan GT3 EVO2", "GT3"),
        34 => ("Porsche 992 GT3 R", "GT3"),
        35 => ("McLaren 720S GT3 Evo", "GT3"),
        36 => ("Ford Mustang GT3", "GT3"),
        50 => ("Alpine A110 GT4", "GT4"),
        51 => ("AMR V8 Vantage GT4", "GT4"),
        52 => ("Audi R8 LMS GT4", "GT4"),
        53 => ("BMW M4 GT4", "GT4"),
        55 => ("Chevrolet Camaro GT4", "GT4"),
        56 => ("Ginetta G55 GT4", "GT4"),
        57 => ("KTM X-Bow GT4", "GT4"),
        58 => ("Maserati MC GT4", "GT4"),
        59 => ("McLaren 570S GT4", "GT4"),
        60 => ("Mercedes-AMG GT4", "GT4"),
        61 => ("Porsche 718 Cayman GT4", "GT4"),
        80 => ("Audi R8 LMS GT2", "GT2"),
        82 => ("KTM X-Bow GT2", "GT2"),
        83 => ("Maserati MC20 GT2", "GT2"),
        84 => ("Mercedes-AMG GT2", "GT2"),
        85 => ("Porsche 911 GT2 RS CS Evo", "GT2"),
        86 => ("Porsche 935", "GT2"),
        _ => return None,
    })
}

/// A car as last heard of.
#[derive(Debug, Clone, PartialEq)]
pub struct CarSeen {
    pub update: CarUpdate,
    pub at_ms: i64,
}

/// What the game has told so far.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    pub connection_id: Option<i32>,
    pub readonly: bool,
    /// Why the game refused the registration.
    pub error: Option<String>,
    pub session: Option<RealtimeUpdate>,
    pub track: Option<TrackData>,
    /// The entry list's cars in its order.
    pub entry_order: Vec<u16>,
    pub entries: BTreeMap<u16, CarEntry>,
    pub cars: BTreeMap<u16, CarSeen>,
    pub events: VecDeque<Event>,
}

impl State {
    /// Take in one message; `true` when the entry list should be asked for
    /// again (a car or driver it does not know).
    pub fn apply(&mut self, msg: Inbound, now_ms: i64) -> bool {
        match msg {
            Inbound::Registration {
                connection_id,
                success,
                readonly,
                error,
            } => {
                if success {
                    self.connection_id = Some(connection_id);
                    self.readonly = readonly;
                    self.error = None;
                } else {
                    self.connection_id = None;
                    self.error = Some(error);
                }
            }
            Inbound::Realtime(u) => {
                // A new session starts its cars over.
                if self.session.as_ref().is_some_and(|s| {
                    (s.event_index, s.session_index) != (u.event_index, u.session_index)
                }) {
                    self.cars.clear();
                }
                self.session = Some(u);
            }
            Inbound::Car(c) => {
                let unknown = self
                    .entries
                    .get(&c.car_index)
                    .is_none_or(|e| e.drivers.len() != usize::from(c.driver_count));
                self.cars.insert(
                    c.car_index,
                    CarSeen {
                        update: c,
                        at_ms: now_ms,
                    },
                );
                return unknown;
            }
            Inbound::EntryList { cars, .. } => {
                self.entries.retain(|id, _| cars.contains(id));
                self.cars.retain(|id, _| cars.contains(id));
                self.entry_order = cars;
            }
            Inbound::Track(t) => self.track = Some(t),
            Inbound::Entry(e) => {
                if !self.entry_order.contains(&e.car_index) {
                    self.entry_order.push(e.car_index);
                }
                self.entries.insert(e.car_index, e);
            }
            Inbound::Event(e) => {
                self.events.push_back(e);
                // One in, at most one out.
                if self.events.len() > EVENTS_KEPT {
                    self.events.pop_front();
                }
            }
        }
        false
    }

    /// The cars heard of lately.
    /// The broadcast fell silent: what it told of the session and the cars
    /// no longer holds, so the pages alone speak until it is back.
    pub fn forget_realtime(&mut self) {
        self.connection_id = None;
        self.session = None;
        self.cars.clear();
    }

    /// The car's update, while it is fresh.
    pub fn live_car(&self, car: u16, now_ms: i64) -> Option<&CarSeen> {
        self.cars
            .get(&car)
            .filter(|c| now_ms - c.at_ms <= CAR_STALE_MS)
    }

    pub fn live_cars(&self, now_ms: i64) -> impl Iterator<Item = &CarSeen> {
        self.cars
            .values()
            .filter(move |c| now_ms - c.at_ms <= CAR_STALE_MS)
    }

    /// The car's current driver: the one the update names, else the entry's.
    pub fn driver(&self, car: u16, index: Option<u16>) -> Option<&Driver> {
        let e = self.entries.get(&car)?;
        let i = index.map_or(usize::from(e.current_driver), usize::from);
        e.drivers
            .get(i)
            .or_else(|| e.drivers.get(usize::from(e.current_driver)))
    }

    /// The entry list and track data, for the extras.
    pub fn info(&self, now_ms: i64) -> Value {
        json!({
            "connectionId": self.connection_id,
            "readonly": self.readonly,
            "error": self.error,
            "session": self.session.as_ref().map(RealtimeUpdate::json),
            "track": self.track.as_ref().map(TrackData::json),
            "entryList": self.entry_order.iter()
                .filter_map(|id| self.entries.get(id))
                .map(CarEntry::json)
                .collect::<Vec<_>>(),
            "cars": self.live_cars(now_ms)
                .map(|c| c.update.json())
                .collect::<Vec<_>>(),
            "events": self.events.iter().map(Event::json).collect::<Vec<_>>(),
        })
    }
}

/// Where and how to register.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub addr: SocketAddr,
    pub password: String,
    pub command_password: String,
    pub display_name: String,
    pub interval_ms: i32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            addr: SocketAddr::from(([127, 0, 0, 1], DEFAULT_PORT)),
            password: DEFAULT_PASSWORD.into(),
            command_password: String::new(),
            display_name: "vibe-racing".into(),
            interval_ms: INTERVAL_MS,
        }
    }
}

/// `broadcasting.json` in the user's documents.
pub fn config_path(documents: &Path) -> PathBuf {
    documents
        .join("Assetto Corsa Competizione")
        .join("Config")
        .join("broadcasting.json")
}

/// The game writes its settings in UTF-16 (little-endian, with a BOM);
/// edited by hand they may be UTF-8.
pub fn decode_text(b: &[u8]) -> String {
    let utf16 = |b: &[u8], le: bool| {
        let units: Vec<u16> = b
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| {
                if le {
                    u16::from_le_bytes(*c)
                } else {
                    u16::from_be_bytes(*c)
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match b {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, true),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, false),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [_, 0, ..] => utf16(b, true),
        _ => String::from_utf8_lossy(b).into_owned(),
    }
}

impl Config {
    /// From the text of `broadcasting.json`. `Ok(None)` when broadcasting
    /// is off (`updListenerPort` 0).
    pub fn from_json(text: &str) -> Result<Option<Self>, String> {
        let v: Value = serde_json::from_str(text.trim()).map_err(|e| e.to_string())?;
        let port = v
            .get("updListenerPort")
            .or_else(|| v.get("udpListenerPort"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let Ok(port) = u16::try_from(port) else {
            return Err(format!("port {port} out of range"));
        };
        if port == 0 {
            return Ok(None);
        }
        let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Ok(Some(Self {
            addr: SocketAddr::from(([127, 0, 0, 1], port)),
            password: text("connectionPassword"),
            command_password: text("commandPassword"),
            ..Self::default()
        }))
    }

    /// From the user's `broadcasting.json`; the game's defaults when there
    /// is none; `None` when it turns broadcasting off or cannot be read.
    pub fn load(documents: Option<&Path>) -> Option<Self> {
        let Some(path) = documents.map(config_path) else {
            return Some(Self::default());
        };
        match std::fs::read(&path) {
            Ok(b) => Self::from_json(&decode_text(&b)).ok().flatten(),
            Err(_) => Some(Self::default()),
        }
    }
}

/// Ask again for the registration this often while the game says nothing.
const ASK_EVERY: Duration = Duration::from_secs(2);
/// After a refusal (a wrong password), less often.
const ASK_REFUSED_EVERY: Duration = Duration::from_secs(10);
/// The entry list at most this often.
const ENTRY_LIST_EVERY: Duration = Duration::from_secs(5);
/// Without a message for this long, the registration is lost.
const SILENT: Duration = Duration::from_secs(5);
/// Messages read at most in one go.
const MAX_MESSAGES: usize = 1024;

/// A registered broadcasting client.
pub struct Client {
    sock: UdpSocket,
    pub config: Config,
    pub state: State,
    asked: Option<Instant>,
    heard: Option<Instant>,
    entry_list_asked: Option<Instant>,
}

impl Client {
    pub fn open(config: Config) -> Result<Self, SourceError> {
        let any: SocketAddr = if config.addr.is_ipv4() {
            SocketAddr::from(([0, 0, 0, 0], 0))
        } else {
            SocketAddr::from(([0u16; 8], 0))
        };
        let sock = UdpSocket::bind(any)?;
        sock.connect(config.addr)?;
        sock.set_nonblocking(true)?;
        Ok(Self {
            sock,
            config,
            state: State::default(),
            asked: None,
            heard: None,
            entry_list_asked: None,
        })
    }

    pub fn registered(&self) -> bool {
        self.state.connection_id.is_some()
    }

    fn send(&self, b: &[u8]) {
        // Refused while the game is not up; asked again later.
        let _ = self.sock.send(b);
    }

    /// Register when not yet, read what arrived, ask for what is missing.
    pub fn pump(&mut self, now_ms: i64) {
        let now = Instant::now();
        if self.heard.is_some_and(|t| now - t > SILENT) {
            self.state.forget_realtime();
            self.heard = None;
        }
        if !self.registered() {
            let every = if self.state.error.is_some() {
                ASK_REFUSED_EVERY
            } else {
                ASK_EVERY
            };
            if self.asked.is_none_or(|t| now - t >= every) {
                self.asked = Some(now);
                let c = &self.config;
                self.send(&register(
                    &c.display_name,
                    &c.password,
                    c.interval_ms,
                    &c.command_password,
                ));
            }
        }
        let mut buf = vec![0u8; 65_536];
        let mut want_entries = false;
        for _ in 0..MAX_MESSAGES {
            let Ok(n) = self.sock.recv(&mut buf) else {
                break;
            };
            let Some(msg) = Inbound::parse(&buf[..n]) else {
                continue;
            };
            self.heard = Some(now);
            let was = self.registered();
            want_entries |= self.state.apply(msg, now_ms);
            if let (false, Some(id)) = (was, self.state.connection_id) {
                // Registered: everything known is asked for.
                self.send(&request_entry_list(id));
                self.send(&request_track_data(id));
                self.entry_list_asked = Some(now);
            }
        }
        if want_entries
            && let Some(id) = self.state.connection_id
            && self
                .entry_list_asked
                .is_none_or(|t| now - t >= ENTRY_LIST_EVERY)
        {
            self.entry_list_asked = Some(now);
            self.send(&request_entry_list(id));
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Some(id) = self.state.connection_id {
            self.send(&unregister(id));
        }
    }
}

#[cfg(test)]
pub(crate) mod testutil {
    use super::*;

    pub fn lap(car: u16, ms: Option<i32>, splits: &[i32]) -> Lap {
        Lap {
            time_ms: ms,
            car_index: car,
            splits_ms: splits.iter().map(|s| Some(*s)).collect(),
            valid_for_best: true,
            ..Lap::default()
        }
    }

    pub fn entry(car: u16, number: i32, first: &str, last: &str, model: u8) -> CarEntry {
        CarEntry {
            car_index: car,
            model,
            team: format!("Team {number}"),
            race_number: number,
            cup_category: 1,
            drivers: vec![Driver {
                first_name: first.into(),
                last_name: last.into(),
                short_name: last.chars().take(3).collect::<String>().to_uppercase(),
                category: 2,
                nationality: 1,
            }],
            ..CarEntry::default()
        }
    }

    pub fn car(car: u16, position: u16, laps: u16, spline: f32) -> CarUpdate {
        CarUpdate {
            car_index: car,
            driver_count: 1,
            gear: 4,
            location: 1,
            kmh: 200,
            position,
            cup_position: position,
            spline,
            laps,
            ..CarUpdate::default()
        }
    }

    pub fn session(session_type: u8, phase: u8) -> RealtimeUpdate {
        RealtimeUpdate {
            session_type,
            phase,
            session_time_ms: 60_000.0,
            session_end_time_ms: 1_740_000.0,
            camera_set: "Drivable".into(),
            camera: "Chase".into(),
            hud_page: "Basic HUD".into(),
            time_of_day_ms: 50_400_000.0,
            ambient_temp: 22,
            track_temp: 30,
            clouds: 3,
            rain_level: 0,
            wetness: 0,
            ..RealtimeUpdate::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::*;
    use super::*;

    fn round_trip(m: Inbound) {
        let b = m.encode();
        assert_eq!(Inbound::parse(&b).as_ref(), Some(&m), "{m:?}");
        // Cut anywhere: not a message.
        for n in 0..b.len() {
            assert_eq!(Inbound::parse(&b[..n]), None, "{m:?} cut at {n}");
        }
    }

    #[test]
    fn every_message_reads_back() {
        round_trip(Inbound::Registration {
            connection_id: 7,
            success: true,
            readonly: false,
            error: String::new(),
        });
        let mut s = session(10, 5);
        s.replay = Some((12.0, 34.0));
        s.best_session_lap = lap(3, Some(101_234), &[30_000, 40_000, 31_234]);
        round_trip(Inbound::Realtime(s));
        round_trip(Inbound::Realtime(session(0, 2)));
        let mut c = car(3, 2, 7, 0.25);
        c.gear = -1;
        c.last = lap(3, Some(102_000), &[30_100, 40_500, 31_400]);
        c.current = Lap {
            splits_ms: vec![Some(29_000), None, None],
            invalid: true,
            outlap: true,
            ..Lap::default()
        };
        round_trip(Inbound::Car(c));
        round_trip(Inbound::EntryList {
            connection_id: 7,
            cars: vec![3, 1001],
        });
        round_trip(Inbound::Track(TrackData {
            connection_id: 7,
            name: "Circuit de Spa-Francorchamps".into(),
            id: 4,
            meters: 7004,
            camera_sets: vec![("Onboard".into(), vec!["Onboard0".into(), "Onboard1".into()])],
            hud_pages: vec!["Blank".into(), "Basic HUD".into()],
        }));
        round_trip(Inbound::Entry(entry(3, 88, "Jörg", "Müller", 30)));
        round_trip(Inbound::Event(Event {
            kind: 4,
            msg: "Accident".into(),
            time_ms: 5000,
            car_id: 3,
        }));
        assert_eq!(Inbound::parse(&[]), None);
        assert_eq!(Inbound::parse(&[42, 0, 0]), None, "unknown type");
    }

    #[test]
    fn wire_bytes_are_the_sdk_s() {
        // Type, protocol version, then length-prefixed UTF-8.
        assert_eq!(
            register("vr", "asd", 250, ""),
            [
                1, 4, 2, 0, b'v', b'r', 3, 0, b'a', b's', b'd', 250, 0, 0, 0, 0, 0
            ]
        );
        assert_eq!(request_entry_list(9), [10, 9, 0, 0, 0]);
        assert_eq!(request_track_data(9), [11, 9, 0, 0, 0]);
        assert_eq!(unregister(9), [9, 9, 0, 0, 0]);
        // The gear goes on the wire 2 up; no lap time is i32::MAX.
        let b = Inbound::Car(car(1, 1, 0, 0.0)).encode();
        assert_eq!(b[0], 3);
        assert_eq!(b[6], 6, "4th gear");
        let r = Inbound::Registration {
            connection_id: 1,
            success: true,
            readonly: true,
            error: "x".into(),
        }
        .encode();
        assert_eq!(r, [1, 1, 0, 0, 0, 1, 0, 1, 0, b'x']);
    }

    #[test]
    fn the_state_follows_the_messages() {
        let mut st = State::default();
        assert!(!st.apply(
            Inbound::Registration {
                connection_id: 0,
                success: false,
                readonly: true,
                error: "wrong password".into(),
            },
            0,
        ));
        assert_eq!(st.error.as_deref(), Some("wrong password"));
        st.apply(
            Inbound::Registration {
                connection_id: 5,
                success: true,
                readonly: false,
                error: String::new(),
            },
            0,
        );
        assert_eq!((st.connection_id, st.error.as_deref()), (Some(5), None));
        // A car not in the entry list: ask for it.
        assert!(st.apply(Inbound::Car(car(3, 1, 2, 0.5)), 100));
        st.apply(
            Inbound::EntryList {
                connection_id: 5,
                cars: vec![3, 4],
            },
            100,
        );
        st.apply(Inbound::Entry(entry(3, 88, "Ada", "Lovelace", 30)), 100);
        assert!(!st.apply(Inbound::Car(car(3, 1, 2, 0.6)), 200), "known");
        let mut two = car(3, 1, 2, 0.6);
        two.driver_count = 2;
        assert!(st.apply(Inbound::Car(two), 200), "a driver more");
        assert_eq!(st.driver(3, Some(0)).unwrap().name(), "Ada Lovelace");
        assert_eq!(st.driver(3, Some(5)).unwrap().name(), "Ada Lovelace");
        assert!(st.driver(4, None).is_none());
        // Stale cars are left out.
        st.apply(Inbound::Car(car(4, 2, 2, 0.4)), 5_000);
        assert_eq!(st.live_cars(10_200).count(), 2);
        assert_eq!(st.live_cars(10_201).count(), 1);
        // A new entry list drops who left.
        st.apply(
            Inbound::EntryList {
                connection_id: 5,
                cars: vec![4],
            },
            300,
        );
        assert!(st.entries.is_empty());
        assert_eq!(st.cars.keys().copied().collect::<Vec<_>>(), [4]);
        // A new session drops the cars.
        st.apply(Inbound::Realtime(session(10, 5)), 400);
        assert_eq!(st.cars.len(), 1);
        let mut next = session(10, 5);
        next.session_index = 1;
        st.apply(Inbound::Realtime(next), 500);
        assert!(st.cars.is_empty());
        for i in 0..40 {
            st.apply(
                Inbound::Event(Event {
                    kind: 5,
                    time_ms: i,
                    ..Event::default()
                }),
                600,
            );
        }
        assert_eq!(st.events.len(), EVENTS_KEPT);
        assert_eq!(st.events[0].time_ms, 8);
        let info = st.info(600);
        assert_eq!(info["connectionId"], 5);
        assert_eq!(info["session"]["sessionIndex"], 1);
        assert_eq!(info["session"]["clouds"], 0.3);
    }

    #[test]
    fn names_categories_and_models() {
        let e = entry(3, 88, " Ada ", "Lovelace", 30);
        assert_eq!(e.drivers[0].name(), "Ada Lovelace");
        assert_eq!(e.drivers[0].category_name(), Some("Gold"));
        assert_eq!(e.cup_name(), Some("Pro-Am"));
        let mut d = e.drivers[0].clone();
        d.first_name.clear();
        d.last_name.clear();
        assert_eq!(d.name(), "LOV");
        d.category = 9;
        assert_eq!(d.category_name(), None);
        assert_eq!(car_model(30), Some(("BMW M4 GT3", "GT3")));
        assert_eq!(car_model(61).unwrap().1, "GT4");
        assert_eq!(car_model(9).unwrap().1, "CUP");
        assert_eq!(car_model(54), None);
        let j = e.json();
        assert_eq!(j["carModel"], "BMW M4 GT3");
        assert_eq!(j["drivers"][0]["lastName"], "Lovelace");
    }

    #[test]
    fn the_config_comes_from_broadcasting_json() {
        let c = Config::from_json(
            r#"{"updListenerPort": 9001, "connectionPassword": "pw", "commandPassword": "cmd"}"#,
        )
        .unwrap()
        .unwrap();
        assert_eq!(c.addr, SocketAddr::from(([127, 0, 0, 1], 9001)));
        assert_eq!(
            (c.password.as_str(), c.command_password.as_str()),
            ("pw", "cmd")
        );
        assert_eq!(c.interval_ms, INTERVAL_MS);
        assert_eq!(
            Config::from_json(r#"{"updListenerPort": 0}"#).unwrap(),
            None,
            "off"
        );
        assert!(Config::from_json(r#"{"updListenerPort": 70000}"#).is_err());
        assert!(Config::from_json("nope").is_err());

        // UTF-16 with a BOM, as the game writes it.
        let text =
            r#"{"updListenerPort": 9000, "connectionPassword": "asd", "commandPassword": ""}"#;
        let mut utf16 = vec![0xFF, 0xFE];
        utf16.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(decode_text(&utf16), text);
        let be: Vec<u8> = [0xFE, 0xFF]
            .into_iter()
            .chain(text.encode_utf16().flat_map(u16::to_be_bytes))
            .collect();
        assert_eq!(decode_text(&be), text);
        assert_eq!(decode_text(&utf16[2..]), text, "no BOM");
        let mut utf8 = vec![0xEF, 0xBB, 0xBF];
        utf8.extend(text.as_bytes());
        assert_eq!(decode_text(&utf8), text);
        assert_eq!(decode_text(text.as_bytes()), text);

        let dir = tempfile::tempdir().unwrap();
        let path = config_path(dir.path());
        assert!(path.ends_with("Assetto Corsa Competizione/Config/broadcasting.json"));
        assert_eq!(
            Config::load(Some(dir.path())),
            Some(Config::default()),
            "none"
        );
        assert_eq!(Config::load(None), Some(Config::default()));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &utf16).unwrap();
        assert_eq!(Config::load(Some(dir.path())), Some(Config::default()));
        std::fs::write(&path, r#"{"updListenerPort": 0}"#).unwrap();
        assert_eq!(Config::load(Some(dir.path())), None, "turned off");
    }

    /// A game on loopback: answers the registration, the requests, and
    /// sends a car.
    #[test]
    fn registers_asks_and_reads_from_a_game() {
        let game = UdpSocket::bind("127.0.0.1:0").unwrap();
        game.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let config = Config {
            addr: game.local_addr().unwrap(),
            ..Config::default()
        };
        let mut client = Client::open(config).unwrap();
        assert!(!client.registered());
        client.pump(0);
        let mut buf = [0u8; 512];
        let (n, from) = game.recv_from(&mut buf).unwrap();
        assert_eq!(&buf[..n], register("vibe-racing", "asd", INTERVAL_MS, ""));
        // Asked once until the retry is due.
        client.pump(0);
        game.set_nonblocking(true).unwrap();
        assert!(game.recv_from(&mut buf).is_err());
        game.set_nonblocking(false).unwrap();

        let reply = |m: Inbound| {
            game.send_to(&m.encode(), from).unwrap();
        };
        reply(Inbound::Registration {
            connection_id: 42,
            success: true,
            readonly: false,
            error: String::new(),
        });
        // Garbage is ignored.
        game.send_to(&[99, 1, 2], from).unwrap();
        let pump_until = |client: &mut Client, done: &dyn Fn(&Client) -> bool| {
            for _ in 0..200 {
                client.pump(1_000);
                if done(client) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("not done");
        };
        pump_until(&mut client, &|c| c.registered());
        let mut asked = Vec::new();
        for _ in 0..2 {
            let (n, _) = game.recv_from(&mut buf).unwrap();
            asked.push(buf[..n].to_vec());
        }
        assert_eq!(asked, [request_entry_list(42), request_track_data(42)]);

        reply(Inbound::EntryList {
            connection_id: 42,
            cars: vec![7],
        });
        reply(Inbound::Entry(entry(7, 12, "Grace", "Hopper", 2)));
        reply(Inbound::Car(car(7, 1, 3, 0.5)));
        pump_until(&mut client, &|c| c.state.cars.contains_key(&7));
        assert_eq!(client.state.entries[&7].race_number, 12);
        // A car it does not know: the entry list again (once in a while).
        reply(Inbound::Car(car(8, 2, 3, 0.4)));
        pump_until(&mut client, &|c| c.state.cars.contains_key(&8));
        game.set_nonblocking(true).unwrap();
        assert!(game.recv_from(&mut buf).is_err(), "asked moments ago");
        game.set_nonblocking(false).unwrap();
        client.entry_list_asked = Some(Instant::now() - ENTRY_LIST_EVERY);
        reply(Inbound::Car(car(8, 2, 3, 0.45)));
        pump_until(&mut client, &|c| c.state.cars[&8].update.spline > 0.44);
        let (n, _) = game.recv_from(&mut buf).unwrap();
        assert_eq!(&buf[..n], request_entry_list(42));

        // Silent for long: registers again.
        client.heard = Some(Instant::now() - SILENT - Duration::from_millis(1));
        client.asked = Some(Instant::now() - ASK_EVERY);
        client.pump(2_000);
        assert!(!client.registered());
        // What it told no longer holds; who is entered still does.
        assert_eq!(client.state.session, None);
        assert!(client.state.cars.is_empty(), "cars forgotten");
        assert!(!client.state.entries.is_empty(), "entries kept");
        let (n, _) = game.recv_from(&mut buf).unwrap();
        assert_eq!(buf[0], 1, "register: {:?}", &buf[..n]);
        // A refusal: asked less often.
        reply(Inbound::Registration {
            connection_id: 0,
            success: false,
            readonly: true,
            error: "bad pw".into(),
        });
        pump_until(&mut client, &|c| c.state.error.is_some());
        client.asked = Some(Instant::now() - ASK_EVERY);
        client.pump(3_000);
        game.set_nonblocking(true).unwrap();
        assert!(game.recv_from(&mut buf).is_err(), "not yet after a refusal");
        game.set_nonblocking(false).unwrap();

        // Registered again, then dropped: unregisters.
        reply(Inbound::Registration {
            connection_id: 43,
            success: true,
            readonly: false,
            error: String::new(),
        });
        pump_until(&mut client, &|c| c.registered());
        for _ in 0..2 {
            game.recv_from(&mut buf).unwrap();
        }
        drop(client);
        let (n, _) = game.recv_from(&mut buf).unwrap();
        assert_eq!(&buf[..n], unregister(43));
    }

    #[test]
    fn every_lap_flag_survives_the_wire() {
        for (invalid, valid_for_best, outlap, inlap) in [
            (true, false, false, false),
            (false, true, false, false),
            (false, false, true, false),
            (false, false, false, true),
        ] {
            let l = Lap {
                time_ms: Some(90_000),
                car_index: 3,
                driver_index: 1,
                splits_ms: vec![Some(30_000), None],
                invalid,
                valid_for_best,
                outlap,
                inlap,
            };
            let mut c = car(3, 1, 1, 0.5);
            c.last = l.clone();
            let back = Inbound::parse(&Inbound::Car(c).encode());
            let Some(Inbound::Car(back)) = back else {
                panic!("not a car")
            };
            assert_eq!(back.last, l);
        }
    }

    #[test]
    fn json_of_laps_cars_and_events() {
        let l = Lap {
            time_ms: Some(90_000),
            car_index: 3,
            driver_index: 1,
            splits_ms: vec![Some(30_000), None],
            invalid: true,
            valid_for_best: false,
            outlap: true,
            inlap: false,
        };
        let lj = json!({
            "laptimeMS": 90_000, "carIndex": 3, "driverIndex": 1,
            "splits": [30_000, null], "isInvalid": true, "isValidForBest": false,
            "isOutlap": true, "isInlap": false,
        });
        assert_eq!(l.json(), lj);
        let mut c = car(3, 2, 7, 0.5);
        c.last = l;
        c.delta_ms = -150;
        c.world_x = 1.5;
        c.world_y = -2.0;
        c.yaw = 0.25;
        c.track_position = 4;
        let empty = Lap::default().json();
        assert_eq!(
            c.json(),
            json!({
                "carIndex": 3, "driverIndex": 0, "driverCount": 1, "gear": 4,
                "worldPosX": 1.5, "worldPosY": -2.0, "yaw": 0.25, "carLocation": 1,
                "kmh": 200, "position": 2, "cupPosition": 2, "trackPosition": 4,
                "splinePosition": 0.5, "laps": 7, "delta": -150,
                "bestSessionLap": empty, "lastLap": lj, "currentLap": empty,
            })
        );
        let e = Event {
            kind: 4,
            msg: "accident".into(),
            time_ms: 61_000,
            car_id: 9,
        };
        assert_eq!(
            e.json(),
            json!({"type": 4, "msg": "accident", "timeMs": 61_000, "carId": 9})
        );
    }

    #[test]
    fn categories_and_cups_by_number() {
        let cat: Vec<Option<&str>> = (0..=4)
            .map(|category| {
                Driver {
                    category,
                    ..Driver::default()
                }
                .category_name()
            })
            .collect();
        assert_eq!(
            cat,
            [
                Some("Bronze"),
                Some("Silver"),
                Some("Gold"),
                Some("Platinum"),
                None
            ]
        );
        let cup: Vec<Option<&str>> = (0..=5)
            .map(|cup_category| {
                CarEntry {
                    cup_category,
                    ..CarEntry::default()
                }
                .cup_name()
            })
            .collect();
        assert_eq!(
            cup,
            [
                Some("Pro"),
                Some("Pro-Am"),
                Some("Am"),
                Some("Silver"),
                Some("National"),
                None
            ]
        );
    }

    #[test]
    fn every_car_model_and_its_class() {
        let classes: Vec<(u8, &str)> = (0..=255)
            .filter_map(|id| car_model(id).map(|m| (id, m.1)))
            .collect();
        let mut want: Vec<(u8, &str)> = (0..=36).map(|id| (id, "GT3")).collect();
        for (id, class) in [
            (9u8, "CUP"),
            (18, "ST"),
            (26, "TCX"),
            (27, "CHL"),
            (28, "CUP"),
            (29, "ST"),
        ] {
            want[usize::from(id)].1 = class;
        }
        want.extend([50, 51, 52, 53, 55, 56, 57, 58, 59, 60, 61].map(|id| (id, "GT4")));
        want.extend([80, 82, 83, 84, 85, 86].map(|id| (id, "GT2")));
        assert_eq!(classes, want);
        assert_eq!(car_model(0).unwrap().0, "Porsche 991 GT3 R");
        assert_eq!(car_model(36).unwrap().0, "Ford Mustang GT3");
        assert_eq!(car_model(86).unwrap().0, "Porsche 935");
    }
}
