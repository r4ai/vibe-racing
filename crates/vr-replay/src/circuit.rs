//! A made-up circuit driven by a simple point-mass car: what the player's car
//! of the demo race (`--game demo`) does on each metre of the lap.
//!
//! The speed comes from the grip of the tyres (more with downforce), the
//! power of the engine and the drag of the air, the way a lap-time
//! simulation does it. Each lap the driver brakes a little earlier or later
//! and carries a little more or less speed into each corner, so that two
//! laps differ where a real driver's do.

use std::f64::consts::PI;

/// Gravity, m/s².
const G: f64 = 9.806_65;
/// Spacing of the points of the lap, in metres.
pub const STEP_M: f64 = 1.0;

/// One piece of the track: straight, or a turn by `angle_deg` (left
/// positive) on a radius.
#[derive(Debug, Clone, Copy)]
enum Piece {
    Straight(f64),
    Turn { angle_deg: f64, radius_m: f64 },
}

/// The pieces of Demo Raceway, from the line, and the names of its turns.
const DEMO: [(Piece, Option<&str>); 21] = [
    (Piece::Straight(1000.0), None),
    (
        Piece::Turn {
            angle_deg: 95.0,
            radius_m: 45.0,
        },
        Some("T1"),
    ),
    (Piece::Straight(350.0), None),
    (
        Piece::Turn {
            angle_deg: -35.0,
            radius_m: 180.0,
        },
        Some("T2"),
    ),
    (Piece::Straight(200.0), None),
    (
        Piece::Turn {
            angle_deg: 60.0,
            radius_m: 90.0,
        },
        Some("T3"),
    ),
    (Piece::Straight(40.0), None),
    (
        Piece::Turn {
            angle_deg: 45.0,
            radius_m: 110.0,
        },
        Some("T4"),
    ),
    (Piece::Straight(750.0), None),
    (
        Piece::Turn {
            angle_deg: 120.0,
            radius_m: 35.0,
        },
        Some("T5"),
    ),
    (Piece::Straight(450.0), None),
    (
        Piece::Turn {
            angle_deg: -50.0,
            radius_m: 140.0,
        },
        Some("T6"),
    ),
    (Piece::Straight(30.0), None),
    (
        Piece::Turn {
            angle_deg: 55.0,
            radius_m: 130.0,
        },
        Some("T7"),
    ),
    (Piece::Straight(30.0), None),
    (
        Piece::Turn {
            angle_deg: -40.0,
            radius_m: 150.0,
        },
        Some("T8"),
    ),
    (Piece::Straight(250.0), None),
    (
        Piece::Turn {
            angle_deg: 70.0,
            radius_m: 75.0,
        },
        Some("T9"),
    ),
    (Piece::Straight(550.0), None),
    (
        Piece::Turn {
            angle_deg: 40.0,
            radius_m: 100.0,
        },
        Some("T10"),
    ),
    (Piece::Straight(0.0), None),
];

/// The car: about a GT3, tuned so that a lap of the demo track takes the
/// 90 s or so of the other cars of the generated race.
#[derive(Debug, Clone, Copy)]
pub struct Car {
    pub mass_kg: f64,
    pub power_w: f64,
    /// Friction of the tyres.
    pub mu: f64,
    /// ½ ρ Cd A, N per (m/s)².
    pub drag: f64,
    /// ½ ρ Cl A, N per (m/s)².
    pub downforce: f64,
    /// Wheel radius, m.
    pub wheel_m: f64,
    /// Gear ratios times the final drive, first to top.
    pub ratios: [f64; 6],
    pub shift_rpm: f64,
    pub wheelbase_m: f64,
    pub steering_ratio: f64,
    pub top_mps: f64,
}

impl Default for Car {
    fn default() -> Self {
        Self {
            mass_kg: 1300.0,
            power_w: 360_000.0,
            mu: 1.30,
            drag: 0.62,
            downforce: 1.7,
            wheel_m: 0.34,
            ratios: [12.4, 9.3, 7.5, 6.3, 5.4, 4.7],
            shift_rpm: 8600.0,
            wheelbase_m: 2.7,
            steering_ratio: 14.0,
            top_mps: 85.0,
        }
    }
}

