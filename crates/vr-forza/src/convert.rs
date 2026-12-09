//! From the game's packets to [`Frame`]s.
//!
//! Every packet is a complete picture of the player's car, sent at 60 Hz (at
//! the frame rate in Forza Horizon), so each one makes a frame. Only the
//! player's car is sent: no other cars, no gaps, no flags, no weather.

use serde_json::json;
use vr_core::layout::View;
use vr_core::{
    Capabilities, CarExtra, CarState, CarTelemetry, Extras, Frame, PlayerTelemetry, SessionKind,
    SessionPhase, SessionState, TrackInfo, TrackSurface, Tyre, Tyres, Wheel, Wheels,
};

use crate::layout::{Format, WHEELS};

pub const GAME: &str = "forza";

/// What the packets hold: the player's car only. Fuel is a fraction of a
/// tank whose size is not sent, so there are no litres.
pub const CAPABILITIES: Capabilities = Capabilities {
    multi_car: false,
    gaps: false,
    fuel: false,
    incidents: false,
    weather: false,
    flags: false,
};

/// The highest gear number read as a gear; above it (neutral in some cars,
/// as the documentation does not say) the gear is unknown.
const TOP_GEAR: i32 = 10;
/// A restarted race: the race clock goes back to under this.
const RESTART_S: f64 = 1.0;
/// The only car, the player's.
const PLAYER: usize = 0;

/// What the game has sent so far.
#[derive(Debug, Default)]
pub struct State {
    /// The latest packet while the race was on.
    latest: Option<(Format, Vec<u8>)>,
    session_num: i32,
    car: Option<i32>,
    track: Option<i32>,
    race_time: Option<f64>,
    /// `TimestampMS` when the session began: the Sled has no race clock.
    clock: u32,
    tick: u64,
}

/// °F to °C.
pub fn celsius(f: f64) -> f64 {
    (f - 32.0) * 5.0 / 9.0
}

/// A pedal byte, 0..255, as 0..1.
fn pedal(v: Option<i64>) -> Option<f64> {
    v.map(|v| v as f64 / 255.0)
}

/// 0 reverse, then the forward gears; the frames count reverse as -1.
fn gear(g: Option<i32>) -> Option<i32> {
    match g? {
        0 => Some(-1),
        g @ 1..=TOP_GEAR => Some(g),
        _ => None,
    }
}

/// A time where 0 means "none".
fn positive(v: Option<f64>) -> Option<f64> {
    v.filter(|v| *v > 0.0)
}

impl State {
    /// Takes one datagram. Gives a frame when it is a Forza packet and the
    /// race is on; menus and pauses (`IsRaceOn` 0) give none.
    pub fn ingest(&mut self, packet: &[u8], now_ms: i64) -> Option<Frame> {
        let format = Format::of(packet.len())?;
        let v = View::new(format.layout(), packet);
        if v.i64("IsRaceOn")? == 0 {
            return None;
        }
        self.follow(&v);
        self.latest = Some((format, packet.to_vec()));
        Some(self.frame(&v, now_ms))
    }

    /// A new session when the car or the track changes or the race restarts.
    fn follow(&mut self, v: &View<'_>) {
        let car = v.i32("CarOrdinal");
        let track = v.i32("TrackOrdinal");
        let race_time = v.f64("CurrentRaceTime");
        let clock = v.u32("TimestampMS").unwrap_or(0);
        let restarted = matches!(
            (self.race_time, race_time),
            (Some(was), Some(now)) if now < was && now < RESTART_S
        );
        if self.tick == 0 {
            self.clock = clock;
        } else if car != self.car || track != self.track || restarted {
            self.session_num += 1;
            self.clock = clock;
        }
        self.car = car;
        self.track = track;
        self.race_time = race_time;
    }

