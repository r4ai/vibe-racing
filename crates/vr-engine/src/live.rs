//! What changes from moment to moment, as one flat set of numbers: for rules
//! that are checked many times a second.

use std::collections::{BTreeMap, HashMap, VecDeque};

use serde::{Deserialize, Serialize};
use vr_core::{Flag, Frame, SessionKind, SessionPhase, TrackSurface};

use crate::RaceState;
use crate::api::{ApiError, ApiResult};
use crate::report::Meta;
use crate::state::is_multi_class;

/// The values and what they mean. Switches are 0 or 1.
pub const LIVE_KEYS: &[(&str, &str)] = &[
    ("speed", "km/h"),
    ("throttle", "0-100"),
    ("brake", "0-100"),
    ("steer", "degrees, positive to the left"),
    ("lat_g", "g, positive to the left"),
    ("long_g", "g, negative when braking"),
    ("gear", "-1 reverse, 0 neutral"),
    ("rpm", ""),
    ("abs", "ABS at work, 0/1"),
    ("tc", "traction control at work, 0/1"),
    ("lap", "lap the car is on"),
    ("lap_pct", "progress around the lap, 0-100"),
    ("lap_m", "metres from the line"),
    ("lap_time", "seconds into the lap"),
    ("last_lap", "s"),
    ("best_lap", "s"),
    (
        "delta_best",
        "s against the own best lap, negative is faster",
    ),
    ("position", "in class"),
    ("cars", "in class"),
    (
        "laps_left",
        "laps to the flag, the rest of this one included",
    ),
    ("time_left", "s"),
    ("session_time", "s"),
    ("gap_ahead", "s to the car one place ahead"),
    ("gap_behind", "s to the car one place behind"),
    ("trend_ahead", "s per lap, negative: closing in"),
    ("trend_behind", "s per lap, negative: being caught"),
    ("near_ahead", "s to the next car on track, any class or lap"),
    (
        "near_behind",
        "s to the car behind on track, any class or lap",
    ),
    (
        "lapping_behind",
        "s to a car behind on track that is laps ahead",
    ),
    ("near_ahead_m", "m along the track to the next car ahead"),
    ("near_behind_m", "m along the track to the next car behind"),
    ("alongside", "a car beside, 0/1"),
    ("left", "cars beside on the left, 0-2"),
    ("right", "cars beside on the right, 0-2"),
    ("live_position", "in class, as the cars run on track now"),
    ("gap_leader", "s to the leader of the class"),
    ("leader_lap", "s, last lap of the leader of the class"),
    ("ahead_lap", "s, last lap of the car one place ahead"),
    ("fuel", "litres"),
    ("fuel_laps", "laps of fuel"),
    ("fuel_spare", "litres left at the flag, negative: short"),
    ("stops", "pit stops made"),
    ("tyre_age", "laps"),
    ("stop_in", "laps to the planned stop, 0: end of this lap"),
    (
        "pit_entry",
        "where pit road begins, 0-100 of the lap, once a car entered it",
    ),
    ("to_pit", "part of the lap to the pit entry, 0-100"),
    ("on_pit", "on pit road, 0/1"),
    ("in_stall", "0/1"),
    (
        "to_stall",
        "m along pit road to the pit box, negative up to 100 m past it",
    ),
    (
        "stopped_ahead_m",
        "m along the track to the nearest car standing ahead",
    ),
    ("on_track", "in the car, 0/1"),
    ("off_track", "0/1"),
    ("incidents", "points"),
    ("incident_limit", "points at which the driver is out"),
    ("rating_change", "rating if the race ended now, an estimate"),
    ("ffb", "force on the steering, 0-100: 100 clips"),
    ("water", "degrees C"),
    ("oil", "degrees C"),
    ("track_temp", "degrees C"),
    ("rain", "0-100"),
    ("p2p", "push-to-pass left"),
    ("drs", "DRS open, 0/1"),
    ("drs_available", "DRS may be opened, 0/1"),
    ("damage", "the worst damaged part, 0-100"),
    ("lap_invalid", "this lap will not count, 0/1"),
    ("yellow", "local or full course, 0/1"),
    ("caution", "full course, 0/1"),
    ("blue", "0/1"),
    ("white", "last lap, 0/1"),
    ("racing", "a race under way, 0/1"),
    ("chequered", "the chequered flag is out, 0/1"),
    ("start_lights", "0 none, 1 ready, 2 set, 3 go"),
    (
        "rival_gap",
        "s the rival (vr rival) is ahead, negative: behind; races only",
    ),
    (
        "rival_laps",
        "whole laps between the player and the rival; races only",
    ),
    (
        "rival_trend",
        "s/lap the gap to the rival changes, negative: shrinking",
    ),
    ("rival_position", "of the rival, in class"),
    ("rival_pit", "the rival on pit road, 0/1"),
    ("rival_last_lap", "s, last lap of the rival"),
    (
        "rival_lap_delta",
        "s, the rival's last lap minus the player's",
    ),
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveReport {
    pub meta: Meta,
    /// Only what is known at the moment.
    pub values: BTreeMap<String, f64>,
}

/// Cars further away on track are not near.
const NEAR_S: f64 = 30.0;
const G: f64 = 9.806_65;

pub(crate) fn live(state: &RaceState) -> LiveReport {
    LiveReport {
        meta: state.meta(),
        values: state
            .frame()
            .map(|f| values(state, f))
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, v)| v.is_finite())
            .map(|(k, v)| (k.to_string(), round3(v)))
            .collect(),
    }
}

