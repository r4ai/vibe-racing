//! What the game does not tell but follows from what it told before: which
//! session this is, where the sectors begin, each car's best third sector,
//! the fuel flow, and the phase while the game is paused.

use std::collections::{BTreeMap, HashMap, VecDeque};

/// The elapsed time going back by more than this is a restart.
const RESTART_S: f64 = 5.0;
/// Fuel flow over this window.
const FUEL_WINDOW_S: f64 = 3.0;
const FUEL_MIN_S: f64 = 1.5;
/// Boundary samples kept per sector.
const SECTOR_SAMPLES: usize = 31;
/// The sector lines told stay put until the samples move them by more than
/// this part of a lap: every move makes the analysis time sectors anew.
const SECTOR_SETTLED: f64 = 0.002;
/// `mGamePhase` from which the session has started (green flag).
const PHASE_GREEN: u8 = 5;
/// `mGamePhase` of a paused game (a heartbeat, not a phase).
pub const PHASE_PAUSED: u8 = 9;

/// What makes one session differ from the next.
#[derive(Debug, Clone, PartialEq)]
struct Key {
    game: &'static str,
    session: i32,
    track: Option<String>,
}

impl Key {
    /// Stable across processes, so a collector that starts again keeps the
    /// session.
    fn hash(&self) -> i64 {
        let text = format!("{self:?}");
        // FNV-1a, 31 bits.
        let mut h: u32 = 0x811c_9dc5;
        for b in text.bytes() {
            h ^= u32::from(b);
            h = h.wrapping_mul(0x0100_0193);
        }
        i64::from(h & 0x7fff_ffff)
    }
}

/// The session as of one sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moment {
    pub session_num: i32,
    pub uid: i64,
    /// The game's phase, the one before a pause while paused.
    pub phase: Option<u8>,
}

#[derive(Debug, Default)]
pub struct Tracker {
    session_num: i32,
    key: Option<Key>,
    restarts: i64,
    last_et: Option<f64>,
    last_phase: Option<u8>,
    /// Per car slot: the sector it was in (0-based).
    sector_of: HashMap<i32, usize>,
    /// Sector index → where it began, as lap fractions.
    starts: BTreeMap<usize, Vec<f64>>,
    /// The lines as last told.
    told: Vec<f64>,
    /// Per car slot: its best third sector this session.
    best_s3: HashMap<i32, f64>,
    fuel: VecDeque<(f64, f64)>,
    fuel_rate: Option<f64>,
}

impl Tracker {
    fn new_session(&mut self) {
        self.session_num += 1;
        self.sector_of.clear();
        self.best_s3.clear();
        self.fuel.clear();
        self.fuel_rate = None;
    }

    /// Advance to a sample of session `session` (`mSession`) at `track`,
    /// at session time `et` in phase `phase` (`mGamePhase`).
    pub fn begin(
        &mut self,
        game: &'static str,
        session: Option<i32>,
        track: Option<String>,
        et: Option<f64>,
        phase: Option<u8>,
    ) -> Moment {
        let running = phase.filter(|p| *p != PHASE_PAUSED);
        if let Some(session) = session {
            let key = Key {
                game,
                session,
                track,
            };
            if Some(&key) != self.key.as_ref() {
                if self.key.as_ref().is_some_and(|k| k.track != key.track) {
                    self.starts.clear();
                    self.told.clear();
                }
                self.key = Some(key);
                self.restarts = 0;
                self.last_et = None;
                self.last_phase = None;
                self.new_session();
            } else {
                let went_back = et
                    .zip(self.last_et)
                    .is_some_and(|(now, before)| now + RESTART_S < before);
                let back_to_start = running
                    .zip(self.last_phase)
                    .is_some_and(|(now, before)| now < PHASE_GREEN && before >= PHASE_GREEN);
                if went_back || back_to_start {
                    self.restarts += 1;
                    self.new_session();
                }
            }
        }
        self.last_et = et.or(self.last_et);
        self.last_phase = running.or(self.last_phase);
        Moment {
            session_num: self.session_num,
            uid: self.key.as_ref().map_or(0, Key::hash) + self.restarts,
            phase: if phase == Some(PHASE_PAUSED) {
                self.last_phase.or(phase)
            } else {
                phase
            },
        }
    }

