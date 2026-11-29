//! How fast the other cars go. The game tells the player's speed only; every
//! car's place on the lap is told 60 times a second, and the way it moves
//! along the lap is its speed on the track.

use std::collections::{HashMap, VecDeque};

use vr_core::{Frame, TrackSurface};

/// The speed is the distance over this much session time: shorter and the
/// network's corrections show, longer and a car braking is seen late.
const WINDOW_S: f64 = 0.5;
/// Less is not enough to tell.
const MIN_S: f64 = 0.1;
/// More between two samples: the session was paused or the car not seen.
const MAX_STEP_S: f64 = 1.0;
/// Faster than this the car was put somewhere (towed, reset), not driven.
const MAX_MPS: f64 = 150.0;
/// Session times are sums of ticks: equal within this.
const EPS_S: f64 = 1e-6;

#[derive(Debug, Default)]
pub struct Motion {
    /// Per car: session time, and laps driven since the first sample.
    seen: HashMap<usize, VecDeque<(f64, f64)>>,
    /// Per car: the place on the lap last seen.
    last_pct: HashMap<usize, f64>,
}

impl Motion {
    /// Fills in the speed of the cars the game does not tell it of.
    pub fn apply(&mut self, f: &mut Frame) {
        let t = f.session.time_s;
        let Some(length) = f
            .session
            .track
            .as_ref()
            .and_then(|t| t.length_m)
            .filter(|l| *l > 0.0)
        else {
            self.seen.clear();
            self.last_pct.clear();
            return;
        };
        let present: Vec<usize> = f.cars.iter().map(|c| c.idx).collect();
        self.seen.retain(|i, _| present.contains(i));
        self.last_pct.retain(|i, _| present.contains(i));
        for car in &mut f.cars {
            let pct = car
                .lap_dist_pct
                .filter(|_| car.surface != TrackSurface::NotInWorld);
            let Some(pct) = pct else {
                self.seen.remove(&car.idx);
                self.last_pct.remove(&car.idx);
                continue;
            };
            let samples = self.seen.entry(car.idx).or_default();
            let before = self.last_pct.insert(car.idx, pct);
            let next = match (samples.back(), before) {
                (Some(&(was_t, laps)), Some(was)) => {
                    let dt = t - was_t;
                    let step = wrap(pct - was);
                    if dt == 0.0 && step == 0.0 {
                        // The same sample again.
                        None
                    } else if dt <= 0.0 || dt > MAX_STEP_S || step.abs() * length / dt > MAX_MPS {
                        samples.clear();
                        Some(0.0)
                    } else {
                        Some(laps + step)
                    }
                }
                _ => {
                    samples.clear();
                    Some(0.0)
                }
            };
            if let Some(next) = next {
                samples.push_back((t, next));
            }
            // The newest sample is now's, so at least two stay.
            while samples.get(1).is_some_and(|s| t - s.0 >= WINDOW_S - EPS_S) {
                samples.pop_front();
            }
            if car.extra.speed_mps.is_some() {
                continue;
            }
            let (Some(&(t0, l0)), Some(&(t1, l1))) = (samples.front(), samples.back()) else {
                continue;
            };
            if t1 - t0 >= MIN_S - EPS_S {
                car.extra.speed_mps = Some(((l1 - l0) * length / (t1 - t0)).max(0.0));
            }
        }
    }
}