/// How often the live values are kept, per second of session time.
pub const HISTORY_HZ: f64 = 20.0;
/// How far back they are kept, in seconds of session time.
pub const HISTORY_S: f64 = 120.0;
/// What is answered when not asked for how long.
pub const HISTORY_DEFAULT_S: f64 = 10.0;

/// The live values of the last minutes, a row every 1/20 s of session time:
/// what just happened, before it is written to disk.
#[derive(Debug, Clone, Default)]
pub(crate) struct LiveHistory {
    keys: Vec<&'static str>,
    index: HashMap<&'static str, usize>,
    /// Session time and a value per key (NaN: not known then).
    rows: VecDeque<(f64, Vec<f64>)>,
}

impl LiveHistory {
    /// The values of `state`'s moment as a row in the order of the keys.
    fn row(&mut self, state: &RaceState, f: &Frame) -> Vec<f64> {
        let mut row = vec![f64::NAN; self.keys.len()];
        for (k, v) in values(state, f) {
            let i = *self.index.entry(k).or_insert_with(|| {
                self.keys.push(k);
                self.keys.len() - 1
            });
            if i >= row.len() {
                row.resize(i + 1, f64::NAN);
            }
            row[i] = v;
        }
        row
    }

    /// Keeps the values at `t` if 1/20 s has passed; a jump back in time (a
    /// new session, a restart) starts over.
    pub(crate) fn sample(&mut self, state: &RaceState) {
        let Some(f) = state.frame() else {
            return;
        };
        let t = f.session.time_s;
        if let Some((last, _)) = self.rows.back() {
            if t < *last {
                self.rows.clear();
            } else if t - last < 1.0 / HISTORY_HZ - 1e-9 {
                return;
            }
        }
        let row = self.row(state, f);
        self.rows.push_back((t, row));
        while self.rows.front().is_some_and(|(t0, _)| t - t0 > HISTORY_S) {
            self.rows.pop_front();
        }
    }

    pub(crate) fn clear(&mut self) {
        self.rows.clear();
    }

