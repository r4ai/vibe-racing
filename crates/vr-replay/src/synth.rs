use std::time::Duration;

use vr_core::{
    Capabilities, CarState, CarTelemetry, Channel, Control, Extras, Flag, Frame, PitState,
    PlayerTelemetry, Poll, SessionKind, SessionPhase, SessionState, Setup, SetupItem, SourceError,
    TelemetrySource, TrackInfo, TrackSurface, Tyre, Tyres, Warning, Weather, Wetness,
};

use crate::Pacer;
use crate::circuit::{Circuit, Lap};

/// How the player's car misbehaves, in seconds per lap.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Balance {
    /// Steering more without turning more, off the pedals.
    pub understeer_mid_s: f64,
    /// Steering against the turn, on the throttle.
    pub oversteer_exit_s: f64,
    pub rear_lock_s: f64,
    pub wheelspin_s: f64,
}

/// Parameters of the generated race.
#[derive(Debug, Clone)]
pub struct SynthConfig {
    pub cars: usize,
    pub laps: i32,
    /// Index of the player's car.
    pub player_idx: usize,
    /// Simulation step in seconds of session time.
    pub dt: f64,
    pub fuel_start_l: f64,
    pub fuel_capacity_l: f64,
    pub fuel_per_lap_l: f64,
    /// Lap on which the player pits (enters at the end of it).
    pub player_pit_lap: Option<i32>,
    /// Lap on which the car directly ahead at the start pits.
    pub rival_pit_lap: Option<i32>,
    /// Session-time window of a local yellow.
    pub yellow: Option<(f64, f64)>,
    /// Session time the player picks up a 2x incident.
    pub incident_at: Option<f64>,
    /// Lap time lost per lap of tyre age, in seconds; cars differ by ±40 %.
    pub tyre_deg_s: f64,
    /// Lap times vary by up to this, in seconds.
    pub lap_noise_s: f64,
    /// One lap in this many has a mistake costing 1.5–4 s (0: none).
    pub mistake_one_in: u32,
    /// More stops: car index and the lap it pits at the end of.
    pub stops: Vec<(usize, i32)>,
    /// Rain: the track is dry before the first session time and fully wet
    /// from the second one; lap times grow by up to `rain_loss_s`.
    pub rain: Option<(f64, f64)>,
    pub rain_loss_s: f64,
    /// Corners in the player's telemetry; `None`: driving straight on.
    pub balance: Option<Balance>,
    /// Session time the player's car is damaged, and how long the crew needs.
    pub damage: Option<(f64, f64)>,
    /// The player drives [`Circuit::demo`] with a simple car: speed, pedals,
    /// gears, steering and the wheels follow the track, and each lap differs
    /// a little (`--game demo`). Without it the player cruises at one speed.
    pub circuit: bool,
    /// Wall clock at session time 0 (unix epoch milliseconds): runs started
    /// at different times are kept as different sessions.
    pub epoch_ms: i64,
}

impl SynthConfig {
    /// The demo race: the player on [`Circuit::demo`] at 60 frames a second.
    pub fn demo() -> Self {
        Self {
            circuit: true,
            dt: 1.0 / 60.0,
            tyre_deg_s: 0.08,
            ..Self::default()
        }
    }
}

impl Default for SynthConfig {
    fn default() -> Self {
        Self {
            cars: 12,
            laps: 20,
            player_idx: 3,
            dt: 0.1,
            fuel_start_l: 30.0,
            fuel_capacity_l: 60.0,
            fuel_per_lap_l: 2.5,
            player_pit_lap: Some(9),
            rival_pit_lap: Some(7),
            yellow: Some((300.0, 330.0)),
            incident_at: Some(150.0),
            tyre_deg_s: 0.0,
            lap_noise_s: 0.4,
            mistake_one_in: 0,
            stops: Vec::new(),
            rain: None,
            rain_loss_s: 8.0,
            balance: None,
            damage: None,
            circuit: false,
            epoch_ms: 0,
        }
    }
}

const PIT_LOSS_S: f64 = 25.0;
const PIT_ROAD_PCT: f64 = 0.03;
const DRIVERS: &[&str] = &[
    "A. Senna",
    "B. Hart",
    "C. Ito",
    "You",
    "D. Kowalski",
    "E. Rossi",
    "F. Mueller",
    "G. Dubois",
    "H. Tanaka",
    "I. Novak",
    "J. Smith",
    "K. Lee",
    "L. Silva",
    "M. Garcia",
    "N. Berg",
    "O. Kim",
];

#[derive(Debug, Clone)]
struct SynthCar {
    idx: usize,
    base_lap: f64,
    laps_completed: i32,
    pct: f64,
    lap_start_t: f64,
    last_lap: Option<f64>,
    best_lap: Option<f64>,
    pit_laps: Vec<i32>,
    /// Laps completed when the tyres were last changed.
    stint_start: i32,
    /// Tyre wear of this car, in seconds per lap of age.
    deg_s: f64,
    finished: bool,
    finish_rank: Option<usize>,
}

impl SynthCar {
    fn current_lap(&self) -> i32 {
        self.laps_completed + 1
    }

    fn progress(&self) -> f64 {
        self.laps_completed as f64 + self.pct
    }