/// A turn of the track, as shares of the lap.
#[derive(Debug, Clone, PartialEq)]
pub struct Bend {
    pub name: &'static str,
    pub from: f64,
    pub to: f64,
}

/// The track: its line and its bends.
#[derive(Debug, Clone)]
pub struct Circuit {
    pub name: &'static str,
    pub length_m: f64,
    /// Curvature at each point, 1/m, left positive.
    pub curvature: Vec<f64>,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub bends: Vec<Bend>,
    pub car: Car,
}

/// How a lap was driven: at each point the speed, and what made it.
#[derive(Debug, Clone)]
pub struct Lap {
    /// m/s at each point.
    pub speed: Vec<f64>,
    /// Longitudinal acceleration, m/s².
    pub accel: Vec<f64>,
    /// Seconds from the line to each point.
    pub time: Vec<f64>,
}

impl Lap {
    pub fn time_s(&self) -> f64 {
        *self.time.last().unwrap_or(&0.0)
    }
}

/// What the car does at one place on the lap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub speed_mps: f64,
    pub long_accel_mps2: f64,
    pub lat_accel_mps2: f64,
    pub yaw_rate_rps: f64,
    pub steering_rad: f64,
    pub throttle: f64,
    pub brake: f64,
    pub gear: i32,
    pub rpm: f64,
    pub heading_rad: f64,
}

impl Circuit {
    /// Demo Raceway: ten turns, a long straight, two hairpins and esses.
    pub fn demo() -> Self {
        Self::build("Demo Raceway", &DEMO, Car::default())
    }

