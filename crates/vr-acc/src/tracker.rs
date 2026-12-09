//! What ACC does not keep but the analysis needs: the session's number and
//! clock, the gaps at the line, where the sectors begin, the fuel flow, the
//! laps of the broadcast cars kept in step with their place on the lap, and
//! where the cars without one are on the lap.

use std::collections::{BTreeMap, HashMap, VecDeque};

/// Steps longer than this are pauses, not driving.
const MAX_STEP_S: f64 = 1.0;
/// Driven distance falling by more than this is a restart.
const RESTART_M: f64 = 50.0;
/// The countdown of a timed session rising by more than this is a restart.
const RESTART_LEFT_S: f64 = 5.0;
/// ACC writes an unknown session type now and then; it counts once it
/// lasts this long (CrewChief waits as long).
const UNKNOWN_KIND_MS: i64 = 1_000;
/// `graphics.session` when the game does not know.
pub const KIND_UNKNOWN: i32 = -1;
/// Lap counts whose first crossing is kept.
const LAPS_KEPT: i32 = 400;
/// Fuel flow over this window.
const FUEL_WINDOW_S: f64 = 3.0;
const FUEL_MIN_S: f64 = 1.5;
/// More fuel than this at once is a refuelling.
const REFUEL_L: f64 = 0.0625;
/// The line, on the lap: before and after it.
const LINE_BEFORE: f64 = 0.9;
const LINE_AFTER: f64 = 0.1;
/// Track map cells and how far a car may be from what was seen.
const CELL_M: f64 = 10.0;
const SAME_POINT_M: f64 = 3.0;
const NEAR_M: f64 = 12.0;
const POINTS_PER_CELL: usize = 8;

/// Where in the session a sample is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clock {
    pub session_num: i32,
    pub uid: i64,
    pub time_s: f64,
}

/// What one sample tells about the session.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sample {
    pub now_ms: i64,
    /// `graphics.session`, as the tracker settled it.
    pub kind: i32,
    /// Car and track: a new one is a new session.
    pub event: String,
    /// `graphics.sessionIndex`.
    pub session_index: Option<i32>,
    /// The broadcast's event and session index.
    pub broadcast_index: Option<(u16, u16)>,
    pub completed_laps: i32,
    pub distance_m: f64,
    pub time_left_s: Option<f64>,
    /// The broadcast's session time, to start the clock from.
    pub session_time_s: Option<f64>,
}

impl Sample {
    fn same_session(&self, o: &Self) -> bool {
        fn same<T: PartialEq>(a: Option<T>, b: Option<T>) -> bool {
            a.zip(b).is_none_or(|(a, b)| a == b)
        }
        self.kind == o.kind
            && self.event == o.event
            && same(self.session_index, o.session_index)
            && same(self.broadcast_index, o.broadcast_index)
    }
}

/// A car's laps and place on the lap, kept in step: the broadcast sends the
/// lap count and the spline apart, so one may cross the line before the
/// other.
#[derive(Debug, Clone, Copy, Default)]
struct Line {
    raw_laps: i32,
    raw_pct: f64,
    /// The spline went round, the count not yet.
    wrapped: bool,
    /// The count went up, the spline not yet round.
    counted: bool,
    /// Never fewer laps than told before.
    laps: i32,
}

#[derive(Debug, Default)]
struct Gaps {
    /// Per car: the lap count and when it was reached.
    crossed: HashMap<usize, (i32, Option<f64>)>,
    /// Lap count → when the first car reached it.
    first: BTreeMap<i32, f64>,
}

#[derive(Debug, Default)]
pub struct Tracker {
    clock: Option<Clock>,
    last: Option<Sample>,
    settled_kind: Option<i32>,
    unknown_since: Option<i64>,
    sectors: Sectors,
    gaps: Gaps,
    lines: HashMap<usize, Line>,
    best_sectors: HashMap<usize, Vec<Option<f64>>>,
    fuel: VecDeque<(f64, f64)>,
    fuel_rate: Option<f64>,
    travel: Option<([Option<f64>; 4], f64)>,
    map: TrackMap,
}