    fn lap_target(&self, cfg: &SynthConfig, t: f64) -> f64 {
        let lap = self.current_lap();
        let mut target = self.base_lap + noise(self.idx as u64, lap as u64) * cfg.lap_noise_s;
        target += self.deg_s * f64::from((lap - 1 - self.stint_start).max(0));
        if cfg.mistake_one_in > 0 {
            // Uniform in [0, 1): a mistake on 1 lap in `mistake_one_in`.
            let u = (noise(self.idx as u64 + 1000, lap as u64) + 1.0) / 2.0;
            if u * f64::from(cfg.mistake_one_in) < 1.0 {
                target += 1.5 + 2.5 * u * f64::from(cfg.mistake_one_in);
            }
        }
        target + cfg.rain_loss_s * wetness(cfg, t)
    }

    /// Progress-rate multiplier: pit lane time loss only applies on pit road.
    fn pace_factor(&self) -> f64 {
        if self.on_pit_road() {
            let lane = 2.0 * PIT_ROAD_PCT * self.base_lap;
            lane / (lane + PIT_LOSS_S)
        } else {
            1.0
        }
    }

    fn on_pit_road(&self) -> bool {
        (self.pit_laps.contains(&self.current_lap()) && self.pct > 1.0 - PIT_ROAD_PCT)
            || (self.pit_laps.contains(&self.laps_completed) && self.pct < PIT_ROAD_PCT)
    }
}

/// How wet the track is, from 0 (dry) to 1.
fn wetness(cfg: &SynthConfig, t: f64) -> f64 {
    match cfg.rain {
        Some((a, b)) if b > a => ((t - a) / (b - a)).clamp(0.0, 1.0),
        Some((a, _)) => f64::from(u8::from(t >= a)),
        None => 0.0,
    }
}

/// How wet the track looks.
fn wetness_word(w: f64) -> Wetness {
    match w {
        w if w < 0.05 => Wetness::Dry,
        w if w < 0.35 => Wetness::LightlyWet,
        w if w < 0.7 => Wetness::ModeratelyWet,
        _ => Wetness::VeryWet,
    }
}

/// Deterministic pseudo-random in [-1, 1].
fn noise(a: u64, b: u64) -> f64 {
    let mut x = a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 33;
    (x % 20_001) as f64 / 10_000.0 - 1.0
}

/// Deterministic generated race for demos and tests.
pub struct SynthSource {
    cfg: SynthConfig,
    t: f64,
    tick: u64,
    cars: Vec<SynthCar>,
    fuel_l: f64,
    pacer: Pacer,
    done: bool,
    demo: Option<Demo>,
}

/// The player's car on the demo circuit.
struct Demo {
    circuit: Circuit,
    /// How the current lap is driven, and its number.
    lap: Lap,
    lap_no: i32,
    /// Seconds left standing in the pit box.
    stop_left: f64,
    stopped_on: Option<i32>,
    /// Brake discs, °C: lf, rf, lr, rr.
    brakes: [f64; 4],
    /// Tyre surfaces, °C.
    tyres: [f64; 4],
    /// The brake pedal, 0 to 1: it takes the driver a moment to press it
    /// to what the lap asks.
    pedal: f64,
    /// The throttle, 0 to 1, the same way: squeezed on out of a corner.
    throttle: f64,
}

/// Pit lane speed limit, m/s (80 km/h).
const PIT_LIMIT_MPS: f64 = 80.0 / 3.6;
/// Seconds standing in the box for tyres and fuel.
const PIT_STOP_S: f64 = 22.0;

impl Demo {
    fn new() -> Self {
        let circuit = Circuit::demo();
        let lap = circuit.drive(&[], 1.0);
        Self {
            circuit,
            lap,
            lap_no: i32::MIN,
            stop_left: 0.0,
            stopped_on: None,
            brakes: [300.0; 4],
            tyres: [80.0; 4],
            pedal: 0.0,
            throttle: 0.0,
        }
    }

    /// The lap `lap` as the driver drives it: a little more or less grip
    /// in each corner, braking a little earlier or later, worn tyres and a
    /// wet track slower.
    fn plan(&mut self, lap: i32, age_laps: f64, wet: f64) {
        if lap == self.lap_no {
            return;
        }
        self.lap_no = lap;
        let wear = 1.0 - 0.004 * age_laps - 0.25 * wet;
        let grip: Vec<f64> = (0..self.circuit.bends.len())
            .map(|b| wear * (1.0 + 0.012 * noise(lap as u64 + 500, b as u64)))
            .collect();
        let brake = 0.96 + 0.03 * noise(lap as u64 + 900, 1);
        self.lap = self.circuit.drive(&grip, brake);
    }

    /// The speed now: the lap's, held to the limit in the pit lane, nothing
    /// while standing in the box.
    fn speed(&self, pct: f64, pit_road: bool) -> f64 {
        if self.stop_left > 0.0 {
            return 0.0;
        }
        let v = self.circuit.sample(&self.lap, pct).speed_mps;
        if pit_road { v.min(PIT_LIMIT_MPS) } else { v }
    }

