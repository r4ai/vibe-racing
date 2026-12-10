//! What a race engineer calls without being asked, besides flags, places and
//! stops: the fastest lap of the class, a penalty, a lap that will not count,
//! tyres or brakes too hot or too cold, worn tyres, the pit window, traffic
//! (being lapped, lapping, a faster class), the track warming or cooling,
//! how much of the race is left, out of a race how many laps the clock
//! still allows, speeding in the pit lane, and water or oil running hotter
//! than the car's usual where the game has no warning light for it, and the
//! places won or lost at the start, the push-to-pass left after each use,
//! a mandatory stop not made as its window closes, a penalty to serve, and
//! the place behind the pace car.

use std::collections::{HashMap, HashSet};

use vr_core::{Frame, SessionKind, SessionPhase, TrackSurface, Warning, WindowUnit};

use crate::events::EventKind;
use crate::report::RelativeCar;

/// The tyre is too hot above this (mean across it), and well again below the
/// second figure.
pub const TYRE_HOT_C: (f64, f64) = (110.0, 100.0);
/// The tyre is too cold below this at racing speed, and well again above.
pub const TYRE_COLD_C: (f64, f64) = (55.0, 65.0);
/// Brakes glowing above this, and well again below.
pub const BRAKE_HOT_C: (f64, f64) = (950.0, 800.0);
/// Hot or cold for this long, not a moment.
const LASTS_S: f64 = 3.0;
/// Racing speed: slower than this the tyres cool anyway.
const RACING_MPS: f64 = 25.0;
/// Tread left at which it is said, in percent.
pub const WEAR_STEPS: [f64; 3] = [50.0, 30.0, 15.0];
/// The track changed this much since it was last said.
pub const TRACK_TEMP_STEP_C: f64 = 3.0;
/// A car this close (seconds on track) is traffic.
pub const TRAFFIC_S: f64 = 1.5;
/// A faster class is called from further back.
pub const FASTER_CLASS_S: f64 = 3.0;
/// A slower class is called this far ahead.
pub const SLOWER_CLASS_S: f64 = 3.0;
/// Two cars this close (seconds on track) are fighting.
pub const BATTLE_S: f64 = 1.0;
/// How far around the player cars are looked at for traffic: the farthest
/// call, and a car fighting it.
pub const TRAFFIC_WINDOW_S: f64 = FASTER_CLASS_S + BATTLE_S;
/// The same car is called again only after this long.
const TRAFFIC_AGAIN_S: f64 = 60.0;
/// Traffic is looked at this often.
pub const TRAFFIC_EVERY_S: f64 = 0.5;

/// Over the pit lane's limit by more than this is speeding (about 1 km/h:
/// the game's own reading wavers at the limiter).
pub const PIT_SPEED_MARGIN_MPS: f64 = 0.3;
/// Speeding for this long, not a moment at the line.
pub const PIT_SPEEDING_S: f64 = 0.5;

/// Battery levels (of 1) told once each as the battery goes under them at
/// the line, and how far over a level it must charge back to be told again.
pub const BATTERY_LOW: [f64; 2] = [0.25, 0.10];
pub const BATTERY_REARM: f64 = 0.10;

/// A window in minutes is told closing this long before its end.
pub const MANDATORY_CLOSING_S: f64 = 120.0;
/// The window closed without the stop for this long (off pit road) before it
/// is told missed: the game may mark the stop done a moment after it.
pub const MANDATORY_MISSED_S: f64 = 5.0;

/// A place behind the pace car is told once it holds this long: the game
/// shuffles the lines for a moment as cars pit or are waved around.
pub const PACE_HOLD_S: f64 = 2.0;

/// The car's usual water and oil temperatures are learnt from this many
/// samples, one a second at racing speed.
pub const ENGINE_USUAL_SAMPLES: u32 = 60;
/// Hotter than its usual by this much is too hot, and well again within the
/// second figure.
pub const ENGINE_HOT_OVER_C: (f64, f64) = (15.0, 10.0);

const CORNERS: [&str; 4] = ["lf", "rf", "lr", "rr"];
/// Damage to a part (0..1) from which it is `minor`, `major`, `destroyed`.
pub const DAMAGE_LEVELS: [(f64, &str); 3] = [(0.15, "minor"), (0.4, "major"), (0.9, "destroyed")];
/// A wheel this much slower than the car on the brakes is locked...
pub const LOCK_SLIP: f64 = 0.25;
/// ...for this long, from this speed, on this much brake.
pub const LOCK_S: f64 = 0.3;
const LOCK_MIN_MPS: f64 = 15.0;
const LOCK_BRAKE: f64 = 0.2;
/// A wheel this much faster than the car on the throttle is spinning, for
/// as long as a lock-up...
pub const SPIN_SLIP: f64 = 0.25;
/// ...from this speed (standing starts spin on purpose), on this much
/// throttle.
const SPIN_MIN_MPS: f64 = 5.0;
const SPIN_THROTTLE: f64 = 0.5;
/// A tyre this far under the highest it reached on the set is losing air
/// (hot tyres rise as they warm; a puncture falls), told after `LASTS_S`;
/// told again once back within the second value.
pub const PRESSURE_LOSS_KPA: (f64, f64) = (30.0, 10.0);
/// A stalled engine on the track this long is told.
pub const STALLED_S: f64 = 1.0;
/// Damage comes in over a few frames: told once it has not grown this long.
pub const DAMAGE_SETTLE_S: f64 = 1.0;

/// A state that holds for a while before it is said.
#[derive(Debug, Clone, Default)]
struct Spell {
    since: Option<f64>,
    on: bool,
}

impl Spell {
    /// `true` once, when `bad` has held for long enough.
    fn update(&mut self, t: f64, bad: bool, well: bool) -> bool {
        if well {
            *self = Self::default();
            return false;
        }
        if !bad {
            self.since = None;
            return false;
        }
        let since = *self.since.get_or_insert(t);
        if !self.on && t - since >= LASTS_S {
            self.on = true;
            return true;
        }
        false
    }
}

/// A temperature against the car's usual one, learnt while racing.
#[derive(Debug, Clone, Default)]
struct Usual {
    sum: f64,
    samples: u32,
    sampled_at: Option<f64>,
    hot: Spell,
}

impl Usual {
    /// The usual temperature, once learnt.
    fn value(&self) -> Option<f64> {
        (self.samples >= ENGINE_USUAL_SAMPLES).then(|| self.sum / f64::from(self.samples))
    }

