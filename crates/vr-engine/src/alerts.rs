//! What a race engineer calls without being asked, besides flags, places and
//! stops: the fastest lap of the class, a penalty, a lap that will not count,
//! tyres or brakes too hot or too cold, worn tyres, the pit window, traffic
//! (being lapped, lapping, a faster class), the track warming or cooling,
//! how much of the race is left, out of a race how many laps the clock
//! still allows, speeding in the pit lane, and water or oil running hotter
//! than the car's usual where the game has no warning light for it, and the
//! places won or lost at the start, and the push-to-pass left after each use.

use std::collections::{HashMap, HashSet};

use vr_core::{Frame, SessionKind, SessionPhase, Warning, WindowUnit};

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

/// The car's usual water and oil temperatures are learnt from this many
/// samples, one a second at racing speed.
pub const ENGINE_USUAL_SAMPLES: u32 = 60;
/// Hotter than its usual by this much is too hot, and well again within the
/// second figure.
pub const ENGINE_HOT_OVER_C: (f64, f64) = (15.0, 10.0);

const CORNERS: [&str; 4] = ["lf", "rf", "lr", "rr"];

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
    invalid: Option<bool>,
    hot: [Spell; 4],
    cold: [Spell; 4],
    brakes: [Spell; 4],
    /// Tread left at the last frame, and the steps said on this set.
    tread: [Option<f64>; 4],
    worn: [usize; 4],
    in_window: Option<bool>,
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
        self.tyres_and_brakes(f, &mut out);
        self.pit_window(f, &mut out);
        self.track(f, &mut out);
        self.progress(f, &mut out);
        self.clock(f, &mut out);
        self.pit_speed(f, &mut out);
        self.engine(f, &mut out);
        self.start(f, &mut out);
        self.push_to_pass(f, &mut out);
        self.drs(f, &mut out);
        self.battery(f, &mut out);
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
        let text = match used {
            Some(u) => format!("battery {pct:.0}%, {:.0}% used last lap", u * 100.0),
            None => format!("battery {pct:.0}%"),
        };
        out.push((
            EventKind::Battery {
                pct,
                used_pct: used.map(|u| u * 100.0),
            },
            text,
        ));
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
            let faster_class = !r.same_class
                && behind
                && gap <= FASTER_CLASS_S
                && match (best(&car.class_name), mine.as_ref().and_then(best)) {
                    (Some(theirs), Some(ours)) => theirs < ours,
                    _ => false,
                };
            let kind = if faster_class {
                "faster_class"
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
                },
                what,
            ));
        }
    }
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
            EventKind::Battery { pct, used_pct } => {
                assert_eq!(*pct, 18.75);
                assert_eq!(*used_pct, Some(31.25));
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