    /// Heats the brakes and the tyres for `dt` seconds, and moves the
    /// pedals toward what the lap asks: the brake up at 5 to 10 a second,
    /// the throttle at 2 to 5 (quicker on some laps); off at once.
    fn heat(&mut self, pct: f64, dt: f64) {
        let s = self.circuit.sample(&self.lap, pct);
        let rate = 5.0 + 5.0 * noise(self.lap_no as u64 + 800, 5).abs();
        self.pedal = if s.brake <= self.pedal {
            s.brake
        } else {
            (self.pedal + rate * dt).min(s.brake)
        };
        let squeeze = 2.0 + 3.0 * noise(self.lap_no as u64 + 810, 5).abs();
        self.throttle = if s.throttle <= self.throttle {
            s.throttle
        } else {
            (self.throttle + squeeze * dt).min(s.throttle)
        };
        let v = s.speed_mps;
        let bias = [0.58, 0.58, 0.42, 0.42];
        for (i, b) in self.brakes.iter_mut().enumerate() {
            let heat = s.brake * v * bias[i] * 9.0;
            let cool = (*b - 25.0) * (0.004 + 0.0004 * v);
            *b += (heat - cool) * dt;
        }
        let lat = s.lat_accel_mps2 / 9.806_65;
        // The outside tyres work hardest: the right ones in a left turn.
        let work = [
            (-lat).max(0.0) + 0.3,
            lat.max(0.0) + 0.3,
            (-lat).max(0.0) * 0.9 + 0.25 + s.throttle * 0.2,
            lat.max(0.0) * 0.9 + 0.25 + s.throttle * 0.2,
        ];
        for (t, w) in self.tyres.iter_mut().zip(work) {
            let target = 70.0 + 22.0 * w;
            *t += (target - *t) * dt / 20.0;
        }
    }
}

impl SynthSource {
    pub fn new(mut cfg: SynthConfig, speed: f64) -> Self {
        let cfg_circuit = cfg.circuit;
        cfg.cars = cfg.cars.max(1);
        cfg.player_idx = cfg.player_idx.min(cfg.cars - 1);
        let cars = (0..cfg.cars)
            .map(|i| {
                let base_lap = if i == cfg.player_idx {
                    // Faster than the car ahead so the gap closes.
                    90.0 + (i as f64 - 2.0) * 0.35
                } else {
                    90.0 + i as f64 * 0.35
                };
                let first = if i == cfg.player_idx {
                    cfg.player_pit_lap
                } else if i + 1 == cfg.player_idx {
                    cfg.rival_pit_lap
                } else {
                    None
                };
                let mut pit_laps: Vec<i32> = first.into_iter().collect();
                pit_laps.extend(cfg.stops.iter().filter(|(c, _)| *c == i).map(|(_, l)| *l));
                SynthCar {
                    idx: i,
                    base_lap,
                    laps_completed: 0,
                    // Grid: staggered just behind the line.
                    pct: 1.0 - 0.02 * (i as f64 + 1.0),
                    lap_start_t: 0.0,
                    last_lap: None,
                    best_lap: None,
                    pit_laps,
                    stint_start: 0,
                    deg_s: cfg.tyre_deg_s * (1.0 + 0.4 * noise(i as u64, 99)),
                    finished: false,
                    finish_rank: None,
                }
            })
            .map(|mut c| {
                c.laps_completed = -1;
                c
            })
            .collect();
        Self {
            fuel_l: cfg.fuel_start_l,
            cfg,
            t: 0.0,
            tick: 0,
            cars,
            pacer: Pacer::new(speed),
            done: false,
            demo: cfg_circuit.then(Demo::new),
        }
    }

    fn leader_laps(&self) -> i32 {
        self.cars
            .iter()
            .map(|c| c.laps_completed)
            .max()
            .unwrap_or(0)
    }

    fn step(&mut self) {
        let dt = self.cfg.dt;
        self.t += dt;
        let laps_total = self.cfg.laps;
        let checkered = self.leader_laps() >= laps_total;
        let player_idx = self.cfg.player_idx;
        let mut finishers = self.cars.iter().filter(|c| c.finished).count();
        for c in &mut self.cars {
            if c.finished {
                continue;
            }
            let target = c.lap_target(&self.cfg, self.t);
            let was = c.pct;
            let mut refuelled = false;
            match self.demo.as_mut().filter(|_| c.idx == player_idx) {
                Some(d) => {
                    let age = f64::from((c.laps_completed - c.stint_start).max(0));
                    d.plan(c.current_lap(), age, wetness(&self.cfg, self.t));
                    // Standing in the box after the line on a stop's lap.
                    let in_box = c.pit_laps.contains(&c.laps_completed) && c.pct >= 0.01;
                    if in_box && d.stopped_on != Some(c.laps_completed) {
                        d.stopped_on = Some(c.laps_completed);
                        d.stop_left = PIT_STOP_S;
                        // Filled up while it stands, not at the line.
                        refuelled = true;
                    }
                    let v = d.speed(c.pct, c.on_pit_road());
                    d.stop_left = (d.stop_left - dt).max(0.0);
                    d.heat(c.pct, dt);
                    c.pct += v * dt / d.circuit.length_m;
                }
                None => c.pct += dt / target * c.pace_factor(),
            }
            if c.idx == player_idx {
                // Burnt by the distance run: none standing in the box.
                let run = c.pct - was;
                self.fuel_l = (self.fuel_l - self.cfg.fuel_per_lap_l * run).max(0.0);
                if refuelled {
                    self.fuel_l = self.cfg.fuel_capacity_l;
                }
            }
            if c.pct >= 1.0 {
                c.pct -= 1.0;
                c.laps_completed += 1;
                if c.laps_completed > 0 {
                    let lap = self.t - c.lap_start_t;
                    c.last_lap = Some(lap);
                    c.best_lap = Some(c.best_lap.map_or(lap, |b: f64| b.min(lap)));
                }
                c.lap_start_t = self.t;
                if c.pit_laps.contains(&c.laps_completed) {
                    c.stint_start = c.laps_completed;
                    // A car with no box to stand in fills up at the line.
                    if c.idx == player_idx && self.demo.is_none() {
                        self.fuel_l = self.cfg.fuel_capacity_l;
                    }
                }
                if checkered || c.laps_completed >= laps_total {
                    c.finished = true;
                    c.finish_rank = Some(finishers);
                    finishers += 1;
                }
            }
        }
        if self.cars.iter().all(|c| c.finished) {
            self.done = true;
        }
    }