    /// `true` once, when `c` has been too hot for a while.
    fn update(&mut self, t: f64, c: f64, racing: bool) -> bool {
        let Some(usual) = self.value() else {
            // A second since the last sample, or the race went back.
            if racing && self.sampled_at.is_none_or(|s| t - s >= 1.0 || t < s) {
                self.sum += c;
                self.samples += 1;
                self.sampled_at = Some(t);
            }
            return false;
        };
        self.hot.update(
            t,
            c > usual + ENGINE_HOT_OVER_C.0,
            c < usual + ENGINE_HOT_OVER_C.1,
        )
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Alerts {
    /// The fastest lap of each class (by class id).
    fastest: HashMap<Option<i32>, f64>,
    penalty_s: Option<f64>,
    /// The penalty to serve at the last frame, whether the car was in the
    /// pit lane since it was given, and whether its last lap was told.
    to_serve: Option<vr_core::Penalty>,
    to_serve_pitted: bool,
    to_serve_last_told: bool,
    invalid: Option<bool>,
    hot: [Spell; 4],
    cold: [Spell; 4],
    brakes: [Spell; 4],
    /// Tread left at the last frame, and the steps said on this set.
    tread: [Option<f64>; 4],
    worn: [usize; 4],
    in_window: Option<bool>,
    /// The mandatory stop: seen before its window closed, closing told,
    /// since when it looks missed, and missed told.
    mandatory_armed: bool,
    mandatory_closing_told: bool,
    mandatory_missed_since: Option<f64>,
    mandatory_missed_told: bool,
    track_c: Option<f64>,
    said: HashSet<String>,
    traffic_at: HashMap<usize, f64>,
    traffic_looked: Option<f64>,
    /// The player's laps a frame ago.
    laps_done: Option<i32>,
    /// Since when the player has been too fast in the pit lane, and whether
    /// it was told this visit.
    pit_fast_since: Option<f64>,
    pit_fast_told: bool,
    /// Water and oil.
    engine: [Usual; 2],
    /// The place behind the pace car (line, row, car to follow): as last
    /// told, and as seen now since when.
    /// Since when the crew has been at work on the car.
    service_since: Option<f64>,
    /// In the box at the last frame.
    service_in_box: bool,
    pace_told: Option<PacePlace>,
    pace_seen: Option<(PacePlace, f64)>,
    /// The player's place on the grid, and whether the start was told.
    grid: Option<u32>,
    start_told: bool,
    /// Whether push-to-pass was on at the last frame.
    p2p_on: Option<bool>,
    /// Whether DRS could be opened at the last frame, and the lap it was
    /// last told on.
    drs_on: Option<bool>,
    drs_told_lap: Option<i32>,
    /// The player's laps and battery at the last line crossed, and the
    /// low levels already told.
    battery_lap: Option<i32>,
    battery_at_line: Option<(i32, f64)>,
    battery_told: Vec<f64>,
    /// The level told for each damaged part (index into `DAMAGE_LEVELS` + 1),
    /// whether damage was seen yet, and since when a part has been worse
    /// than told (with the damage then, summed).
    damage_told: HashMap<&'static str, usize>,
    damage_seen: bool,
    /// Since when the engine has been stalled, and whether it was told.
    stalled_since: Option<f64>,
    stalled_told: bool,
    /// Since when each wheel has been locked, and the lap a lock was last
    /// told on.
    locked_since: [Option<f64>; 4],
    lock_told_lap: Option<i32>,
    /// The same for wheels spinning on the throttle.
    spun_since: [Option<f64>; 4],
    spin_told_lap: Option<i32>,
    /// The highest pressure of each tyre on this set, and its loss.
    pressure_max: [Option<f64>; 4],
    pressure_loss: [Spell; 4],
    damage_worse_since: Option<(f64, f64)>,
}

type Found = Vec<(EventKind, String)>;

impl Alerts {
    /// Whether traffic should be looked at this frame (it costs a little).
    pub fn wants_traffic(&self, t: f64) -> bool {
        self.traffic_looked
            .is_none_or(|l| t - l >= TRAFFIC_EVERY_S || t < l)
    }

    pub fn ingest(&mut self, f: &Frame, traffic: Option<&[RelativeCar]>) -> Found {
        let mut out = Vec::new();
        self.fastest_laps(f, &mut out);
        self.penalties(f, &mut out);
        self.penalty_to_serve(f, &mut out);
        self.tyres_and_brakes(f, &mut out);
        self.pit_window(f, &mut out);
        self.mandatory_stop(f, &mut out);
        self.pace_order(f, &mut out);
        self.pit_service(f, &mut out);
        self.track(f, &mut out);
        self.progress(f, &mut out);
        self.clock(f, &mut out);
        self.pit_speed(f, &mut out);
        self.engine(f, &mut out);
        self.start(f, &mut out);
        self.push_to_pass(f, &mut out);
        self.drs(f, &mut out);
        self.battery(f, &mut out);
        self.part_damage(f, &mut out);
        self.stalled(f, &mut out);
        self.lock_up(f, &mut out);
        self.wheel_spin(f, &mut out);
        self.pressure(f, &mut out);
        if let Some(near) = traffic {
            self.traffic_looked = Some(f.session.time_s);
            self.traffic(f, near, &mut out);
        }
        out
    }

    fn fastest_laps(&mut self, f: &Frame, out: &mut Found) {
        // The fastest of each class in this frame: the times already set
        // when reading starts are no news, however many cars have one.
        let mut quickest: std::collections::BTreeMap<Option<i32>, (f64, &vr_core::CarState)> =
            Default::default();
        for c in &f.cars {
            let Some(best) = c.best_lap_s.filter(|b| *b > 0.0) else {
                continue;
            };
            let q = quickest.entry(c.class_id).or_insert((best, c));
            if best < q.0 {
                *q = (best, c);
            }
        }
        for (class, (best, c)) in quickest {
            match self.fastest.get(&class) {
                // The first time of a class is no news; a better one is.
                Some(old) if best < old - 1e-3 => {
                    let is_player = c.is_player || Some(c.idx) == f.player_car_idx;
                    out.push((
                        EventKind::FastestLap {
                            car_idx: c.idx,
                            number: c.number.clone(),
                            driver: c.driver.clone(),
                            time_s: best,
                            is_player,
                            class_name: c.class_name.clone(),
                        },
                        format!(
                            "fastest lap{}: #{} {} {}",
                            c.class_name
                                .as_ref()
                                .map(|k| format!(" ({k})"))
                                .unwrap_or_default(),
                            c.number,
                            c.driver,
                            crate::render::fmt_lap(best)
                        ),
                    ));
                    self.fastest.insert(class, best);
                }
                Some(_) => {}
                None => {
                    self.fastest.insert(class, best);
                }
            }
        }
    }

    fn penalties(&mut self, f: &Frame, out: &mut Found) {
        let Some(p) = &f.player else {
            return;
        };
        if let Some(now) = p.car.penalty_s {
            if let Some(was) = self.penalty_s
                && now > was + 1e-6
            {
                out.push((
                    EventKind::Penalty {
                        added_s: now - was,
                        total_s: now,
                    },
                    format!("penalty: +{:.0}s (total {:.0}s)", now - was, now),
                ));
            }
            self.penalty_s = Some(now);
        }
        let car = f.player_car();
        if let Some(inv) = car.and_then(|c| c.extra.lap_invalidated) {
            if inv && self.invalid == Some(false) {
                let lap = car.and_then(|c| c.lap);
                out.push((
                    EventKind::LapInvalidated { lap },
                    format!(
                        "lap{} will not count (track limits)",
                        lap.map(|l| format!(" {l}")).unwrap_or_default()
                    ),
                ));
            }
            self.invalid = Some(inv);
        }
    }

    /// A penalty to serve: told when given (or more of it), on the last lap
    /// to serve it when the game counts them, and when it is gone: served
    /// if the car went down the pit lane since, else cleared.
    fn penalty_to_serve(&mut self, f: &Frame, out: &mut Found) {
        let Some(p) = &f.player else {
            return;
        };
        let now = p.car.pit.penalty;
        let was = std::mem::replace(&mut self.to_serve, now);
        let in_lane = f.player_car().is_some_and(|c| c.on_pit_road);
        let event = |state: &str, p: &vr_core::Penalty| EventKind::PenaltyToServe {
            kind: p.kind.as_str().into(),
            state: state.into(),
            count: p.count,
            seconds: p.seconds,
            laps_left: p.laps_left,
        };
        match (was, now) {
            (Some(w), None) => {
                let state = if self.to_serve_pitted || in_lane {
                    "served"
                } else {
                    "cleared"
                };
                out.push((
                    event(state, &w),
                    format!("penalty {state}: {}", w.kind.as_str().replace('_', " ")),
                ));
            }
            (w, Some(n)) if w.is_none_or(|w| w.kind != n.kind || n.count > w.count) => {
                self.to_serve_pitted = in_lane;
                self.to_serve_last_told = false;
                let mut text = format!("penalty to serve: {}", n.kind.as_str().replace('_', " "));
                if let Some(s) = n.seconds {
                    text.push_str(&format!(" {s:.0}s"));
                }
                if n.count > 1 {
                    text.push_str(&format!(" x{}", n.count));
                }
                if let Some(l) = n.laps_left {
                    text.push_str(&format!(", {l} lap(s) left to serve it"));
                }
                out.push((event("new", &n), text));
            }
            _ => {}
        }
        let Some(n) = now else {
            self.to_serve_pitted = false;
            return;
        };
        self.to_serve_pitted |= in_lane;
        if n.laps_left == Some(1) && !self.to_serve_last_told && !in_lane {
            self.to_serve_last_told = true;
            out.push((
                event("last_lap", &n),
                format!(
                    "penalty to serve: {}, this is the last lap to serve it",
                    n.kind.as_str().replace('_', " ")
                ),
            ));
        }
    }

    fn tyres_and_brakes(&mut self, f: &Frame, out: &mut Found) {
        let Some(p) = &f.player else {
            return;
        };
        let t = f.session.time_s;
        let car = &p.car;
        let racing = p.on_track && p.speed_mps.is_some_and(|v| v >= RACING_MPS);
        if car.tyres.live {
            for (i, (_, tyre)) in car.tyres.all().into_iter().enumerate() {
                let Some(c) = tyre.mean_temp_c() else {
                    continue;
                };
                if self.hot[i].update(t, c > TYRE_HOT_C.0, c < TYRE_HOT_C.1) {
                    out.push(tyre_temp(CORNERS[i], c, "hot"));
                }
                let cold = racing && c < TYRE_COLD_C.0;
                if self.cold[i].update(t, cold, c > TYRE_COLD_C.1) {
                    out.push(tyre_temp(CORNERS[i], c, "cold"));
                }
            }
        }
        let tyres = car.tyres.all();
        for i in 0..4 {
            let Some(left) = tyres[i].1.min_tread().map(|v| v * 100.0) else {
                continue;
            };
            // New tyres start the steps again.
            if self.tread[i].is_some_and(|was| left > was + 10.0) {
                self.worn[i] = 0;
            }
            self.tread[i] = Some(left);
            // The steps reached; only the last of them is told, not every
            // one passed on the way.
            let reached = WEAR_STEPS.iter().take_while(|s| left <= **s).count();
            if reached > self.worn[i] {
                self.worn[i] = reached;
                out.push((
                    EventKind::TyreWear {
                        corner: CORNERS[i].to_string(),
                        tread_pct: left,
                    },
                    format!("tyre wear {}: {left:.0}% left", CORNERS[i].to_uppercase()),
                ));
            }
        }
        if let Some(w) = &car.wheels {
            for (i, wheel) in [&w.lf, &w.rf, &w.lr, &w.rr].into_iter().enumerate() {
                let Some(c) = wheel.brake_temp_c else {
                    continue;
                };
                if self.brakes[i].update(t, c > BRAKE_HOT_C.0, c < BRAKE_HOT_C.1) {
                    out.push((
                        EventKind::BrakeTemp {
                            corner: CORNERS[i].to_string(),
                            temp_c: c,
                        },
                        format!("brakes hot {}: {c:.0}C", CORNERS[i].to_uppercase()),
                    ));
                }
            }
        }
    }

    fn pit_window(&mut self, f: &Frame, out: &mut Found) {
        let Some(w) = f.player.as_ref().and_then(|p| p.car.pit.window.as_ref()) else {
            return;
        };
        let now = match w.unit {
            WindowUnit::Lap => f.player_car().and_then(|c| c.lap).map(f64::from),
            WindowUnit::Minute => Some(f.session.time_s / 60.0),
        };
        let Some(now) = now else {
            return;
        };
        let open = (w.from..=w.to).contains(&now);
        let was = self.in_window.replace(open);
        // The window as it was when first seen is no news, unless open.
        if was != Some(open) && (was.is_some() || open) {
            out.push((
                EventKind::PitWindow { open },
                if open {
                    "pit window open".to_string()
                } else {
                    "pit window closed".to_string()
                },
            ));
        }
    }

    /// The stop the rules require, in a race, while it is not made: told as
    /// its window is about to close (the last lap of a window in laps, two
    /// minutes before the end of one in minutes), and once if the window
    /// closed without it. Only where the game tells whether it was made.
    fn mandatory_stop(&mut self, f: &Frame, out: &mut Found) {
        let Some(pit) = f.player.as_ref().map(|p| &p.car.pit) else {
            return;
        };
        let (Some(w), Some(car)) = (pit.window.as_ref(), f.player_car()) else {
            return;
        };
        if f.session.kind != SessionKind::Race || f.session.phase != SessionPhase::Racing {
            return;
        }
        let t = f.session.time_s;
        // Laps or seconds left in the window, the current one counted.
        let (left, closed, closing) = match w.unit {
            WindowUnit::Lap => {
                let Some(lap) = car.lap.map(f64::from) else {
                    return;
                };
                let left = (w.to - lap).floor() as i32 + 1;
                (Left::Laps(left), lap > w.to, lap >= w.from && left == 1)
            }
            WindowUnit::Minute => {
                let left = w.to * 60.0 - t;
                (
                    Left::Seconds(left),
                    left < 0.0,
                    t >= w.from * 60.0 && (0.0..=MANDATORY_CLOSING_S).contains(&left),
                )
            }
        };
        if pit.mandatory_done != Some(false) {
            // Made, or not told: nothing to say.
            self.mandatory_missed_since = None;
            if pit.mandatory_done == Some(true) {
                self.mandatory_closing_told = true;
                self.mandatory_missed_told = true;
            }
            return;
        }
        if !closed {
            self.mandatory_armed = true;
            self.mandatory_missed_since = None;
        }
        if car.on_pit_road {
            // Making it now.
            self.mandatory_missed_since = None;
            return;
        }
        if closing && !self.mandatory_closing_told {
            self.mandatory_closing_told = true;
            let (laps_left, time_left_s, text) = match left {
                Left::Laps(n) => (
                    Some(n),
                    None,
                    "mandatory stop not made: last lap of the window".to_string(),
                ),
                Left::Seconds(s) => (
                    None,
                    Some(s),
                    format!("mandatory stop not made: window closes in {s:.0}s"),
                ),
            };
            out.push((
                EventKind::MandatoryStop {
                    kind: "closing".into(),
                    laps_left,
                    time_left_s,
                },
                text,
            ));
        }
        if !closed || !self.mandatory_armed || self.mandatory_missed_told {
            return;
        }
        let since = match self.mandatory_missed_since {
            Some(s) if s <= t => s,
            _ => t,
        };
        self.mandatory_missed_since = Some(since);
        if t - since < MANDATORY_MISSED_S {
            return;
        }
        self.mandatory_missed_told = true;
        out.push((
            EventKind::MandatoryStop {
                kind: "missed".into(),
                laps_left: None,
                time_left_s: None,
            },
            "mandatory stop missed: the window closed".to_string(),
        ));
    }

    /// Behind the pace car (formation laps or a caution), where the game
    /// gives the lines: which line, and whom to follow, told when it changes
    /// and has held for a moment.
    fn pace_order(&mut self, f: &Frame, out: &mut Found) {
        let pacing = f.session.phase == SessionPhase::ParadeLaps
            || f.session.flags.contains(&vr_core::Flag::Caution);
        let me = f.player_car();
        let place = me.and_then(|c| Some((c.extra.pace_line?, c.extra.pace_row?)));
        let (Some((line, row)), true, Some(me)) = (place, pacing, me) else {
            // Green again: the next caution is told afresh.
            if !pacing {
                self.pace_told = None;
            }
            self.pace_seen = None;
            return;
        };
        let lines = f
            .cars
            .iter()
            .filter_map(|c| c.extra.pace_line)
            .max()
            .unwrap_or(line)
            .max(line);
        let ahead = f.cars.iter().find(|c| {
            c.idx != me.idx && c.extra.pace_line == Some(line) && c.extra.pace_row == Some(row - 1)
        });
        let key = (line, row, ahead.map(|c| c.idx));
        let t = f.session.time_s;
        let since = match self.pace_seen {
            Some((k, s)) if k == key && s <= t => s,
            _ => t,
        };
        self.pace_seen = Some((key, since));
        if t - since < PACE_HOLD_S || self.pace_told == Some(key) {
            return;
        }
        self.pace_told = Some(key);
        let who = ahead.map_or("the pace car".to_string(), |c| {
            format!("#{} {}", c.number, c.driver)
        });
        out.push((
            EventKind::PaceOrder {
                line,
                row,
                lines,
                car_idx: ahead.map(|c| c.idx),
                number: ahead.map(|c| c.number.clone()),
                driver: ahead.map(|c| c.driver.clone()),
            },
            format!("pace order: line {line} of {lines}, row {row}, follow {who}"),
        ));
    }

    /// The crew done with the car in its box: time to go, with how long
    /// they took. In the box as of the service's last moment, since a game
    /// may end the service and the stall together (AMS2 tells both from
    /// one value); still in the pit lane now.
    fn pit_service(&mut self, f: &Frame, out: &mut Found) {
        let t = f.session.time_s;
        let pit = f.player.as_ref().map(|p| &p.car.pit);
        let active = pit.and_then(|p| p.service_active);
        let on_pit_road = f.player_car().is_some_and(|c| c.on_pit_road);
        let in_box = on_pit_road && pit.is_some_and(|p| p.in_stall != Some(false));
        let since = self.service_since.filter(|s| *s <= t);
        let was_in_box = std::mem::replace(&mut self.service_in_box, in_box);
        self.service_since = match active {
            Some(true) => Some(since.unwrap_or(t)),
            _ => None,
        };
        if let (Some(since), Some(false), true) = (since, active, was_in_box && on_pit_road) {
            let service_s = t - since;
            out.push((
                EventKind::PitStopDone { service_s },
                format!("pit stop done: {service_s:.1}s of service, go"),
            ));
        }
    }

    fn pit_speed(&mut self, f: &Frame, out: &mut Found) {
        let t = f.session.time_s;
        let in_lane = f.player_car().is_some_and(|c| c.on_pit_road);
        if !in_lane {
            self.pit_fast_since = None;
            self.pit_fast_told = false;
            return;
        }
        let Some(p) = &f.player else {
            return;
        };
        let (Some(speed), Some(limit)) = (p.speed_mps, p.car.pit.speed_limit_mps) else {
            return;
        };
        if speed <= limit + PIT_SPEED_MARGIN_MPS {
            self.pit_fast_since = None;
            return;
        }
        // From now if it just began, or the race went back.
        let since = match self.pit_fast_since {
            Some(s) if s <= t => s,
            _ => t,
        };
        self.pit_fast_since = Some(since);
        if self.pit_fast_told || t - since < PIT_SPEEDING_S {
            return;
        }
        self.pit_fast_told = true;
        let (speed_kmh, limit_kmh) = (speed * 3.6, limit * 3.6);
        let limiter_on = p.car.warnings.contains(&Warning::PitLimiter);
        let limiter = if limiter_on { "" } else { ", limiter off" };
        out.push((
            EventKind::PitSpeeding {
                speed_kmh,
                limit_kmh,
                limiter_on,
            },
            format!("pit lane speeding: {speed_kmh:.0} km/h, limit {limit_kmh:.0}{limiter}"),
        ));
    }

    /// Water or oil hotter than the car's usual, where the game does not
    /// light its own warning for it (that is told as it lights).
    fn engine(&mut self, f: &Frame, out: &mut Found) {
        let Some(p) = &f.player else {
            return;
        };
        let t = f.session.time_s;
        let racing = p.on_track && p.speed_mps.is_some_and(|v| v >= RACING_MPS);
        let temps = [
            (p.water_temp_c, Warning::WaterTemp, "water"),
            (p.oil_temp_c, Warning::OilTemp, "oil"),
        ];
        for (i, (temp, warning, name)) in temps.into_iter().enumerate() {
            let Some(c) = temp else {
                continue;
            };
            if self.engine[i].update(t, c, racing) && !p.car.warnings.contains(&warning) {
                let usual = self.engine[i].value().unwrap_or(c);
                out.push((
                    EventKind::Damage { warning },
                    format!("car warning: {name} {c:.0}C, usually {usual:.0}C"),
                ));
            }
        }
    }

    /// Places won or lost at the start, at the end of the first lap of a
    /// race. A server started after the green has no grid to tell from.
    fn start(&mut self, f: &Frame, out: &mut Found) {
        let s = &f.session;
        if s.kind != SessionKind::Race || s.phase != SessionPhase::Racing || self.start_told {
            return;
        }
        let Some(p) = f.player_car() else {
            return;
        };
        let laps = p.laps_completed.unwrap_or(0);
        if laps <= 0 {
            if self.grid.is_none() {
                self.grid = p.extra.grid_position.or(p.position).filter(|g| *g > 0);
            }
            return;
        }
        self.start_told = true;
        let (Some(from), Some(to), 1) = (self.grid, p.position.filter(|p| *p > 0), laps) else {
            return;
        };
        let how = match from.cmp(&to) {
            std::cmp::Ordering::Greater => format!("gained {}", from - to),
            std::cmp::Ordering::Less => format!("lost {}", to - from),
            std::cmp::Ordering::Equal => "held".to_string(),
        };
        out.push((
            EventKind::RaceStart { from, to },
            format!("start: P{from} to P{to} ({how})"),
        ));
    }

    /// A push-to-pass that ended, in a race: what is left. Counted by its
    /// switching off, not by the count, which runs down continuously in some
    /// games (seconds, or percent of boost).
    fn push_to_pass(&mut self, f: &Frame, out: &mut Found) {
        let car = f.player.as_ref().map(|p| &p.car);
        let on = car.and_then(|c| c.p2p_active);
        let was = std::mem::replace(&mut self.p2p_on, on);
        if f.session.kind != SessionKind::Race || was != Some(true) || on != Some(false) {
            return;
        }
        let left = car.and_then(|c| c.p2p_count).filter(|n| *n >= 0);
        let text = match left {
            Some(n) => format!("push to pass used: {n} left"),
            None => "push to pass used".to_string(),
        };
        out.push((EventKind::PushToPass { left }, text));
    }

    /// DRS that may be opened, in a race: told as it becomes available, at
    /// most once a lap (some games flicker it at the detection point).
    fn drs(&mut self, f: &Frame, out: &mut Found) {
        let on = f.player.as_ref().and_then(|p| p.car.drs_available);
        let was = std::mem::replace(&mut self.drs_on, on);
        if f.session.kind != SessionKind::Race || on != Some(true) || was == Some(true) {
            return;
        }
        let lap = f.player_car().and_then(|c| c.laps_completed);
        if lap.is_some() && lap == self.drs_told_lap {
            return;
        }
        self.drs_told_lap = lap;
        out.push((EventKind::DrsAvailable, "DRS available".to_string()));
    }

    /// A hybrid's battery at the line in a race, told once as it goes under
    /// each low level, with what the last lap used. Looked at only at the
    /// line: in a lap it is spent and harvested all the time.
    fn battery(&mut self, f: &Frame, out: &mut Found) {
        let Some(p) = f.player_car() else {
            return;
        };
        let before = std::mem::replace(&mut self.battery_lap, p.laps_completed);
        let crossed = before.zip(p.laps_completed).is_some_and(|(a, b)| b > a);
        if !crossed {
            return;
        }
        let lap = p.laps_completed.unwrap_or_default();
        let now = f.player.as_ref().and_then(|p| p.car.battery_pct);
        let last = std::mem::replace(&mut self.battery_at_line, now.map(|b| (lap, b)));
        let Some(now) = now else {
            return;
        };
        // Only the lap just done: laps not seen are not one lap's use.
        let last = last.filter(|(l, _)| *l == lap - 1).map(|(_, b)| b);
        // Charged back well over a level: told again if it goes under.
        self.battery_told.retain(|l| now < l + BATTERY_REARM);
        if f.session.kind != SessionKind::Race {
            return;
        }
        let Some(level) = BATTERY_LOW
            .into_iter()
            .filter(|l| now < *l && !self.battery_told.contains(l))
            .min_by(f64::total_cmp)
        else {
            return;
        };
        self.battery_told
            .extend(BATTERY_LOW.into_iter().filter(|l| *l >= level));
        let used = last.map(|l| l - now).filter(|u| *u > 0.0);
        let pct = now * 100.0;
        // At the last lap's use: laps of it left, to a tenth.
        let laps_left = used.map(|u| (now / u * 10.0).floor() / 10.0);
        let text = match used {
            Some(u) => format!("battery {pct:.0}%, {:.0}% used last lap", u * 100.0),
            None => format!("battery {pct:.0}%"),
        };
        out.push((
            EventKind::Battery {
                pct,
                used_pct: used.map(|u| u * 100.0),
                laps_left,
            },
            text,
        ));
    }

    /// Parts of the player's car hurt past a level (minor, major,
    /// destroyed), once each level. The damage seen when reading starts is
    /// no news; a repair lowers what was told.
    fn part_damage(&mut self, f: &Frame, out: &mut Found) {
        let Some(d) = f.player.as_ref().and_then(|p| p.car.damage.as_ref()) else {
            return;
        };
        let level = |v: f64| DAMAGE_LEVELS.iter().filter(|(l, _)| v >= *l).count();
        let parts: Vec<(&'static str, f64, usize)> = d
            .parts()
            .into_iter()
            .filter_map(|(n, v)| Some((n, v?, level(v?))))
            .collect();
        if !std::mem::replace(&mut self.damage_seen, true) {
            self.damage_told = parts.iter().map(|(n, _, l)| (*n, *l)).collect();
            return;
        }
        for (n, _, l) in &parts {
            let told = self.damage_told.entry(n).or_default();
            *told = (*told).min(*l);
        }
        let worse = |p: &&(&'static str, f64, usize)| {
            p.2 > self.damage_told.get(p.0).copied().unwrap_or_default()
        };
        let t = f.session.time_s;
        if !parts.iter().any(|p| worse(&p)) {
            self.damage_worse_since = None;
            return;
        }
        // The worse damage must stand still for a moment: a crash comes in
        // over several frames, and is told once.
        let total: f64 = parts.iter().map(|p| p.1).sum();
        match self.damage_worse_since {
            Some((since, was)) if (total - was).abs() < 1e-6 && t >= since => {
                if t - since < DAMAGE_SETTLE_S {
                    return;
                }
            }
            _ => {
                self.damage_worse_since = Some((t, total));
                return;
            }
        }
        let mut news: Vec<(&'static str, f64, usize)> =
            parts.iter().filter(|p| worse(p)).copied().collect();
        news.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.total_cmp(&a.1)));
        for (n, _, l) in &news {
            self.damage_told.insert(n, *l);
        }
        self.damage_worse_since = None;
        let (part, pct, l) = news[0];
        let level = DAMAGE_LEVELS[l - 1].1;
        let also: Vec<String> = news[1..].iter().map(|(n, _, _)| n.to_string()).collect();
        let more = if also.is_empty() {
            String::new()
        } else {
            format!(" (also {})", also.join(", "))
        };
        out.push((
            EventKind::PartDamage {
                part: part.into(),
                level: level.into(),
                pct: (pct * 1000.0).round() / 10.0,
                also,
            },
            format!("damage: {part} {level} {:.0}%{more}", pct * 100.0),
        ));
    }

    /// The engine stalled on the track while racing (not in the pit lane,
    /// where it is switched off on purpose): once a stall.
    fn stalled(&mut self, f: &Frame, out: &mut Found) {
        let on_track = f.player.as_ref().is_some_and(|p| p.on_track)
            && f.player_car().is_some_and(|c| !c.on_pit_road);
        let stalled = f
            .player
            .as_ref()
            .is_some_and(|p| p.car.warnings.contains(&Warning::Stalled));
        let t = f.session.time_s;
        if !stalled || !on_track || f.session.phase != SessionPhase::Racing {
            self.stalled_since = None;
            if !stalled {
                self.stalled_told = false;
            }
            return;
        }
        let since = *self.stalled_since.get_or_insert(t);
        if self.stalled_told || t - since < STALLED_S {
            return;
        }
        self.stalled_told = true;
        out.push((EventKind::EngineStalled, "engine stalled".into()));
    }

    /// A wheel locked on the brakes for a moment, where the game tells the
    /// wheels' speeds while driving: once a lap at most, with the corner
    /// where the track is known.
    fn lock_up(&mut self, f: &Frame, out: &mut Found) {
        let Some(p) = &f.player else {
            return;
        };
        let speed = p.speed_mps.unwrap_or(0.0);
        let on = driving(f) && speed >= LOCK_MIN_MPS && p.brake.is_some_and(|b| b > LOCK_BRAKE);
        let slow = |v: f64| v < speed * (1.0 - LOCK_SLIP);
        let Some(i) = slipping(f, on, slow, &mut self.locked_since) else {
            return;
        };
        let Some((corner, at)) = once_a_lap(f, &mut self.lock_told_lap) else {
            return;
        };
        out.push((
            EventKind::LockUp {
                wheel: CORNERS[i].to_string(),
                axle: axle(i).into(),
                corner,
            },
            format!("lock-up {}{at}", CORNERS[i].to_uppercase()),
        ));
    }

    /// A wheel spinning on the throttle for a moment, likewise: once a lap
    /// at most, with the corner where the track is known.
    fn wheel_spin(&mut self, f: &Frame, out: &mut Found) {
        let Some(p) = &f.player else {
            return;
        };
        let speed = p.speed_mps.unwrap_or(0.0);
        let on =
            driving(f) && speed >= SPIN_MIN_MPS && p.throttle.is_some_and(|t| t > SPIN_THROTTLE);
        let fast = |v: f64| v > speed * (1.0 + SPIN_SLIP);
        let Some(i) = slipping(f, on, fast, &mut self.spun_since) else {
            return;
        };
        let Some((corner, at)) = once_a_lap(f, &mut self.spin_told_lap) else {
            return;
        };
        out.push((
            EventKind::WheelSpin {
                wheel: CORNERS[i].to_string(),
                axle: axle(i).into(),
                corner,
            },
            format!("wheelspin {}{at}", CORNERS[i].to_uppercase()),
        ));
    }

    /// A tyre losing air: well under the highest it reached on this set,
    /// while racing. A stop starts the set again.
    fn pressure(&mut self, f: &Frame, out: &mut Found) {
        let Some(p) = &f.player else {
            return;
        };
        if f.player_car().is_some_and(|c| c.on_pit_road) {
            self.pressure_max = [None; 4];
            self.pressure_loss = Default::default();
            return;
        }
        let t = f.session.time_s;
        let racing = p.on_track && p.speed_mps.is_some_and(|v| v >= RACING_MPS);
        let tyres = p.car.tyres.all();
        let wheels = p.car.wheels.as_ref().map(|w| [&w.lf, &w.rf, &w.lr, &w.rr]);
        for i in 0..4 {
            let kpa = wheels
                .and_then(|w| w[i].pressure_kpa)
                .or_else(|| p.car.tyres.live.then_some(tyres[i].1.hot_kpa).flatten());
            let Some(kpa) = kpa.filter(|k| *k > 0.0) else {
                continue;
            };
            let max = self.pressure_max[i].map_or(kpa, |m| m.max(kpa));
            self.pressure_max[i] = Some(max);
            let low = racing && kpa < max - PRESSURE_LOSS_KPA.0;
            if self.pressure_loss[i].update(t, low, kpa >= max - PRESSURE_LOSS_KPA.1) {
                out.push((
                    EventKind::TyrePressureLoss {
                        corner: CORNERS[i].to_string(),
                        kpa,
                        from_kpa: max,
                    },
                    format!(
                        "tyre losing air {}: {kpa:.0} kPa, was {max:.0}",
                        CORNERS[i].to_uppercase()
                    ),
                ));
            }
        }
    }

    fn track(&mut self, f: &Frame, out: &mut Found) {
        let Some(now) = f.weather.as_ref().and_then(|w| w.track_temp_c) else {
            return;
        };
        match self.track_c {
            Some(was) if (now - was).abs() >= TRACK_TEMP_STEP_C => {
                out.push((
                    EventKind::TrackTemp {
                        from_c: was,
                        to_c: now,
                    },
                    format!("track temperature {was:.0}C -> {now:.0}C"),
                ));
                self.track_c = Some(now);
            }
            Some(_) => {}
            None => self.track_c = Some(now),
        }
    }

    fn progress(&mut self, f: &Frame, out: &mut Found) {
        let s = &f.session;
        if s.kind != SessionKind::Race || s.phase != SessionPhase::Racing {
            return;
        }
        let mut marks: Vec<(String, bool)> = Vec::new();
        if let Some(left) = s.time_remaining_s.filter(|l| *l > 0.0) {
            // A total of nought or less is never half done: `left` is above.
            if let Some(total) = s.time_total_s {
                marks.push(("half time".to_string(), left <= total / 2.0));
            }
            for m in [10, 5, 2] {
                marks.push((format!("{m} minutes left"), left <= f64::from(m) * 60.0));
            }
        } else if let Some(left) = s.laps_remaining.filter(|l| *l > 0) {
            if let Some(total) = s.laps_total {
                marks.push(("half distance".to_string(), left * 2 <= total));
            }
            for m in [5, 2] {
                marks.push((format!("{m} laps left"), left <= m));
            }
        }
        // Only the newest mark reached: a server started late says one thing.
        let fresh: Vec<String> = marks
            .into_iter()
            .filter(|(m, reached)| *reached && !self.said.contains(m))
            .map(|(m, _)| m)
            .collect();
        if let Some(last) = fresh.last() {
            out.push((
                EventKind::RaceProgress {
                    label: last.clone(),
                    time_left_s: s.time_remaining_s.filter(|l| *l > 0.0),
                    laps_left: s.laps_remaining.filter(|l| *l > 0),
                },
                format!("race: {last}"),
            ));
        }
        self.said.extend(fresh);
    }

    /// At the player's line in practice or qualifying: whether the clock
    /// allows another lap after this one, or this is the last.
    fn clock(&mut self, f: &Frame, out: &mut Found) {
        let Some(p) = f.player_car() else {
            return;
        };
        let before = std::mem::replace(&mut self.laps_done, p.laps_completed);
        let crossed = before.zip(p.laps_completed).is_some_and(|(a, b)| b > a);
        if !crossed || f.session.kind == SessionKind::Race || p.on_pit_road {
            return;
        }
        let Some(left) = f.session.time_remaining_s.filter(|l| *l > 0.0) else {
            return;
        };
        // The slower of the best and the last: the pace may have gone since
        // the best (rain, traffic, worn tyres), and a lap promised is a lap.
        // No time yet (none, nought, or the game's -1) is no lap to fit: no
        // clock left is under it, below.
        let Some(lap_s) = [p.best_lap_s, p.last_lap_s]
            .into_iter()
            .flatten()
            .max_by(f64::total_cmp)
        else {
            return;
        };
        let kind = if left < lap_s {
            "last_lap"
        } else if left < 2.0 * lap_s {
            "one_more"
        } else {
            return;
        };
        out.push((
            EventKind::SessionClock {
                kind: kind.into(),
                time_left_s: left,
                lap_s,
            },
            format!("{kind}: {left:.0}s left, laps of {lap_s:.1}s"),
        ));
    }

    fn traffic(&mut self, f: &Frame, near: &[RelativeCar], out: &mut Found) {
        let t = f.session.time_s;
        let best = |class: &Option<String>| {
            f.cars
                .iter()
                .filter(|c| c.class_name == *class)
                .filter_map(|c| c.best_lap_s.filter(|b| *b > 0.0))
                .min_by(f64::total_cmp)
        };
        let mine = f.player_car().map(|c| c.class_name.clone());
        for r in near {
            let Some(car) = f.cars.iter().find(|c| c.idx == r.car.idx) else {
                continue;
            };
            if car.on_pit_road {
                continue;
            }
            let behind = r.rel_s < 0.0;
            let gap = r.rel_s.abs();
            let faster = match (best(&car.class_name), mine.as_ref().and_then(best)) {
                (Some(theirs), Some(ours)) => Some(theirs < ours),
                _ => None,
            };
            let faster_class =
                !r.same_class && behind && gap <= FASTER_CLASS_S && faster == Some(true);
            let slower_class =
                !r.same_class && !behind && gap <= SLOWER_CLASS_S && faster == Some(false);
            // Fighting a car of its own class, either side of it.
            let battling = slower_class
                && near.iter().any(|o| {
                    o.car.idx != car.idx
                        && o.car.class_name == car.class_name
                        && (o.rel_s - r.rel_s).abs() <= BATTLE_S
                        && f.car(o.car.idx).is_some_and(|c| !c.on_pit_road)
                });
            let kind = if faster_class {
                "faster_class"
            } else if slower_class {
                "slower_class"
            } else if r.same_class && behind && r.lap_diff > 0 && gap <= TRAFFIC_S {
                "being_lapped"
            } else if r.same_class && !behind && r.lap_diff < 0 && gap <= TRAFFIC_S {
                "lapping"
            } else {
                continue;
            };
            if self
                .traffic_at
                .get(&car.idx)
                .is_some_and(|at| (0.0..TRAFFIC_AGAIN_S).contains(&(t - at)))
            {
                continue;
            }
            self.traffic_at.insert(car.idx, t);
            let what = match kind {
                "slower_class" => format!(
                    "slower class ahead: #{} {} ({}) {gap:.1}s{}",
                    car.number,
                    car.driver,
                    car.class_name.as_deref().unwrap_or("?"),
                    if battling { ", battling" } else { "" }
                ),
                "faster_class" => format!(
                    "faster class behind: #{} {} ({}) {gap:.1}s",
                    car.number,
                    car.driver,
                    car.class_name.as_deref().unwrap_or("?")
                ),
                "being_lapped" => {
                    format!(
                        "blue: leader-lap car #{} {} {gap:.1}s behind",
                        car.number, car.driver
                    )
                }
                _ => format!("lapping #{} {} {gap:.1}s ahead", car.number, car.driver),
            };
            out.push((
                EventKind::Traffic {
                    car_idx: car.idx,
                    number: car.number.clone(),
                    driver: car.driver.clone(),
                    kind: kind.to_string(),
                    gap_s: gap,
                    battling,
                },
                what,
            ));
        }
    }
}

/// Line, row, and the car to follow behind the pace car.
type PacePlace = (i32, i32, Option<usize>);

/// What is left of a window, in its unit.
enum Left {
    Laps(i32),
    Seconds(f64),
}

fn tyre_temp(corner: &str, temp_c: f64, state: &str) -> (EventKind, String) {
    (
        EventKind::TyreTemp {
            corner: corner.to_string(),
            temp_c,
            state: state.to_string(),
        },
        format!("tyre {state} {}: {temp_c:.0}C", corner.to_uppercase()),
    )
}

/// The player on the track itself, not off it or in the pit lane.
fn driving(f: &Frame) -> bool {
    f.player.as_ref().is_some_and(|p| p.on_track)
        && f.player_car()
            .is_some_and(|c| !c.on_pit_road && c.surface == TrackSurface::OnTrack)
}

fn axle(wheel: usize) -> &'static str {
    if wheel < 2 { "front" } else { "rear" }
}

/// The first wheel whose speed has been `off` for `LOCK_S` while `on`,
/// keeping since when each has been.
fn slipping(
    f: &Frame,
    on: bool,
    off: impl Fn(f64) -> bool,
    since: &mut [Option<f64>; 4],
) -> Option<usize> {
    let t = f.session.time_s;
    let speeds = f
        .player
        .as_ref()
        .and_then(|p| p.car.wheels.as_ref())
        .map(|w| [&w.lf, &w.rf, &w.lr, &w.rr].map(|w| w.speed_mps));
    let mut found = None;
    for (i, at) in since.iter_mut().enumerate() {
        if !(on && speeds.and_then(|s| s[i]).is_some_and(&off)) {
            *at = None;
            continue;
        }
        let from = *at.get_or_insert(t);
        if t - from >= LOCK_S && found.is_none() {
            found = Some(i);
        }
    }
    found
}

/// Whether this lap has not been told yet (marking it told), with the
/// corner and its " at …" for the text.
fn once_a_lap(f: &Frame, told: &mut Option<i32>) -> Option<(Option<String>, String)> {
    let car = f.player_car();
    let lap = car.and_then(|c| c.lap);
    if told.is_some() && *told == lap {
        return None;
    }
    *told = lap;
    let corner = f
        .session
        .track
        .as_ref()
        .and_then(crate::tracks::of_track)
        .zip(car.and_then(|c| c.lap_dist_pct))
        .and_then(|(b, at)| crate::tracks::name_at(b, at))
        .map(str::to_string);
    let at = corner
        .as_ref()
        .map(|c| format!(" at {c}"))
        .unwrap_or_default();
    Some((corner, at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::CarRef;
    use vr_core::{PitWindow, Tyre, Tyres, Wheels};

    fn base() -> Frame {
        let mut f = vr_replay::synth_frames(vr_replay::SynthConfig::default(), Some(400.0))
            .pop()
            .unwrap();
        // Nothing of the race's own unless a test sets it.
        for c in &mut f.cars {
            c.best_lap_s = None;
            c.extra.lap_invalidated = None;
        }
        let p = f.player.as_mut().unwrap();
        p.car.tyres = Tyres::default();
        p.car.wheels = None;
        p.car.penalty_s = None;
        p.car.pit.window = None;
        f.weather = None;
        f.session.time_remaining_s = None;
        f.session.laps_remaining = None;
        f
    }

    fn at(f: &Frame, t: f64) -> Frame {
        let mut f = f.clone();
        f.session.time_s = t;
        f
    }

    fn types(found: &Found) -> Vec<String> {
        found
            .iter()
            .map(|(k, _)| {
                serde_json::to_value(k).unwrap()["type"]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .collect()
    }

    fn only(found: Found) -> (EventKind, String) {
        assert_eq!(found.len(), 1, "{found:?}");
        found.into_iter().next().unwrap()
    }

    fn tyres(temp: f64, tread: f64) -> Tyres {
        let t = Tyre {
            temp_c: [Some(temp); 3],
            tread: [Some(tread); 3],
            ..Default::default()
        };
        Tyres {
            lf: t.clone(),
            rf: t.clone(),
            lr: t.clone(),
            rr: t,
            live: true,
        }
    }

    #[test]
    fn a_better_lap_of_the_class_is_news_the_first_is_not() {
        let mut a = Alerts::default();
        let mut f = base();
        f.cars[0].best_lap_s = Some(90.0);
        assert!(a.ingest(&f, None).is_empty());
        f.cars[1].best_lap_s = Some(90.0 - 1e-3);
        assert!(a.ingest(&f, None).is_empty(), "not better by a thousandth");
        f.cars[1].best_lap_s = Some(89.5);
        let (kind, text) = only(a.ingest(&f, None));
        assert_eq!(
            kind,
            EventKind::FastestLap {
                car_idx: f.cars[1].idx,
                number: f.cars[1].number.clone(),
                driver: f.cars[1].driver.clone(),
                time_s: 89.5,
                is_player: f.cars[1].is_player,
                class_name: f.cars[1].class_name.clone(),
            }
        );
        assert!(text.starts_with("fastest lap (GT3): #"), "{text}");
        assert!(a.ingest(&f, None).is_empty(), "told once");
        // Another class keeps its own.
        f.cars[2].class_id = Some(99);
        f.cars[2].best_lap_s = Some(100.0);
        assert!(a.ingest(&f, None).is_empty());
    }

    #[test]
    fn the_times_set_before_reading_are_no_news_and_one_frame_tells_its_fastest() {
        let mut a = Alerts::default();
        let mut f = base();
        for (i, t) in [95.0, 92.0, 90.0].into_iter().enumerate() {
            f.cars[i].best_lap_s = Some(t);
        }
        assert!(a.ingest(&f, None).is_empty());
        // Two of the class better in one frame: only the fastest is told.
        f.cars[0].best_lap_s = Some(89.0);
        f.cars[1].best_lap_s = Some(88.0);
        let (kind, _) = only(a.ingest(&f, None));
        assert!(
            matches!(kind, EventKind::FastestLap { car_idx, time_s, .. } if car_idx == f.cars[1].idx && time_s == 88.0),
            "{kind:?}"
        );
        // Equal to the fastest: no news.
        f.cars[0].best_lap_s = Some(88.0);
        assert!(a.ingest(&f, None).is_empty());
        // Level in one frame: the first in the list is told; the frame's
        // player car is the player's, whatever the car says.
        f.cars[0].best_lap_s = Some(87.0);
        f.cars[1].best_lap_s = Some(87.0);
        f.cars[0].is_player = false;
        f.player_car_idx = Some(f.cars[0].idx);
        let (kind, _) = only(a.ingest(&f, None));
        assert!(
            matches!(kind, EventKind::FastestLap { car_idx, is_player: true, .. } if car_idx == f.cars[0].idx),
            "{kind:?}"
        );
    }

    #[test]
    fn a_class_without_a_time_yet_waits_for_its_first() {
        let mut a = Alerts::default();
        let mut f = base();
        f.cars[0].best_lap_s = Some(0.0);
        assert!(a.ingest(&f, None).is_empty());
        f.cars[0].best_lap_s = Some(90.0);
        assert!(a.ingest(&f, None).is_empty(), "the first real time");
        f.cars[0].best_lap_s = Some(89.5);
        assert_eq!(types(&a.ingest(&f, None)), vec!["fastest_lap"]);
    }

    /// The pit lane speeding told by a frame at `t`, `speed` m/s against a
    /// 20 m/s limit, in the lane or not.
    fn pit_at(a: &mut Alerts, t: f64, speed: f64, in_lane: bool) -> Vec<(EventKind, String)> {
        let mut f = at(&base(), t);
        let me = f.player_car_idx.unwrap();
        for c in &mut f.cars {
            c.on_pit_road = c.idx == me && in_lane;
        }
        let p = f.player.as_mut().unwrap();
        p.speed_mps = Some(speed);
        p.car.pit.speed_limit_mps = Some(20.0);
        a.ingest(&f, None)
            .into_iter()
            .filter(|(k, _)| matches!(k, EventKind::PitSpeeding { .. }))
            .collect()
    }

    #[test]
    fn speeding_in_the_pit_lane_for_half_a_second_is_told_once_a_visit() {
        let mut a = Alerts::default();
        // At the limit and its margin: not speeding, however long.
        assert!(pit_at(&mut a, 10.0, 20.0 + PIT_SPEED_MARGIN_MPS, true).is_empty());
        assert!(pit_at(&mut a, 12.0, 20.0 + PIT_SPEED_MARGIN_MPS, true).is_empty());
        // Over it: told once it has lasted half a second.
        let fast = 20.0 + PIT_SPEED_MARGIN_MPS + 0.01;
        assert!(pit_at(&mut a, 20.0, fast, true).is_empty());
        assert!(pit_at(&mut a, 20.0 + PIT_SPEEDING_S - 0.01, fast, true).is_empty());
        let told = pit_at(&mut a, 20.0 + PIT_SPEEDING_S, fast, true);
        assert_eq!(
            told,
            vec![(
                EventKind::PitSpeeding {
                    speed_kmh: fast * 3.6,
                    limit_kmh: 72.0,
                    limiter_on: false,
                },
                "pit lane speeding: 73 km/h, limit 72, limiter off".to_string()
            )]
        );
        assert!(pit_at(&mut a, 22.0, fast, true).is_empty(), "once a visit");
        // Out of the lane and in again: a new visit.
        assert!(pit_at(&mut a, 30.0, fast, false).is_empty());
        assert!(pit_at(&mut a, 31.0, fast, true).is_empty());
        assert_eq!(pit_at(&mut a, 31.5, fast, true).len(), 1);

        // Slowing down starts the half second again.
        let mut a = Alerts::default();
        assert!(pit_at(&mut a, 40.0, fast, true).is_empty());
        assert!(pit_at(&mut a, 40.3, 19.0, true).is_empty());
        assert!(pit_at(&mut a, 40.4, fast, true).is_empty());
        assert!(pit_at(&mut a, 40.8, fast, true).is_empty());
        assert_eq!(pit_at(&mut a, 40.9, fast, true).len(), 1);

        // The race went back: from then.
        let mut a = Alerts::default();
        assert!(pit_at(&mut a, 50.0, fast, true).is_empty());
        assert!(pit_at(&mut a, 45.0, fast, true).is_empty());
        assert!(pit_at(&mut a, 45.4, fast, true).is_empty());
        assert_eq!(pit_at(&mut a, 45.5, fast, true).len(), 1);
        // With the limiter on (set too high): said so.
        let mut a = Alerts::default();
        let mut f = at(&base(), 60.0);
        let me = f.player_car_idx.unwrap();
        for c in &mut f.cars {
            c.on_pit_road = c.idx == me;
        }
        let p = f.player.as_mut().unwrap();
        p.speed_mps = Some(fast);
        p.car.pit.speed_limit_mps = Some(20.0);
        p.car.warnings = vec![Warning::PitLimiter];
        a.ingest(&f, None);
        let told = only(
            a.ingest(&at(&f, 60.5), None)
                .into_iter()
                .filter(|(k, _)| matches!(k, EventKind::PitSpeeding { .. }))
                .collect(),
        );
        assert_eq!(
            told,
            (
                EventKind::PitSpeeding {
                    speed_kmh: fast * 3.6,
                    limit_kmh: 72.0,
                    limiter_on: true,
                },
                "pit lane speeding: 73 km/h, limit 72".to_string()
            )
        );
    }

    #[test]
    fn no_limit_or_no_speed_is_no_speeding() {
        let mut a = Alerts::default();
        let mut f = base();
        let me = f.player_car_idx.unwrap();
        f.cars.iter_mut().find(|c| c.idx == me).unwrap().on_pit_road = true;
        let p = f.player.as_mut().unwrap();
        p.speed_mps = Some(40.0);
        p.car.pit.speed_limit_mps = None;
        for t in [10.0, 11.0] {
            assert!(!types(&a.ingest(&at(&f, t), None)).contains(&"pit_speeding".into()));
        }
        let p = f.player.as_mut().unwrap();
        p.speed_mps = None;
        p.car.pit.speed_limit_mps = Some(20.0);
        for t in [12.0, 13.0] {
            assert!(!types(&a.ingest(&at(&f, t), None)).contains(&"pit_speeding".into()));
        }
        // Without the player's car, nothing to tell.
        f.player = None;
        for t in [14.0, 15.0] {
            assert!(!types(&a.ingest(&at(&f, t), None)).contains(&"pit_speeding".into()));
        }
    }

    /// What the engine monitor tells of a frame at `t` with these water and
    /// oil temperatures.
    fn engine_at(a: &mut Alerts, t: f64, water: f64, oil: f64) -> Vec<String> {
        let mut f = at(&base(), t);
        let p = f.player.as_mut().unwrap();
        p.water_temp_c = Some(water);
        p.oil_temp_c = Some(oil);
        p.speed_mps = Some(RACING_MPS);
        p.on_track = true;
        a.ingest(&f, None)
            .into_iter()
            .filter(|(k, _)| matches!(k, EventKind::Damage { .. }))
            .map(|(_, text)| text)
            .collect()
    }

    #[test]
    fn water_or_oil_hotter_than_usual_for_a_while_is_told_once() {
        let mut a = Alerts::default();
        // Learnt a sample a second: 90 C water, 110 C oil.
        for i in 0..ENGINE_USUAL_SAMPLES {
            let t = f64::from(i);
            assert!(engine_at(&mut a, t, 90.0, 110.0).is_empty());
            // In between: not a sample, however hot.
            assert!(engine_at(&mut a, t + 0.5, 200.0, 200.0).is_empty());
        }
        assert_eq!(a.engine[0].value(), Some(90.0));
        assert_eq!(a.engine[1].value(), Some(110.0));
        // At the margin: not too hot, however long.
        assert!(engine_at(&mut a, 100.0, 105.0, 125.0).is_empty());
        assert!(engine_at(&mut a, 110.0, 105.0, 125.0).is_empty());
        // Over it for three seconds: told once.
        assert!(engine_at(&mut a, 120.0, 105.5, 110.0).is_empty());
        assert!(engine_at(&mut a, 122.9, 105.5, 110.0).is_empty());
        assert_eq!(
            engine_at(&mut a, 123.0, 105.5, 110.0),
            vec!["car warning: water 106C, usually 90C"]
        );
        assert!(engine_at(&mut a, 130.0, 105.5, 110.0).is_empty());
        // Cooled to within ten of the usual, and hot again: told again.
        assert!(engine_at(&mut a, 140.0, 100.5, 110.0).is_empty());
        assert!(engine_at(&mut a, 141.0, 106.0, 110.0).is_empty());
        assert!(engine_at(&mut a, 145.0, 106.0, 110.0).is_empty());
        assert!(engine_at(&mut a, 146.0, 99.9, 110.0).is_empty());
        assert!(engine_at(&mut a, 147.0, 106.0, 110.0).is_empty());
        assert_eq!(engine_at(&mut a, 150.0, 106.0, 110.0).len(), 1);
        // Exactly ten over is not cooled yet: not told again.
        assert!(engine_at(&mut a, 151.0, 100.0, 110.0).is_empty());
        assert!(engine_at(&mut a, 152.0, 106.0, 110.0).is_empty());
        assert!(engine_at(&mut a, 156.0, 106.0, 110.0).is_empty());
        assert!(engine_at(&mut a, 157.0, 90.0, 110.0).is_empty());
        // The oil the same way.
        assert!(engine_at(&mut a, 160.0, 90.0, 126.0).is_empty());
        assert_eq!(
            engine_at(&mut a, 163.0, 90.0, 126.0),
            vec!["car warning: oil 126C, usually 110C"]
        );
    }

    #[test]
    fn the_usual_is_learnt_only_at_racing_speed_and_the_game_s_light_goes_first() {
        let mut a = Alerts::default();
        let mut f = base();
        let p = f.player.as_mut().unwrap();
        p.water_temp_c = Some(90.0);
        p.oil_temp_c = None;
        p.speed_mps = Some(RACING_MPS - 0.1);
        for i in 0..100 {
            a.ingest(&at(&f, f64::from(i)), None);
        }
        assert_eq!(a.engine[0].samples, 0, "too slow to learn");
        assert_eq!(a.engine[1].samples, 0, "no oil temperature");
        let p = f.player.as_mut().unwrap();
        p.speed_mps = Some(RACING_MPS);
        p.on_track = false;
        a.ingest(&at(&f, 100.0), None);
        assert_eq!(a.engine[0].samples, 0, "off the track");
        // The race went back: sampled from then.
        let mut a = Alerts::default();
        engine_at(&mut a, 50.0, 90.0, 110.0);
        engine_at(&mut a, 50.0, 90.0, 110.0);
        assert_eq!(a.engine[0].samples, 1, "the same moment twice");
        engine_at(&mut a, 10.0, 90.0, 110.0);
        engine_at(&mut a, 10.5, 90.0, 110.0);
        engine_at(&mut a, 11.0, 90.0, 110.0);
        assert_eq!(a.engine[0].samples, 3);
        // With the game's own light on, the light tells it, not this.
        let mut a = Alerts::default();
        for i in 0..ENGINE_USUAL_SAMPLES {
            engine_at(&mut a, f64::from(i), 90.0, 110.0);
        }
        let mut f = at(&base(), 100.0);
        let p = f.player.as_mut().unwrap();
        p.water_temp_c = Some(120.0);
        p.speed_mps = Some(RACING_MPS);
        p.car.warnings = vec![Warning::WaterTemp];
        for t in [100.0, 104.0] {
            assert!(!types(&a.ingest(&at(&f, t), None)).contains(&"damage".into()));
        }
    }

    /// What the start tells of a race frame at `t`: the player `laps` done
    /// and at `place`, from `grid` on the game's grid.
    fn start_at(
        a: &mut Alerts,
        t: f64,
        phase: SessionPhase,
        laps: i32,
        place: u32,
        grid: Option<u32>,
    ) -> Vec<(EventKind, String)> {
        let mut f = at(&base(), t);
        f.session.kind = SessionKind::Race;
        f.session.phase = phase;
        let me = f.player_car_idx.unwrap();
        let c = f.cars.iter_mut().find(|c| c.idx == me).unwrap();
        c.laps_completed = Some(laps);
        c.position = Some(place);
        c.extra.grid_position = grid;
        a.ingest(&f, None)
            .into_iter()
            .filter(|(k, _)| matches!(k, EventKind::RaceStart { .. }))
            .collect()
    }

    #[test]
    fn places_won_or_lost_at_the_start_are_told_after_the_first_lap() {
        use SessionPhase::{ParadeLaps, Racing};
        // From the game's grid, though the order moved before the line.
        let mut a = Alerts::default();
        assert!(start_at(&mut a, 1.0, ParadeLaps, 0, 9, Some(8)).is_empty());
        assert!(start_at(&mut a, 2.0, Racing, 0, 7, Some(8)).is_empty());
        assert!(start_at(&mut a, 3.0, Racing, 0, 6, Some(8)).is_empty());
        assert_eq!(
            start_at(&mut a, 90.0, Racing, 1, 5, Some(8)),
            vec![(
                EventKind::RaceStart { from: 8, to: 5 },
                "start: P8 to P5 (gained 3)".to_string()
            )]
        );
        assert!(
            start_at(&mut a, 180.0, Racing, 2, 4, Some(8)).is_empty(),
            "once"
        );
        // Without one, the place at the green, not on the pace laps.
        let mut a = Alerts::default();
        start_at(&mut a, 1.0, ParadeLaps, 0, 9, None);
        start_at(&mut a, 2.0, Racing, 0, 4, None);
        start_at(&mut a, 3.0, Racing, 0, 2, None);
        assert_eq!(
            start_at(&mut a, 90.0, Racing, 1, 6, None)[0].1,
            "start: P4 to P6 (lost 2)"
        );
        let mut a = Alerts::default();
        start_at(&mut a, 2.0, Racing, 0, 4, None);
        assert_eq!(
            start_at(&mut a, 90.0, Racing, 1, 4, None)[0].0,
            EventKind::RaceStart { from: 4, to: 4 }
        );
        assert_eq!(
            start_at(
                &mut Alerts {
                    grid: Some(4),
                    ..Default::default()
                },
                9.0,
                Racing,
                1,
                4,
                None
            )[0]
            .1,
            "start: P4 to P4 (held)"
        );
    }

    #[test]
    fn no_start_to_tell_joined_late_or_out_of_a_race() {
        use SessionPhase::Racing;
        // Joined after the first lap: no grid seen, nothing told, ever.
        let mut a = Alerts::default();
        assert!(start_at(&mut a, 500.0, Racing, 5, 3, Some(8)).is_empty());
        assert!(start_at(&mut a, 600.0, Racing, 6, 3, Some(8)).is_empty());
        // Joined during the first lap with the game's grid: from it.
        let mut a = Alerts::default();
        assert!(start_at(&mut a, 30.0, Racing, 0, 3, Some(8)).is_empty());
        assert_eq!(start_at(&mut a, 90.0, Racing, 1, 3, Some(8)).len(), 1);
        // A grid or place of nought is none.
        let mut a = Alerts::default();
        start_at(&mut a, 2.0, Racing, 0, 0, Some(0));
        assert!(start_at(&mut a, 90.0, Racing, 1, 3, Some(0)).is_empty());
        let mut a = Alerts::default();
        start_at(&mut a, 2.0, Racing, 0, 3, None);
        assert!(start_at(&mut a, 90.0, Racing, 1, 0, None).is_empty());
        // Practice has no start.
        let mut a = Alerts::default();
        let mut f = base();
        f.session.kind = SessionKind::Practice;
        f.session.phase = Racing;
        let me = f.player_car_idx.unwrap();
        for (t, laps) in [(1.0, 0), (90.0, 1)] {
            let c = f.cars.iter_mut().find(|c| c.idx == me).unwrap();
            c.laps_completed = Some(laps);
            assert!(!types(&a.ingest(&at(&f, t), None)).contains(&"race_start".into()));
        }
    }

    /// What a frame at `t` with push-to-pass `on` and `left` tells.
    fn p2p_at(
        a: &mut Alerts,
        t: f64,
        kind: SessionKind,
        on: Option<bool>,
        left: Option<i32>,
    ) -> Vec<String> {
        let mut f = at(&base(), t);
        f.session.kind = kind;
        let car = &mut f.player.as_mut().unwrap().car;
        car.p2p_active = on;
        car.p2p_count = left;
        a.ingest(&f, None)
            .into_iter()
            .filter(|(k, _)| matches!(k, EventKind::PushToPass { .. }))
            .map(|(_, text)| text)
            .collect()
    }

    #[test]
    fn each_push_to_pass_used_in_a_race_is_told_once_as_it_ends() {
        use SessionKind::{Practice, Race};
        let mut a = Alerts::default();
        assert!(p2p_at(&mut a, 1.0, Race, Some(false), Some(100)).is_empty());
        // Running down while on (a boost in percent): nothing until it ends.
        for (t, left) in [(2.0, 100), (2.5, 99), (3.0, 97), (3.5, 95)] {
            assert!(p2p_at(&mut a, t, Race, Some(true), Some(left)).is_empty());
        }
        assert_eq!(
            p2p_at(&mut a, 4.0, Race, Some(false), Some(94)),
            vec!["push to pass used: 94 left"]
        );
        assert!(p2p_at(&mut a, 5.0, Race, Some(false), Some(94)).is_empty());
        // No count shown, or below nought: told without one.
        p2p_at(&mut a, 6.0, Race, Some(true), None);
        assert_eq!(
            p2p_at(&mut a, 7.0, Race, Some(false), Some(-1)),
            vec!["push to pass used"]
        );
        // On and off unknown: nothing either way.
        p2p_at(&mut a, 8.0, Race, Some(true), Some(5));
        assert!(p2p_at(&mut a, 9.0, Race, None, Some(5)).is_empty());
        assert!(p2p_at(&mut a, 10.0, Race, Some(false), Some(5)).is_empty());
        // Out of a race: nothing.
        let mut a = Alerts::default();
        p2p_at(&mut a, 1.0, Practice, Some(true), Some(9));
        assert!(p2p_at(&mut a, 2.0, Practice, Some(false), Some(8)).is_empty());
    }

    /// What a frame at `t` on lap `lap` with DRS available `on` tells.
    fn drs_at(a: &mut Alerts, t: f64, kind: SessionKind, lap: i32, on: Option<bool>) -> usize {
        let mut f = at(&base(), t);
        f.session.kind = kind;
        let me = f.player_car_idx.unwrap();
        f.cars
            .iter_mut()
            .find(|c| c.idx == me)
            .unwrap()
            .laps_completed = Some(lap);
        f.player.as_mut().unwrap().car.drs_available = on;
        a.ingest(&f, None)
            .into_iter()
            .filter(|(k, _)| matches!(k, EventKind::DrsAvailable))
            .inspect(|(_, text)| assert_eq!(text, "DRS available"))
            .count()
    }

    #[test]
    fn drs_available_in_a_race_is_told_as_it_comes_once_a_lap() {
        use SessionKind::{Practice, Race};
        let mut a = Alerts::default();
        assert_eq!(drs_at(&mut a, 1.0, Race, 2, Some(false)), 0);
        assert_eq!(drs_at(&mut a, 2.0, Race, 2, Some(true)), 1);
        assert_eq!(drs_at(&mut a, 3.0, Race, 2, Some(true)), 0, "still on");
        // Flickering at the detection point: not again this lap.
        assert_eq!(drs_at(&mut a, 4.0, Race, 2, Some(false)), 0);
        assert_eq!(drs_at(&mut a, 5.0, Race, 2, Some(true)), 0);
        // The next lap: told again, also after not knowing.
        assert_eq!(drs_at(&mut a, 6.0, Race, 3, None), 0);
        assert_eq!(drs_at(&mut a, 7.0, Race, 3, Some(true)), 1);
        // Out of a race: nothing.
        let mut a = Alerts::default();
        assert_eq!(drs_at(&mut a, 1.0, Practice, 1, Some(false)), 0);
        assert_eq!(drs_at(&mut a, 2.0, Practice, 1, Some(true)), 0);
    }

    /// What a frame at `t` on lap `lap` with the battery at `pct` tells.
    fn battery_at(
        a: &mut Alerts,
        t: f64,
        kind: SessionKind,
        lap: i32,
        pct: Option<f64>,
    ) -> Vec<String> {
        battery_events(a, t, kind, lap, pct)
            .into_iter()
            .map(|(_, text)| text)
            .collect()
    }

    fn battery_events(
        a: &mut Alerts,
        t: f64,
        kind: SessionKind,
        lap: i32,
        pct: Option<f64>,
    ) -> Vec<(EventKind, String)> {
        let mut f = at(&base(), t);
        f.session.kind = kind;
        let me = f.player_car_idx.unwrap();
        f.cars
            .iter_mut()
            .find(|c| c.idx == me)
            .unwrap()
            .laps_completed = Some(lap);
        f.player.as_mut().unwrap().car.battery_pct = pct;
        a.ingest(&f, None)
            .into_iter()
            .filter(|(k, _)| matches!(k, EventKind::Battery { .. }))
            .collect()
    }

    #[test]
    fn a_low_battery_is_told_at_the_line_once_a_level() {
        use SessionKind::{Practice, Race};
        let mut a = Alerts::default();
        let none: Vec<String> = Vec::new();
        assert_eq!(battery_at(&mut a, 1.0, Race, 1, Some(0.40)), none);
        // Under a level within the lap: not looked at.
        assert_eq!(battery_at(&mut a, 2.0, Race, 1, Some(0.05)), none);
        assert_eq!(
            battery_at(&mut a, 3.0, Race, 2, Some(0.30)),
            none,
            "over both"
        );
        assert_eq!(
            battery_at(&mut a, 4.0, Race, 3, Some(0.25)),
            none,
            "at a level"
        );
        assert_eq!(
            battery_at(&mut a, 5.0, Race, 4, Some(0.20)),
            vec!["battery 20%, 5% used last lap"]
        );
        assert_eq!(battery_at(&mut a, 6.0, Race, 5, Some(0.15)), none, "told");
        assert_eq!(
            battery_at(&mut a, 7.0, Race, 6, Some(0.09)),
            vec!["battery 9%, 6% used last lap"]
        );
        // Charged back: under 0.20 is not far enough over 0.10, 0.35 is
        // well over 0.25.
        assert_eq!(battery_at(&mut a, 8.0, Race, 7, Some(0.19)), none);
        assert_eq!(battery_at(&mut a, 9.0, Race, 8, Some(0.09)), none);
        assert_eq!(battery_at(&mut a, 10.0, Race, 9, Some(0.36)), none);
        assert_eq!(
            battery_at(&mut a, 11.0, Race, 10, Some(0.24)),
            vec!["battery 24%, 12% used last lap"]
        );
        // Both levels passed in one lap: told once, for the lower.
        let mut a = Alerts::default();
        battery_at(&mut a, 0.5, Race, 0, Some(0.60));
        battery_at(&mut a, 1.0, Race, 1, Some(0.50));
        assert_eq!(
            battery_at(&mut a, 2.0, Race, 2, Some(0.05)),
            vec!["battery 5%, 45% used last lap"]
        );
        assert_eq!(battery_at(&mut a, 3.0, Race, 3, Some(0.04)), none);
        // Gaining over the lap, or nothing known before: no use told.
        let mut a = Alerts::default();
        battery_at(&mut a, 1.0, Race, 1, None);
        assert_eq!(
            battery_at(&mut a, 2.0, Race, 2, Some(0.20)),
            vec!["battery 20%"]
        );
        let mut a = Alerts::default();
        battery_at(&mut a, 1.0, Race, 1, Some(0.15));
        battery_at(&mut a, 2.0, Race, 2, Some(0.30));
        assert_eq!(
            battery_at(&mut a, 3.0, Race, 3, Some(0.20)),
            vec!["battery 20%, 10% used last lap"]
        );
        let mut a = Alerts::default();
        battery_at(&mut a, 1.0, Race, 1, Some(0.15));
        assert_eq!(
            battery_at(&mut a, 2.0, Race, 2, Some(0.20)),
            vec!["battery 20%"],
            "gained"
        );
        // Out of a race: nothing.
        let mut a = Alerts::default();
        battery_at(&mut a, 1.0, Practice, 1, Some(0.50));
        assert_eq!(battery_at(&mut a, 2.0, Practice, 2, Some(0.05)), none);
    }

    #[test]
    fn the_battery_s_use_is_of_the_lap_just_done_and_exact_at_the_edges() {
        use SessionKind::{Practice, Race};
        let none: Vec<String> = Vec::new();
        // The event carries percent, as the text does.
        let mut a = Alerts::default();
        battery_at(&mut a, 0.5, Race, 0, Some(0.6));
        battery_at(&mut a, 1.0, Race, 1, Some(0.5));
        let got = battery_events(&mut a, 2.0, Race, 2, Some(0.25 - 0.0625));
        assert_eq!(got.len(), 1);
        match &got[0].0 {
            EventKind::Battery {
                pct,
                used_pct,
                laps_left,
            } => {
                assert_eq!(*pct, 18.75);
                assert_eq!(*used_pct, Some(31.25));
                // 0.1875 / 0.3125: 0.6 laps of it left.
                assert_eq!(*laps_left, Some(0.6));
            }
            other => panic!("{other:?}"),
        }
        // Laps not seen between: no use told.
        let mut a = Alerts::default();
        battery_at(&mut a, 0.5, Race, 0, Some(0.6));
        battery_at(&mut a, 1.0, Race, 1, Some(0.5));
        assert_eq!(
            battery_at(&mut a, 2.0, Race, 4, Some(0.2)),
            vec!["battery 20%"]
        );
        // Nothing used over the lap: no use told.
        let mut a = Alerts::default();
        battery_at(&mut a, 0.5, Practice, 0, Some(0.2));
        battery_at(&mut a, 1.0, Practice, 1, Some(0.2));
        assert_eq!(
            battery_at(&mut a, 2.0, Race, 2, Some(0.2)),
            vec!["battery 20%"]
        );
        // Charged back to exactly a level and the margin: told again.
        let mut a = Alerts::default();
        battery_at(&mut a, 0.5, Race, 0, Some(0.3));
        battery_at(&mut a, 1.0, Race, 1, Some(0.3));
        assert_eq!(battery_at(&mut a, 2.0, Race, 2, Some(0.05)).len(), 1);
        assert_eq!(battery_at(&mut a, 3.0, Race, 3, Some(0.1 + 0.1)), none);
        assert_eq!(
            battery_at(&mut a, 4.0, Race, 4, Some(0.09)),
            vec!["battery 9%, 11% used last lap"]
        );
        // Laps left are rounded down to a tenth: 0.2 / 0.1 is 2.0, and
        // 0.24 / 0.11 (2.18...) is 2.1.
        let laps = |a: &mut Alerts, t: f64, lap: i32, pct: f64| match battery_events(
            a,
            t,
            Race,
            lap,
            Some(pct),
        )
        .pop()
        .map(|e| e.0)
        {
            Some(EventKind::Battery { laps_left, .. }) => laps_left,
            other => panic!("{other:?}"),
        };
        let mut a = Alerts::default();
        battery_at(&mut a, 0.5, Race, 0, Some(0.3));
        battery_at(&mut a, 1.0, Race, 1, Some(0.3));
        assert_eq!(laps(&mut a, 2.0, 2, 0.2), Some(2.0));
        let mut a = Alerts::default();
        battery_at(&mut a, 0.5, Race, 0, Some(0.35));
        battery_at(&mut a, 1.0, Race, 1, Some(0.35));
        assert_eq!(laps(&mut a, 2.0, 2, 0.24), Some(2.1));
        let mut a = Alerts::default();
        battery_at(&mut a, 0.5, Race, 0, None);
        battery_at(&mut a, 1.0, Race, 1, None);
        assert_eq!(laps(&mut a, 2.0, 2, 0.24), None, "no use known");
    }

    #[test]
    fn traffic_is_looked_at_every_half_second_and_again_after_a_rewind() {
        let mut a = Alerts::default();
        assert!(a.wants_traffic(10.0), "never looked");
        let f = at(&base(), 10.0);
        a.ingest(&f, Some(&[]));
        assert!(!a.wants_traffic(10.0), "just looked");
        assert!(!a.wants_traffic(10.0 + TRAFFIC_EVERY_S - 0.01));
        assert!(a.wants_traffic(10.0 + TRAFFIC_EVERY_S));
        assert!(a.wants_traffic(9.99), "the race went back");
    }

    #[test]
    fn penalties_and_laps_that_will_not_count() {
        let mut a = Alerts::default();
        let mut f = base();
        f.player.as_mut().unwrap().car.penalty_s = Some(0.0);
        assert!(a.ingest(&f, None).is_empty());
        f.player.as_mut().unwrap().car.penalty_s = Some(5.0);
        let (kind, text) = only(a.ingest(&f, None));
        assert_eq!(
            kind,
            EventKind::Penalty {
                added_s: 5.0,
                total_s: 5.0
            }
        );
        assert_eq!(text, "penalty: +5s (total 5s)");
        assert!(a.ingest(&f, None).is_empty());
        // Served: no news.
        f.player.as_mut().unwrap().car.penalty_s = Some(0.0);
        assert!(a.ingest(&f, None).is_empty());
        // More on top: what was added and the total.
        f.player.as_mut().unwrap().car.penalty_s = Some(5.0);
        a.ingest(&f, None);
        f.player.as_mut().unwrap().car.penalty_s = Some(12.0);
        let (kind, _) = only(a.ingest(&f, None));
        assert_eq!(
            kind,
            EventKind::Penalty {
                added_s: 7.0,
                total_s: 12.0
            }
        );
        // A millionth of a second is not a penalty.
        f.player.as_mut().unwrap().car.penalty_s = Some(12.0 + 1e-6);
        assert!(a.ingest(&f, None).is_empty());

        let me = f.cars.iter().position(|c| c.is_player).unwrap();
        f.cars[me].extra.lap_invalidated = Some(true);
        assert!(a.ingest(&f, None).is_empty(), "invalid when first seen");
        f.cars[me].extra.lap_invalidated = Some(false);
        assert!(a.ingest(&f, None).is_empty());
        f.cars[me].extra.lap_invalidated = Some(true);
        let lap = f.cars[me].lap;
        let (kind, text) = only(a.ingest(&f, None));
        assert_eq!(kind, EventKind::LapInvalidated { lap });
        assert_eq!(
            text,
            format!("lap {} will not count (track limits)", lap.unwrap())
        );
        assert!(a.ingest(&f, None).is_empty());
    }

    #[test]
    fn tyres_too_hot_or_cold_for_a_while_are_told_once() {
        let mut a = Alerts::default();
        let mut f = base();
        f.player.as_mut().unwrap().on_track = true;
        f.player.as_mut().unwrap().speed_mps = Some(RACING_MPS);
        f.player.as_mut().unwrap().car.tyres = tyres(TYRE_HOT_C.0 + 1.0, 1.0);
        assert!(a.ingest(&at(&f, 10.0), None).is_empty());
        assert!(a.ingest(&at(&f, 12.9), None).is_empty());
        let found = a.ingest(&at(&f, 13.0), None);
        assert_eq!(types(&found), ["tyre_temp"; 4]);
        assert_eq!(
            found[0].0,
            EventKind::TyreTemp {
                corner: "lf".into(),
                temp_c: TYRE_HOT_C.0 + 1.0,
                state: "hot".into()
            }
        );
        assert_eq!(found[3].1, "tyre hot RR: 111C");
        assert!(a.ingest(&at(&f, 20.0), None).is_empty(), "once");
        // Between the two figures it stays hot; below the second it is well.
        f.player.as_mut().unwrap().car.tyres = tyres(TYRE_HOT_C.1, 1.0);
        assert!(a.ingest(&at(&f, 21.0), None).is_empty());
        f.player.as_mut().unwrap().car.tyres = tyres(TYRE_HOT_C.0 + 1.0, 1.0);
        assert!(
            a.ingest(&at(&f, 25.0), None).is_empty(),
            "still the same spell"
        );
        f.player.as_mut().unwrap().car.tyres = tyres(TYRE_HOT_C.1 - 0.1, 1.0);
        assert!(a.ingest(&at(&f, 26.0), None).is_empty());
        f.player.as_mut().unwrap().car.tyres = tyres(TYRE_HOT_C.0 + 1.0, 1.0);
        a.ingest(&at(&f, 27.0), None);
        assert_eq!(types(&a.ingest(&at(&f, 30.0), None)), ["tyre_temp"; 4]);

        // Cold only at racing speed.
        let mut a = Alerts::default();
        f.player.as_mut().unwrap().car.tyres = tyres(TYRE_COLD_C.0 - 0.1, 1.0);
        f.player.as_mut().unwrap().speed_mps = Some(RACING_MPS - 0.1);
        a.ingest(&at(&f, 0.0), None);
        assert!(
            a.ingest(&at(&f, 5.0), None).is_empty(),
            "slow: cools anyway"
        );
        f.player.as_mut().unwrap().speed_mps = Some(RACING_MPS);
        a.ingest(&at(&f, 6.0), None);
        let found = a.ingest(&at(&f, 9.0), None);
        assert_eq!(types(&found), ["tyre_temp"; 4]);
        assert!(found[0].1.starts_with("tyre cold LF"), "{}", found[0].1);
        // Not live: temperatures only change at the stops.
        let mut a = Alerts::default();
        f.player.as_mut().unwrap().car.tyres.live = false;
        a.ingest(&at(&f, 0.0), None);
        assert!(a.ingest(&at(&f, 9.0), None).is_empty());
    }

    #[test]
    fn wear_is_told_at_each_step_and_again_on_new_tyres() {
        let mut a = Alerts::default();
        let mut f = base();
        let mut step = |tread: f64| {
            f.player.as_mut().unwrap().car.tyres = tyres(80.0, tread);
            f.player.as_mut().unwrap().car.tyres.live = false;
            a.ingest(&f, None)
                .into_iter()
                .map(|(k, _)| match k {
                    EventKind::TyreWear { tread_pct, .. } => tread_pct,
                    other => panic!("{other:?}"),
                })
                .collect::<Vec<f64>>()
        };
        assert!(step(0.501).is_empty());
        assert_eq!(step(0.5), [50.0; 4]);
        assert!(step(0.31).is_empty());
        // Past two steps at once: only the one reached.
        assert_eq!(step(0.15), [15.0; 4]);
        assert!(step(0.05).is_empty());
        // New tyres.
        assert!(step(0.99).is_empty());
        assert_eq!(step(0.3), [30.0; 4]);
    }

    #[test]
    fn glowing_brakes_for_a_while() {
        let mut a = Alerts::default();
        let mut f = base();
        let mut w = Wheels::default();
        w.rr.brake_temp_c = Some(BRAKE_HOT_C.0 + 1.0);
        w.lf.brake_temp_c = Some(BRAKE_HOT_C.0);
        f.player.as_mut().unwrap().car.wheels = Some(w);
        assert!(a.ingest(&at(&f, 0.0), None).is_empty());
        let (kind, text) = only(a.ingest(&at(&f, 3.0), None));
        assert_eq!(
            kind,
            EventKind::BrakeTemp {
                corner: "rr".into(),
                temp_c: BRAKE_HOT_C.0 + 1.0
            }
        );
        assert_eq!(text, "brakes hot RR: 951C");
    }

    #[test]
    fn the_pit_window_opens_and_closes() {
        let mut a = Alerts::default();
        let mut f = base();
        let me = f.cars.iter().position(|c| c.is_player).unwrap();
        f.player.as_mut().unwrap().car.pit.window = Some(PitWindow {
            from: 5.0,
            to: 10.0,
            unit: WindowUnit::Lap,
        });
        let mut on = |lap: i32| {
            f.cars[me].lap = Some(lap);
            a.ingest(&f, None)
        };
        assert!(on(4).is_empty(), "closed when first seen: no news");
        let (kind, text) = only(on(5));
        assert_eq!(
            (kind, text.as_str()),
            (EventKind::PitWindow { open: true }, "pit window open")
        );
        assert!(on(10).is_empty());
        let (kind, text) = only(on(11));
        assert_eq!(
            (kind, text.as_str()),
            (EventKind::PitWindow { open: false }, "pit window closed")
        );
        // Open when first seen is news; in minutes too.
        let mut a = Alerts::default();
        let mut f = base();
        f.player.as_mut().unwrap().car.pit.window = Some(PitWindow {
            from: 20.0,
            to: 30.0,
            unit: WindowUnit::Minute,
        });
        assert!(a.ingest(&at(&f, 20.0 * 60.0 - 1.0), None).is_empty());
        assert_eq!(types(&a.ingest(&at(&f, 20.0 * 60.0), None)), ["pit_window"]);
        let mut b = Alerts::default();
        assert_eq!(types(&b.ingest(&at(&f, 25.0 * 60.0), None)), ["pit_window"]);
    }

    /// The mandatory stop told by a race frame at `t` on lap `lap` with
    /// this window, made or not, in the pits or not.
    fn mandatory_at(
        a: &mut Alerts,
        w: PitWindow,
        t: f64,
        lap: i32,
        done: Option<bool>,
        in_pits: bool,
    ) -> Vec<(EventKind, String)> {
        let mut f = at(&base(), t);
        f.session.kind = SessionKind::Race;
        f.session.phase = SessionPhase::Racing;
        let me = f.player_car_idx.unwrap();
        for c in &mut f.cars {
            if c.idx == me {
                c.lap = Some(lap);
                c.on_pit_road = in_pits;
            }
        }
        let pit = &mut f.player.as_mut().unwrap().car.pit;
        pit.window = Some(w);
        pit.mandatory_done = done;
        a.ingest(&f, None)
            .into_iter()
            .filter(|(k, _)| matches!(k, EventKind::MandatoryStop { .. }))
            .collect()
    }

    #[test]
    fn a_mandatory_stop_not_made_is_told_on_the_last_lap_and_when_missed() {
        let laps = PitWindow {
            from: 5.0,
            to: 10.0,
            unit: WindowUnit::Lap,
        };
        let mut a = Alerts::default();
        assert!(mandatory_at(&mut a, laps, 100.0, 4, Some(false), false).is_empty());
        assert!(mandatory_at(&mut a, laps, 200.0, 9, Some(false), false).is_empty());
        assert_eq!(
            mandatory_at(&mut a, laps, 300.0, 10, Some(false), false),
            vec![(
                EventKind::MandatoryStop {
                    kind: "closing".into(),
                    laps_left: Some(1),
                    time_left_s: None,
                },
                "mandatory stop not made: last lap of the window".to_string()
            )]
        );
        assert!(
            mandatory_at(&mut a, laps, 301.0, 10, Some(false), false).is_empty(),
            "once"
        );
        // Closed: told once it has lasted, not in the pits.
        assert!(mandatory_at(&mut a, laps, 400.0, 11, Some(false), false).is_empty());
        assert!(mandatory_at(&mut a, laps, 404.9, 11, Some(false), true).is_empty());
        assert!(mandatory_at(&mut a, laps, 405.0, 11, Some(false), false).is_empty());
        assert!(
            mandatory_at(
                &mut a,
                laps,
                405.0 + MANDATORY_MISSED_S - 0.01,
                11,
                Some(false),
                false
            )
            .is_empty()
        );
        assert_eq!(
            mandatory_at(
                &mut a,
                laps,
                405.0 + MANDATORY_MISSED_S,
                11,
                Some(false),
                false
            ),
            vec![(
                EventKind::MandatoryStop {
                    kind: "missed".into(),
                    laps_left: None,
                    time_left_s: None,
                },
                "mandatory stop missed: the window closed".to_string()
            )]
        );
        assert!(mandatory_at(&mut a, laps, 500.0, 12, Some(false), false).is_empty());

        // Made in time: nothing; in the pits on the last lap: nothing yet.
        let mut a = Alerts::default();
        assert!(mandatory_at(&mut a, laps, 300.0, 10, Some(false), true).is_empty());
        assert!(mandatory_at(&mut a, laps, 310.0, 11, Some(true), false).is_empty());
        assert!(mandatory_at(&mut a, laps, 400.0, 11, Some(true), false).is_empty());
        // Not told by the game: nothing.
        let mut a = Alerts::default();
        assert!(mandatory_at(&mut a, laps, 300.0, 10, None, false).is_empty());
        assert!(mandatory_at(&mut a, laps, 400.0, 11, None, false).is_empty());
        assert!(mandatory_at(&mut a, laps, 410.0, 11, None, false).is_empty());
        // First seen closed: nothing known of it.
        let mut a = Alerts::default();
        assert!(mandatory_at(&mut a, laps, 400.0, 11, Some(false), false).is_empty());
        assert!(mandatory_at(&mut a, laps, 410.0, 11, Some(false), false).is_empty());
    }

    #[test]
    fn a_mandatory_window_in_minutes_closes_two_minutes_ahead() {
        let mins = PitWindow {
            from: 20.0,
            to: 30.0,
            unit: WindowUnit::Minute,
        };
        let end = 30.0 * 60.0;
        let mut a = Alerts::default();
        let at = |a: &mut Alerts, t: f64| mandatory_at(a, mins, t, 12, Some(false), false);
        assert!(at(&mut a, end - MANDATORY_CLOSING_S - 0.01).is_empty());
        assert_eq!(
            at(&mut a, end - MANDATORY_CLOSING_S),
            vec![(
                EventKind::MandatoryStop {
                    kind: "closing".into(),
                    laps_left: None,
                    time_left_s: Some(MANDATORY_CLOSING_S),
                },
                "mandatory stop not made: window closes in 120s".to_string()
            )]
        );
        assert!(at(&mut a, end).is_empty());
        assert!(at(&mut a, end + 0.01).is_empty());
        assert_eq!(at(&mut a, end + 0.01 + MANDATORY_MISSED_S).len(), 1);
        // A window shorter than the warning: told as it opens, not before.
        let short = PitWindow {
            from: 29.0,
            to: 30.0,
            unit: WindowUnit::Minute,
        };
        let mut a = Alerts::default();
        assert!(mandatory_at(&mut a, short, 29.0 * 60.0 - 0.01, 12, Some(false), false).is_empty());
        assert_eq!(
            mandatory_at(&mut a, short, 29.0 * 60.0, 12, Some(false), false).len(),
            1
        );
    }

    /// The penalty calls of a frame with this penalty to serve, in the pit
    /// lane or not.
    fn serve_at(a: &mut Alerts, p: Option<vr_core::Penalty>, in_lane: bool) -> Vec<String> {
        let mut f = base();
        let me = f.player_car_idx.unwrap();
        for c in &mut f.cars {
            c.on_pit_road = c.idx == me && in_lane;
        }
        f.player.as_mut().unwrap().car.pit.penalty = p;
        a.ingest(&f, None)
            .into_iter()
            .filter_map(|(k, text)| match k {
                EventKind::PenaltyToServe { .. } => Some(text),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_penalty_to_serve_is_told_given_on_its_last_lap_and_served() {
        use vr_core::{Penalty, PenaltyKind};
        let dt = |laps_left: Option<i32>| Penalty {
            kind: PenaltyKind::DriveThrough,
            count: 1,
            seconds: None,
            laps_left,
        };
        let mut a = Alerts::default();
        assert!(serve_at(&mut a, None, false).is_empty());
        assert_eq!(
            serve_at(&mut a, Some(dt(Some(3))), false),
            ["penalty to serve: drive through, 3 lap(s) left to serve it"]
        );
        assert!(serve_at(&mut a, Some(dt(Some(2))), false).is_empty());
        assert_eq!(
            serve_at(&mut a, Some(dt(Some(1))), false),
            ["penalty to serve: drive through, this is the last lap to serve it"]
        );
        assert!(
            serve_at(&mut a, Some(dt(Some(1))), false).is_empty(),
            "once"
        );
        assert!(serve_at(&mut a, Some(dt(Some(1))), true).is_empty());
        assert_eq!(
            serve_at(&mut a, None, false),
            ["penalty served: drive through"]
        );
        // A stop and go of ten seconds, twice, then one less: no news; gone
        // without the pit lane: cleared. The JSON as `vr events` gives it.
        let sg = |count| Penalty {
            kind: PenaltyKind::StopGo,
            count,
            seconds: Some(10.0),
            laps_left: None,
        };
        let mut a = Alerts::default();
        let mut f = base();
        f.player.as_mut().unwrap().car.pit.penalty = Some(sg(2));
        let (kind, text) = only(a.ingest(&f, None));
        assert_eq!(text, "penalty to serve: stop go 10s x2");
        assert_eq!(
            serde_json::to_value(&kind).unwrap(),
            serde_json::json!({
                "type": "penalty_to_serve",
                "kind": "stop_go",
                "state": "new",
                "count": 2,
                "seconds": 10.0
            })
        );
        assert!(serve_at(&mut a, Some(sg(1)), false).is_empty());
        assert_eq!(
            serve_at(&mut a, Some(sg(2)), false),
            ["penalty to serve: stop go 10s x2"]
        );
        assert_eq!(serve_at(&mut a, None, false), ["penalty cleared: stop go"]);
        // Another kind is news; in the lane as it goes, served.
        assert_eq!(serve_at(&mut a, Some(dt(None)), false).len(), 1);
        assert_eq!(
            serve_at(&mut a, Some(sg(1)), false),
            ["penalty to serve: stop go 10s"]
        );
        assert_eq!(serve_at(&mut a, None, true), ["penalty served: stop go"]);
        // Given in the lane: the last lap is not told there.
        let mut a = Alerts::default();
        assert_eq!(serve_at(&mut a, Some(dt(Some(1))), true).len(), 1);
        assert!(serve_at(&mut a, Some(dt(Some(1))), true).is_empty());
    }

    /// The pace order told by a frame at `t`, pacing or not, with these
    /// (line, row) of the first cars in the list, the player among them.
    fn pace_at(a: &mut Alerts, t: f64, pacing: bool, places: &[(i32, i32)]) -> Vec<EventKind> {
        let mut f = at(&base(), t);
        f.session.phase = if pacing {
            SessionPhase::ParadeLaps
        } else {
            SessionPhase::Racing
        };
        for (c, place) in f
            .cars
            .iter_mut()
            .zip(places.iter().map(Some).chain(std::iter::repeat(None)))
        {
            c.extra.pace_line = place.map(|p| p.0);
            c.extra.pace_row = place.map(|p| p.1);
        }
        a.ingest(&f, None)
            .into_iter()
            .filter(|(k, _)| matches!(k, EventKind::PaceOrder { .. }))
            .map(|(k, _)| k)
            .collect()
    }

    #[test]
    fn the_place_behind_the_pace_car_is_told_when_it_changes_and_holds() {
        let f = base();
        let me = f.cars.iter().position(|c| c.is_player).unwrap();
        let other = (me + 1) % f.cars.len();
        let (other_idx, other_number) = (f.cars[other].idx, f.cars[other].number.clone());
        // The player behind `other` in line 2 of 2.
        let mut places = vec![(1, 1); f.cars.len()];
        places[me] = (2, 3);
        places[other] = (2, 2);
        let mut a = Alerts::default();
        assert!(pace_at(&mut a, 10.0, true, &places).is_empty());
        assert!(pace_at(&mut a, 10.0 + PACE_HOLD_S - 0.01, true, &places).is_empty());
        let told = pace_at(&mut a, 10.0 + PACE_HOLD_S, true, &places);
        assert_eq!(
            told,
            [EventKind::PaceOrder {
                line: 2,
                row: 3,
                lines: 2,
                car_idx: Some(other_idx),
                number: Some(other_number),
                driver: Some(f.cars[other].driver.clone()),
            }]
        );
        assert!(pace_at(&mut a, 20.0, true, &places).is_empty(), "the same");
        // Moved up to the front of the line for a moment: not told.
        let mut front = places.clone();
        front[me] = (2, 1);
        front[other] = (1, 1);
        assert!(pace_at(&mut a, 21.0, true, &front).is_empty());
        assert!(pace_at(&mut a, 22.0, true, &places).is_empty());
        // For good: behind the pace car.
        assert!(pace_at(&mut a, 30.0, true, &front).is_empty());
        let told = pace_at(&mut a, 32.0, true, &front);
        assert!(
            matches!(
                told[..],
                [EventKind::PaceOrder {
                    line: 2,
                    row: 1,
                    car_idx: None,
                    ..
                }]
            ),
            "{told:?}"
        );
        // Green: nothing; the next caution tells the same place again.
        assert!(pace_at(&mut a, 40.0, false, &front).is_empty());
        assert!(pace_at(&mut a, 50.0, true, &front).is_empty());
        assert_eq!(pace_at(&mut a, 52.0, true, &front).len(), 1);
        // No lines from the game: nothing.
        let mut a = Alerts::default();
        assert!(pace_at(&mut a, 10.0, true, &[]).is_empty());
        assert!(pace_at(&mut a, 20.0, true, &[]).is_empty());
    }

    #[test]
    fn the_track_warming_by_a_few_degrees() {
        let mut a = Alerts::default();
        let mut f = base();
        let mut track = |c: f64| {
            f.weather = Some(vr_core::Weather {
                track_temp_c: Some(c),
                ..Default::default()
            });
            a.ingest(&f, None)
        };
        assert!(track(30.0).is_empty());
        assert!(track(32.9).is_empty());
        let (kind, text) = only(track(33.0));
        assert_eq!(
            kind,
            EventKind::TrackTemp {
                from_c: 30.0,
                to_c: 33.0
            }
        );
        assert_eq!(text, "track temperature 30C -> 33C");
        assert!(track(30.1).is_empty(), "from the last told");
        assert_eq!(types(&track(30.0)), ["track_temp"]);
    }

    #[test]
    fn how_much_of_the_race_is_left() {
        let mut a = Alerts::default();
        let mut f = base();
        f.session.kind = SessionKind::Race;
        f.session.phase = SessionPhase::Racing;
        f.session.time_total_s = Some(3600.0);
        let mut left = |s: f64| {
            f.session.time_remaining_s = Some(s);
            a.ingest(&f, None)
                .into_iter()
                .map(|(_, t)| t)
                .collect::<Vec<_>>()
        };
        assert!(left(1800.1).is_empty());
        assert_eq!(left(1800.0), ["race: half time"]);
        assert!(left(1700.0).is_empty());
        assert_eq!(left(600.0), ["race: 10 minutes left"]);
        // Two marks at once: the latest.
        assert_eq!(left(119.0), ["race: 2 minutes left"]);
        assert!(left(60.0).is_empty());

        let mut a = Alerts::default();
        let mut f = base();
        f.session.kind = SessionKind::Race;
        f.session.phase = SessionPhase::Racing;
        f.session.laps_total = Some(20);
        let mut laps = |n: i32| {
            f.session.laps_remaining = Some(n);
            a.ingest(&f, None)
        };
        assert!(laps(11).is_empty());
        let (kind, _) = only(laps(10));
        assert_eq!(
            kind,
            EventKind::RaceProgress {
                label: "half distance".into(),
                time_left_s: None,
                laps_left: Some(10)
            }
        );
        assert_eq!(types(&laps(5)), ["race_progress"]);
        assert_eq!(types(&laps(2)), ["race_progress"]);
        // Not in practice.
        let mut a = Alerts::default();
        let mut f = base();
        f.session.kind = SessionKind::Practice;
        f.session.laps_remaining = Some(1);
        f.session.laps_total = Some(20);
        assert!(a.ingest(&f, None).is_empty());
    }

    #[test]
    fn the_clock_out_of_a_race_allows_one_more_lap_or_this_is_the_last() {
        let mut f = base();
        f.session.kind = SessionKind::Qualify;
        let idx = f.player_car().unwrap().idx;
        let set = |f: &mut Frame, laps: i32, left: f64, best: Option<f64>, last: Option<f64>| {
            f.session.time_remaining_s = Some(left);
            let c = f.cars.iter_mut().find(|c| c.idx == idx).unwrap();
            c.laps_completed = Some(laps);
            c.best_lap_s = best;
            c.last_lap_s = last;
            c.on_pit_road = false;
        };
        let mut a = Alerts::default();
        let mut run = |f: &Frame| a.ingest(f, None);
        set(&mut f, 3, 500.0, Some(90.0), Some(91.0));
        assert!(run(&f).is_empty(), "the first frame only sets the count");
        // Two laps exactly: nothing yet.
        set(&mut f, 4, 182.0, Some(90.0), Some(91.0));
        assert!(run(&f).is_empty());
        // Not at the line: nothing.
        set(&mut f, 4, 181.9, Some(90.0), Some(91.0));
        assert!(run(&f).is_empty());
        // Just under two laps of the slower of best and last: one more.
        set(&mut f, 5, 181.9, Some(90.0), Some(91.0));
        assert_eq!(
            only(run(&f)).0,
            EventKind::SessionClock {
                kind: "one_more".into(),
                time_left_s: 181.9,
                lap_s: 91.0
            }
        );
        // A lap exactly: still one more after it; under: the last.
        set(&mut f, 6, 90.0, Some(90.0), None);
        assert!(
            matches!(only(run(&f)).0, EventKind::SessionClock { ref kind, .. } if kind == "one_more")
        );
        set(&mut f, 7, 89.9, Some(90.0), None);
        assert!(
            matches!(only(run(&f)).0, EventKind::SessionClock { ref kind, .. } if kind == "last_lap")
        );
        // Slower now than the best: the last lap's pace decides.
        set(&mut f, 8, 95.0, Some(90.0), Some(110.0));
        assert!(
            matches!(only(run(&f)).0, EventKind::SessionClock { ref kind, lap_s, .. } if kind == "last_lap" && lap_s == 110.0)
        );
        // Without a best (nought is none), the last lap's time.
        set(&mut f, 9, 100.0, Some(0.0), Some(101.0));
        assert!(matches!(only(run(&f)).0, EventKind::SessionClock { lap_s, .. } if lap_s == 101.0));
        // No time at all, the clock run out, or in the pits: nothing.
        set(&mut f, 10, 50.0, None, None);
        assert!(run(&f).is_empty());
        set(&mut f, 10, 50.0, Some(0.0), Some(-1.0));
        assert!(run(&f).is_empty(), "same lap: not at the line");
        for (laps, best, last) in [(11, Some(0.0), Some(-1.0)), (12, Some(-1.0), None)] {
            set(&mut f, laps, 0.5, best, last);
            assert!(run(&f).is_empty(), "no time is no lap: {best:?} {last:?}");
        }
        set(&mut f, 13, 0.0, Some(90.0), None);
        assert!(run(&f).is_empty());
        set(&mut f, 14, 50.0, Some(90.0), None);
        f.cars
            .iter_mut()
            .find(|c| c.idx == idx)
            .unwrap()
            .on_pit_road = true;
        assert!(run(&f).is_empty());
        // In a race the race's own marks are told instead.
        let mut f = base();
        f.session.kind = SessionKind::Race;
        f.session.phase = SessionPhase::Checkered;
        let mut a = Alerts::default();
        set(&mut f, 6, 500.0, Some(90.0), None);
        a.ingest(&f, None);
        set(&mut f, 7, 50.0, Some(90.0), None);
        assert!(a.ingest(&f, None).is_empty());
    }

    fn near(f: &Frame, i: usize, rel_s: f64, same_class: bool, lap_diff: i32) -> RelativeCar {
        let c = &f.cars[i];
        RelativeCar {
            car: CarRef {
                idx: c.idx,
                number: c.number.clone(),
                driver: c.driver.clone(),
                class_name: c.class_name.clone(),
                position: c.position,
                class_position: c.class_position,
            },
            rel_s,
            same_class,
            lap_diff,
        }
    }

    #[test]
    fn cars_to_let_by_and_to_pass() {
        let mut a = Alerts::default();
        let mut f = base();
        let me = f.cars.iter().position(|c| c.is_player).unwrap();
        let other = (me + 1) % f.cars.len();
        let third = (me + 2) % f.cars.len();
        f.cars[other].on_pit_road = false;
        let lapped = near(&f, other, -TRAFFIC_S, true, 1);
        assert!(a.wants_traffic(10.0));
        let (kind, text) = only(a.ingest(&at(&f, 10.0), Some(std::slice::from_ref(&lapped))));
        assert_eq!(
            kind,
            EventKind::Traffic {
                car_idx: f.cars[other].idx,
                number: f.cars[other].number.clone(),
                driver: f.cars[other].driver.clone(),
                kind: "being_lapped".into(),
                gap_s: TRAFFIC_S,
                battling: false,
            }
        );
        assert!(text.starts_with("blue: leader-lap car #"), "{text}");
        assert!(!a.wants_traffic(10.4));
        assert!(a.wants_traffic(10.5));
        // The same car again only after a while.
        assert!(
            a.ingest(&at(&f, 69.9), Some(std::slice::from_ref(&lapped)))
                .is_empty()
        );
        assert_eq!(
            types(&a.ingest(&at(&f, 70.0), Some(&[lapped]))),
            ["traffic"]
        );

        let ahead = near(&f, third, TRAFFIC_S, true, -1);
        let (kind, _) = only(a.ingest(&at(&f, 80.0), Some(&[ahead])));
        assert!(matches!(kind, EventKind::Traffic { ref kind, .. } if kind == "lapping"));
        // Too far, or the same lap: nothing.
        let mut b = Alerts::default();
        let far = near(&f, other, -(TRAFFIC_S + 0.1), true, 1);
        let same = near(&f, third, -0.5, true, 0);
        assert!(b.ingest(&f, Some(&[far, same])).is_empty());

        // A faster class from further back; a slower one is no news.
        let mut c = Alerts::default();
        f.cars[other].class_name = Some("GTP".into());
        f.cars[other].best_lap_s = Some(80.0);
        f.cars[me].best_lap_s = Some(90.0);
        let fast = near(&f, other, -FASTER_CLASS_S, false, 0);
        let found = c.ingest(&f, Some(&[fast]));
        let traffic: Vec<_> = found
            .into_iter()
            .filter(|(k, _)| matches!(k, EventKind::Traffic { .. }))
            .collect();
        let (kind, text) = only(traffic);
        assert!(matches!(kind, EventKind::Traffic { ref kind, .. } if kind == "faster_class"));
        assert!(text.contains("(GTP) 3.0s"), "{text}");
        let mut d = Alerts::default();
        f.cars[other].best_lap_s = Some(95.0);
        let slow = near(&f, other, -1.0, false, 0);
        assert!(
            d.ingest(&f, Some(&[slow]))
                .iter()
                .all(|(k, _)| !matches!(k, EventKind::Traffic { .. }))
        );
        // A slower class ahead, alone or fighting its own class.
        let fourth = (me + 3) % f.cars.len();
        f.cars[third].class_name = Some("GT4".into());
        f.cars[third].best_lap_s = Some(100.0);
        f.cars[fourth].class_name = Some("GT4".into());
        f.cars[fourth].on_pit_road = false;
        f.cars[third].on_pit_road = false;
        let ahead = near(&f, third, SLOWER_CLASS_S, false, 0);
        let mut g = Alerts::default();
        let (kind, text) = only(g.ingest(&f, Some(std::slice::from_ref(&ahead))));
        assert_eq!(
            kind,
            EventKind::Traffic {
                car_idx: f.cars[third].idx,
                number: f.cars[third].number.clone(),
                driver: f.cars[third].driver.clone(),
                kind: "slower_class".into(),
                gap_s: SLOWER_CLASS_S,
                battling: false,
            }
        );
        assert!(text.ends_with("(GT4) 3.0s"), "{text}");
        let fight = near(&f, fourth, SLOWER_CLASS_S + BATTLE_S, false, 0);
        let mut g = Alerts::default();
        let (kind, text) = only(g.ingest(&f, Some(&[ahead.clone(), fight.clone()])));
        assert!(
            matches!(kind, EventKind::Traffic { battling: true, .. }),
            "{kind:?}"
        );
        assert!(text.ends_with("(GT4) 3.0s, battling"), "{text}");
        // Just too far apart, or the other in the pits: not a fight.
        let apart = near(&f, fourth, SLOWER_CLASS_S + BATTLE_S + 0.01, false, 0);
        let mut g = Alerts::default();
        let found = g.ingest(&f, Some(&[ahead.clone(), apart]));
        assert!(matches!(
            found[0].0,
            EventKind::Traffic {
                battling: false,
                ..
            }
        ));
        f.cars[fourth].on_pit_road = true;
        let mut g = Alerts::default();
        let found = g.ingest(&f, Some(&[ahead.clone(), fight]));
        assert!(matches!(
            found[0].0,
            EventKind::Traffic {
                battling: false,
                ..
            }
        ));
        // Too far ahead: not yet.
        let mut g = Alerts::default();
        assert!(
            g.ingest(
                &f,
                Some(&[near(&f, third, SLOWER_CLASS_S + 0.01, false, 0)])
            )
            .is_empty()
        );
        f.cars[third].class_name = Some("GT3".into());
        f.cars[fourth].class_name = Some("GT3".into());
        // A car in the pits is not traffic.
        let mut e = Alerts::default();
        f.cars[third].on_pit_road = true;
        assert!(
            e.ingest(&f, Some(&[near(&f, third, -0.5, true, 1)]))
                .is_empty()
        );
    }

    #[test]
    fn cold_tyres_and_hot_brakes_at_their_exact_figures() {
        let mut f = base();
        f.player.as_mut().unwrap().on_track = true;
        f.player.as_mut().unwrap().speed_mps = Some(RACING_MPS);
        let mut a = Alerts::default();
        let mut temp = |c: f64, t: f64| {
            f.player.as_mut().unwrap().car.tyres = tyres(c, 1.0);
            a.ingest(&at(&f, t), None).len()
        };
        // At the hot figure exactly: not hot.
        temp(TYRE_HOT_C.0, 0.0);
        assert_eq!(temp(TYRE_HOT_C.0, 4.0), 0);
        temp(TYRE_HOT_C.0 + 1.0, 5.0);
        assert_eq!(temp(TYRE_HOT_C.0 + 1.0, 8.0), 4);
        // At the well figure exactly still hot: no second call.
        temp(TYRE_HOT_C.1, 9.0);
        temp(TYRE_HOT_C.0 + 1.0, 10.0);
        assert_eq!(temp(TYRE_HOT_C.0 + 1.0, 14.0), 0);
        // Just below, well: hot again is told again.
        temp(TYRE_HOT_C.1 - 0.1, 15.0);
        temp(TYRE_HOT_C.0 + 1.0, 16.0);
        assert_eq!(temp(TYRE_HOT_C.0 + 1.0, 19.0), 4);
        let mut a = Alerts::default();
        let mut temp = |c: f64, t: f64| {
            f.player.as_mut().unwrap().car.tyres = tyres(c, 1.0);
            a.ingest(&at(&f, t), None).len()
        };
        // At the cold figure exactly: not cold.
        temp(TYRE_COLD_C.0, 0.0);
        assert_eq!(temp(TYRE_COLD_C.0, 5.0), 0);
        temp(TYRE_COLD_C.0 - 0.1, 6.0);
        assert_eq!(temp(TYRE_COLD_C.0 - 0.1, 9.0), 4);
        // At the well figure exactly it is still cold: no second call.
        temp(TYRE_COLD_C.1, 10.0);
        temp(TYRE_COLD_C.0 - 0.1, 11.0);
        assert_eq!(temp(TYRE_COLD_C.0 - 0.1, 15.0), 0);
        // Just above, well: cold again is told again.
        temp(TYRE_COLD_C.1 + 0.1, 16.0);
        temp(TYRE_COLD_C.0 - 0.1, 17.0);
        assert_eq!(temp(TYRE_COLD_C.0 - 0.1, 20.0), 4);

        let mut a = Alerts::default();
        f.player.as_mut().unwrap().car.tyres = tyres(80.0, 1.0);
        let mut brake = |c: f64, t: f64| {
            let mut w = Wheels::default();
            w.rr.brake_temp_c = Some(c);
            f.player.as_mut().unwrap().car.wheels = Some(w);
            a.ingest(&at(&f, t), None).len()
        };
        brake(BRAKE_HOT_C.0 + 1.0, 0.0);
        assert_eq!(brake(BRAKE_HOT_C.0 + 1.0, 3.0), 1);
        // At the well figure exactly still hot.
        brake(BRAKE_HOT_C.1, 4.0);
        brake(BRAKE_HOT_C.0 + 1.0, 5.0);
        assert_eq!(brake(BRAKE_HOT_C.0 + 1.0, 9.0), 0);
        brake(BRAKE_HOT_C.1 - 0.1, 10.0);
        brake(BRAKE_HOT_C.0 + 1.0, 11.0);
        assert_eq!(brake(BRAKE_HOT_C.0 + 1.0, 14.0), 1);
    }

    #[test]
    fn new_tyres_are_more_than_ten_points_of_tread_more() {
        let mut a = Alerts::default();
        let mut f = base();
        let mut step = |tread: f64| {
            f.player.as_mut().unwrap().car.tyres = tyres(80.0, tread);
            f.player.as_mut().unwrap().car.tyres.live = false;
            a.ingest(&f, None)
                .into_iter()
                .map(|(k, _)| match k {
                    EventKind::TyreWear { tread_pct, .. } => (tread_pct * 10.0).round() / 10.0,
                    other => panic!("{other:?}"),
                })
                .collect::<Vec<f64>>()
        };
        assert_eq!(step(0.15), [15.0; 4]);
        // Ten points more exactly: the same tyres, nothing told, then or again.
        assert!(step(0.25).is_empty());
        assert!(step(0.25).is_empty());
        // More: new tyres, their first step reached is told.
        assert_eq!(step(0.351), [35.1; 4]);
    }

    #[test]
    fn a_clock_or_count_at_nought_says_nothing_of_the_race() {
        let race = || {
            let mut f = base();
            f.session.kind = SessionKind::Race;
            f.session.phase = SessionPhase::Racing;
            f
        };
        // Nothing left on the clock and no laps: nothing.
        let mut f = race();
        f.session.time_remaining_s = Some(0.0);
        f.session.time_total_s = Some(3600.0);
        f.session.laps_remaining = Some(0);
        f.session.laps_total = Some(20);
        assert!(Alerts::default().ingest(&f, None).is_empty());
        // No clock: the laps tell, and no time is given.
        f.session.laps_remaining = Some(4);
        assert_eq!(
            only(Alerts::default().ingest(&f, None)).0,
            EventKind::RaceProgress {
                label: "5 laps left".into(),
                time_left_s: None,
                laps_left: Some(4)
            }
        );
        // A clock without laps: no laps are given.
        let mut f = race();
        f.session.time_remaining_s = Some(100.0);
        f.session.laps_remaining = Some(0);
        assert_eq!(
            only(Alerts::default().ingest(&f, None)).0,
            EventKind::RaceProgress {
                label: "2 minutes left".into(),
                time_left_s: Some(100.0),
                laps_left: None
            }
        );
    }

    #[test]
    fn traffic_at_its_edges() {
        let mut f = base();
        let me = f.cars.iter().position(|c| c.is_player).unwrap();
        let other = (me + 1) % f.cars.len();
        for c in &mut f.cars {
            c.on_pit_road = false;
        }
        let kinds = |f: &Frame, r: RelativeCar| -> Vec<String> {
            Alerts::default()
                .ingest(f, Some(&[r]))
                .into_iter()
                .filter_map(|(k, _)| match k {
                    EventKind::Traffic { kind, .. } => Some(kind),
                    _ => None,
                })
                .collect()
        };
        // Level on track is not behind: a car a lap down there is to pass.
        assert_eq!(kinds(&f, near(&f, other, 0.0, true, -1)), ["lapping"]);
        // Ahead on the same lap, or on the lap ahead: not to pass.
        assert!(kinds(&f, near(&f, other, 0.5, true, 0)).is_empty());
        assert!(kinds(&f, near(&f, other, 0.5, true, 1)).is_empty());
        // Another class as fast as ours is no faster class.
        f.cars[other].class_name = Some("GTP".into());
        f.cars[other].best_lap_s = Some(90.0);
        f.cars[me].best_lap_s = Some(90.0);
        assert!(kinds(&f, near(&f, other, -1.0, false, 0)).is_empty());
        // A best of nought is no time: theirs is the slower one set.
        let third = (me + 2) % f.cars.len();
        f.cars[third].class_name = Some("GTP".into());
        f.cars[third].best_lap_s = Some(0.0);
        f.cars[other].best_lap_s = Some(95.0);
        assert!(kinds(&f, near(&f, other, -1.0, false, 0)).is_empty());
    }
}
