//! From the game's packets to [`Frame`]s.
//!
//! The game sends each kind of packet on its own clock. [`State`] keeps the
//! latest of each and builds a frame whenever lap data arrives: positions,
//! laps and gaps are what the analysis needs most, and the game sends them at
//! the rate set in its menu.

use std::collections::{BTreeMap, VecDeque};

use serde_json::{Value, json};
use vr_core::{
    CarExtra, CarState, CarTelemetry, Control, Damage, Extras, Flag, Frame, Penalty, PenaltyKind,
    PitState, PitWindow, PlayerTelemetry, SessionKind, SessionPhase, SessionState, Setup,
    SetupItem, TrackInfo, TrackSurface, Tyre, Tyres, Warning, Weather, Wetness, Wheel, Wheels,
    WindowUnit,
};

use crate::layout::{self, CARS, FORMAT, HEADER, View, id};
use crate::tables;

pub const GAME: &str = "f1-25";

/// The game counts fuel in kilograms; the frames count litres. F1 fuel
/// weighs about this much a litre.
pub const FUEL_KG_PER_L: f64 = 0.75;
/// The most the energy store holds, 4 MJ, as in the real cars.
pub const ERS_STORE_J: f64 = 4.0e6;
const PSI_KPA: f64 = 6.894_757;
/// km/h in a m/s.
const KPH: f64 = 3.6;
/// Where each wheel sits in the game's arrays (RL, RR, FL, FR), in the
/// frame's order: LF, RF, LR, RR.
const WHEEL: [usize; 4] = [2, 3, 0, 1];
/// Events kept for the extras.
const EVENT_LOG: usize = 32;

/// What the event packets said about the session as a whole.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Events {
    lights: bool,
    red: bool,
    chequered: bool,
    ended: bool,
}

/// What the game has sent so far in this session.
#[derive(Debug, Default)]
pub struct State {
    /// The body of the latest packet of each kind, by packet id.
    latest: BTreeMap<u8, Vec<u8>>,
    /// The latest lap history of each car, by car slot.
    history: BTreeMap<u8, Vec<u8>>,
    session_uid: Option<u64>,
    session_num: i32,
    player: Option<u8>,
    session_time: f64,
    version: Option<(u8, u8)>,
    events: Events,
    log: VecDeque<Value>,
    tick: u64,
}

impl State {
    /// Takes one datagram. Gives a frame when it was lap data; anything not
    /// a packet of format 2025 of the right size is ignored.
    pub fn ingest(&mut self, packet: &[u8], now_ms: i64) -> Option<Frame> {
        let header = packet.get(..HEADER.size)?;
        let h = View::new(&HEADER, header);
        if h.f64("packetFormat")? != f64::from(FORMAT) {
            return None;
        }
        let packet_id = h.u8("packetId")?;
        let layout = layout::body(packet_id)?;
        if packet.len() != HEADER.size + layout.size {
            return None;
        }
        let uid = h.u64("sessionUID")?;
        if self.session_uid != Some(uid) {
            if self.session_uid.is_some() {
                self.session_num += 1;
            }
            self.session_uid = Some(uid);
            self.latest.clear();
            self.history.clear();
            self.events = Events::default();
            self.log.clear();
        }
        // 255 when spectating: no slot has that index.
        self.player = h.u8("playerCarIndex");
        self.session_time = h.f64("sessionTime").unwrap_or(0.0);
        self.version = h.u8("gameMajorVersion").zip(h.u8("gameMinorVersion"));
        let body = &packet[HEADER.size..];
        match packet_id {
            id::EVENT => self.event(body),
            id::SESSION_HISTORY => {
                if let Some(car) = View::new(&layout::SESSION_HISTORY, body).u8("carIdx") {
                    self.history.insert(car, body.to_vec());
                }
            }
            _ => {
                self.latest.insert(packet_id, body.to_vec());
            }
        }
        (packet_id == id::LAP_DATA).then(|| self.frame(now_ms))
    }

