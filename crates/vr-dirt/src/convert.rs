//! From the game's packets to [`Frame`]s.
//!
//! Every packet is a complete picture of the player's car, so each one makes
//! a frame. Only the player's car is sent: no other cars, no gaps, no flags,
//! no weather. On a rally stage the "lap" is the stage.

use serde_json::json;
use vr_core::layout::View;
use vr_core::{
    Capabilities, CarExtra, CarState, CarTelemetry, Extras, Frame, PlayerTelemetry, SessionKind,
    SessionPhase, SessionState, TrackInfo, TrackSurface, Wheel, Wheels,
};

use crate::layout::{PACKET, SIZE, WHEELS};

pub const GAME: &str = "dirt";

/// What the packets hold: the player's car only. DiRT Rally 2.0 sends no
/// fuel.
pub const CAPABILITIES: Capabilities = Capabilities {
    multi_car: false,
    gaps: false,
    fuel: false,
    incidents: false,
    weather: false,
    flags: false,
};

/// Revolutions are sent divided by ten.
const RPM_SCALE: f64 = 10.0;
/// The gear that means reverse.
const REVERSE: f64 = 10.0;
const G: f64 = 9.80665;
/// The only car, the player's.
const PLAYER: usize = 0;

/// What the game has sent so far.
#[derive(Debug, Default)]
pub struct State {
    latest: Option<Vec<u8>>,
    session_num: i32,
    track_m: Option<f64>,
    run_time: Option<f64>,
    tick: u64,
}

/// A value where 0 means "none".
fn positive(v: Option<f64>) -> Option<f64> {
    v.filter(|v| *v > 0.0)
}

/// 0 neutral, 10 reverse, the forward gears between; the frames count
/// reverse as -1.
fn gear(g: Option<f64>) -> Option<i32> {
    let g = g?;
    if g == REVERSE {
        Some(-1)
    } else if (0.0..REVERSE).contains(&g) {
        Some(g.round() as i32)
    } else {
        None
    }
}

impl State {
    /// Takes one datagram. Gives a frame when it is the 264-byte packet.
    pub fn ingest(&mut self, packet: &[u8], now_ms: i64) -> Option<Frame> {
        if packet.len() != SIZE {
            return None;
        }
        let v = View::new(&PACKET, packet);
        self.follow(&v);
        self.latest = Some(packet.to_vec());
        Some(self.frame(&v, now_ms))
    }

    /// A new session when the stage changes (its length) or starts again
    /// (the clock since loading goes back).
    fn follow(&mut self, v: &View<'_>) {
        let track = positive(v.f64("TrackLength"));
        let run = v.f64("RunTime");
        let restarted = matches!((self.run_time, run), (Some(was), Some(now)) if now < was);
        if self.tick > 0 && (track != self.track_m || restarted) {
            self.session_num += 1;
        }
        self.track_m = track;
        self.run_time = run;
    }

    fn frame(&mut self, v: &View<'_>, now_ms: i64) -> Frame {
        self.tick += 1;
        let f = |n: &str| v.f64(n);
        let wheel = |n: &str| WHEELS.map(|w| f(&format!("{n}{w}")));
        let speed = f("Speed");
        let rpm = f("Rpm").map(|r| r * RPM_SCALE);
        let gear = gear(f("Gear"));
        let laps_done = f("LapsCompleted").map(|n| n as i32);
        let finished = positive(f("LastLapTime"));
        let total = f("TotalLaps").map(|n| n as i32).filter(|n| *n > 0);

        let car = CarState {
            idx: PLAYER,
            number: PLAYER.to_string(),
            driver: "Player".into(),
            team: None,
            car_name: None,
            class_name: None,
            class_id: None,
            rating: None,
            is_player: true,
            position: f("CarPos").map(|p| p as u32).filter(|p| *p > 0),
            class_position: None,
            lap: f("CurrentLap").map(|n| n as i32 + 1),
            laps_completed: laps_done,
            lap_dist_pct: f("Progress").map(|p| p.clamp(0.0, 1.0)),
            on_pit_road: false,
            surface: TrackSurface::OnTrack,
            last_lap_s: finished,
            best_lap_s: None,
            gap_to_leader_s: None,
            est_lap_s: None,
            extra: CarExtra {
                gear,
                rpm,
                speed_mps: speed,
                ..Default::default()
            },
        };

        let wheel_speed = wheel("WheelSpeed");
        let travel = wheel("Susp");
        let shock = wheel("SuspVel");
        let brake_temp = wheel("BrakeTemp");
        let w = |i: usize| Wheel {
            speed_mps: wheel_speed[i],
            travel_m: travel[i].map(|mm| mm / 1000.0),
            shock_mps: shock[i].map(|mm| mm / 1000.0),
            brake_temp_c: brake_temp[i],
            ..Default::default()
        };
        let capacity = positive(f("FuelCapacity"));

        let player = PlayerTelemetry {
            on_track: true,
            speed_mps: speed,
            rpm,
            gear,
            throttle: f("Throttle"),
            brake: f("Brake"),
            fuel_l: capacity.and(f("FuelInTank")),
            fuel_capacity_l: capacity,
            fuel_use_lph: None,
            incidents: None,
            current_lap_s: positive(f("LapTime")),
            delta_to_best_s: None,
            water_temp_c: None,
            oil_temp_c: None,
            car: CarTelemetry {
                clutch: f("Clutch"),
                lat_accel_mps2: f("GForceLat").map(|g| g * G),
                long_accel_mps2: f("GForceLon").map(|g| g * G),
                wheels: Some(Wheels {
                    lf: w(0),
                    rf: w(1),
                    lr: w(2),
                    rr: w(3),
                }),
                redline_rpm: positive(f("MaxRpm")).map(|r| r * RPM_SCALE),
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
                phase: if finished.is_some() {
                    SessionPhase::Checkered
                } else {
                    SessionPhase::Racing
                },
                time_s: f("RunTime").unwrap_or(0.0),
                time_remaining_s: None,
                laps_remaining: total.zip(laps_done).map(|(t, d)| (t - d).max(0)),
                laps_total: total,
                flags: Vec::new(),
                track: self.track_m.map(|m| TrackInfo {
                    name: format!("stage {m:.0} m"),
                    length_m: Some(m),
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

    /// Every field of the latest packet under the game's names.
    pub fn extras(&self) -> Option<Extras> {
        let bytes = self.latest.as_ref()?;
        let v = View::new(&PACKET, bytes);
        Some(Extras {
            channels: v.channels("dirt"),
            info: Some(json!({ "format": "extradata 3", "packetBytes": bytes.len() })),
            setup: None,
        })
    }
}

#[cfg(test)]
#[path = "convert/tests.rs"]
mod tests;