/// A step across the line is a small one.
fn wrap(d: f64) -> f64 {
    if d > 0.5 {
        d - 1.0
    } else if d < -0.5 {
        d + 1.0
    } else {
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vr_core::{CarState, SessionState, TrackInfo};

    fn frame(t: f64, cars: &[(usize, Option<f64>)]) -> Frame {
        Frame {
            game: "iracing".into(),
            tick: 0,
            timestamp_ms: 0,
            session: SessionState {
                session_num: 0,
                kind: vr_core::SessionKind::Race,
                phase: vr_core::SessionPhase::Racing,
                time_s: t,
                time_remaining_s: None,
                laps_remaining: None,
                laps_total: None,
                flags: Vec::new(),
                track: Some(TrackInfo {
                    name: "Ring".into(),
                    length_m: Some(4000.0),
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
            player_car_idx: None,
            player: None,
            cars: cars
                .iter()
                .map(|&(idx, pct)| CarState {
                    idx,
                    number: idx.to_string(),
                    driver: String::new(),
                    team: None,
                    car_name: None,
                    class_name: None,
                    class_id: None,
                    rating: None,
                    is_player: false,
                    position: None,
                    class_position: None,
                    lap: None,
                    laps_completed: None,
                    lap_dist_pct: pct,
                    on_pit_road: false,
                    surface: TrackSurface::OnTrack,
                    last_lap_s: None,
                    best_lap_s: None,
                    gap_to_leader_s: None,
                    est_lap_s: None,
                    extra: Default::default(),
                })
                .collect(),
            weather: None,
        }
    }

    fn speeds(m: &mut Motion, t: f64, cars: &[(usize, Option<f64>)]) -> Vec<Option<f64>> {
        let mut f = frame(t, cars);
        m.apply(&mut f);
        f.cars.iter().map(|c| c.extra.speed_mps).collect()
    }

    fn close(a: Option<f64>, b: f64) -> bool {
        a.is_some_and(|a| (a - b).abs() < 1e-6)
    }

    #[test]
    fn speed_is_the_way_along_the_lap() {
        let mut m = Motion::default();
        // 0.5 % of 4000 m per 1/10 s: 200 m/s would be a jump, so 0.1 %: 40 m/s.
        assert_eq!(speeds(&mut m, 10.0, &[(1, Some(0.5))]), [None]);
        assert_eq!(
            speeds(&mut m, 10.05, &[(1, Some(0.5005))]),
            [None],
            "too short"
        );
        let s = speeds(&mut m, 10.1, &[(1, Some(0.501))]);
        assert!(close(s[0], 40.0), "{s:?}");
        // Across the line.
        let mut m = Motion::default();
        speeds(&mut m, 0.0, &[(2, Some(0.999))]);
        let s = speeds(&mut m, 0.2, &[(2, Some(0.001))]);
        assert!(close(s[0], 40.0), "{s:?}");
        // Over the last half second only: the car stopped.
        let mut m = Motion::default();
        for (t, pct) in [(0.0, 0.1), (0.25, 0.1025), (0.5, 0.105)] {
            speeds(&mut m, t, &[(3, Some(pct))]);
        }
        for t in [0.75, 1.0] {
            speeds(&mut m, t, &[(3, Some(0.105))]);
        }
        let s = speeds(&mut m, 1.25, &[(3, Some(0.105))]);
        assert!(close(s[0], 0.0), "{s:?}");
        // Backwards along the lap is standing still.
        let s = speeds(&mut m, 1.5, &[(3, Some(0.1045))]);
        assert!(close(s[0], 0.0), "{s:?}");
    }

    #[test]
    fn jumps_and_gaps_start_again() {
        let mut m = Motion::default();
        speeds(&mut m, 0.0, &[(1, Some(0.1))]);
        // 0.4 of the lap in 0.2 s: towed.
        assert_eq!(speeds(&mut m, 0.2, &[(1, Some(0.5))]), [None]);
        let s = speeds(&mut m, 0.4, &[(1, Some(0.502))]);
        assert!(close(s[0], 40.0), "{s:?}");
        // A second without samples.
        assert_eq!(speeds(&mut m, 1.41, &[(1, Some(0.6))]), [None]);
        // Out of the world, then back.
        assert_eq!(speeds(&mut m, 1.5, &[(1, None)]), [None]);
        assert_eq!(speeds(&mut m, 1.6, &[(1, Some(0.7))]), [None]);
        // The clock went back.
        speeds(&mut m, 1.8, &[(1, Some(0.702))]);
        assert_eq!(speeds(&mut m, 1.0, &[(1, Some(0.704))]), [None]);
        // The same sample again changes nothing.
        let mut m = Motion::default();
        speeds(&mut m, 0.0, &[(1, Some(0.1))]);
        speeds(&mut m, 0.2, &[(1, Some(0.102))]);
        let s = speeds(&mut m, 0.2, &[(1, Some(0.102))]);
        assert!(close(s[0], 40.0), "{s:?}");
    }

    #[test]
    fn told_speeds_and_unknown_tracks_stay() {
        let mut m = Motion::default();
        let mut f = frame(0.0, &[(1, Some(0.1))]);
        m.apply(&mut f);
        let mut f = frame(0.2, &[(1, Some(0.102))]);
        f.cars[0].extra.speed_mps = Some(12.0);
        m.apply(&mut f);
        assert_eq!(f.cars[0].extra.speed_mps, Some(12.0));
        let mut f = frame(0.4, &[(1, Some(0.104))]);
        f.session.track = None;
        m.apply(&mut f);
        assert_eq!(f.cars[0].extra.speed_mps, None);
        // Forgotten with the track: starts again.
        assert_eq!(speeds(&mut m, 0.6, &[(1, Some(0.106))]), [None]);
        // A car that left is forgotten.
        speeds(&mut m, 0.8, &[(1, Some(0.108)), (2, Some(0.5))]);
        speeds(&mut m, 1.0, &[(2, Some(0.502))]);
        assert_eq!(m.seen.len(), 1);
        assert_eq!(wrap(0.25), 0.25);
        assert_eq!(wrap(0.75), -0.25);
        assert_eq!(wrap(-0.75), 0.25);
        // Half a lap either way stays as it is.
        assert_eq!(wrap(0.5), 0.5);
        assert_eq!(wrap(-0.5), -0.5);
        // A track of no length tells no speed.
        let mut m = Motion::default();
        for (t, pct) in [(0.0, 0.1), (0.2, 0.102)] {
            let mut f = frame(t, &[(1, Some(pct))]);
            f.session.track.as_mut().unwrap().length_m = Some(0.0);
            m.apply(&mut f);
            assert_eq!(f.cars[0].extra.speed_mps, None);
        }
    }

    #[test]
    fn the_limits_of_a_sample() {
        // A second apart is still driven; a little more is a gap.
        let mut m = Motion::default();
        speeds(&mut m, 0.0, &[(1, Some(0.1))]);
        let s = speeds(&mut m, 1.0, &[(1, Some(0.11))]);
        assert!(close(s[0], 40.0), "{s:?}");
        let mut m = Motion::default();
        speeds(&mut m, 0.0, &[(1, Some(0.1))]);
        assert_eq!(speeds(&mut m, 1.2, &[(1, Some(0.112))]), [None]);
        // 40 m in a tenth of a second is a jump, not 400 m/s.
        let mut m = Motion::default();
        speeds(&mut m, 0.0, &[(1, Some(0.1))]);
        assert_eq!(speeds(&mut m, 0.1, &[(1, Some(0.11))]), [None]);
        // Exactly 150 m/s is still driven (3/128 of 1600 m in 1/4 s).
        let mut m = Motion::default();
        let mut at = |t: f64, pct: f64| {
            let mut f = frame(t, &[(1, Some(pct))]);
            f.session.track.as_mut().unwrap().length_m = Some(1600.0);
            m.apply(&mut f);
            f.cars[0].extra.speed_mps
        };
        at(0.0, 0.25);
        assert_eq!(at(0.25, 0.25 + 3.0 / 128.0), Some(150.0));
        // After the clock went back, the speed is of the samples since.
        let mut m = Motion::default();
        speeds(&mut m, 1.6, &[(1, Some(0.7))]);
        speeds(&mut m, 1.8, &[(1, Some(0.702))]);
        speeds(&mut m, 1.0, &[(1, Some(0.704))]);
        let s = speeds(&mut m, 1.2, &[(1, Some(0.706))]);
        assert!(close(s[0], 40.0), "{s:?}");
        // Over the half second, not the last step: 40 m/s, then standing.
        let mut m = Motion::default();
        for (t, pct) in [(0.0, 0.1), (0.25, 0.1025)] {
            speeds(&mut m, t, &[(1, Some(pct))]);
        }
        let s = speeds(&mut m, 0.5, &[(1, Some(0.1025))]);
        assert!(close(s[0], 20.0), "{s:?}");
        // 0.7 - 0.2 is a hair under half a second in floating point: still
        // half a second, so the sample before it goes.
        let mut m = Motion::default();
        for (t, pct) in [(0.0, 0.1), (0.2, 0.102)] {
            speeds(&mut m, t, &[(1, Some(pct))]);
        }
        let s = speeds(&mut m, 0.7, &[(1, Some(0.102))]);
        assert!(close(s[0], 0.0), "{s:?}");
    }
}