    /// The session packet of this session has arrived.
    pub fn has_session(&self) -> bool {
        self.latest.contains_key(&id::SESSION)
    }

    fn view(&self, packet_id: u8) -> Option<View<'_>> {
        Some(View::new(
            layout::body(packet_id)?,
            self.latest.get(&packet_id)?,
        ))
    }

    /// Car `idx`'s slot of a per-car packet.
    fn car(&self, packet_id: u8, array: &str, idx: usize) -> Option<View<'_>> {
        self.view(packet_id)?.sub(array, idx)
    }

    fn event(&mut self, body: &[u8]) {
        let v = View::new(&layout::EVENT, body);
        let Some(code) = v.text("eventStringCode") else {
            return;
        };
        let d = v.bytes("eventDetails").unwrap_or(&[]);
        let b = |i: usize| d.get(i).copied().map(Value::from).unwrap_or(Value::Null);
        let f = |i: usize| {
            d.get(i..i + 4)
                .and_then(|x| x.try_into().ok())
                .map(f32::from_le_bytes)
                .map_or(Value::Null, |x| json!(f64::from(x)))
        };
        let e = &mut self.events;
        let details = match code.as_str() {
            "SSTA" => {
                *e = Events::default();
                json!({})
            }
            "SEND" => {
                e.ended = true;
                json!({})
            }
            "CHQF" => {
                e.chequered = true;
                json!({})
            }
            "RDFL" => {
                e.red = true;
                json!({})
            }
            "STLG" => {
                e.lights = true;
                json!({"numLights": b(0)})
            }
            "LGOT" => {
                e.lights = false;
                e.red = false;
                json!({})
            }
            "SCAR" => {
                // Resume race.
                if d.get(1) == Some(&3) {
                    e.red = false;
                }
                json!({"safetyCarType": b(0), "eventType": b(1)})
            }
            "FTLP" => json!({"vehicleIdx": b(0), "lapTime": f(1)}),
            "RTMT" => json!({"vehicleIdx": b(0), "reason": b(1)}),
            "DRSD" => json!({"reason": b(0)}),
            "TMPT" | "RCWN" | "DTSV" => json!({"vehicleIdx": b(0)}),
            "SGSV" => json!({"vehicleIdx": b(0), "stopTime": f(1)}),
            "PENA" => json!({
                "penaltyType": b(0),
                "infringementType": b(1),
                "vehicleIdx": b(2),
                "otherVehicleIdx": b(3),
                "time": b(4),
                "lapNum": b(5),
                "placesGained": b(6),
            }),
            "OVTK" => json!({"overtakingVehicleIdx": b(0), "beingOvertakenVehicleIdx": b(1)}),
            "COLL" => json!({"vehicle1Idx": b(0), "vehicle2Idx": b(1)}),
            // Button presses and every car's speed trap: too many to keep.
            "BUTN" | "SPTP" => return,
            _ => json!({}),
        };
        if self.log.len() == EVENT_LOG {
            self.log.pop_front();
        }
        self.log.push_back(json!({
            "code": code,
            "sessionTime": self.session_time,
            "details": details,
        }));
    }

    fn frame(&mut self, now_ms: i64) -> Frame {
        self.tick += 1;
        let session = self.view(id::SESSION);
        let su8 = |n: &str| session.and_then(|s| s.u8(n));
        let track_len = session
            .and_then(|s| s.f64("trackLength"))
            .filter(|l| *l > 0.0);
        let kind = su8("sessionType").map_or(SessionKind::Other, session_kind);
        let race = kind == SessionKind::Race;

        let cars: Vec<CarState> = (0..CARS)
            .filter_map(|i| self.car_state(i, track_len, race))
            .collect();
        let player_idx = self
            .player
            .map(usize::from)
            .filter(|i| cars.iter().any(|c| c.idx == *i));

        let laps_total = su8("totalLaps").filter(|l| race && *l > 0).map(i32::from);
        let leader_done = cars
            .iter()
            .find(|c| c.position == Some(1))
            .and_then(|c| c.laps_completed);

        let player_flag = player_idx
            .and_then(|i| self.car(id::CAR_STATUS, "carStatusData", i))
            .and_then(|s| s.i8("vehicleFIAFlags"))
            .and_then(fia_flag);
        let mut flags = Vec::new();
        if matches!(su8("safetyCarStatus"), Some(1 | 2)) {
            flags.push(Flag::Caution);
        }
        if self.events.red {
            flags.push(Flag::Red);
        }
        if self.events.chequered {
            flags.push(Flag::Checkered);
        }
        let zones = usize::from(su8("numMarshalZones").unwrap_or(0)).min(21);
        let marshal_yellow = (0..zones).any(|z| {
            session
                .and_then(|s| s.sub("marshalZones", z))
                .and_then(|m| m.i8("zoneFlag"))
                == Some(3)
        });
        if marshal_yellow {
            flags.push(Flag::Yellow);
        }
        flags.extend(player_flag);
        flags.sort();
        flags.dedup();

        let phase = if self.events.ended {
            SessionPhase::CoolDown
        } else if self.events.chequered {
            SessionPhase::Checkered
        } else if su8("safetyCarStatus") == Some(3) {
            SessionPhase::ParadeLaps
        } else if self.events.lights {
            SessionPhase::Warmup
        } else {
            SessionPhase::Racing
        };

        let track = session.and_then(|s| {
            let id = s.i8("trackId")?;
            let sector = |n: &str| {
                s.f64(n)
                    .zip(track_len)
                    .map(|(d, l)| d / l)
                    .filter(|p| *p > 0.0 && *p < 1.0)
            };
            let sectors = match (
                sector("sector2LapDistanceStart"),
                sector("sector3LapDistanceStart"),
            ) {
                (Some(a), Some(b)) if a < b => vec![0.0, a, b],
                _ => Vec::new(),
            };
            Some(TrackInfo {
                name: tables::track(id).map_or_else(|| format!("track {id}"), str::to_string),
                config: None,
                length_m: track_len,
                sectors,
            })
        });

        let player = player_idx.and_then(|i| self.player_telemetry(i, session));
        Frame {
            game: GAME.into(),
            tick: self.tick,
            timestamp_ms: now_ms,
            session: SessionState {
                session_num: self.session_num,
                kind,
                phase,
                time_s: self.session_time,
                time_remaining_s: session.and_then(|s| s.f64("sessionTimeLeft")),
                laps_remaining: laps_total
                    .zip(leader_done)
                    .map(|(total, done)| (total - done).max(0)),
                laps_total,
                flags,
                track,
                uid: self.session_uid.map(|u| (u & i64::MAX as u64) as i64),
                time_total_s: session
                    .and_then(|s| s.f64("sessionDuration"))
                    .filter(|d| *d > 0.0),
                time_of_day_s: session.and_then(|s| s.f64("timeOfDay")).map(|m| m * 60.0),
                pace_mode: None,
                incident_limit: None,
                // Safety car and virtual safety car periods; the laps run
                // under them are not sent.
                cautions: session.and_then(|s| {
                    Some(
                        i32::from(s.u8("numSafetyCarPeriods")?)
                            + i32::from(s.u8("numVirtualSafetyCarPeriods")?),
                    )
                }),
                caution_laps: None,
            },
            player_car_idx: player_idx,
            player,
            cars,
            weather: session.map(weather),
        }
    }

    fn car_state(&self, i: usize, track_len: Option<f64>, race: bool) -> Option<CarState> {
        let l = self.car(id::LAP_DATA, "lapData", i)?;
        let result = l.u8("resultStatus")?;
        // 0 invalid, 1 inactive: an empty slot.
        if result < 2 {
            return None;
        }
        let part = self.car(id::PARTICIPANTS, "participants", i);
        let tel = self.car(id::CAR_TELEMETRY, "carTelemetryData", i);
        let status = self.car(id::CAR_STATUS, "carStatusData", i);
        let lap = l.u8("currentLapNum").filter(|n| *n > 0).map(i32::from);
        let pit = l.u8("pitStatus").unwrap_or(0);
        let off = tel.is_some_and(|t| {
            (0..4)
                .filter(|w| {
                    t.at("surfaceType", *w)
                        .is_some_and(|s| (3.0..=8.0).contains(&s))
                })
                .count()
                >= 3
        });
        let surface = if l.u8("driverStatus") == Some(0) || pit == 2 {
            TrackSurface::InPitStall
        } else if pit == 1 {
            TrackSurface::ApproachingPits
        } else if off {
            TrackSurface::OffTrack
        } else {
            TrackSurface::OnTrack
        };
        let position = l.u8("carPosition").filter(|p| *p > 0).map(u32::from);
        let gap = if !race {
            None
        } else if position == Some(1) {
            Some(0.0)
        } else {
            split(
                l.f64("deltaToRaceLeaderMSPart"),
                l.f64("deltaToRaceLeaderMinutesPart"),
            )
        };
        let history = self
            .history
            .get(&(i as u8))
            .map(|b| View::new(&layout::SESSION_HISTORY, b));
        let (sectors, best_lap, best_lap_num, best_sectors) =
            history.map_or_else(|| (Vec::new(), None, None, Vec::new()), |h| lap_history(&h));
        let team = part.and_then(|p| p.u8("teamId"));
        Some(CarState {
            idx: i,
            number: part
                .and_then(|p| p.u8("raceNumber"))
                .filter(|n| *n > 0)
                .map_or_else(|| i.to_string(), |n| n.to_string()),
            driver: part
                .and_then(|p| p.text("name"))
                .unwrap_or_else(|| format!("Car {i}")),
            team: team.and_then(tables::team).map(str::to_string),
            car_name: team.and_then(tables::team).map(str::to_string),
            class_name: None,
            class_id: None,
            rating: None,
            is_player: self.player.map(usize::from) == Some(i),
            position,
            class_position: position,
            lap,
            laps_completed: lap.map(|n| n - 1),
            lap_dist_pct: l
                .f64("lapDistance")
                .zip(track_len)
                .and_then(|(d, len)| lap_pct(d, len)),
            on_pit_road: pit != 0,
            surface,
            last_lap_s: ms(l.f64("lastLapTimeInMS")),
            best_lap_s: best_lap,
            gap_to_leader_s: gap,
            est_lap_s: None,
            extra: CarExtra {
                tyre_compound: status
                    .and_then(|s| s.u8("visualTyreCompound"))
                    .and_then(tables::compound)
                    .map(str::to_string),
                best_lap_num,
                flags: status
                    .and_then(|s| s.i8("vehicleFIAFlags"))
                    .and_then(fia_flag)
                    .into_iter()
                    .collect(),
                gear: tel.and_then(|t| t.f64("gear")).map(|g| g as i32),
                rpm: tel.and_then(|t| t.f64("engineRPM")),
                speed_mps: tel.and_then(|t| t.f64("speed")).map(|v| v / KPH),
                lap_invalidated: l.u8("currentLapInvalid").map(|v| v == 1),
                retired: Some(result >= 4),
                sector_s: sectors,
                best_sector_s: best_sectors,
                ..Default::default()
            },
        })
    }

    fn player_telemetry(&self, i: usize, session: Option<View<'_>>) -> Option<PlayerTelemetry> {
        let l = self.car(id::LAP_DATA, "lapData", i)?;
        let tel = self.car(id::CAR_TELEMETRY, "carTelemetryData", i);
        let st = self.car(id::CAR_STATUS, "carStatusData", i);
        let dmg = self.car(id::CAR_DAMAGE, "carDamageData", i);
        let mx = self.view(id::MOTION_EX);
        let t = |n: &str| tel.and_then(|t| t.f64(n));
        let s = |n: &str| st.and_then(|s| s.f64(n));
        let d = |n: &str| dmg.and_then(|d| d.f64(n)).map(|v| v / 100.0);

        let mut warnings = Vec::new();
        if s("pitLimiterStatus") == Some(1.0) {
            warnings.push(Warning::PitLimiter);
        }
        if dmg.is_some_and(|d| d.u8("engineBlown") == Some(1) || d.u8("engineSeized") == Some(1)) {
            warnings.push(Warning::Engine);
        }

        let tyre = |w: usize| {
            let at = WHEEL[w];
            let ta = |n: &str| tel.and_then(|t| t.at(n, at)).filter(|v| *v > 0.0);
            Tyre {
                hot_kpa: ta("tyresPressure").map(|p| p * PSI_KPA),
                temp_c: [None, ta("tyresSurfaceTemperature"), None],
                tread: [
                    None,
                    dmg.and_then(|d| d.at("tyresWear", at))
                        .map(|w| (1.0 - w / 100.0).clamp(0.0, 1.0)),
                    None,
                ],
                core_c: ta("tyresInnerTemperature"),
                ..Default::default()
            }
        };
        let wheel = |w: usize| {
            let at = WHEEL[w];
            let ta = |n: &str| tel.and_then(|t| t.at(n, at)).filter(|v| *v > 0.0);
            let m = |n: &str| mx.and_then(|m| m.at(n, at));
            Wheel {
                speed_mps: m("wheelSpeed").map(f64::abs),
                pressure_kpa: ta("tyresPressure").map(|p| p * PSI_KPA),
                surface_c: [None, ta("tyresSurfaceTemperature"), None],
                load_n: m("wheelVertForce"),
                camber_rad: m("wheelCamber"),
                brake_temp_c: ta("brakesTemperature"),
                ..Default::default()
            }
        };
        let damage = dmg.map(|_| {
            let max = |names: &[&str]| names.iter().filter_map(|n| d(n)).max_by(f64::total_cmp);
            let brake = |w: usize| {
                dmg.and_then(|x| x.at("brakesDamage", WHEEL[w]))
                    .map(|v| v / 100.0)
            };
            Damage {
                front: max(&["frontLeftWingDamage", "frontRightWingDamage"]),
                rear: d("rearWingDamage"),
                aero: max(&["floorDamage", "diffuserDamage", "sidepodDamage"]),
                engine: d("engineDamage"),
                brakes: [brake(0), brake(1), brake(2), brake(3)],
                ..Default::default()
            }
        });

        let controls = [
            ("brake_bias", s("frontBrakeBias")),
            ("traction_control", s("tractionControl")),
            ("abs", s("antiLockBrakes")),
            ("fuel_mix", s("fuelMix")),
            ("ers_mode", s("ersDeployMode")),
        ]
        .into_iter()
        .filter_map(|(id, v)| {
            Some(Control {
                id: id.into(),
                value: v?,
            })
        })
        .collect();

        let ideal = session
            .and_then(|s| s.f64("pitStopWindowIdealLap"))
            .filter(|v| *v > 0.0);
        let latest = session
            .and_then(|s| s.f64("pitStopWindowLatestLap"))
            .filter(|v| *v > 0.0);
        let planned = if l.u8("numUnservedDriveThroughPens").unwrap_or(0) > 0 {
            Some("drive through".to_string())
        } else if l.u8("numUnservedStopGoPens").unwrap_or(0) > 0 {
            Some("stop and go".to_string())
        } else {
            None
        };
        let (drive_through, stop_go) = (
            u32::from(l.u8("numUnservedDriveThroughPens").unwrap_or(0)),
            u32::from(l.u8("numUnservedStopGoPens").unwrap_or(0)),
        );
        // The drive-through first, as the planned stop says.
        let penalty = [
            (drive_through, PenaltyKind::DriveThrough),
            (stop_go, PenaltyKind::StopGo),
        ]
        .into_iter()
        .find(|(n, _)| *n > 0)
        .map(|(count, kind)| Penalty {
            kind,
            count,
            seconds: None,
            laps_left: None,
        });
        let pit = l.u8("pitStatus");
        Some(PlayerTelemetry {
            on_track: l.u8("driverStatus").is_some_and(|d| d != 0)
                && session.and_then(|s| s.u8("isSpectating")) != Some(1),
            speed_mps: t("speed").map(|v| v / KPH),
            rpm: t("engineRPM"),
            gear: t("gear").map(|g| g as i32),
            throttle: t("throttle"),
            brake: t("brake"),
            fuel_l: s("fuelInTank").map(|kg| kg / FUEL_KG_PER_L),
            fuel_capacity_l: s("fuelCapacity")
                .filter(|c| *c > 0.0)
                .map(|kg| kg / FUEL_KG_PER_L),
            fuel_use_lph: None,
            incidents: l.f64("totalWarnings").map(|w| w as i32),
            current_lap_s: l.f64("currentLapTimeInMS").map(|v| v / 1000.0),
            delta_to_best_s: None,
            water_temp_c: t("engineTemperature").filter(|v| *v > 0.0),
            oil_temp_c: None,
            car: CarTelemetry {
                clutch: t("clutch").map(|c| (1.0 - c / 100.0).clamp(0.0, 1.0)),
                warnings,
                tyres: Tyres {
                    lf: tyre(0),
                    rf: tyre(1),
                    lr: tyre(2),
                    rr: tyre(3),
                    live: true,
                },
                tyre_compound: st
                    .and_then(|s| s.u8("visualTyreCompound"))
                    .and_then(tables::compound)
                    .map(str::to_string),
                pit: PitState {
                    in_stall: pit.map(|p| p == 2),
                    // In the box: serviced until the car leaves it.
                    service_active: pit.map(|p| p == 2),
                    speed_limit_mps: session
                        .and_then(|s| s.f64("pitSpeedLimit"))
                        .filter(|v| *v > 0.0)
                        .map(|v| v / KPH),
                    planned,
                    penalty,
                    window: ideal.zip(latest).map(|(from, to)| PitWindow {
                        from,
                        to,
                        unit: WindowUnit::Lap,
                    }),
                    ..Default::default()
                },
                controls,
                drs_active: t("drs").map(|v| v == 1.0),
                drs_available: s("drsAllowed").map(|v| v == 1.0),
                battery_pct: s("ersStoreEnergy").map(|j| (j / ERS_STORE_J).clamp(0.0, 1.0)),
                wheels: Some(Wheels {
                    lf: wheel(0),
                    rf: wheel(1),
                    lr: wheel(2),
                    rr: wheel(3),
                }),
                damage,
                penalty_s: l.f64("penalties").filter(|p| *p > 0.0),
                ..Default::default()
            },
        })
    }

    /// The player's slot of every packet under the game's names, the session,
    /// the field, the latest events and the player's setup.
    pub fn extras(&self) -> Option<Extras> {
        let lap = self.view(id::LAP_DATA)?;
        let mut channels = Vec::new();
        let player = self.player.map(usize::from);
        if let Some(i) = player {
            for (packet_id, array, prefix) in [
                (id::LAP_DATA, "lapData", "f1.lap"),
                (id::CAR_TELEMETRY, "carTelemetryData", "f1.telemetry"),
                (id::CAR_STATUS, "carStatusData", "f1.status"),
                (id::CAR_DAMAGE, "carDamageData", "f1.damage"),
                (id::CAR_SETUPS, "carSetupData", "f1.setup"),
            ] {
                if let Some(v) = self.car(packet_id, array, i) {
                    channels.extend(v.channels(prefix));
                }
            }
        }
        if let Some(m) = self.view(id::MOTION_EX) {
            channels.extend(m.channels("f1.motion_ex"));
        }
        if let Some(t) = self.view(id::CAR_TELEMETRY) {
            channels.extend(
                t.channels("f1.telemetry")
                    .into_iter()
                    .filter(|c| c.name != "f1.telemetry.carTelemetryData"),
            );
        }
        channels.sort_by(|a, b| a.name.cmp(&b.name));

        let mut info = serde_json::Map::new();
        if let Some(s) = self.view(id::SESSION) {
            info.insert("session".into(), Value::Object(s.object()));
        }
        let field: Vec<Value> = (0..CARS)
            .filter(|i| {
                lap.sub("lapData", *i)
                    .and_then(|l| l.u8("resultStatus"))
                    .is_some_and(|r| r >= 2)
            })
            .filter_map(|i| {
                let p = self.car(id::PARTICIPANTS, "participants", i)?;
                let mut o = p.object();
                o.remove("liveryColours");
                o.insert("carIdx".into(), json!(i));
                Some(Value::Object(o))
            })
            .collect();
        info.insert("participants".into(), Value::Array(field));
        info.insert(
            "events".into(),
            Value::Array(self.log.iter().cloned().collect()),
        );
        if let Some((major, minor)) = self.version {
            info.insert("gameVersion".into(), json!(format!("{major}.{minor:02}")));
        }
        Some(Extras {
            channels,
            info: Some(Value::Object(info)),
            setup: player
                .and_then(|i| self.car(id::CAR_SETUPS, "carSetupData", i))
                .and_then(|v| setup(&v)),
        })
    }
}