    /// Note that car `id` is in sector `sector` (0-based) at lap fraction
    /// `pct`.
    pub fn sector(&mut self, id: i32, sector: usize, pct: f64) {
        let before = self.sector_of.insert(id, sector);
        if before.is_some_and(|b| sector == b + 1) && (0.01..0.99).contains(&pct) {
            let v = self.starts.entry(sector).or_default();
            v.push(pct);
            if v.len() > SECTOR_SAMPLES {
                v.remove(0);
            }
        }
    }

    /// Where the three sectors begin once each line has been seen twice; the
    /// first is 0.
    pub fn sector_starts(&mut self) -> Vec<f64> {
        if self.starts.len() != 2 || self.starts.values().any(|v| v.len() < 2) {
            return Vec::new();
        }
        let mut out = vec![0.0];
        for v in self.starts.values() {
            let mut v = v.clone();
            v.sort_by(f64::total_cmp);
            out.push(v[v.len() / 2]);
        }
        out.sort_by(f64::total_cmp);
        let moved = self.told.len() != out.len()
            || self
                .told
                .iter()
                .zip(&out)
                .any(|(a, b)| (a - b).abs() > SECTOR_SETTLED);
        if moved {
            self.told = out;
        }
        self.told.clone()
    }

    /// Note car `id`'s last third sector; its best this session.
    pub fn best_s3(&mut self, id: i32, last: Option<f64>) -> Option<f64> {
        if let Some(s) = last.filter(|s| *s > 0.0) {
            let best = self.best_s3.entry(id).or_insert(s);
            *best = best.min(s);
        }
        self.best_s3.get(&id).copied()
    }

