//! What RaceRoom does not tell but follows from what it told before: which
//! session this is, whether it was restarted, and the fuel flow.

use std::collections::VecDeque;

/// What makes one session differ from the next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub kind: i64,
    pub iteration: i64,
    pub event: i64,
    pub track: i64,
    pub layout: i64,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    pub session_num: i32,
    pub uid: i64,
}

/// The game clock going back by more than this is a restart.
const RESTART_S: f64 = 1.0;
/// Fuel flow over this window.
const FUEL_WINDOW_S: f64 = 3.0;
const FUEL_MIN_S: f64 = 1.5;

#[derive(Debug, Default)]
pub struct Tracker {
    key: Option<Key>,
    session_num: i32,
    restarts: i64,
    last_time: Option<f64>,
    last_laps: Option<i64>,
    fuel: VecDeque<(f64, f64)>,
    fuel_rate: Option<f64>,
}

impl Tracker {
    fn reset(&mut self) {
        self.last_time = None;
        self.last_laps = None;
        self.fuel.clear();
        self.fuel_rate = None;
    }

    /// Advance to a sample of session `key` at game time `time_s`, the
    /// player having completed `laps`.
    pub fn begin(&mut self, key: Key, time_s: f64, laps: Option<i64>) -> Moment {
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
            self.session_num += 1;
            self.restarts = 0;
            self.reset();
        } else {
            let back = self
                .last_time
                .is_some_and(|before| time_s < before - RESTART_S);
            let fewer = laps.zip(self.last_laps).is_some_and(|(now, b)| now < b);
            if back || fewer {
                self.restarts += 1;
                self.reset();
            }
        }
        self.last_time = Some(time_s);
        self.last_laps = laps.or(self.last_laps);
        Moment {
            session_num: self.session_num,
            uid: self.key.as_ref().map_or(0, Key::hash) + self.restarts,
        }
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
        // Time never goes back here (that cleared the window above), so a
        // sample at another time is a later one.
        if self.fuel.back().is_none_or(|(t, _)| time_s != *t) {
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

    /// FNV-1a of `key(1)`'s debug text, masked to 31 bits.
    const PINNED_HASH: i64 = 213_868_005;

    fn key(kind: i64) -> Key {
        Key {
            kind,
            iteration: 1,
            event: -1,
            track: 1693,
            layout: 1694,
        }
    }

    #[test]
    fn a_new_session_or_a_restart_changes_the_ids() {
        let mut t = Tracker::default();
        let a = t.begin(key(0), 10.0, Some(2));
        assert_eq!(a.session_num, 1);
        assert_eq!(t.begin(key(0), 11.0, Some(2)), a, "same session");
        // Back by exactly the limit: the same session still.
        assert_eq!(t.begin(key(0), 10.0, Some(2)), a);
        // Back by more: restarted, same number, new uid.
        let b = t.begin(key(0), 8.99, Some(2));
        assert_eq!(b.session_num, 1);
        assert_eq!(b.uid, a.uid + 1);
        // Fewer laps: restarted.
        let c = t.begin(key(0), 20.0, Some(1));
        assert_eq!(c.uid, a.uid + 2);
        // Unknown laps do not count.
        assert_eq!(t.begin(key(0), 21.0, None), c);
        // Qualifying: a new number.
        let q = t.begin(key(1), 0.5, Some(0));
        assert_eq!(q.session_num, 2);
        assert_ne!(q.uid, a.uid);
        assert_eq!(key(1).hash(), q.uid, "no restarts counted");
        assert_eq!(key(1).hash(), PINNED_HASH, "stable across builds");
    }

    #[test]
    fn a_restart_forgets_the_fuel() {
        let mut t = Tracker::default();
        t.begin(key(0), 20.0, Some(5));
        t.fuel_flow(20.0, Some(50.0));
        t.begin(key(0), 22.0, Some(5));
        assert_eq!(t.fuel_flow(22.0, Some(49.0)), Some(1800.0));
        t.begin(key(0), 23.0, Some(1));
        assert_eq!(t.fuel_flow(23.0, None), None, "restarted");
    }

    #[test]
    fn fuel_flow_over_a_window() {
        let mut t = Tracker::default();
        assert_eq!(t.fuel_flow(0.0, Some(50.0)), None);
        assert_eq!(t.fuel_flow(1.0, Some(49.99)), None, "too short");
        // 0.015 L in 1.5 s: 36 L/h.
        let lph = t.fuel_flow(1.5, Some(49.985)).unwrap();
        assert!((lph - 36.0).abs() < 1e-6, "{lph}");
        assert_eq!(t.fuel_flow(1.6, None), Some(lph), "kept when unknown");
        // Refuelled: starts again.
        assert_eq!(t.fuel_flow(2.0, Some(80.0)), None);
        // Up by just the slosh allowance: not a refuel.
        let mut s = Tracker::default();
        s.fuel_flow(0.0, Some(10.0));
        s.fuel_flow(1.0, Some(10.0 + 0.05));
        assert_eq!(s.fuel_flow(2.0, Some(9.0)), Some(1800.0));
        // A sample exactly a window old still counts.
        let mut e = Tracker::default();
        e.fuel_flow(0.0, Some(10.0));
        e.fuel_flow(1.0, Some(9.5));
        assert_eq!(e.fuel_flow(3.0, Some(9.0)), Some(1200.0));
        // The same sample again: kept.
        assert_eq!(s.fuel_flow(2.0, Some(9.0)), Some(1800.0));
        // Back in time: starts again too.
        t.fuel_flow(5.0, Some(79.0));
        assert_eq!(t.fuel_flow(4.0, Some(79.0)), None);
        // Old samples fall out of the window.
        let mut t = Tracker::default();
        t.fuel_flow(0.0, Some(10.0));
        t.fuel_flow(2.0, Some(9.0));
        let r = t.fuel_flow(4.0, Some(9.0)).unwrap();
        assert_eq!(r, 0.0, "the 2 s sample is the oldest: no use since");
    }
}