fn session_kind(t: u8) -> SessionKind {
    match t {
        1..=4 => SessionKind::Practice,
        // Qualifying and sprint shootouts.
        5..=14 => SessionKind::Qualify,
        15..=17 => SessionKind::Race,
        _ => SessionKind::Other,
    }
}

fn fia_flag(f: i8) -> Option<Flag> {
    match f {
        1 => Some(Flag::Green),
        2 => Some(Flag::Blue),
        3 => Some(Flag::Yellow),
        _ => None,
    }
}

fn ms(v: Option<f64>) -> Option<f64> {
    v.filter(|v| *v > 0.0).map(|v| v / 1000.0)
}

/// A time the game splits into whole minutes and milliseconds.
fn split(ms_part: Option<f64>, minutes: Option<f64>) -> Option<f64> {
    let t = ms_part? / 1000.0 + minutes.unwrap_or(0.0) * 60.0;
    (t > 0.0).then_some(t)
}

/// The lap distance is negative before the car first crosses the line.
fn lap_pct(d: f64, len: f64) -> Option<f64> {
    let d = if d < 0.0 { d + len } else { d };
    (0.0..=len).contains(&d).then(|| (d / len).min(1.0))
}

type History = (Vec<Option<f64>>, Option<f64>, Option<i32>, Vec<Option<f64>>);

