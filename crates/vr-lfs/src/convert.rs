//! From Live for Speed's packets to [`Frame`]s.
//!
//! Three protocols, each optional:
//!
//! - OutGauge: the dashboard of the player's car. Each packet makes a frame.
//! - OutSim: the motion of the same car, joined to the next frame.
//! - InSim: every car and the session. Without OutGauge, the last `IS_MCI`
//!   of each set makes a frame.

use serde_json::{Value, json};
use vr_core::{
    Capabilities, CarExtra, CarState, CarTelemetry, Channel, Extras, Flag, Frame, Penalty,
    PenaltyKind, PitState, PlayerTelemetry, SessionKind, SessionPhase, SessionState, TrackInfo,
    TrackSurface, Warning, Weather, Wetness, Wheel, Wheels,
};

use crate::layout::{
    self, DASH_LIGHTS, OUTGAUGE, OUTGAUGE_SIZES, OUTSIM, OUTSIM_SIZES, OUTSIM2, View, cci,
};
use crate::race::{self, Change, Player, Race, penalty};
use crate::text;

pub const GAME: &str = "lfs";
/// BeamNG.drive, which sends LFS's OutGauge and OutSim packets
/// (<https://docs.beamng.com/modding/protocols>).
pub const GAME_BEAMNG: &str = "beamng";
/// BeamNG's fixed OutGauge car name: it names no car.
const BEAMNG_CAR: &str = "beam";

/// OutGauge or OutSim older than this is no longer the car's: the driver
/// has left it or switched views.
pub const STALE_MS: i64 = 2000;
/// Without OutGauge for this long, InSim's car positions make the frames.
pub const OG_QUIET_MS: i64 = 500;
/// Where each wheel sits in LFS's arrays (RL, RR, FL, FR), in the frame's
/// order: LF, RF, LR, RR.
const WHEEL: [usize; 4] = [2, 3, 0, 1];
/// `DL_x` bits used directly.
const DL_PITSPEED: u32 = 3;
const DL_TC: u32 = 4;
const DL_OILWARN: u32 = 8;
const DL_ABS: u32 = 10;
const DL_ENGINE: u32 = 11;

/// The latest OutSim packet: its layout and bytes.
#[derive(Debug)]
struct Motion {
    layout: &'static layout::Layout,
    bytes: Vec<u8>,
    at_ms: i64,
}

impl Motion {
    fn view(&self) -> View<'_> {
        View::new(self.layout, &self.bytes)
    }
}

/// What the game has sent so far.
#[derive(Debug, Default)]
pub struct State {
    /// The latest OutGauge packet and the wall clock it came at.
    og: Option<(Vec<u8>, i64)>,
    os: Option<Motion>,
    pub race: Race,
    insim: bool,
    tick: u64,
    /// The packets come from BeamNG.drive, not LFS.
    pub beamng: bool,
}

/// Which UDP packet a datagram is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Udp {
    OutGauge,
    OutSim,
    Unknown,
}

/// Tells OutGauge from OutSim by size and header: either may come on
/// either port.
pub fn classify(b: &[u8]) -> (Udp, Option<&'static layout::Layout>) {
    if OUTGAUGE_SIZES.contains(&b.len()) {
        return (Udp::OutGauge, Some(&OUTGAUGE));
    }
    if b.starts_with(b"LFST") {
        return match OUTSIM2.iter().find(|(_, l)| l.size == b.len()) {
            Some((_, l)) => (Udp::OutSim, Some(l)),
            None => (Udp::Unknown, None),
        };
    }
    if OUTSIM_SIZES.contains(&b.len()) {
        return (Udp::OutSim, Some(&OUTSIM));
    }
    (Udp::Unknown, None)
}

fn positive(v: Option<f64>) -> Option<f64> {
    v.filter(|x| *x > 0.0)
}