    /// Litres per hour, from how the fuel went down.
    pub fn fuel_flow(&mut self, time_s: f64, fuel_l: Option<f64>) -> Option<f64> {
        let Some(fuel) = fuel_l else {
            return self.fuel_rate;
        };
        if self
            .fuel
            .back()
            .is_some_and(|(t, f)| fuel > f + 0.05 || time_s < *t)
        {
            // Refuelled or reset.
            self.fuel.clear();
            self.fuel_rate = None;
        }
        if self.fuel.back().is_none_or(|(t, _)| time_s > *t) {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(t: &mut Tracker, session: i32, et: f64, phase: u8) -> Moment {
        t.begin(
            "lmu",
            Some(session),
            Some("Spa".into()),
            Some(et),
            Some(phase),
        )
    }

    #[test]
    fn sessions_change_with_number_track_and_restart() {
        let mut t = Tracker::default();
        let p = at(&mut t, 1, 10.0, 5);
        assert_eq!((p.session_num, p.phase), (1, Some(5)));
        assert_eq!(at(&mut t, 1, 20.0, 5).session_num, 1);
        // Back by exactly 5 s is not yet a restart; by more is.
        assert_eq!(at(&mut t, 1, 15.0, 5).session_num, 1);
        let r = at(&mut t, 1, 9.9, 5);
        assert_eq!(r.session_num, 2);
        assert_eq!(r.uid, p.uid + 1);
        // Green, then back on the grid: restarted.
        assert_eq!(at(&mut t, 1, 30.0, 4).session_num, 3);
        assert_eq!(at(&mut t, 1, 31.0, 5).session_num, 3);
        // Qualifying.
        let q = at(&mut t, 5, 0.0, 0);
        assert_eq!(q.session_num, 4);
        assert_ne!(q.uid, p.uid);
        // Paused: the phase before.
        assert_eq!(at(&mut t, 5, 1.0, PHASE_PAUSED).phase, Some(0));
        assert_eq!(at(&mut t, 5, 1.0, PHASE_PAUSED).session_num, 4);
        // Nothing known: nothing changes.
        assert_eq!(t.begin("lmu", None, None, None, None).session_num, 4);
    }

    #[test]
    fn same_session_same_uid_in_a_new_process() {
        let a = at(&mut Tracker::default(), 10, 0.0, 5);
        let b = at(&mut Tracker::default(), 10, 500.0, 5);
        assert_eq!(a.uid, b.uid);
        let c = Tracker::default().begin("rf2", Some(10), Some("Spa".into()), None, None);
        assert_ne!(a.uid, c.uid, "another game");
        assert!(a.uid >= 0 && a.uid <= i64::from(i32::MAX));
        let none = Tracker::default().begin("lmu", None, None, None, Some(PHASE_PAUSED));
        assert_eq!((none.session_num, none.uid, none.phase), (0, 0, Some(9)));
    }

    #[test]
    fn sector_lines_are_learnt_from_two_passes() {
        let mut t = Tracker::default();
        at(&mut t, 1, 0.0, 5);
        for lap in 0..2 {
            let d = f64::from(lap) * 0.002;
            t.sector(1, 0, 0.05);
            assert!(lap == 1 || t.sector_starts().is_empty());
            t.sector(1, 1, 0.30 + d);
            t.sector(1, 2, 0.70 + d);
        }
        assert_eq!(t.sector_starts(), vec![0.0, 0.302, 0.702]);
        // More passes that move the lines a little leave them where they
        // were told; by more than 0.002 of a lap, they move.
        for _ in 0..3 {
            t.sector(4, 0, 0.1);
            t.sector(4, 1, 0.3035);
            t.sector(4, 2, 0.7035);
        }
        assert_eq!(t.sector_starts(), vec![0.0, 0.302, 0.702]);
        for _ in 0..5 {
            t.sector(4, 0, 0.1);
            t.sector(4, 1, 0.306);
        }
        assert_eq!(t.sector_starts(), vec![0.0, 0.306, 0.7035]);
        let mut t = Tracker::default();
        at(&mut t, 1, 0.0, 5);
        for lap in 0..2 {
            let d = f64::from(lap) * 0.002;
            t.sector(1, 0, 0.05);
            t.sector(1, 1, 0.30 + d);
            t.sector(1, 2, 0.70 + d);
        }
        // A jump (pit lane, reset) and the line itself are not boundaries.
        t.sector(2, 0, 0.5);
        t.sector(2, 2, 0.9);
        t.sector(3, 0, 0.5);
        t.sector(3, 1, 0.995);
        assert_eq!(t.sector_starts(), vec![0.0, 0.302, 0.702]);
        // A new track forgets them.
        t.begin("lmu", Some(1), Some("Monza".into()), Some(0.0), Some(5));
        assert!(t.sector_starts().is_empty());
    }

    #[test]
    fn best_third_sector_per_car_and_session() {
        let mut t = Tracker::default();
        at(&mut t, 1, 0.0, 5);
        assert_eq!(t.best_s3(1, None), None);
        assert_eq!(t.best_s3(1, Some(30.0)), Some(30.0));
        assert_eq!(t.best_s3(1, Some(29.5)), Some(29.5));
        assert_eq!(t.best_s3(1, Some(31.0)), Some(29.5));
        assert_eq!(t.best_s3(1, Some(-1.0)), Some(29.5));
        assert_eq!(t.best_s3(2, Some(0.0)), None);
        at(&mut t, 5, 0.0, 5);
        assert_eq!(t.best_s3(1, None), None, "new session");
    }

    #[test]
    fn fuel_flow_over_a_window() {
        let mut t = Tracker::default();
        assert_eq!(t.fuel_flow(0.0, Some(50.0)), None);
        assert_eq!(t.fuel_flow(1.0, Some(49.99)), None, "under 1.5 s");
        let r = t.fuel_flow(1.5, Some(49.985)).unwrap();
        assert!((r - 36.0).abs() < 1e-6, "{r}");
        assert_eq!(t.fuel_flow(1.6, None), Some(r));
        // Refuelled.
        assert_eq!(t.fuel_flow(2.0, Some(80.0)), None);
        // Backwards in time: reset.
        assert_eq!(t.fuel_flow(1.0, Some(80.0)), None);
        let r = t.fuel_flow(2.5, Some(79.985)).unwrap();
        assert!((r - 36.0).abs() < 1e-6, "{r}");
        // The window keeps 3 s: from 2.5 s on, 25 mL in 2.5 s.
        let r = t.fuel_flow(5.0, Some(79.96)).unwrap();
        assert!((r - 36.0).abs() < 1e-6, "{r}");
        // From 5.0 s: 40 mL in 2 s.
        let r = t.fuel_flow(7.0, Some(79.92)).unwrap();
        assert!((r - 72.0).abs() < 1e-6, "{r}");
    }

    #[test]
    fn the_session_hash_is_fixed() {
        let key = Key {
            game: "lmu",
            session: 10,
            track: Some("Spa".into()),
        };
        assert_eq!(key.hash(), 1_823_432_855);
    }

    #[test]
    fn old_boundary_samples_go() {
        let mut t = Tracker::default();
        at(&mut t, 1, 0.0, 5);
        let mut pass = |s1: f64| {
            t.sector(1, 0, 0.05);
            t.sector(1, 1, s1);
            t.sector(1, 2, 0.7);
        };
        // 31 samples are kept: 16 at 0.2 and 15 at 0.4 have 0.2 in the middle.
        for _ in 0..16 {
            pass(0.2);
        }
        for _ in 0..15 {
            pass(0.4);
        }
        assert_eq!(t.sector_starts(), vec![0.0, 0.2, 0.7]);
        // The 32nd drops the oldest.
        t.sector(1, 0, 0.05);
        t.sector(1, 1, 0.4);
        t.told.clear();
        assert_eq!(t.sector_starts(), vec![0.0, 0.4, 0.7]);
    }

    #[test]
    fn a_line_moved_by_exactly_the_tolerance_stays() {
        let mut t = Tracker::default();
        at(&mut t, 1, 0.0, 5);
        for _ in 0..2 {
            t.sector(1, 0, 0.005);
            t.sector(1, 1, 0.0102);
            t.sector(1, 2, 0.5);
        }
        assert_eq!(t.sector_starts(), vec![0.0, 0.0102, 0.5]);
        for _ in 0..3 {
            t.sector(1, 0, 0.005);
            t.sector(1, 1, 0.0122);
        }
        assert_eq!(t.sector_starts(), vec![0.0, 0.0102, 0.5]);
    }

    #[test]
    fn fuel_flow_edges() {
        // Up by exactly 0.05 L is not a refuel; the same moment again is not
        // a reset.
        let mut t = Tracker::default();
        t.fuel_flow(0.0, Some(1.0));
        t.fuel_flow(1.0, Some(1.05));
        let r = t.fuel_flow(2.0, Some(0.95)).unwrap();
        assert!((r - 90.0).abs() < 1e-6, "{r}");
        assert_eq!(t.fuel_flow(2.0, Some(0.95)), Some(r));
        // A second sample at the same moment is not kept.
        let mut t = Tracker::default();
        t.fuel_flow(0.0, Some(50.0));
        t.fuel_flow(2.0, Some(50.0));
        t.fuel_flow(2.0, Some(49.9));
        assert!(t.fuel_flow(3.0, Some(49.97)).is_some());
        // A sample exactly 3 s old stays in the window.
        let mut t = Tracker::default();
        t.fuel_flow(0.0, Some(50.0));
        t.fuel_flow(1.5, Some(49.99));
        let r = t.fuel_flow(3.0, Some(49.97)).unwrap();
        assert!((r - 36.0).abs() < 1e-6, "{r}");
    }
}