/// The sectors of the last lap done, and the best lap and sectors.
fn lap_history(h: &View<'_>) -> History {
    let lap =
        |n: u8| -> Option<View<'_>> { h.sub("lapHistoryData", usize::from(n.checked_sub(1)?)) };
    let sectors = |l: View<'_>| -> [Option<f64>; 3] {
        [1, 2, 3].map(|s| {
            split(
                l.f64(&format!("sector{s}TimeMSPart")),
                l.f64(&format!("sector{s}TimeMinutesPart")),
            )
        })
    };
    let num = h.u8("numLaps").unwrap_or(0);
    // The last entry is the lap being driven.
    let last = (1..num)
        .rev()
        .filter_map(lap)
        .find(|l| l.f64("lapTimeInMS").is_some_and(|t| t > 0.0));
    // 0 for none: `lap` finds no entry before the first.
    let best_num = h.u8("bestLapTimeLapNum");
    let best = best_num
        .and_then(lap)
        .and_then(|l| ms(l.f64("lapTimeInMS")));
    let best_sectors: Vec<Option<f64>> = [
        "bestSector1LapNum",
        "bestSector2LapNum",
        "bestSector3LapNum",
    ]
    .iter()
    .enumerate()
    .map(|(s, n)| h.u8(n).and_then(lap).and_then(|l| sectors(l)[s]))
    .collect();
    (
        last.map(|l| sectors(l).to_vec()).unwrap_or_default(),
        best,
        best.and(best_num).map(i32::from),
        if best_sectors.iter().any(Option::is_some) {
            best_sectors
        } else {
            Vec::new()
        },
    )
}