    fn build(name: &'static str, pieces: &[(Piece, Option<&'static str>)], car: Car) -> Self {
        let mut curvature = Vec::new();
        let mut bends = Vec::new();
        for (piece, label) in pieces {
            let (len, angle) = match *piece {
                Piece::Straight(l) => (l, 0.0),
                Piece::Turn {
                    angle_deg,
                    radius_m,
                } => (
                    angle_deg.abs().to_radians() * radius_m,
                    angle_deg.to_radians(),
                ),
            };
            let from = curvature.len();
            let n = (len / STEP_M).round() as usize;
            // Exactly the angle over whole points.
            let k = if n == 0 {
                0.0
            } else {
                angle / (n as f64 * STEP_M)
            };
            curvature.extend(std::iter::repeat_n(k, n));
            if let Some(label) = label {
                bends.push((label, from, curvature.len()));
            }
        }
        // Turns are eased in and out over 40 m, the way a road is built.
        let curvature = smooth(&curvature, (40.0 / STEP_M) as usize);
        let n = curvature.len();
        let length_m = n as f64 * STEP_M;
        // The line: heading from the curvature, then the small gap at the end
        // spread over the lap.
        let (mut x, mut y, mut h) = (vec![0.0; n], vec![0.0; n], 0.0);
        for i in 1..n {
            h += curvature[i - 1] * STEP_M;
            x[i] = x[i - 1] + h.cos() * STEP_M;
            y[i] = y[i - 1] + h.sin() * STEP_M;
        }
        let (ex, ey) = (x[n - 1] + h.cos() * STEP_M, y[n - 1] + h.sin() * STEP_M);
        for i in 0..n {
            let share = i as f64 / n as f64;
            x[i] -= ex * share;
            y[i] -= ey * share;
        }
        let bends = bends
            .into_iter()
            .map(|(name, from, to)| Bend {
                name,
                // The bend starts where the braking does: 150 m before.
                from: (from as f64 - 150.0 / STEP_M).max(0.0) / n as f64,
                to: to as f64 / n as f64,
            })
            .collect();
        Self {
            name,
            length_m,
            curvature,
            x,
            y,
            bends,
            car,
        }
    }

    /// The point at a share of the lap.
    fn index(&self, pct: f64) -> usize {
        let n = self.curvature.len();
        ((pct.rem_euclid(1.0) * n as f64) as usize).min(n - 1)
    }

    /// The fastest the car goes on each point: grip `mu` times `grip` (one
    /// factor per bend, 1 elsewhere), braking `brake` times as hard.
    pub fn drive(&self, grip: &[f64], brake: f64) -> Lap {
        let c = &self.car;
        let n = self.curvature.len();
        let mu_at = |i: usize| {
            let pct = i as f64 / n as f64;
            let bend = self.bends.iter().position(|b| pct >= b.from && pct < b.to);
            c.mu * bend.and_then(|b| grip.get(b)).copied().unwrap_or(1.0)
        };
        let mu: Vec<f64> = (0..n).map(mu_at).collect();
        // Grip with the downforce of speed v.
        let grip_at = |i: usize, v: f64| mu[i] * (G + c.downforce * v * v / c.mass_kg);
        // The limit of each corner.
        let mut v: Vec<f64> = (0..n)
            .map(|i| {
                let k = self.curvature[i].abs();
                let aero = mu[i] * c.downforce / c.mass_kg;
                if k <= aero {
                    c.top_mps
                } else {
                    (mu[i] * G / (k - aero)).sqrt().min(c.top_mps)
                }
            })
            .collect();
        // Twice round, so the lap joins itself at the line.
        let lat = |i: usize, v: f64| v * v * self.curvature[i].abs();
        for _ in 0..2 {
            for j in 0..n {
                let i = j;
                let next = (j + 1) % n;
                let vi = v[i].max(1.0);
                let left = (grip_at(i, vi).powi(2) - lat(i, vi).powi(2))
                    .max(0.0)
                    .sqrt();
                let engine = c.power_w / (c.mass_kg * vi);
                let a = engine.min(left) - c.drag * vi * vi / c.mass_kg;
                let reach = (vi * vi + 2.0 * a * STEP_M).max(1.0).sqrt();
                v[next] = v[next].min(reach);
            }
            for j in (0..n).rev() {
                let i = j;
                let prev = (j + n - 1) % n;
                let vi = v[i].max(1.0);
                let left = (grip_at(i, vi).powi(2) - lat(i, vi).powi(2))
                    .max(0.0)
                    .sqrt();
                let a = brake * left + c.drag * vi * vi / c.mass_kg;
                let reach = (vi * vi + 2.0 * a * STEP_M).sqrt();
                v[prev] = v[prev].min(reach);
            }
        }
        let mut time = vec![0.0; n];
        for i in 1..n {
            time[i] = time[i - 1] + 2.0 * STEP_M / (v[i - 1] + v[i]);
        }
        let accel = (0..n)
            .map(|i| {
                let next = v[(i + 1) % n];
                (next * next - v[i] * v[i]) / (2.0 * STEP_M)
            })
            .collect();
        Lap {
            speed: v,
            accel,
            time,
        }
    }

    /// What the car does at a share of `lap`.
    pub fn sample(&self, lap: &Lap, pct: f64) -> Sample {
        let c = &self.car;
        let i = self.index(pct);
        let v = lap.speed[i];
        let a = lap.accel[i];
        let k = self.curvature[i];
        let full = c.power_w / (c.mass_kg * v.max(1.0)) - c.drag * v * v / c.mass_kg;
        let resist = c.drag * v * v / c.mass_kg;
        let max_brake = c.mu * (G + c.downforce * v * v / c.mass_kg) + resist;
        // What it takes to hold the speed, and the rest to gain it: some
        // throttle as long as the car slows less than the drag alone would.
        let need = (a + resist) / (full + resist).max(0.1);
        let (throttle, brake) = if need > 0.0 {
            // Flat out once nearly all of it is needed.
            (if need > 0.97 { 1.0 } else { need.max(0.08) }, 0.0)
        } else if -a > resist + 0.5 {
            (0.0, ((-a - resist) / (max_brake - resist)).clamp(0.0, 1.0))
        } else {
            (0.0, 0.0)
        };
        let gear = gear_for(c, v);
        let rpm = v / c.wheel_m * c.ratios[(gear - 1) as usize] * 60.0 / (2.0 * PI);
        let heading = {
            let n = self.x.len();
            let j = (i + 1) % n;
            (self.y[j] - self.y[i]).atan2(self.x[j] - self.x[i])
        };
        Sample {
            speed_mps: v,
            long_accel_mps2: a,
            lat_accel_mps2: v * v * k,
            yaw_rate_rps: v * k,
            steering_rad: (c.wheelbase_m * k).atan() * c.steering_ratio,
            throttle,
            brake,
            gear,
            rpm: rpm.max(2500.0),
            heading_rad: heading,
        }
    }
}