impl Tracker {
    /// The session type, an unknown one only once it lasts.
    pub fn kind(&mut self, raw: Option<i32>, now_ms: i64) -> i32 {
        let raw = raw.unwrap_or(KIND_UNKNOWN);
        if raw != KIND_UNKNOWN {
            self.unknown_since = None;
            self.settled_kind = Some(raw);
            return raw;
        }
        let since = *self.unknown_since.get_or_insert(now_ms);
        match self.settled_kind {
            Some(k) if now_ms - since < UNKNOWN_KIND_MS => k,
            _ => {
                self.settled_kind = Some(KIND_UNKNOWN);
                KIND_UNKNOWN
            }
        }
    }

    fn forget_session(&mut self) {
        self.gaps = Gaps::default();
        self.lines.clear();
        self.best_sectors.clear();
        self.fuel.clear();
        self.fuel_rate = None;
        self.travel = None;
    }

    pub fn advance(&mut self, s: &Sample) -> Clock {
        let start = s.session_time_s.filter(|t| *t >= 0.0).unwrap_or(0.0);
        let mut c = self.clock.unwrap_or(Clock {
            session_num: 0,
            uid: 0,
            time_s: start,
        });
        if let Some(last) = self.last.take() {
            let restarted = s.completed_laps < last.completed_laps
                || s.distance_m < last.distance_m - RESTART_M
                || s.time_left_s
                    .zip(last.time_left_s)
                    .is_some_and(|(now, before)| now > before + RESTART_LEFT_S);
            if !s.same_session(&last) {
                c.session_num += 1;
                c.time_s = start;
                self.forget_session();
            } else if restarted {
                c.uid += 1;
                c.time_s = start;
                self.forget_session();
            } else {
                let step = (s.now_ms - last.now_ms) as f64 / 1000.0;
                c.time_s += step.clamp(0.0, MAX_STEP_S);
            }
            if last.event != s.event {
                self.sectors = Sectors::default();
                self.map = TrackMap::default();
            }
        }
        self.clock = Some(c);
        self.last = Some(s.clone());
        c
    }

    /// Where the sectors begin, once each has been entered from the one
    /// before it.
    pub fn sectors(&mut self, count: i32, index: i32, at: f64) -> Vec<f64> {
        self.sectors.see(count, index, at)
    }

    /// A broadcast car's laps and place on the lap, in step.
    pub fn line(&mut self, idx: usize, raw_laps: i32, raw_pct: f64) -> (i32, f64) {
        let l = self.lines.entry(idx).or_insert(Line {
            raw_laps,
            ..Line::default()
        });
        if raw_laps < l.raw_laps {
            // Back to the pits or a restart: take it as told.
            *l = Line {
                raw_laps,
                ..Line::default()
            };
        }
        if (LINE_AFTER..LINE_BEFORE).contains(&raw_pct) {
            // Away from the line: in step.
            l.wrapped = false;
            l.counted = false;
        } else {
            let counted_up = raw_laps > l.raw_laps;
            let went_round = l.raw_pct >= LINE_BEFORE && raw_pct < LINE_BEFORE;
            // Both at once (or neither): in step.
            match (counted_up, went_round) {
                (true, false) if l.wrapped => l.wrapped = false,
                (true, false) if raw_pct >= LINE_BEFORE => l.counted = true,
                (false, true) if l.counted => l.counted = false,
                (false, true) => l.wrapped = true,
                _ => {}
            }
        }
        l.raw_laps = raw_laps;
        l.raw_pct = raw_pct;
        l.laps = l.laps.max(raw_laps + i32::from(l.wrapped));
        let pct = if l.counted { 0.0 } else { raw_pct };
        (l.laps, pct)
    }

    /// Note that car `idx` has `laps` at `time_s`, having crossed the line
    /// `ago_s` before; returns its time behind the first car to complete
    /// as many laps.
    pub fn gap(&mut self, idx: usize, laps: i32, time_s: f64, ago_s: f64) -> Option<f64> {
        let g = &mut self.gaps;
        let crossed = g.crossed.entry(idx).or_insert((laps, None));
        if laps > crossed.0 {
            let at = time_s - ago_s.max(0.0);
            *crossed = (laps, Some(at));
            let first = g.first.entry(laps).or_insert(at);
            *first = first.min(at);
            g.first.retain(|l, _| *l > laps - LAPS_KEPT);
        } else if laps < crossed.0 {
            *crossed = (laps, None);
        }
        let (lap, at) = *crossed;
        Some(at? - g.first.get(&lap)?).filter(|gap| *gap >= 0.0)
    }