    /// The rows kept over the last seconds, the newest always the moment of
    /// `state`.
    pub(crate) fn report(
        &self,
        state: &RaceState,
        p: &LiveHistoryParams,
    ) -> ApiResult<LiveHistoryReport> {
        let seconds = p.seconds.unwrap_or(HISTORY_DEFAULT_S);
        if seconds.is_nan() || seconds <= 0.0 {
            return Err(ApiError::Other(format!(
                "seconds must be above 0, not {seconds}"
            )));
        }
        let wanted: Vec<&str> = p
            .keys
            .as_deref()
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .collect();
        if let Some(k) = wanted
            .iter()
            .find(|k| !LIVE_KEYS.iter().any(|(name, _)| name == *k))
        {
            return Err(ApiError::NotFound(format!(
                "no live value {k} (`vr live` lists them)"
            )));
        }
        // The moment itself, when it is newer than the last row kept.
        let mut this = self.clone();
        let now = state.frame().and_then(|f| {
            let t = f.session.time_s;
            this.rows
                .back()
                .is_none_or(|(last, _)| t > *last)
                .then(|| (t, this.row(state, f)))
        });
        let rows: Vec<&(f64, Vec<f64>)> = this.rows.iter().chain(now.as_ref()).collect();
        let end = rows.last().map_or(0.0, |(t, _)| *t);
        // Spaced back from the newest, so the newest is always in.
        let every = p.every.filter(|e| e.is_finite()).unwrap_or(0.0).max(0.0);
        let mut picked = Vec::new();
        let mut due = f64::INFINITY;
        for r in rows
            .iter()
            .rev()
            .take_while(|(t, _)| end - t <= seconds + 1e-9)
        {
            if r.0 <= due + 1e-9 {
                picked.push(*r);
                due = r.0 - every;
            }
        }
        picked.reverse();
        let values = LIVE_KEYS
            .iter()
            .map(|(k, _)| *k)
            .filter(|k| wanted.is_empty() || wanted.contains(k))
            .filter_map(|k| {
                let i = *this.index.get(k)?;
                let col: Vec<Option<f64>> = picked
                    .iter()
                    .map(|(_, r)| r.get(i).copied().filter(|v| v.is_finite()).map(round3))
                    .collect();
                col.iter()
                    .any(Option::is_some)
                    .then(|| (k.to_string(), col))
            })
            .collect();
        Ok(LiveHistoryReport {
            meta: state.meta(),
            hz: HISTORY_HZ,
            kept_s: HISTORY_S,
            t: picked.iter().map(|(t, _)| *t).collect(),
            values,
        })
    }
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// The live values over the last seconds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveHistoryParams {
    /// How far back, in seconds of session time (default 10, kept 120).
    pub seconds: Option<f64>,
    /// Only these values, separated by commas (default: all).
    pub keys: Option<String>,
    /// At most one row per this many seconds (default: every row, 20 a second).
    pub every: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveHistoryReport {
    pub meta: Meta,
    /// Rows kept per second of session time.
    pub hz: f64,
    /// Seconds kept at the most.
    pub kept_s: f64,
    /// Session time of each row, oldest first.
    pub t: Vec<f64>,
    /// Each value, a number or null per row. Values never known in the
    /// period are left out.
    pub values: BTreeMap<String, Vec<Option<f64>>>,
}

/// A table when this few values were asked for; a summary of each above.
const TABLE_KEYS: usize = 6;

fn num(v: Option<f64>) -> String {
    v.map_or("--".into(), |v| format!("{v}"))
}

impl LiveHistoryReport {
    pub fn to_text(&self) -> String {
        use std::fmt::Write;
        let mut out = format!("{}\n", crate::render::meta_line(&self.meta));
        let (Some(first), Some(last)) = (self.t.first(), self.t.last()) else {
            out.push_str("no live values kept yet\n");
            return out;
        };
        let _ = writeln!(
            out,
            "last {:.1}s, {} rows (session time {first:.2}-{last:.2}s)",
            last - first,
            self.t.len()
        );
        if self.values.len() <= TABLE_KEYS {
            let keys: Vec<&String> = self.values.keys().collect();
            let _ = writeln!(
                out,
                "ago_s {}",
                keys.iter()
                    .map(|k| k.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            for (i, t) in self.t.iter().enumerate() {
                let row: Vec<String> = keys.iter().map(|k| num(self.values[*k][i])).collect();
                let _ = writeln!(out, "{:.2} {}", t - last, row.join(" "));
            }
            return out;
        }
        // In the order `vr live` lists them.
        for (key, unit) in LIVE_KEYS {
            let Some(col) = self.values.get(*key) else {
                continue;
            };
            let known: Vec<f64> = col.iter().flatten().copied().collect();
            let lo = known.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = known.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let first = col.iter().flatten().next().copied();
            let now = col.last().copied().flatten();
            let unit = if unit.is_empty() {
                String::new()
            } else {
                format!(" | {unit}")
            };
            if lo == hi {
                let _ = writeln!(out, "{key} {}{unit}", num(Some(lo)));
            } else {
                let _ = writeln!(
                    out,
                    "{key} {} -> {} (min {lo} max {hi}){unit}",
                    num(first),
                    num(now)
                );
            }
        }
        out
    }
}

/// Cars on the left and on the right.
fn beside(alongside: Option<&str>) -> (f64, f64) {
    match alongside {
        Some("left") => (1.0, 0.0),
        Some("right") => (0.0, 1.0),
        Some("left and right") => (1.0, 1.0),
        Some("two on the left") => (2.0, 0.0),
        Some("two on the right") => (0.0, 2.0),
        _ => (0.0, 0.0),
    }
}

fn values(state: &RaceState, f: &Frame) -> BTreeMap<&'static str, f64> {
    let mut out = BTreeMap::new();
    let mut put = |k: &'static str, v: Option<f64>| {
        if let Some(v) = v {
            out.insert(k, v);
        }
    };
    let on = |b: bool| Some(f64::from(u8::from(b)));
    let flag = |wanted: &[Flag]| f.session.flags.iter().any(|x| wanted.contains(x));
    let race = f.session.kind == SessionKind::Race;