impl State {
    /// Takes one OutGauge or OutSim datagram. Gives a frame for OutGauge.
    pub fn udp(&mut self, b: &[u8], now_ms: i64) -> Option<Frame> {
        match classify(b) {
            (Udp::OutGauge, _) => {
                self.og = Some((b.to_vec(), now_ms));
                Some(self.frame(now_ms))
            }
            (Udp::OutSim, Some(layout)) => {
                self.os = Some(Motion {
                    layout,
                    bytes: b.to_vec(),
                    at_ms: now_ms,
                });
                None
            }
            _ => None,
        }
    }

    /// Takes one InSim packet. Gives a frame on new car positions when
    /// OutGauge is quiet.
    pub fn insim(&mut self, p: &[u8], now_ms: i64) -> Option<Frame> {
        let change = self.race.ingest(p, now_ms);
        let quiet = self
            .og
            .as_ref()
            .is_none_or(|(_, at)| now_ms - at > OG_QUIET_MS);
        (change == Change::Cars && quiet).then(|| self.frame(now_ms))
    }

    /// Whether an InSim connection is open: it adds every car. What an
    /// earlier connection told is dropped either way: a closed one no longer
    /// speaks for the race, and a new one tells it afresh.
    pub fn set_insim(&mut self, on: bool) {
        self.insim = on;
        self.race = Race::default();
    }

    pub fn capabilities(&self) -> Capabilities {
        Capabilities {
            multi_car: self.insim,
            gaps: self.insim,
            fuel: false,
            incidents: false,
            weather: self.insim,
            flags: self.insim,
        }
    }