    fn frame(&self) -> Frame {
        let mut order: Vec<&SynthCar> = self.cars.iter().collect();
        // Finished cars keep their finishing order; the rest run on progress.
        order.sort_by(|a, b| match (a.finish_rank, b.finish_rank) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => b.progress().total_cmp(&a.progress()),
        });
        let leader = order[0];
        let leader_lap_s = leader.base_lap;

        let cars = self
            .cars
            .iter()
            .map(|c| {
                let pos = order.iter().position(|o| o.idx == c.idx).unwrap() as u32 + 1;
                let on_pit = c.on_pit_road();
                CarState {
                    idx: c.idx,
                    number: format!("{}", c.idx * 7 % 90 + 2),
                    driver: DRIVERS[c.idx % DRIVERS.len()].to_string(),
                    team: None,
                    car_name: Some("GT3 Demo".into()),
                    class_name: Some("GT3".into()),
                    class_id: Some(1),
                    rating: Some(2500 - c.idx as i32 * 50),
                    is_player: c.idx == self.cfg.player_idx,
                    position: Some(pos),
                    class_position: Some(pos),
                    lap: Some(c.current_lap().max(0)),
                    laps_completed: Some(c.laps_completed.max(0)),
                    lap_dist_pct: Some(c.pct),
                    on_pit_road: on_pit,
                    surface: if on_pit {
                        TrackSurface::ApproachingPits
                    } else {
                        TrackSurface::OnTrack
                    },
                    last_lap_s: c.last_lap,
                    best_lap_s: c.best_lap,
                    gap_to_leader_s: Some((leader.progress() - c.progress()) * leader_lap_s),
                    est_lap_s: Some(90.0),
                    extra: Default::default(),
                }
            })
            .collect();

        let mut flags = Vec::new();
        let phase = if self.leader_laps() >= self.cfg.laps {
            flags.push(Flag::Checkered);
            SessionPhase::Checkered
        } else {
            if self.leader_laps() == self.cfg.laps - 1 {
                flags.push(Flag::White);
            }
            match self.cfg.yellow {
                Some((a, b)) if self.t >= a && self.t < b => flags.push(Flag::YellowWaving),
                _ => flags.push(Flag::Green),
            }
            SessionPhase::Racing
        };

        let incidents = match self.cfg.incident_at {
            Some(at) if self.t >= at => 2,
            _ => 0,
        };
        let player = &self.cars[self.cfg.player_idx];
        Frame {
            game: "synthetic".into(),
            tick: self.tick,
            timestamp_ms: self.cfg.epoch_ms + (self.t * 1000.0) as i64,
            session: SessionState {
                session_num: 0,
                kind: SessionKind::Race,
                phase,
                time_s: self.t,
                time_remaining_s: None,
                laps_remaining: Some((self.cfg.laps - self.leader_laps().max(0)).max(0)),
                laps_total: Some(self.cfg.laps),
                flags,
                track: Some(TrackInfo {
                    name: "Demo Raceway".into(),
                    config: Some("GP".into()),
                    length_m: Some(self.demo.as_ref().map_or(4500.0, |d| d.circuit.length_m)),
                    sectors: vec![0.0, 0.3, 0.7],
                }),
                uid: None,
                time_total_s: None,
                time_of_day_s: None,
                pace_mode: None,
                incident_limit: None,
                cautions: None,
                caution_laps: None,
            },
            player_car_idx: Some(self.cfg.player_idx),
            player: Some(PlayerTelemetry {
                on_track: true,
                speed_mps: Some(if player.on_pit_road() { 22.0 } else { 50.0 }),
                rpm: Some(7000.0),
                gear: Some(4),
                throttle: Some(0.8),
                brake: Some(0.0),
                fuel_l: Some(self.fuel_l),
                fuel_capacity_l: Some(self.cfg.fuel_capacity_l),
                fuel_use_lph: Some(self.cfg.fuel_per_lap_l * 3600.0 / 90.0),
                incidents: Some(incidents),
                current_lap_s: Some(self.t - player.lap_start_t),
                delta_to_best_s: None,
                water_temp_c: Some(88.0),
                oil_temp_c: Some(102.0),
                car: self.car_telemetry(),
            })
            .map(|p| self.driven(p))
            .map(|p| self.on_circuit(p)),
            cars,
            weather: {
                let w = wetness(&self.cfg, self.t);
                Some(Weather {
                    air_temp_c: Some(22.0 - 3.0 * w),
                    track_temp_c: Some(31.0 - 8.0 * w),
                    wetness: Some(wetness_word(w)),
                    precipitation: Some(w),
                    ..Default::default()
                })
            },
        }
    }
}

