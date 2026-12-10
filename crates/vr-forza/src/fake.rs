//! A made-up drive as the game would send it, for tests and fake games.

use vr_core::layout::Writer;

use crate::layout::{Format, WHEELS};

/// The player's car at one moment, in the packet's own units.
#[derive(Debug, Clone)]
pub struct Drive {
    pub format: Format,
    pub race_on: bool,
    pub timestamp_ms: u32,
    pub max_rpm: f32,
    pub idle_rpm: f32,
    pub rpm: f32,
    /// Car's local space: X right, Y up, Z forward.
    pub accel: [f32; 3],
    pub velocity: [f32; 3],
    /// Pitch, yaw, roll.
    pub angular: [f32; 3],
    /// FL, FR, RL, RR.
    pub travel_m: [f32; 4],
    pub slip_ratio: [f32; 4],
    pub car_ordinal: i32,
    pub car_class: i32,
    pub pi: i32,
    pub drivetrain: i32,
    pub speed: f32,
    pub tire_temp_f: [f32; 4],
    pub fuel: f32,
    pub distance_m: f32,
    pub best_lap: f32,
    pub last_lap: f32,
    pub current_lap: f32,
    pub race_time: f32,
    pub lap_number: u16,
    pub position: u8,
    pub accel_in: u8,
    pub brake_in: u8,
    pub clutch_in: u8,
    pub gear: u8,
    pub steer: i8,
    pub tire_wear: [f32; 4],
    pub track: i32,
}

impl Drive {
    pub fn new(format: Format) -> Self {
        Self {
            format,
            race_on: true,
            timestamp_ms: 1_000,
            max_rpm: 8000.0,
            idle_rpm: 900.0,
            rpm: 6000.0,
            accel: [0.0; 3],
            velocity: [0.0, 0.0, 50.0],
            angular: [0.0; 3],
            travel_m: [0.05; 4],
            slip_ratio: [0.0; 4],
            car_ordinal: 2844,
            car_class: 5,
            pi: 800,
            drivetrain: 1,
            speed: 50.0,
            tire_temp_f: [180.0; 4],
            fuel: 1.0,
            distance_m: 0.0,
            best_lap: 0.0,
            last_lap: 0.0,
            current_lap: 0.0,
            race_time: 0.0,
            lap_number: 0,
            position: 1,
            accel_in: 255,
            brake_in: 0,
            clutch_in: 0,
            gear: 4,
            steer: 0,
            tire_wear: [0.0; 4],
            track: 110,
        }
    }

    /// The datagram.
    pub fn packet(&self) -> Vec<u8> {
        let mut w = Writer::new(self.format.layout());
        let mut put = |name: &str, v: f64| {
            // Fields the format does not have are left out.
            if w.layout.field(name).is_some() {
                w.set(name, v);
            }
        };
        put("IsRaceOn", f64::from(u8::from(self.race_on)));
        put("TimestampMS", f64::from(self.timestamp_ms));
        put("EngineMaxRpm", f64::from(self.max_rpm));
        put("EngineIdleRpm", f64::from(self.idle_rpm));
        put("CurrentEngineRpm", f64::from(self.rpm));
        for (i, axis) in ["X", "Y", "Z"].iter().enumerate() {
            put(&format!("Acceleration{axis}"), f64::from(self.accel[i]));
            put(&format!("Velocity{axis}"), f64::from(self.velocity[i]));
            put(
                &format!("AngularVelocity{axis}"),
                f64::from(self.angular[i]),
            );
        }
        for (i, wheel) in WHEELS.iter().enumerate() {
            put(
                &format!("SuspensionTravelMeters{wheel}"),
                f64::from(self.travel_m[i]),
            );
            put(
                &format!("TireSlipRatio{wheel}"),
                f64::from(self.slip_ratio[i]),
            );
            put(&format!("TireTemp{wheel}"), f64::from(self.tire_temp_f[i]));
            put(&format!("TireWear{wheel}"), f64::from(self.tire_wear[i]));
        }
        put("CarOrdinal", f64::from(self.car_ordinal));
        put("CarClass", f64::from(self.car_class));
        put("CarPerformanceIndex", f64::from(self.pi));
        put("DrivetrainType", f64::from(self.drivetrain));
        put("Speed", f64::from(self.speed));
        put("Fuel", f64::from(self.fuel));
        put("DistanceTraveled", f64::from(self.distance_m));
        put("BestLap", f64::from(self.best_lap));
        put("LastLap", f64::from(self.last_lap));
        put("CurrentLap", f64::from(self.current_lap));
        put("CurrentRaceTime", f64::from(self.race_time));
        put("LapNumber", f64::from(self.lap_number));
        put("RacePosition", f64::from(self.position));
        put("Accel", f64::from(self.accel_in));
        put("Brake", f64::from(self.brake_in));
        put("Clutch", f64::from(self.clutch_in));
        put("Gear", f64::from(self.gear));
        put("Steer", f64::from(self.steer));
        put("TrackOrdinal", f64::from(self.track));
        w.bytes
    }
}