    /// The best of each sector a car has shown.
    pub fn best_sectors(&mut self, idx: usize, seen: &[&[Option<f64>]]) -> Vec<Option<f64>> {
        let best = self.best_sectors.entry(idx).or_default();
        for splits in seen {
            best.resize(best.len().max(splits.len()), None);
            for (b, s) in best.iter_mut().zip(splits.iter()) {
                if let Some(s) = s.filter(|s| *s > 0.0) {
                    *b = Some(b.map_or(s, |b: f64| b.min(s)));
                }
            }
        }
        best.clone()
    }

    /// Litres per hour, from how the fuel went down.
    pub fn fuel_flow(&mut self, time_s: f64, fuel_l: Option<f64>) -> Option<f64> {
        let Some(fuel) = fuel_l else {
            return self.fuel_rate;
        };
        if self
            .fuel
            .back()
            .is_some_and(|(t, f)| fuel > f + REFUEL_L || time_s < *t)
        {
            // Refuelled or reset.
            self.fuel.clear();
            self.fuel_rate = None;
        }
        if self.fuel.back().is_none_or(|(t, _)| *t != time_s) {
            self.fuel.push_back((time_s, fuel));
        }
        while self
            .fuel
            .front()
            .is_some_and(|(t, _)| time_s - t > FUEL_WINDOW_S)
        {
            self.fuel.pop_front();
        }
        if let Some((t0, f0)) = self.fuel.front().copied()
            && time_s - t0 >= FUEL_MIN_S
        {
            self.fuel_rate = Some(((f0 - fuel) / (time_s - t0) * 3600.0).max(0.0));
        }
        self.fuel_rate
    }

    /// How fast each wheel's suspension moves, positive in bump.
    pub fn shock(&mut self, travel: [Option<f64>; 4], time_s: f64) -> [Option<f64>; 4] {
        let before = self.travel.replace((travel, time_s));
        let Some((prev, t0)) = before else {
            return [None; 4];
        };
        let dt = time_s - t0;
        if !(1e-4..=0.25).contains(&dt) {
            return [None; 4];
        }
        std::array::from_fn(|i| Some((travel[i]? - prev[i]?) / dt))
    }

    /// Learn the lap from where the player drives.
    pub fn learn_map(&mut self, x: f64, z: f64, pct: f64) {
        self.map.learn(x, z, pct);
    }

    /// Where a car is on the lap, from where it is in the world.
    pub fn place(&self, x: f64, z: f64) -> Option<f64> {
        self.map.place(x, z)
    }
}

#[derive(Debug, Default)]
struct Sectors {
    count: i32,
    starts: Vec<Option<f64>>,
    index: Option<i32>,
}

impl Sectors {
    fn see(&mut self, count: i32, index: i32, at: f64) -> Vec<f64> {
        if !(2..=100).contains(&count) {
            return Vec::new();
        }
        if count != self.count {
            *self = Self {
                count,
                starts: vec![None; count as usize],
                index: None,
            };
            self.starts[0] = Some(0.0);
        }
        if let Some(before) = self.index
            && index == before + 1
            && (1..count).contains(&index)
            && (0.0..1.0).contains(&at)
        {
            self.starts[index as usize] = Some(at);
        }
        self.index = Some(index);
        let starts: Option<Vec<f64>> = self.starts.iter().copied().collect();
        starts
            .filter(|s| s.windows(2).all(|w| w[0] < w[1]))
            .unwrap_or_default()
    }
}

/// x, z and the place on the lap.
type Point = (f64, f64, f64);

/// Points of the lap in the world, by 10 m cells.
#[derive(Debug, Default)]
struct TrackMap {
    cells: HashMap<(i64, i64), Vec<Point>>,
}

fn cell(x: f64, z: f64) -> (i64, i64) {
    ((x / CELL_M).floor() as i64, (z / CELL_M).floor() as i64)
}