impl SynthSource {
    /// A steady car: balanced, with slowly wearing tyres.
    fn car_telemetry(&self) -> CarTelemetry {
        let player = &self.cars[self.cfg.player_idx];
        let age = f64::from((player.laps_completed - player.stint_start).max(0)) + player.pct;
        let tread = (1.0 - 0.01 * age).max(0.0);
        let tyre = Tyre {
            cold_kpa: Some(160.0),
            hot_kpa: None,
            temp_c: [Some(84.0), Some(86.0), Some(90.0)],
            tread: [Some(tread); 3],
            distance_m: Some(age * 4500.0),
            core_c: None,
            grip: None,
        };
        CarTelemetry {
            clutch: Some(1.0),
            steering_rad: Some(0.0),
            yaw_rate_rps: Some(0.0),
            lat_accel_mps2: Some(0.0),
            long_accel_mps2: Some(0.0),
            velocity_x_mps: Some(50.0),
            velocity_y_mps: Some(0.0),
            abs_active: Some(false),
            tyres: Tyres {
                lf: tyre.clone(),
                rf: tyre.clone(),
                lr: tyre.clone(),
                rr: tyre,
                live: false,
            },
            pit: PitState {
                open: Some(true),
                fast_repairs_available: Some(1),
                fast_repairs_used: Some(0),
                repair_left_s: self
                    .cfg
                    .damage
                    .filter(|(at, _)| self.t >= *at)
                    .map(|(_, s)| s),
                ..Default::default()
            },
            controls: vec![
                Control {
                    id: "brake_bias".into(),
                    value: 54.0,
                },
                Control {
                    id: "traction_control".into(),
                    value: 3.0,
                },
            ],
            warnings: match self.cfg.damage {
                Some((at, _)) if self.t >= at => vec![Warning::Damage],
                _ => Vec::new(),
            },
            p2p_count: Some(200),
            p2p_active: Some(false),
            ..Default::default()
        }
    }
}

impl SynthSource {
    /// The player's car as it drives the demo circuit, when there is one.
    fn on_circuit(&self, mut p: PlayerTelemetry) -> PlayerTelemetry {
        let Some(d) = &self.demo else { return p };
        let car = &self.cars[self.cfg.player_idx];
        let pit_road = car.on_pit_road();
        let v = d.speed(car.pct, pit_road);
        let s = d.circuit.sample(&d.lap, car.pct);
        let held = s.speed_mps > v + 0.1;
        let i = (car.pct * d.circuit.length_m) as u64;
        // Bumps of the road, the same on every lap, and a little sensor noise.
        let road = |k: u64| 0.002 * noise(i / 3 + k * 7919, 17);
        let jitter = |k: u64, a: f64| a * noise(self.tick, k);
        let c = &d.circuit.car;
        let (lat_g, long_g) = (s.lat_accel_mps2 / 9.806_65, s.long_accel_mps2 / 9.806_65);
        let (lat_g, long_g) = if held { (0.0, 0.0) } else { (lat_g, long_g) };
        // A GT car: 45 % of its weight and 40 % of its downforce on the
        // front, its centre of gravity at 12 % of the wheelbase high.
        let static_n = c.mass_kg * 9.806_65 / 2.0;
        let aero_n = c.downforce * v * v / 2.0;
        let (front, rear) = (
            static_n * 0.45 + aero_n * 0.4,
            static_n * 0.55 + aero_n * 0.6,
        );
        // Weight moves to the outside in a turn and forward under braking.
        let lat_n = c.mass_kg * 9.806_65 * lat_g * 0.3 / 2.0;
        let long_n = c.mass_kg * 9.806_65 * long_g * 0.12 / 2.0;
        let load = [
            front - lat_n - long_n,
            front + lat_n - long_n,
            rear - lat_n + long_n,
            rear + lat_n + long_n,
        ];
        let stiffness = [120_000.0, 120_000.0, 140_000.0, 140_000.0];
        let base_ride = [0.042, 0.042, 0.060, 0.060];
        let brake_bar = if held { 0.0 } else { d.pedal * 120.0 };
        let wheel = |k: usize| {
            let travel = load[k] / stiffness[k] + road(k as u64);
            // Faster through the turn on the outside.
            let side = if k.is_multiple_of(2) { 1.0 } else { -1.0 };
            let speed = v
                * (1.0 - side * 0.8 * d.circuit.curvature[i as usize % d.circuit.curvature.len()]);
            // At the top of the pedal the fronts slip under ABS, more on
            // some laps than others; the rears a little.
            let slip = if held || d.pedal < 0.95 {
                0.0
            } else if k < 2 {
                0.06 + 0.05 * noise(d.lap_no as u64 + 700, 3).abs()
            } else {
                0.02
            };
            // Out of a slow corner on the throttle the rears spin a little,
            // more on some laps than others.
            let spin = if held || k < 2 || d.throttle < 0.5 {
                0.0
            } else {
                (0.05 + 0.08 * noise(d.lap_no as u64 + 900, 7).abs())
                    * d.throttle
                    * (1.0 - v / 60.0).max(0.0)
            };
            let speed = speed * (1.0 - slip + spin);
            vr_core::Wheel {
                speed_mps: Some(speed.max(0.0)),
                pressure_kpa: Some(178.0 + (d.tyres[k] - 70.0) * 0.6),
                surface_c: [
                    Some(d.tyres[k] + 3.0),
                    Some(d.tyres[k]),
                    Some(d.tyres[k] + 6.0),
                ],
                ride_height_m: Some(base_ride[k] - travel + 0.03),
                shock_mps: Some(jitter(k as u64 + 40, 0.03) + road(k as u64 + 9) * v * 0.5),
                brake_bar: Some(brake_bar * if k < 2 { 1.0 } else { 0.72 }),
                load_n: Some(load[k].max(0.0)),
                camber_rad: Some((-3.0_f64 + side * lat_g * 0.4).to_radians()),
                travel_m: Some(travel),
                brake_temp_c: Some(d.brakes[k]),
            }
        };
        p.speed_mps = Some(v + jitter(1, 0.02));
        p.throttle = Some(if held { 0.0 } else { d.throttle });
        p.brake = Some(if held { 0.0 } else { d.pedal });
        p.gear = Some(if v < 0.5 { 1 } else { s.gear });
        p.rpm = Some(
            if v < 0.5 {
                2500.0
            } else {
                v / s.speed_mps.max(1.0) * s.rpm
            }
            .max(2500.0),
        );
        let car_t = &mut p.car;
        // The car steers more than its path needs, more in fast turns as
        // the front loses downforce and on the power, and on some laps a
        // little less on the brakes: degrees at the wheels per G.
        let kmh = v * 3.6;
        let lean = if d.pedal > 0.05 {
            0.3 - 0.4 * noise(d.lap_no as u64 + 1000, 5).abs()
        } else if d.throttle >= 0.5 {
            0.9 + 0.2 * noise(d.lap_no as u64 + 1100, 5)
        } else {
            0.5 + 0.5 * ((kmh - 100.0) / 80.0).clamp(0.0, 1.0)
        };
        // Each lap takes its own line: in each corner it turns a few
        // metres earlier or later, and steers and yaws there.
        let len = d.circuit.length_m;
        let shift = LINE_M * (std::f64::consts::TAU * car.pct * 7.0 + f64::from(d.lap_no)).sin();
        let line_pct = (car.pct + shift / len).rem_euclid(1.0);
        let line = d.circuit.sample(&d.lap, line_pct);
        let k = d.circuit.curvature[(line_pct * len) as usize % d.circuit.curvature.len()];
        let turn = k.signum();
        let understeer = turn * c.steering_ratio * (lean * lat_g.abs()).to_radians();
        car_t.steering_rad = Some(if v < 0.5 {
            0.0
        } else {
            line.steering_rad + understeer + jitter(2, 0.002)
        });
        car_t.lat_accel_mps2 = Some(lat_g * 9.806_65 + jitter(3, 0.15));
        car_t.long_accel_mps2 = Some(long_g * 9.806_65 + jitter(4, 0.15));
        car_t.yaw_rate_rps = Some(v * k);
        car_t.velocity_x_mps = Some(v);
        // The body slides a little across the corner: about a degree a G,
        // more on the power, a bit different each lap.
        let power = if d.throttle >= 0.5 { 1.6 } else { 1.0 };
        let slip_deg = turn * lat_g.abs() * power * (1.0 + 0.2 * noise(d.lap_no as u64 + 1200, 5));
        car_t.velocity_y_mps = Some(v * slip_deg.to_radians().tan());
        car_t.abs_active = Some(s.brake > 0.97);
        car_t.wheels = Some(vr_core::Wheels {
            lf: wheel(0),
            rf: wheel(1),
            lr: wheel(2),
            rr: wheel(3),
        });
        for (k, t) in [
            &mut car_t.tyres.lf,
            &mut car_t.tyres.rf,
            &mut car_t.tyres.lr,
            &mut car_t.tyres.rr,
        ]
        .into_iter()
        .enumerate()
        {
            // Outer, middle, inner: the fronts well set, the rears with a
            // hot middle (too much pressure) and too little camber.
            let spread = if k < 2 {
                [-1.0, 3.0, 7.0]
            } else {
                [2.0, 7.0, 3.0]
            };
            t.temp_c = spread.map(|s| Some(d.tyres[k] + s));
        }
        car_t.tyres.live = true;
        p
    }
}