    put("session_time", Some(f.session.time_s));
    put(
        "time_left",
        f.session.time_remaining_s.filter(|t| *t >= 0.0),
    );
    put(
        "yellow",
        on(flag(&[Flag::Yellow, Flag::YellowWaving, Flag::Caution])),
    );
    put("caution", on(flag(&[Flag::Caution])));
    put("blue", on(flag(&[Flag::Blue])));
    put(
        "start_lights",
        Some(if flag(&[Flag::StartGo]) {
            3.0
        } else if flag(&[Flag::StartSet]) {
            2.0
        } else if flag(&[Flag::StartReady]) {
            1.0
        } else {
            0.0
        }),
    );
    put("incident_limit", f.session.incident_limit.map(f64::from));
    put("white", on(flag(&[Flag::White])));
    put(
        "racing",
        on(race && f.session.phase == SessionPhase::Racing),
    );
    put(
        "chequered",
        on(f.session.phase == SessionPhase::Checkered || flag(&[Flag::Checkered])),
    );
    if let Some(w) = &f.weather {
        put("track_temp", w.track_temp_c);
        put("rain", w.precipitation.map(|p| p * 100.0));
    }
    if let Some(p) = &f.player {
        let c = &p.car;
        put("speed", p.speed_mps.map(|v| v * 3.6));
        put("throttle", p.throttle.map(|v| v * 100.0));
        put("brake", p.brake.map(|v| v * 100.0));
        put("steer", c.steering_rad.map(f64::to_degrees));
        put("lat_g", c.lat_accel_mps2.map(|a| a / G));
        put("long_g", c.long_accel_mps2.map(|a| a / G));
        put("gear", p.gear.map(f64::from));
        put("rpm", p.rpm);
        put("abs", c.abs_active.and_then(on));
        put("tc", c.tc_active.and_then(on));
        put("drs", c.drs_active.and_then(on));
        put("drs_available", c.drs_available.and_then(on));
        put(
            "damage",
            c.damage.as_ref().and_then(|d| d.worst()).map(|d| d * 100.0),
        );
        put("lap_time", p.current_lap_s.filter(|t| *t >= 0.0));
        put("delta_best", p.delta_to_best_s);
        put("fuel", p.fuel_l);
        put("incidents", p.incidents.map(f64::from));
        put("ffb", c.ffb.map(|v| v * 100.0));
        put("water", p.water_temp_c);
        put("oil", p.oil_temp_c);
        put("p2p", c.p2p_count.map(f64::from));
        put("in_stall", c.pit.in_stall.and_then(on));
        put("on_track", on(p.on_track));
        let (ahead, behind) = state.near_m(f);
        put("near_ahead_m", ahead);
        put("near_behind_m", behind);
        put("alongside", on(c.alongside.is_some()));
        let (left, right) = beside(c.alongside.as_deref());
        put("left", Some(left));
        put("right", Some(right));
    }
    if let Some(i) = state.fuel_info(f) {
        put("fuel_laps", i.laps_of_fuel);
        put("fuel_spare", i.to_finish_l.map(|l| -l));
        put("laps_left", i.laps_to_finish);
    }
    if let Some(car) = f.player_car() {
        let multi = is_multi_class(f);
        let place = if multi {
            car.class_position
        } else {
            car.position
        };
        let lap = car.lap;
        put("lap", lap.map(f64::from));
        put("lap_pct", car.lap_dist_pct.map(|p| p * 100.0));
        let entry = state.pit_entry();
        put("pit_entry", entry.map(|e| e * 100.0));
        put(
            "to_pit",
            entry
                .zip(car.lap_dist_pct)
                .map(|(e, p)| (e - p).rem_euclid(1.0) * 100.0),
        );
        let length = f.session.track.as_ref().and_then(|t| t.length_m);
        put("lap_m", length.zip(car.lap_dist_pct).map(|(l, p)| l * p));
        put("last_lap", car.last_lap_s.filter(|t| *t > 0.0));
        put("best_lap", car.best_lap_s.filter(|t| *t > 0.0));
        put("position", place.map(f64::from));
        let same = f.cars.iter().filter(|c| c.class_id == car.class_id);
        put("cars", Some(same.count() as f64));
        put("on_pit", on(car.on_pit_road));
        put("to_stall", RaceState::to_stall_m(f));
        put("stopped_ahead_m", state.stopped_ahead_m(f));
        put("rating_change", crate::rating::estimate(f));
        put("off_track", on(car.surface == TrackSurface::OffTrack));
        put("lap_invalid", car.extra.lap_invalidated.and_then(on));
        for (offset, gap, trend) in [
            (-1, "gap_ahead", "trend_ahead"),
            (1, "gap_behind", "trend_behind"),
        ] {
            if let Some(g) = state.adjacent(f, offset) {
                put(
                    gap,
                    g.live_s
                        .filter(|_| g.live_ahead == Some(offset < 0))
                        .or(g.gap_s),
                );
                put(trend, g.trend_s_per_lap);
                if offset < 0 {
                    put("ahead_lap", g.their_last_lap_s);
                }
            }
        }
        put("live_position", state.live_position(f).map(f64::from));
        let first = state.leader(f).or_else(|| {
            state
                .adjacent(f, -1)
                .filter(|g| g.car.class_position.or(g.car.position) == Some(1))
        });
        if let Some(g) = first {
            put("gap_leader", g.gap_s.filter(|_| race));
            put("leader_lap", g.their_last_lap_s);
        }
        let near = state.nearby(f, Some(NEAR_S));
        let least = |v: &mut dyn Iterator<Item = f64>| v.min_by(f64::total_cmp);
        put(
            "near_ahead",
            least(&mut near.iter().map(|c| c.rel_s).filter(|s| *s > 0.0)),
        );
        put(
            "near_behind",
            least(&mut near.iter().map(|c| -c.rel_s).filter(|s| *s > 0.0)),
        );
        put(
            "lapping_behind",
            least(
                &mut near
                    .iter()
                    .filter(|c| c.lap_diff > 0)
                    .map(|c| -c.rel_s)
                    .filter(|s| race && *s > 0.0),
            ),
        );
        if let Some(r) = state.rival_now(f) {
            put("rival_gap", r.ahead_s);
            put("rival_laps", race.then_some(f64::from(r.gap.laps)));
            put("rival_trend", r.gap.trend_s_per_lap.filter(|_| race));
            put("rival_position", r.place.map(f64::from));
            put("rival_pit", on(r.gap.on_pit_road));
            put("rival_last_lap", r.gap.their_last_lap_s);
            put("rival_lap_delta", r.gap.last_lap_delta_s);
        }
        let laps = state.car_laps(car.idx);
        if let Some(lap) = lap {
            let (stops, age) = crate::strategy::stint(&laps, lap);
            put("stops", Some(stops as f64));
            put("tyre_age", Some(f64::from(age)));
            put(
                "stop_in",
                state
                    .next_stop()
                    .filter(|s| *s >= lap)
                    .map(|s| f64::from(s - lap)),
            );
        }
    }
    out
}