    fn frame(&mut self, v: &View<'_>, now_ms: i64) -> Frame {
        self.tick += 1;
        let f = |n: &str| v.f64(n);
        let wheel = |n: &str| WHEELS.map(|w| v.f64(&format!("{n}{w}")));
        let time_s = self.race_time.unwrap_or_else(|| {
            f64::from(v.u32("TimestampMS").unwrap_or(0).wrapping_sub(self.clock)) / 1000.0
        });
        // The Sled has no speed: the length of the velocity.
        let speed = f("Speed").or_else(|| {
            let [x, y, z] = ["VelocityX", "VelocityY", "VelocityZ"].map(f);
            Some((x? * x? + y? * y? + z? * z?).sqrt())
        });
        let rpm = f("CurrentEngineRpm");
        let gear = gear(v.i32("Gear"));
        let laps_done = v.i32("LapNumber");
        let position = v.u32("RacePosition").filter(|p| *p > 0);

        let car = CarState {
            idx: PLAYER,
            number: PLAYER.to_string(),
            driver: "Player".into(),
            team: None,
            car_name: None,
            class_name: None,
            class_id: v.i32("CarClass"),
            rating: None,
            is_player: true,
            position,
            class_position: None,
            lap: laps_done.map(|n| n + 1),
            laps_completed: laps_done,
            lap_dist_pct: None,
            on_pit_road: false,
            surface: TrackSurface::OnTrack,
            last_lap_s: positive(f("LastLap")),
            best_lap_s: positive(f("BestLap")),
            gap_to_leader_s: None,
            est_lap_s: None,
            extra: CarExtra {
                gear,
                rpm,
                speed_mps: speed,
                ..Default::default()
            },
        };

        let temp = wheel("TireTemp");
        let wear = wheel("TireWear");
        let tyre = |i: usize| Tyre {
            temp_c: [None, positive(temp[i]).map(celsius), None],
            tread: [None, wear[i].map(|w| (1.0 - w).clamp(0.0, 1.0)), None],
            ..Default::default()
        };
        let travel = wheel("SuspensionTravelMeters");
        let w = |i: usize| Wheel {
            surface_c: [None, positive(temp[i]).map(celsius), None],
            travel_m: travel[i],
            ..Default::default()
        };

        let player = PlayerTelemetry {
            on_track: true,
            speed_mps: speed,
            rpm,
            gear,
            throttle: pedal(v.i64("Accel")),
            brake: pedal(v.i64("Brake")),
            fuel_l: None,
            fuel_capacity_l: None,
            fuel_use_lph: None,
            incidents: None,
            current_lap_s: positive(f("CurrentLap")),
            delta_to_best_s: None,
            water_temp_c: None,
            oil_temp_c: None,
            car: CarTelemetry {
                // The pedal: 255 pressed, the clutch open.
                clutch: pedal(v.i64("Clutch")).map(|c| 1.0 - c),
                // X right, Y up, Z forward; the frames count to the left.
                yaw_rate_rps: f("AngularVelocityY").map(|r| -r),
                lat_accel_mps2: f("AccelerationX").map(|a| -a),
                long_accel_mps2: f("AccelerationZ"),
                velocity_x_mps: f("VelocityZ"),
                velocity_y_mps: f("VelocityX").map(|v| -v),
                tyres: Tyres {
                    lf: tyre(0),
                    rf: tyre(1),
                    lr: tyre(2),
                    rr: tyre(3),
                    live: true,
                },
                wheels: Some(Wheels {
                    lf: w(0),
                    rf: w(1),
                    lr: w(2),
                    rr: w(3),
                }),
                redline_rpm: positive(f("EngineMaxRpm")),
                ..Default::default()
            },
        };

        Frame {
            game: GAME.into(),
            tick: self.tick,
            timestamp_ms: now_ms,
            session: SessionState {
                session_num: self.session_num,
                kind: SessionKind::Other,
                phase: SessionPhase::Racing,
                time_s,
                time_remaining_s: None,
                laps_remaining: None,
                laps_total: None,
                flags: Vec::new(),
                track: self.track.map(|id| TrackInfo {
                    name: format!("track {id}"),
                    ..Default::default()
                }),
                uid: None,
                time_total_s: None,
                time_of_day_s: None,
                pace_mode: None,
                incident_limit: None,
                cautions: None,
                caution_laps: None,
            },
            player_car_idx: Some(PLAYER),
            player: Some(player),
            cars: vec![car],
            weather: None,
        }
    }

    /// Every field of the latest packet under the game's names, and which
    /// format it came in.
    pub fn extras(&self) -> Option<Extras> {
        let (format, bytes) = self.latest.as_ref()?;
        let v = View::new(format.layout(), bytes);
        Some(Extras {
            channels: v.channels("forza"),
            info: Some(json!({
                "format": format.name(),
                "games": format.games(),
                "packetBytes": bytes.len(),
            })),
            setup: None,
        })
    }
}

#[cfg(test)]
mod tests;