fn weather(s: View<'_>) -> Weather {
    let w = s.u8("weather");
    Weather {
        air_temp_c: s.f64("airTemperature"),
        track_temp_c: s.f64("trackTemperature"),
        wetness: w.and_then(|w| match w {
            0..=2 => Some(Wetness::Dry),
            3 => Some(Wetness::LightlyWet),
            4 => Some(Wetness::VeryWet),
            5 => Some(Wetness::ExtremelyWet),
            _ => None,
        }),
        skies: w
            .and_then(|w| match w {
                0 => Some("clear"),
                1 => Some("partly cloudy"),
                2..=5 => Some("overcast"),
                _ => None,
            })
            .map(str::to_string),
        ..Default::default()
    }
}

/// The player's setup; all zero when the game does not share it.
fn setup(v: &View<'_>) -> Option<Setup> {
    if v.f64("brakeBias").unwrap_or(0.0) <= 0.0 {
        return None;
    }
    let n = |name: &str| v.f64(name).unwrap_or(0.0);
    let items = [
        ("Aero/FrontWing", format!("{}", n("frontWing"))),
        ("Aero/RearWing", format!("{}", n("rearWing"))),
        (
            "Transmission/DiffOnThrottle",
            format!("{} %", n("onThrottle")),
        ),
        (
            "Transmission/DiffOffThrottle",
            format!("{} %", n("offThrottle")),
        ),
        (
            "Transmission/EngineBraking",
            format!("{} %", n("engineBraking")),
        ),
        (
            "Suspension/FrontCamber",
            format!("{:.2} deg", n("frontCamber")),
        ),
        (
            "Suspension/RearCamber",
            format!("{:.2} deg", n("rearCamber")),
        ),
        ("Suspension/FrontToe", format!("{:.2} deg", n("frontToe"))),
        ("Suspension/RearToe", format!("{:.2} deg", n("rearToe"))),
        (
            "Suspension/FrontSuspension",
            format!("{}", n("frontSuspension")),
        ),
        (
            "Suspension/RearSuspension",
            format!("{}", n("rearSuspension")),
        ),
        (
            "Suspension/FrontAntiRollBar",
            format!("{}", n("frontAntiRollBar")),
        ),
        (
            "Suspension/RearAntiRollBar",
            format!("{}", n("rearAntiRollBar")),
        ),
        (
            "Suspension/FrontRideHeight",
            format!("{}", n("frontSuspensionHeight")),
        ),
        (
            "Suspension/RearRideHeight",
            format!("{}", n("rearSuspensionHeight")),
        ),
        ("Brakes/BrakePressure", format!("{} %", n("brakePressure"))),
        ("Brakes/BrakeBias", format!("{} %", n("brakeBias"))),
        (
            "Tyres/FrontLeftPressure",
            format!("{:.1} psi", n("frontLeftTyrePressure")),
        ),
        (
            "Tyres/FrontRightPressure",
            format!("{:.1} psi", n("frontRightTyrePressure")),
        ),
        (
            "Tyres/RearLeftPressure",
            format!("{:.1} psi", n("rearLeftTyrePressure")),
        ),
        (
            "Tyres/RearRightPressure",
            format!("{:.1} psi", n("rearRightTyrePressure")),
        ),
        ("Ballast", format!("{}", n("ballast"))),
        ("Fuel/FuelLoad", format!("{:.1} kg", n("fuelLoad"))),
    ]
    .into_iter()
    .map(|(path, value)| SetupItem {
        path: path.into(),
        value,
    })
    .collect();
    Some(Setup {
        items,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests;