    fn og(&self, now_ms: i64) -> Option<View<'_>> {
        self.og
            .as_ref()
            .filter(|(_, at)| now_ms - at <= STALE_MS)
            .map(|(b, _)| View::new(&OUTGAUGE, b))
    }

    fn os(&self, now_ms: i64) -> Option<View<'_>> {
        self.os
            .as_ref()
            .filter(|m| now_ms - m.at_ms <= STALE_MS)
            .map(Motion::view)
    }

    /// The player's car: the one OutGauge shows, else the one human on this
    /// computer, else the one being watched.
    fn player_plid(&self, og: Option<&View<'_>>) -> Option<u8> {
        og.and_then(|g| g.i64("PLID"))
            .map(|p| p as u8)
            .filter(|p| *p != 0)
            .or_else(|| self.race.local_plid())
            .or_else(|| self.race.view_plid())
    }

    fn frame(&mut self, now_ms: i64) -> Frame {
        self.tick += 1;
        let og = self.og(now_ms);
        let os = self.os(now_ms);
        let race = &self.race;
        let kind = race.kind();
        let plid = self.player_plid(og.as_ref());

        let mut cars: Vec<CarState> = race
            .players
            .values()
            .map(|p| self.car_state(p, plid, kind))
            .collect();
        if cars.is_empty()
            && let Some(g) = &og
        {
            cars.push(og_car(g, plid, self.beamng));
        }
        let player_idx = plid
            .map(usize::from)
            .filter(|i| cars.iter().any(|c| c.idx == *i));
        let player_pl = plid.and_then(|id| race.players.get(&id));

        let race_time = race.time_s(now_ms);
        let time_s = race_time
            .or_else(|| og.as_ref().and_then(|g| g.f64("Time")).map(|t| t / 1000.0))
            .or_else(|| os.as_ref().and_then(|m| m.f64("Time")).map(|t| t / 1000.0))
            .unwrap_or(0.0);

        let finished = kind == SessionKind::Race && race.players.values().any(|p| p.finished);
        let phase = if race.race_over() {
            SessionPhase::CoolDown
        } else if finished {
            SessionPhase::Checkered
        } else if race.in_game() == Some(true) {
            SessionPhase::Racing
        } else {
            SessionPhase::Unknown
        };
        let mut flags = Vec::new();
        if race
            .players
            .values()
            .any(|p| p.yellow || p.info & cci::YELLOW != 0)
        {
            flags.push(Flag::Yellow);
        }
        if player_pl.is_some_and(|p| p.blue || p.info & cci::BLUE != 0) {
            flags.push(Flag::Blue);
        }
        if phase == SessionPhase::Checkered {
            flags.push(Flag::Checkered);
        }
        flags.sort();

        let laps_total = race.laps_total().filter(|_| kind == SessionKind::Race);
        let leader_done = race.leader().and_then(Player::completed).map(i32::from);
        let time_total_s = race.time_total_s();
        let track = race.track_code().map(|code| {
            let (name, config) = text::track(&code);
            TrackInfo {
                name,
                config,
                length_m: None,
                sectors: race.sectors(),
            }
        });
        // LFS has no rain: the track is always dry.
        let weather = race.weather_wind().map(|_| Weather {
            wetness: Some(Wetness::Dry),
            precipitation: Some(0.0),
            ..Default::default()
        });

        let player = self.player_telemetry(og.as_ref(), os.as_ref(), player_pl, race_time);
        Frame {
            game: if self.beamng { GAME_BEAMNG } else { GAME }.into(),
            tick: self.tick,
            timestamp_ms: now_ms,
            session: SessionState {
                session_num: race.session_num,
                kind,
                phase,
                time_s,
                time_remaining_s: time_total_s
                    .zip(race_time)
                    .map(|(total, t)| (total - t).max(0.0)),
                laps_remaining: laps_total.zip(leader_done).map(|(t, d)| (t - d).max(0)),
                laps_total,
                flags,
                track,
                uid: None,
                time_total_s,
                time_of_day_s: None,
                pace_mode: None,
                incident_limit: None,
                cautions: None,
                caution_laps: None,
            },
            player_car_idx: player_idx,
            player,
            cars,
            weather,
        }
    }

    fn car_state(&self, p: &Player, player: Option<u8>, kind: SessionKind) -> CarState {
        let race = &self.race;
        let position = p.position.map(u32::from);
        let surface = if p.in_garage {
            TrackSurface::NotInWorld
        } else if p.in_stall {
            TrackSurface::InPitStall
        } else if p.pit_lane.is_some() {
            TrackSurface::ApproachingPits
        } else if p.info & cci::OOB != 0 {
            TrackSurface::OffTrack
        } else {
            TrackSurface::OnTrack
        };
        let mut flags = Vec::new();
        if p.blue || p.info & cci::BLUE != 0 {
            flags.push(Flag::Blue);
        }
        let out_reason = if p.disqualified() {
            Some("disqualified".to_string())
        } else if p.info & cci::RETIRED != 0 {
            Some("retired".to_string())
        } else {
            None
        };
        CarState {
            idx: usize::from(p.plid),
            number: p.plate.clone().unwrap_or_else(|| p.plid.to_string()),
            driver: p.name.clone(),
            team: None,
            car_name: p.car.clone(),
            class_name: None,
            class_id: None,
            rating: None,
            is_player: player == Some(p.plid),
            position,
            class_position: position,
            lap: p.lap.map(i32::from),
            laps_completed: p.completed().map(i32::from),
            lap_dist_pct: p.node.and_then(|n| race.lap_pct(n)),
            on_pit_road: p.pit_lane.is_some() || p.in_stall,
            surface,
            last_lap_s: p.last_lap_ms.map(|t| f64::from(t) / 1000.0),
            best_lap_s: p.best_lap_ms.map(|t| f64::from(t) / 1000.0),
            gap_to_leader_s: if kind == SessionKind::Race {
                race.gap_s(p)
            } else {
                None
            },
            est_lap_s: None,
            extra: CarExtra {
                tyre_compound: text::compounds(p.tyres),
                best_lap_num: p.best_lap_num.map(i32::from),
                flags,
                speed_mps: p.speed_mps,
                retired: (p.info & cci::RETIRED != 0).then_some(true),
                sector_s: p.sector_s.clone(),
                best_sector_s: p.best_sector_s.clone(),
                grid_position: p.grid,
                out_reason,
                ..Default::default()
            },
        }
    }

    fn player_telemetry(
        &self,
        og: Option<&View<'_>>,
        os: Option<&View<'_>>,
        pl: Option<&Player>,
        race_time: Option<f64>,
    ) -> Option<PlayerTelemetry> {
        // InSim alone still knows the player's pit lane, stops and
        // penalties: only the dashboard and the motion are missing.
        if og.is_none() && os.is_none() && pl.is_none() {
            return None;
        }
        let g = |n: &str| og.and_then(|g| g.f64(n));
        let m = |n: &str| os.and_then(|m| m.f64(n));
        let lights = og.map(|g| {
            let bits = |n: &str| g.i64(n).unwrap_or(0) as u32;
            (bits("DashLights"), bits("ShowLights"))
        });
        // A light this car has: whether it is on.
        let light = |bit: u32| {
            lights
                .filter(|(have, _)| have & (1 << bit) != 0)
                .map(|(_, on)| on & (1 << bit) != 0)
        };
        let mut warnings = Vec::new();
        for (bit, w) in [
            (DL_PITSPEED, Warning::PitLimiter),
            (DL_OILWARN, Warning::OilPressure),
            (DL_ENGINE, Warning::Engine),
        ] {
            if light(bit) == Some(true) {
                warnings.push(w);
            }
        }
        // The TC and ABS lights are on when the aid works or is switched
        // off: the setup tells which.
        let aid = |bit: u32, enabled: u8| {
            let on = light(bit)?;
            Some(on && pl?.setf & enabled != 0)
        };

        let gear = g("Gear").or_else(|| m("Gear")).map(|v| v as i32 - 1);
        let rpm = g("RPM").or_else(|| m("EngineAngVel").map(|w| w * 60.0 / std::f64::consts::TAU));

        // OutSim's vectors are in the world (X, Y on the ground, Z up):
        // turned into the car's frame by the heading.
        let heading = m("Main.Heading");
        let to_car = |x: Option<f64>, y: Option<f64>| {
            let (h, x, y) = (heading?, x?, y?);
            let (s, c) = h.sin_cos();
            // Forward is (-sin h, cos h), left (-cos h, -sin h).
            Some((-s * x + c * y, -c * x - s * y))
        };
        let accel = to_car(m("Main.Accel[0]"), m("Main.Accel[1]"));
        let vel = to_car(m("Main.Vel[0]"), m("Main.Vel[1]"));

        let wheels = os.filter(|m| m.has("Wheels[3]")).map(|m| {
            let w = |i: usize| {
                let at = |n: &str| m.f64(&format!("Wheels[{}].{n}", WHEEL[i]));
                Wheel {
                    load_n: at("VerticalLoad"),
                    travel_m: at("SuspDeflect"),
                    ..Default::default()
                }
            };
            Wheels {
                lf: w(0),
                rf: w(1),
                lr: w(2),
                rr: w(3),
            }
        });

        let pit = pl.map(|p| PitState {
            in_stall: Some(p.in_stall),
            service_active: Some(p.in_stall),
            planned: match p.penalty {
                penalty::DT | penalty::DT_VALID => Some("drive through".into()),
                penalty::SG | penalty::SG_VALID => Some("stop and go".into()),
                _ => None,
            },
            mandatory_done: self.race.must_pit().then_some(p.num_stops > 0),
            penalty: match p.penalty {
                penalty::DT | penalty::DT_VALID => Some(PenaltyKind::DriveThrough),
                penalty::SG | penalty::SG_VALID => Some(PenaltyKind::StopGo),
                _ => None,
            }
            .map(|kind| Penalty {
                kind,
                count: 1,
                seconds: None,
                laps_left: None,
            }),
            ..Default::default()
        });
        let penalty_s = pl.map(|p| match p.penalty {
            penalty::S30 => 30.0,
            penalty::S45 => 45.0,
            _ => 0.0,
        });
        // Race time since the car last crossed the line.
        let current_lap_s = pl.zip(race_time).and_then(|(p, now)| {
            let start = p.crossings.get(&(4 * u32::from(p.laps_done?)))?;
            Some(now - f64::from(*start) / 1000.0).filter(|t| *t >= 0.0)
        });

        Some(PlayerTelemetry {
            on_track: !pl.is_some_and(|p| p.in_garage),
            speed_mps: g("Speed")
                .or_else(|| {
                    let (x, y, z) = (m("Main.Vel[0]")?, m("Main.Vel[1]")?, m("Main.Vel[2]")?);
                    Some((x * x + y * y + z * z).sqrt())
                })
                .or_else(|| pl?.speed_mps),
            rpm,
            gear,
            throttle: g("Throttle").or_else(|| m("Inputs.Throttle")),
            brake: g("Brake").or_else(|| m("Inputs.Brake")),
            fuel_l: None,
            fuel_capacity_l: None,
            fuel_use_lph: None,
            incidents: None,
            current_lap_s,
            delta_to_best_s: None,
            water_temp_c: positive(g("EngTemp")),
            oil_temp_c: positive(g("OilTemp")),
            car: CarTelemetry {
                // The pedal: 1 is pressed, the clutch open.
                clutch: g("Clutch").or_else(|| m("Inputs.Clutch")).map(|c| 1.0 - c),
                yaw_rate_rps: m("Main.AngVel[2]"),
                long_accel_mps2: accel.map(|a| a.0),
                lat_accel_mps2: accel.map(|a| a.1),
                velocity_x_mps: vel.map(|v| v.0),
                velocity_y_mps: vel.map(|v| v.1),
                abs_active: aid(DL_ABS, race::SETF_ABS_ENABLE),
                tc_active: aid(DL_TC, race::SETF_TC_ENABLE),
                oil_press_bar: positive(g("OilPressure")),
                warnings,
                tyre_compound: pl.and_then(|p| text::compounds(p.tyres)),
                pit: pit.unwrap_or_default(),
                penalty_s,
                wheels,
                ..Default::default()
            },
        })
    }

    /// Every value as LFS names it, and what InSim keeps.
    pub fn extras(&self) -> Option<Extras> {
        let mut channels = Vec::new();
        if let Some((b, _)) = &self.og {
            let v = View::new(&OUTGAUGE, b);
            channels.extend(v.channels("og"));
            let have = v.i64("DashLights").unwrap_or(0) as u32;
            let on = v.i64("ShowLights").unwrap_or(0) as u32;
            for (bit, name) in DASH_LIGHTS {
                if have & (1 << bit) != 0 {
                    channels.push(Channel {
                        name: format!("og.light.{name}"),
                        unit: String::new(),
                        description: "dash light on".into(),
                        value: Value::Bool(on & (1 << bit) != 0),
                    });
                }
            }
        }
        if let Some(m) = &self.os {
            channels.extend(m.view().channels("os"));
        }
        let insim = self.race.known() || !self.race.players.is_empty();
        if channels.is_empty() && !insim {
            return None;
        }
        let mut info = serde_json::Map::new();
        if insim {
            info.insert("insim".into(), self.race.info());
        }
        if let Some((w, wind)) = self.race.weather_wind() {
            info.insert("weather".into(), json!({"Weather": w, "Wind": wind}));
        }
        Some(Extras {
            channels,
            info: (!info.is_empty()).then_some(Value::Object(info)),
            setup: None,
        })
    }
}

/// The player's car when only OutGauge is there: no laps, no position.
fn og_car(g: &View<'_>, plid: Option<u8>, beamng: bool) -> CarState {
    let id = plid.unwrap_or(0);
    CarState {
        idx: usize::from(id),
        number: id.to_string(),
        driver: format!("Car {id}"),
        team: None,
        car_name: g.text("Car").filter(|c| !(beamng && c == BEAMNG_CAR)),
        class_name: None,
        class_id: None,
        rating: None,
        is_player: plid.is_some(),
        position: None,
        class_position: None,
        lap: None,
        laps_completed: None,
        lap_dist_pct: None,
        on_pit_road: false,
        surface: TrackSurface::OnTrack,
        last_lap_s: None,
        best_lap_s: None,
        gap_to_leader_s: None,
        est_lap_s: None,
        extra: CarExtra {
            speed_mps: g.f64("Speed"),
            gear: g.f64("Gear").map(|v| v as i32 - 1),
            rpm: g.f64("RPM"),
            ..Default::default()
        },
    }
}

#[cfg(test)]
#[path = "convert/tests.rs"]
mod tests;