/// Metres the demo car turns in earlier or later than its usual line, at
/// most.
const LINE_M: f64 = 3.0;

/// Corners of a lap, all alike.
const CORNERS: f64 = 10.0;
/// Understeer shows only after the car was followed for this long, a slide
/// once the steering is smoothed.
const NOTICE_S: f64 = 0.2;
const SMOOTH_S: f64 = 0.1;

impl SynthSource {
    /// The inputs and motion of a corner of `balance`: brakes, coasts, gets on
    /// the throttle. Each tendency lasts its share of the lap.
    fn driven(&self, mut p: PlayerTelemetry) -> PlayerTelemetry {
        let Some(b) = self.cfg.balance else { return p };
        let car = &self.cars[self.cfg.player_idx];
        let corner_s = car.base_lap / CORNERS;
        // Seconds since the corner began.
        let s = (car.pct * CORNERS).fract() * corner_s;
        let (brake_s, mid_s, exit_s) = (1.5, 2.5, 2.0);
        let c = &mut p.car;
        let turning = |c: &mut CarTelemetry, steer: f64, yaw: f64| {
            c.steering_rad = Some(steer);
            c.yaw_rate_rps = Some(yaw);
            c.lat_accel_mps2 = Some(20.0);
        };
        p.throttle = Some(0.9);
        if s < brake_s {
            (p.throttle, p.brake) = (Some(0.0), Some(0.8));
            if s < b.rear_lock_s / CORNERS {
                p.rpm = p.rpm.map(|r| r * 0.85);
            }
        } else if s < brake_s + mid_s {
            let s = s - brake_s;
            p.throttle = Some(0.0);
            // The wheel goes on turning, the car does not.
            let more = if b.understeer_mid_s > 0.0 {
                s.min(b.understeer_mid_s / CORNERS + NOTICE_S)
            } else {
                0.0
            };
            turning(c, 0.1 + 0.5 * more, 0.4 - 0.05 * more);
        } else if s < brake_s + mid_s + exit_s {
            let s = s - brake_s - mid_s;
            let caught = b.oversteer_exit_s > 0.0 && s < b.oversteer_exit_s / CORNERS + SMOOTH_S;
            turning(c, if caught { -0.1 } else { 0.1 }, 0.4);
        } else if s < brake_s + mid_s + exit_s + b.wheelspin_s / CORNERS {
            p.rpm = p.rpm.map(|r| r * 1.15);
        }
        p
    }
}

impl TelemetrySource for SynthSource {
    fn game(&self) -> &str {
        "synthetic"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::ALL
    }