/// The gear a driver would be in at speed `v`: the lowest that does not pass
/// the shift point.
fn gear_for(c: &Car, v: f64) -> i32 {
    let rpm = |g: usize| v / c.wheel_m * c.ratios[g] * 60.0 / (2.0 * PI);
    (0..c.ratios.len())
        .find(|&g| rpm(g) < c.shift_rpm)
        .unwrap_or(c.ratios.len() - 1) as i32
        + 1
}

/// A running mean over `w` points, round the lap.
fn smooth(v: &[f64], w: usize) -> Vec<f64> {
    let n = v.len();
    let half = w / 2;
    (0..n)
        .map(|i| {
            let sum: f64 = (0..w).map(|k| v[(i + n + k - half) % n]).sum();
            sum / w as f64
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_demo_track_closes_and_turns_once_round() {
        let c = Circuit::demo();
        assert_eq!(c.length_m, 4602.0, "1 m points");
        let turned: f64 = c.curvature.iter().map(|k| k * STEP_M).sum();
        assert!((turned - 2.0 * PI).abs() < 1e-9, "{turned}");
        let n = c.x.len();
        let gap = ((c.x[n - 1] - c.x[0]).powi(2) + (c.y[n - 1] - c.y[0]).powi(2)).sqrt();
        assert!(gap < 1.5, "the end meets the line: {gap}");
        assert_eq!(c.bends.len(), 10);
        assert_eq!(c.bends[0].name, "T1");
        assert!(c.bends.windows(2).all(|w| w[0].to <= w[1].from + 0.05));
    }

    #[test]
    fn a_lap_takes_about_ninety_seconds_and_slows_for_each_turn() {
        let c = Circuit::demo();
        let lap = c.drive(&[], 1.0);
        let t = lap.time_s();
        assert!((88.0..92.0).contains(&t), "{t}");
        let kmh = |pct: f64| c.sample(&lap, pct).speed_mps * 3.6;
        let top = lap.speed.iter().cloned().fold(0.0, f64::max) * 3.6;
        assert!((240.0..290.0).contains(&top), "top speed {top}");
        // The hairpins are slow, the straight before T1 is not.
        let t1 = &c.bends[0];
        let t1_min = lap.speed[(t1.from * 4602.0) as usize..(t1.to * 4602.0) as usize]
            .iter()
            .cloned()
            .fold(f64::MAX, f64::min)
            * 3.6;
        assert!((80.0..130.0).contains(&t1_min), "T1 apex {t1_min}");
        assert!(kmh(0.15) > 220.0, "{}", kmh(0.15));
    }

    #[test]
    fn braking_harder_and_more_grip_are_faster() {
        let c = Circuit::demo();
        let base = c.drive(&[], 1.0).time_s();
        assert!(c.drive(&[], 0.9).time_s() > base);
        assert!(c.drive(&[1.02; 10], 1.0).time_s() < base);
        assert!(c.drive(&[0.97], 1.0).time_s() > base, "a slower T1");
    }

    #[test]
    fn the_pedals_gears_and_steering_follow_the_lap() {
        let c = Circuit::demo();
        let lap = c.drive(&[], 1.0);
        // On the main straight: full throttle, high gear, no steering.
        let s = c.sample(&lap, 0.15);
        assert_eq!((s.throttle, s.brake), (1.0, 0.0));
        assert!(s.gear >= 5, "{}", s.gear);
        assert_eq!(s.steering_rad, 0.0);
        // Braking for T1.
        let i = (0..4602)
            .map(|i| i as f64 / 4602.0)
            .find(|p| c.sample(&lap, *p).brake > 0.5)
            .unwrap();
        assert!(i > 0.15 && i < c.bends[0].to, "{i}");
        // In T1, turning left: positive steering and lateral acceleration.
        let mid = (c.bends[0].from + c.bends[0].to) / 2.0 + 0.01;
        let s = c.sample(&lap, mid);
        assert!(s.steering_rad > 0.0 && s.lat_accel_mps2 > 0.0, "{s:?}");
        assert!(s.rpm >= 2500.0 && s.rpm < 9000.0);
        assert_eq!(gear_for(&c.car, 0.0), 1);
        assert_eq!(gear_for(&c.car, 200.0), 6);
    }
}