impl TrackMap {
    fn nearest(&self, x: f64, z: f64) -> Option<(f64, f64)> {
        let (cx, cz) = cell(x, z);
        let mut best: Option<(f64, f64)> = None;
        for gx in cx.saturating_sub(1)..=cx.saturating_add(1) {
            for gz in cz.saturating_sub(1)..=cz.saturating_add(1) {
                for (px, pz, pct) in self.cells.get(&(gx, gz)).into_iter().flatten() {
                    let d = (px - x).hypot(pz - z);
                    if best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, *pct));
                    }
                }
            }
        }
        best
    }

    fn learn(&mut self, x: f64, z: f64, pct: f64) {
        if !(x.is_finite() && z.is_finite() && (0.0..=1.0).contains(&pct)) || (x == 0.0 && z == 0.0)
        {
            return;
        }
        if self.nearest(x, z).is_some_and(|(d, _)| d < SAME_POINT_M) {
            return;
        }
        let points = self.cells.entry(cell(x, z)).or_default();
        if points.len() < POINTS_PER_CELL {
            points.push((x, z, pct));
        }
    }

    fn place(&self, x: f64, z: f64) -> Option<f64> {
        if ![x, z].iter().all(|v| v.is_finite()) || (x == 0.0 && z == 0.0) {
            return None;
        }
        self.nearest(x, z)
            .filter(|(d, _)| *d <= NEAR_M)
            .map(|(_, pct)| pct)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(now_ms: i64, laps: i32, dist: f64) -> Sample {
        Sample {
            now_ms,
            kind: 2,
            event: "car@track".into(),
            completed_laps: laps,
            distance_m: dist,
            ..Sample::default()
        }
    }

    #[test]
    fn the_clock_runs_and_restarts_with_the_session() {
        let mut t = Tracker::default();
        let c = t.advance(&at(1_000, 0, 0.0));
        assert_eq!(
            c,
            Clock {
                session_num: 0,
                uid: 0,
                time_s: 0.0
            }
        );
        assert_eq!(t.advance(&at(1_250, 0, 10.0)).time_s, 0.25);
        assert_eq!(t.advance(&at(61_250, 0, 20.0)).time_s, 1.25, "a pause");
        assert_eq!(t.advance(&at(61_000, 1, 30.0)).time_s, 1.25, "back");
        let c = t.advance(&at(61_100, 0, 30.0));
        assert_eq!((c.session_num, c.uid, c.time_s), (0, 1, 0.0), "fewer laps");
        t.advance(&at(61_200, 0, 500.0));
        assert_eq!(t.advance(&at(61_300, 0, 449.0)).uid, 2, "50 m back");
        let c = t.advance(&at(61_400, 0, 399.0));
        assert_eq!((c.uid, c.time_s), (2, 0.1), "exactly 50 m is not");
        let timed = |now_ms, left| Sample {
            time_left_s: Some(left),
            ..at(now_ms, 0, 400.0)
        };
        t.advance(&timed(61_500, 100.0));
        assert_eq!(t.advance(&timed(61_600, 105.0)).uid, 2);
        assert_eq!(t.advance(&timed(61_700, 110.1)).uid, 3);
        // The session index told late: the same session.
        let c = t.advance(&Sample {
            session_index: Some(0),
            ..at(61_800, 0, 400.0)
        });
        assert_eq!((c.session_num, c.uid), (0, 3));
        // The next session of the weekend; the broadcast tells its clock.
        let c = t.advance(&Sample {
            session_index: Some(1),
            session_time_s: Some(42.5),
            ..at(62_000, 0, 400.0)
        });
        assert_eq!((c.session_num, c.uid, c.time_s), (1, 3, 42.5));
        // Told late: the same session.
        let c = t.advance(&Sample {
            session_index: Some(1),
            broadcast_index: Some((0, 1)),
            ..at(62_250, 0, 400.0)
        });
        assert_eq!((c.session_num, c.time_s), (1, 42.75));
        let c = t.advance(&Sample {
            session_index: Some(1),
            broadcast_index: Some((0, 2)),
            ..at(62_400, 0, 400.0)
        });
        assert_eq!((c.session_num, c.time_s), (2, 0.0));
        let c = t.advance(&Sample {
            kind: 1,
            ..at(62_500, 0, 400.0)
        });
        assert_eq!(c.session_num, 3, "another type");
        let c = t.advance(&Sample {
            kind: 1,
            event: "other@track".into(),
            ..at(62_600, 0, 400.0)
        });
        assert_eq!(c.session_num, 4, "another car");
    }

    #[test]
    fn an_unknown_session_type_counts_once_it_lasts() {
        let mut t = Tracker::default();
        assert_eq!(t.kind(None, 0), KIND_UNKNOWN, "nothing known");
        assert_eq!(t.kind(Some(2), 100), 2);
        assert_eq!(t.kind(Some(-1), 200), 2);
        assert_eq!(t.kind(Some(-1), 1_199), 2);
        assert_eq!(t.kind(Some(2), 1_250), 2, "back");
        assert_eq!(t.kind(Some(-1), 1_300), 2);
        assert_eq!(t.kind(Some(-1), 2_300), KIND_UNKNOWN, "a second");
        assert_eq!(t.kind(Some(-1), 2_400), KIND_UNKNOWN);
        assert_eq!(t.kind(Some(0), 2_500), 0);
    }

    #[test]
    fn laps_and_spline_cross_the_line_together() {
        let mut t = Tracker::default();
        assert_eq!(t.line(1, 3, 0.95), (3, 0.95));
        // The spline goes round first: the lap counts at once.
        assert_eq!(t.line(1, 3, 0.02), (4, 0.02));
        assert_eq!(t.line(1, 4, 0.04), (4, 0.04), "the count catches up");
        assert_eq!(t.line(1, 4, 0.5), (4, 0.5));
        // The count first: the car stands at the line until the spline
        // goes round.
        assert_eq!(t.line(1, 4, 0.97), (4, 0.97));
        assert_eq!(t.line(1, 5, 0.99), (5, 0.0));
        assert_eq!(t.line(1, 5, 0.01), (5, 0.01));
        // The spline round without the count (a lap the game does not count
        // until later): never fewer laps than told.
        t.line(1, 5, 0.95);
        assert_eq!(t.line(1, 5, 0.05), (6, 0.05));
        assert_eq!(t.line(1, 5, 0.2), (6, 0.2), "kept");
        assert_eq!(t.line(1, 6, 0.3), (6, 0.3));
        // The count and the spline in the same message.
        t.line(1, 6, 0.96);
        assert_eq!(t.line(1, 7, 0.01), (7, 0.01));
        assert_eq!(t.line(1, 7, 0.2), (7, 0.2));
        // Fewer laps: a restart, taken as told.
        assert_eq!(t.line(1, 0, 0.5), (0, 0.5));
        // Exactly at the edges: 0.9 is before the line, 0.1 after it.
        let mut t = Tracker::default();
        t.line(2, 1, 0.9);
        assert_eq!(t.line(2, 1, 0.099), (2, 0.099));
        let mut t = Tracker::default();
        t.line(2, 1, 0.899);
        assert_eq!(t.line(2, 1, 0.05), (1, 0.05), "not near the line");
        let mut t = Tracker::default();
        t.line(2, 1, 0.9);
        assert_eq!(t.line(2, 1, 0.1), (1, 0.1), "past the line");
    }

    #[test]
    fn gaps_are_taken_at_the_line() {
        let mut t = Tracker::default();
        assert_eq!(t.gap(0, 2, 10.0, 0.0), None, "not crossed yet");
        assert_eq!(t.gap(1, 2, 10.0, 0.0), None);
        assert_eq!(t.gap(0, 3, 100.0, 0.0), Some(0.0));
        // Seen 0.5 s after it crossed.
        assert_eq!(t.gap(1, 3, 102.0, 0.5), Some(1.5));
        assert_eq!(t.gap(1, 3, 105.0, 0.0), Some(1.5), "kept");
        // Seen late, it was first after all.
        assert_eq!(t.gap(2, 2, 100.0, 0.0), None);
        assert_eq!(t.gap(2, 3, 101.0, 2.0), Some(0.0));
        assert_eq!(t.gap(0, 3, 101.5, 0.0), Some(1.0), "the line moved");
        assert_eq!(t.gap(0, 1, 102.0, 0.0), None, "a reset");
        // A new session forgets.
        t.advance(&at(0, 0, 0.0));
        t.advance(&Sample {
            kind: 1,
            ..at(1, 0, 0.0)
        });
        assert_eq!(t.gap(1, 3, 200.0, 0.0), None);
    }

    #[test]
    fn best_sectors_are_kept_per_car() {
        let mut t = Tracker::default();
        let a = [Some(30.0), Some(40.0), None];
        let b = [Some(31.0), Some(39.5), Some(0.0)];
        assert_eq!(t.best_sectors(1, &[&a]), a.to_vec());
        assert_eq!(
            t.best_sectors(1, &[&b, &[]]),
            [Some(30.0), Some(39.5), None]
        );
        assert!(t.best_sectors(2, &[]).is_empty());
    }

    #[test]
    fn fuel_flow_from_the_fuel_left() {
        let mut t = Tracker::default();
        assert_eq!(t.fuel_flow(0.0, Some(50.0)), None);
        assert_eq!(t.fuel_flow(1.0, Some(49.99)), None, "too short");
        let f = t.fuel_flow(1.5, Some(49.985)).unwrap();
        assert!((f - 36.0).abs() < 1e-6, "{f}");
        assert_eq!(t.fuel_flow(1.6, None), Some(f), "kept");
        assert_eq!(t.fuel_flow(2.0, Some(60.0)), None, "refuelled");
        assert_eq!(t.fuel_flow(1.0, Some(60.0)), None, "back in time");
    }

    #[test]
    fn damper_speeds_come_from_the_travel() {
        let mut t = Tracker::default();
        let travel = |v: f64| [Some(v), Some(v), None, Some(0.0)];
        assert_eq!(t.shock(travel(0.010), 1.0), [None; 4]);
        let s = t.shock(travel(0.012), 1.02);
        assert!((s[0].unwrap() - 0.1).abs() < 1e-9, "{s:?}");
        assert_eq!((s[2], s[3]), (None, Some(0.0)));
        assert_eq!(t.shock(travel(0.012), 1.5), [None; 4], "a gap");
    }

    #[test]
    fn sectors_are_learned_from_their_entries() {
        let mut t = Tracker::default();
        assert!(t.sectors(1, 0, 0.5).is_empty(), "one sector");
        assert!(t.sectors(3, 1, 0.4).is_empty(), "joined in sector 1");
        assert!(t.sectors(3, 2, 0.7).is_empty());
        assert!(t.sectors(3, 0, 0.01).is_empty());
        assert_eq!(t.sectors(3, 1, 0.33), vec![0.0, 0.33, 0.7]);
        assert_eq!(t.sectors(3, 0, 0.9), vec![0.0, 0.33, 0.7], "a reset");
        assert!(t.sectors(3, 1, 0.8).is_empty(), "out of order");
        assert!(t.sectors(101, 0, 0.6).is_empty());
    }

    #[test]
    fn other_cars_are_placed_by_the_players_path() {
        let mut t = Tracker::default();
        assert_eq!(t.place(5.0, 5.0), None, "nothing learned");
        // A straight along x, 1 km = the whole lap.
        for i in 0..=1000 {
            let x = f64::from(i);
            t.learn_map(x, 0.0, x / 1000.0);
        }
        let p = t.place(500.4, 3.0).unwrap();
        assert!((p - 0.5).abs() <= 0.003, "{p}");
        assert_eq!(t.place(499.0, 12.0), Some(0.499), "12 m off");
        assert_eq!(t.place(499.0, 12.01), None, "too far");
        assert_eq!(t.place(0.0, 0.0), None, "the origin is unset");
        assert_eq!(t.place(f64::NAN, 1.0), None);
        // Points closer than 3 m are kept once.
        let cells: usize = t.map.cells.values().map(Vec::len).sum();
        assert_eq!(cells, 334);
        t.learn_map(f64::INFINITY, 0.0, 0.5);
        t.learn_map(3.0, 50.0, 1.5);
        assert_eq!(t.map.cells.values().map(Vec::len).sum::<usize>(), cells);
        // A new track forgets.
        t.advance(&at(0, 0, 0.0));
        t.advance(&Sample {
            event: "x".into(),
            ..at(1, 0, 0.0)
        });
        assert_eq!(t.place(500.0, 0.0), None);
    }

    #[test]
    fn the_line_after_a_restart_and_missed_wraps() {
        let mut t = Tracker::default();
        t.line(1, 5, 0.5);
        // Back to 2 laps right before the line: no count to wait for.
        assert_eq!(t.line(1, 2, 0.95), (2, 0.95));
        // At 0.9 exactly the car has not gone round.
        assert_eq!(t.line(1, 2, 0.9), (2, 0.9));
        assert_eq!(t.line(1, 2, 0.95), (2, 0.95));
        // First seen after the line, the count comes late: nothing to hold.
        let mut t = Tracker::default();
        t.line(3, 3, 0.05);
        assert_eq!(t.line(3, 4, 0.06), (4, 0.06));
    }

    #[test]
    fn the_first_crossings_of_the_last_400_laps_are_kept() {
        let mut t = Tracker::default();
        t.gap(0, 0, 0.0, 0.0);
        for lap in 1..=450 {
            t.gap(0, lap, f64::from(lap), 0.0);
        }
        let first: Vec<i32> = t.gaps.first.keys().copied().collect();
        assert_eq!((first.len(), first[0], first[399]), (400, 51, 450));
    }

    #[test]
    fn best_sectors_grow_with_longer_laps() {
        let mut t = Tracker::default();
        t.best_sectors(1, &[&[Some(30.0)]]);
        assert_eq!(
            t.best_sectors(1, &[&[Some(31.0), Some(40.0)]]),
            [Some(30.0), Some(40.0)]
        );
        assert_eq!(
            t.best_sectors(1, &[&[Some(29.0)]]),
            [Some(29.0), Some(40.0)]
        );
    }

    #[test]
    fn fuel_flow_over_the_last_three_seconds() {
        // 36 L/h for two seconds, then 72 L/h.
        let fuel = |t: f64| 50.0 - 0.01 * t.min(2.0) - 0.02 * (t - 2.0).max(0.0);
        let mut tr = Tracker::default();
        let mut rate = None;
        let mut at3 = None;
        for i in 0..=20 {
            let s = f64::from(i) * 0.5;
            rate = tr.fuel_flow(s, Some(fuel(s)));
            if i == 6 {
                at3 = rate;
            }
        }
        // At 3 s the window still starts at 0 s.
        let want3 = (fuel(0.0) - fuel(3.0)) / 3.0 * 3600.0;
        assert!((at3.unwrap() - want3).abs() < 1e-6, "{at3:?} vs {want3}");
        // At 10 s it starts at 7 s.
        assert!((rate.unwrap() - 72.0).abs() < 1e-6, "{rate:?}");
        // The same moment again changes nothing.
        assert_eq!(tr.fuel_flow(10.0, Some(fuel(10.0))), rate);
        // Back in time without more fuel: a reset.
        assert_eq!(tr.fuel_flow(9.0, Some(fuel(10.0))), None);
        // A little more fuel is noise; more is a refuelling.
        let mut tr = Tracker::default();
        tr.fuel_flow(0.0, Some(50.0));
        tr.fuel_flow(1.0, Some(50.0625));
        assert_eq!(tr.fuel_flow(2.0, Some(50.0)), Some(0.0));
        tr.fuel_flow(3.0, Some(50.125));
        assert_eq!(tr.fuel_flow(4.0, Some(50.0)), None, "refuelled");
    }

    #[test]
    fn equal_sector_starts_are_not_learned() {
        let mut t = Tracker::default();
        t.sectors(3, 0, 0.1);
        t.sectors(3, 1, 0.4);
        assert!(t.sectors(3, 2, 0.4).is_empty());
    }

    #[test]
    fn the_map_away_from_the_axes() {
        let mut t = Tracker::default();
        // A straight along x at z = 100.
        for i in 0..=100 {
            let x = f64::from(i) * 4.0;
            t.learn_map(x, 100.0, x / 1000.0);
        }
        assert_eq!(t.place(200.0, 101.0), Some(0.2));
        // From the next cell in z.
        assert_eq!(t.place(200.0, 109.5), Some(0.2));
        assert_eq!(t.place(200.0, 90.5), Some(0.2));
        // On an axis but not the origin.
        t.learn_map(0.0, 50.0, 0.7);
        assert_eq!(t.place(0.0, 50.5), Some(0.7));
        // A cell holds eight points.
        let mut t = Tracker::default();
        for i in 0..9 {
            t.learn_map(
                1.0 + f64::from(i % 3) * 3.5,
                1.0 + f64::from(i / 3) * 3.5,
                0.5,
            );
        }
        assert_eq!(t.map.cells.get(&(0, 0)).map(Vec::len), Some(8));
        assert_eq!(t.place(1e300, 1.0), None);
    }
}