    fn poll(&mut self, timeout: Duration) -> Result<Poll, SourceError> {
        if self.done {
            return Ok(Poll::Disconnected);
        }
        if !self.pacer.wait_until(self.t + self.cfg.dt, timeout) {
            return Ok(Poll::Idle);
        }
        self.step();
        self.tick += 1;
        Ok(Poll::Frame(Box::new(self.frame())))
    }

    fn extras(&mut self) -> Option<Extras> {
        let item = |path: &str, value: &str| SetupItem {
            path: path.into(),
            value: value.into(),
        };
        Some(Extras {
            channels: vec![Channel {
                name: "SessionTime".into(),
                unit: "s".into(),
                description: "Seconds since session start".into(),
                value: self.t.into(),
            }],
            info: Some(serde_json::json!({ "WeekendInfo": { "TrackName": "demo" } })),
            setup: Some(Setup {
                name: Some("baseline".into()),
                modified: Some(false),
                passed_tech: Some(true),
                items: vec![
                    item("Chassis/Front/ArbBlades", "3"),
                    item("Chassis/Rear/WingAngle", "7 deg"),
                ],
                unavailable: Vec::new(),
            }),
        })
    }

    fn reconnectable(&self) -> bool {
        false
    }
}

/// Run a synthetic race to completion (or until `until_s`) and collect frames.
pub fn synth_frames(cfg: SynthConfig, until_s: Option<f64>) -> Vec<Frame> {
    let mut src = SynthSource::new(cfg, 0.0);
    let mut out = Vec::new();
    while let Ok(Poll::Frame(f)) = src.poll(Duration::ZERO) {
        let stop = until_s.is_some_and(|u| f.session.time_s >= u);
        out.push(*f);
        if stop {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_demo_driver_varies_by_lap_and_heats_the_car() {
        assert_eq!(SynthConfig::demo().tyre_deg_s, 0.08, "tyres wear");
        assert!((PIT_LIMIT_MPS * 3.6 - 80.0).abs() < 1e-9);
        let mut d = Demo::new();
        d.plan(1, 0.0, 0.0);
        let first = d.lap.time.last().copied().unwrap();
        d.plan(2, 0.0, 0.0);
        let second = d.lap.time.last().copied().unwrap();
        assert_ne!(first, second, "no two laps alike");
        let (brakes, tyres) = (d.brakes, d.tyres);
        for k in 0..600 {
            d.heat(f64::from(k) / 600.0, 0.05);
        }
        assert_ne!(d.brakes, brakes);
        assert_ne!(d.tyres, tyres);
    }

    #[test]
    fn synthetic_race_finishes() {
        let frames = synth_frames(
            SynthConfig {
                laps: 3,
                ..Default::default()
            },
            None,
        );
        let last = frames.last().unwrap();
        assert_eq!(last.session.phase, SessionPhase::Checkered);
        assert!(last.cars.iter().all(|c| c.laps_completed.unwrap() >= 3));
    }

    #[test]
    fn the_players_tyres_wear_as_it_drives() {
        let frames = synth_frames(SynthConfig::default(), Some(300.0));
        let tyres = &frames.last().unwrap().player.as_ref().unwrap().car.tyres;
        for (_, t) in tyres.all() {
            assert_eq!(t.cold_kpa, Some(160.0));
            assert!(t.min_tread().is_some_and(|w| w < 1.0), "{t:?}");
        }
        assert!(!tyres.live, "as of the last stop, like iRacing");
    }

    fn player_laps(cfg: SynthConfig) -> Vec<f64> {
        let mut laps = Vec::new();
        for f in synth_frames(cfg, None) {
            let p = &f.cars[3];
            if let Some(l) = p.last_lap_s
                && laps.len() < p.laps_completed.unwrap_or(0) as usize
            {
                laps.push(l);
            }
        }
        laps
    }

    #[test]
    fn the_demo_car_drives_the_circuit_and_stops_in_the_box() {
        let cfg = SynthConfig {
            laps: 4,
            player_pit_lap: Some(2),
            ..SynthConfig::demo()
        };
        let frames = synth_frames(cfg.clone(), None);
        let laps = player_laps(cfg);
        assert_eq!(laps.len(), 4);
        // Laps of the circuit's length, a little apart; the stop's are slower.
        assert!((88.0..92.0).contains(&laps[0]), "{laps:?}");
        assert!(laps[0] != laps[3], "{laps:?}");
        assert!(
            laps[2] > laps[0] + PIT_STOP_S,
            "the out-lap stands in the box: {laps:?}"
        );
        let length = frames[0].session.track.as_ref().unwrap().length_m.unwrap();
        assert_eq!(length, Circuit::demo().length_m);
        // Sixty frames a second.
        let dt = frames[1].session.time_s - frames[0].session.time_s;
        assert!((dt - 1.0 / 60.0).abs() < 1e-9, "{dt}");
        let me = |f: &Frame| f.player.clone().unwrap();
        let speeds: Vec<f64> = frames.iter().map(|f| me(f).speed_mps.unwrap()).collect();
        let top = speeds.iter().cloned().fold(0.0, f64::max) * 3.6;
        assert!((240.0..290.0).contains(&top), "{top}");
        assert!(speeds.contains(&0.0), "standing in the box");
        // Fuel goes by the distance run and comes in the box, standing.
        let fuel: Vec<f64> = frames.iter().map(|f| me(f).fuel_l.unwrap()).collect();
        let filled: Vec<usize> = (1..fuel.len()).filter(|&i| fuel[i] > fuel[i - 1]).collect();
        assert_eq!(filled.len(), 1, "one stop");
        assert!(speeds[filled[0]] < 0.1, "in the box: {}", speeds[filled[0]]);
        assert_eq!(fuel[filled[0]], cfg_capacity(&frames));
        let still = (1..fuel.len()).filter(|&i| speeds[i] == 0.0 && i != filled[0]);
        assert!(
            still.into_iter().all(|i| fuel[i] == fuel[i - 1]),
            "none burnt standing"
        );
        // Braking and turning happen, with the wheels and the tyres alive.
        assert!(frames.iter().any(|f| me(f).brake.unwrap() > 0.8));
        assert!(
            frames
                .iter()
                .any(|f| me(f).car.lat_accel_mps2.unwrap() > 15.0)
        );
        let last = me(frames.last().unwrap());
        let w = last.car.wheels.unwrap();
        assert!(
            w.lf.brake_temp_c.unwrap() > 100.0,
            "{:?}",
            w.lf.brake_temp_c
        );
        let fast = frames
            .iter()
            .map(me)
            .find(|p| p.speed_mps.unwrap() > 70.0)
            .unwrap();
        let load = fast.car.wheels.unwrap().lf.load_n.unwrap();
        assert!(load > 1300.0 * 9.806_65 / 4.0, "downforce at speed: {load}");
        assert!(last.car.tyres.live);
        assert!(last.car.tyres.lf.temp_c[1].unwrap() > 75.0);
        // The race without the circuit is as before.
        let plain = synth_frames(SynthConfig::default(), Some(5.0));
        assert_eq!(me(plain.last().unwrap()).speed_mps, Some(50.0));
    }

    fn cfg_capacity(frames: &[Frame]) -> f64 {
        frames[0].player.as_ref().unwrap().fuel_capacity_l.unwrap()
    }

    fn quiet(laps: i32) -> SynthConfig {
        SynthConfig {
            laps,
            lap_noise_s: 0.0,
            player_pit_lap: None,
            rival_pit_lap: None,
            yellow: None,
            ..Default::default()
        }
    }

    /// Defaults keep the race the tests and fixtures were written for.
    #[test]
    fn defaults_add_nothing() {
        let c = SynthConfig::default();
        assert_eq!(
            (c.tyre_deg_s, c.lap_noise_s, c.mistake_one_in),
            (0.0, 0.4, 0)
        );
        assert!(c.stops.is_empty() && c.rain.is_none());
    }

    #[test]
    fn tyres_wear_until_the_stop() {
        let deg = 0.3 * (1.0 + 0.4 * noise(3, 99));
        let laps = player_laps(SynthConfig {
            tyre_deg_s: 0.3,
            stops: vec![(3, 7)],
            ..quiet(10)
        });
        // Laps 1..6 lose `deg` per lap of age (times are in 0.1 s steps).
        let slope = (laps[5] - laps[0]) / 5.0;
        assert!((slope - deg).abs() < 0.05, "{slope} vs {deg}: {laps:?}");
        // The stop costs the in and the out lap; then the tyres are new.
        assert!(laps[6] + laps[7] > 2.0 * laps[5] + 20.0, "{laps:?}");
        assert!((laps[8] - laps[0]).abs() < 0.25, "{laps:?}");
    }

    #[test]
    fn rain_slows_everyone_and_shows_in_the_weather() {
        let cfg = SynthConfig {
            rain: Some((200.0, 380.0)),
            ..quiet(6)
        };
        let laps = player_laps(cfg.clone());
        assert!(laps[5] - laps[0] > 7.0, "{laps:?}");
        let frames = synth_frames(cfg, Some(400.0));
        let w = |t: f64| {
            let f = frames
                .iter()
                .find(|f| f.session.time_s >= t)
                .unwrap()
                .weather
                .clone()
                .unwrap();
            (f.wetness.unwrap(), f.precipitation.unwrap())
        };
        assert_eq!(w(100.0), (Wetness::Dry, 0.0));
        assert_eq!(w(245.0).0, Wetness::LightlyWet);
        assert_eq!(w(290.0).0, Wetness::ModeratelyWet);
        assert_eq!(w(395.0), (Wetness::VeryWet, 1.0));
        let dry = frames[0].weather.clone().unwrap();
        assert_eq!((dry.air_temp_c, dry.track_temp_c), (Some(22.0), Some(31.0)));
        assert_eq!(wetness_word(0.049), Wetness::Dry);
        assert_eq!(wetness_word(0.05), Wetness::LightlyWet);
        assert_eq!(wetness_word(0.35), Wetness::ModeratelyWet);
        assert_eq!(wetness_word(0.7), Wetness::VeryWet);
    }

    #[test]
    fn damage_needs_the_crew() {
        let cfg = SynthConfig {
            damage: Some((20.0, 35.0)),
            ..quiet(2)
        };
        let repair = |t: f64| {
            let f = synth_frames(cfg.clone(), Some(t)).pop().unwrap();
            let car = f.player.unwrap().car;
            (car.pit.repair_left_s, car.warnings)
        };
        assert_eq!(repair(19.0), (None, vec![]));
        assert_eq!(repair(20.5), (Some(35.0), vec![Warning::Damage]));
    }

    #[test]
    fn mistakes_cost_whole_seconds_on_a_few_laps() {
        let laps = player_laps(SynthConfig {
            mistake_one_in: 4,
            ..quiet(16)
        });
        let slow = laps
            .iter()
            .filter(|l| **l > laps[0].min(laps[1]) + 1.4)
            .count();
        assert!((1..=8).contains(&slow), "{laps:?}");
        assert!(laps.iter().all(|l| *l < 90.0 + 4.5), "{laps:?}");
    }
}
