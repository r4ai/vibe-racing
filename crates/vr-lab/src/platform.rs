//! The car's platform: how high it rides front and rear at each speed
//! (the rake the aero works with), where it touches the ground, and how
//! fast the dampers move.
//!
//! Downforce pushes the car down as the speed rises: the ride heights by
//! speed band show how much, and whether the rake holds. A ride height at
//! or under [`BOTTOM_MM`] is the floor on the road. The damper speeds are
//! read as the share of time in each band: the slow ones are the car's
//! weight moving (roll, pitch), the fast ones the road and the kerbs.

use serde::Serialize;

use crate::lap::{LapData, WHEELS, row_seconds, speed_band};

/// Slower than this the car is in the pits: not read.
pub const MIN_KMH: f64 = 30.0;
/// A ride height at or under this is the floor on the road, mm.
pub const BOTTOM_MM: f64 = 5.0;
/// Damper speed, mm/s, from which it is fast either way: under it the
/// car's weight moving, over it the road and the kerbs. Bump above zero,
/// rebound below.
pub const FAST_MMS: f64 = 100.0;
/// The rake lost (or gained) from slow to fast past this, mm: one end
/// sinks more than the other and the aero balance moves.
pub const RAKE_MM: f64 = 5.0;
/// The damper histogram: bins this wide, mm/s, out to [`HIST_MMS`] either
/// way; faster goes in the end bins.
pub const BIN_MMS: f64 = 25.0;
pub const HIST_MMS: f64 = 250.0;
/// Bins of the histogram: rebound from -[`HIST_MMS`], then bump to it.
pub const BINS: usize = 20;

/// The histogram bin of a damper speed, mm/s.
pub fn bin(mms: f64) -> usize {
    (((mms + HIST_MMS) / BIN_MMS).floor().max(0.0) as usize).min(BINS - 1)
}

/// Bump against rebound time past this share apart, of the time moving.
pub const LOPSIDED: f64 = 0.15;

/// Mean ride heights front and rear in one speed band, mm.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Heights {
    pub front_mm: f64,
    pub rear_mm: f64,
    pub seconds: f64,
}

impl Heights {
    pub fn rake_mm(&self) -> f64 {
        self.rear_mm - self.front_mm
    }
}

/// One wheel's damper: the share of time in each band, fast rebound to
/// fast bump.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Damper {
    /// Fast rebound, slow rebound, slow bump, fast bump; a share of the
    /// time, summing to 1.
    pub share: [f64; 4],
    /// The share of time in each [`BIN_MMS`] bin, [`bin`]: summing to 1.
    pub histogram: [f64; BINS],
}

impl Damper {
    /// Bump minus rebound, of the time moving.
    pub fn lopsided(&self) -> f64 {
        self.share[2] + self.share[3] - self.share[0] - self.share[1]
    }

    /// The share of time fast either way.
    pub fn fast(&self) -> f64 {
        self.share[0] + self.share[3]
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Platform {
    /// Per speed band: none where the car never was there.
    pub bands: [Option<Heights>; 3],
    /// Per wheel (lf, rf, lr, rr): metres on the ground.
    pub bottom_m: [Option<f64>; 4],
    /// Per wheel: the lowest ride height, mm.
    pub lowest_mm: [Option<f64>; 4],
    pub dampers: [Option<Damper>; 4],
}

/// A change the platform asks for.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    pub at: &'static str,
    pub symptom: String,
    pub change: &'static str,
}

/// The platform of laps together.
pub fn platform(laps: &[&LapData]) -> Option<Platform> {
    let mut sums = [[0.0_f64; 3]; 3];
    let mut bottom = [None::<f64>; 4];
    let mut lowest = [None::<f64>; 4];
    let mut damper = [None::<[f64; 4]>; 4];
    let mut histogram = [[0.0_f64; BINS]; 4];
    // Seconds each damper was read moving: what its shares are of.
    let mut read = [0.0; 4];
    let mut any = false;
    for l in laps {
        let Some(speed) = l.channel("speed_kmh") else {
            continue;
        };
        let ride: Vec<Option<&[f64]>> = WHEELS
            .iter()
            .map(|(w, _)| l.channel(&format!("{w}ride_mm")))
            .collect();
        let shock: Vec<Option<&[f64]>> = WHEELS
            .iter()
            .map(|(w, _)| l.channel(&format!("{w}shock_mps")))
            .collect();
        for i in 0..l.time.len().saturating_sub(1) {
            let v = speed[i];
            let Some(dt) = row_seconds(&l.time, i).filter(|_| v.is_finite() && v >= MIN_KMH) else {
                continue;
            };
            let m = v / 3.6 * dt;
            let at = |k: usize| ride[k].map(|r| r[i]).filter(|x| x.is_finite());
            for k in 0..4 {
                if let Some(h) = at(k) {
                    any = true;
                    lowest[k] = Some(lowest[k].map_or(h, |x: f64| x.min(h)));
                    let b = bottom[k].get_or_insert(0.0);
                    if h <= BOTTOM_MM {
                        *b += m;
                    }
                }
                // Standing still says nothing of either way.
                if let Some(s) = shock[k]
                    .map(|s| s[i] * 1000.0)
                    .filter(|x| x.is_finite() && *x != 0.0)
                {
                    let d = damper[k].get_or_insert([0.0; 4]);
                    let j = if s <= -FAST_MMS {
                        0
                    } else if s.is_sign_negative() {
                        1
                    } else if s < FAST_MMS {
                        2
                    } else {
                        3
                    };
                    d[j] += dt;
                    histogram[k][bin(s)] += dt;
                    read[k] += dt;
                }
            }
            let axle = |a: usize, b: usize| Some((at(a)? + at(b)?) / 2.0);
            if let (Some(f), Some(r), Some(b)) = (axle(0, 1), axle(2, 3), speed_band(v)) {
                sums[b][0] += f * dt;
                sums[b][1] += r * dt;
                sums[b][2] += dt;
            }
        }
    }
    let any_damper = damper.iter().any(Option::is_some);
    (any || any_damper).then(|| Platform {
        bands: sums.map(|[f, r, s]| {
            (s > 0.0).then(|| Heights {
                front_mm: f / s,
                rear_mm: r / s,
                seconds: s,
            })
        }),
        bottom_m: bottom,
        lowest_mm: lowest,
        dampers: std::array::from_fn(|k| {
            damper[k].map(|d| Damper {
                share: d.map(|x| x / read[k]),
                histogram: histogram[k].map(|x| x / read[k]),
            })
        }),
    })
}

/// What the platform asks of the setup: the floor on the road, the rake
/// lost with speed, and dampers that move one way much more than the
/// other.
pub fn changes(p: &Platform) -> Vec<Change> {
    let mut out = Vec::new();
    for (pair, at) in [((0, 1), "前"), ((2, 3), "後ろ")] {
        let m = [pair.0, pair.1]
            .iter()
            .filter_map(|&k| p.bottom_m[k])
            .fold(0.0_f64, f64::max);
        if m > 0.0 {
            out.push(Change {
                at,
                symptom: format!("床が路面に当たっている（{m:.0} m、車高 {BOTTOM_MM:.0} mm 以下）"),
                change: "車高を 1〜2 mm 上げるか、バネかバンプストップを硬く",
            });
        }
    }
    if let (Some(slow), Some(fast)) = (p.bands[0], p.bands[2]) {
        let lost = slow.rake_mm() - fast.rake_mm();
        if lost >= RAKE_MM {
            out.push(Change {
                at: "前後",
                symptom: format!(
                    "高速でレーキが {lost:.0} mm 減る（低速 {:.0} → 高速 {:.0} mm）: 高速でリアが沈む",
                    slow.rake_mm(),
                    fast.rake_mm()
                ),
                change: "高速コーナーでアンダーなら、リアのバネを硬くするか車高を上げる",
            });
        } else if -lost >= RAKE_MM {
            out.push(Change {
                at: "前後",
                symptom: format!(
                    "高速でレーキが {:.0} mm 増える（低速 {:.0} → 高速 {:.0} mm）: 高速でフロントが沈む",
                    -lost,
                    slow.rake_mm(),
                    fast.rake_mm()
                ),
                change: "高速コーナーでオーバーなら、フロントのバネを硬くするか車高を上げる",
            });
        }
    }
    for (k, d) in p.dampers.iter().enumerate() {
        let Some(d) = d else { continue };
        let side = d.lopsided();
        if side.abs() >= LOPSIDED {
            out.push(Change {
                at: WHEELS[k].1,
                symptom: format!(
                    "ダンパーが{}側に {:.0} % 多く動いている",
                    if side.is_sign_positive() {
                        "縮み"
                    } else {
                        "伸び"
                    },
                    side.abs() * 100.0
                ),
                change: if side.is_sign_positive() {
                    "車高が下がり続けていないか確かめ、伸び側の減衰を弱める"
                } else {
                    "伸び側の減衰を強める"
                },
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    /// A lap of 10 rows a second apart at `kmh`, each wheel's ride height
    /// and damper speed (m/s) as given.
    fn lap(
        kmh: &[f64],
        ride: impl Fn(usize, usize) -> f64,
        shock: impl Fn(usize, usize) -> f64,
    ) -> LapData {
        let n = kmh.len();
        let mut channels = BTreeMap::new();
        channels.insert("speed_kmh".to_string(), kmh.to_vec());
        for (k, (w, _)) in WHEELS.iter().enumerate() {
            channels.insert(format!("{w}ride_mm"), (0..n).map(|i| ride(k, i)).collect());
            channels.insert(
                format!("{w}shock_mps"),
                (0..n).map(|i| shock(k, i)).collect(),
            );
        }
        LapData {
            session: "s".into(),
            lap: 1,
            time_s: None,
            length_m: 1000.0,
            source: crate::lap::Source::Lake,
            distance: (0..n).map(|i| i as f64).collect(),
            time: (0..n).map(|i| i as f64).collect(),
            channels,
            x: Vec::new(),
            y: Vec::new(),
        }
    }

    #[test]
    fn ride_heights_by_speed_and_the_floor() {
        let kmh = [80.0, 80.0, 180.0, 180.0, 180.0, 20.0];
        // Front 50 slow, 40 fast; rear 60 slow, 44 fast but the left rear
        // touches at the third row (50 m at 180 km/h).
        let ride = |k: usize, i: usize| {
            let fast = kmh[i] > 100.0;
            match (k < 2, fast) {
                (true, false) => 50.0,
                (true, true) => 40.0,
                (false, false) => 60.0,
                (false, true) => {
                    if k == 2 && i == 2 {
                        5.0
                    } else {
                        44.0
                    }
                }
            }
        };
        let l = lap(&kmh, ride, |_, _| 0.0);
        let p = platform(&[&l]).unwrap();
        let slow = p.bands[0].unwrap();
        assert_eq!(
            (slow.front_mm, slow.rear_mm, slow.seconds, slow.rake_mm()),
            (50.0, 60.0, 2.0, 10.0)
        );
        assert_eq!(p.bands[1], None);
        let fast = p.bands[2].unwrap();
        assert_eq!(
            fast.seconds, 3.0,
            "the last row stands for no time, the slow one is not read"
        );
        assert_eq!(fast.front_mm, 40.0);
        assert_eq!(fast.rear_mm, (24.5 + 44.0 + 44.0) / 3.0);
        assert_eq!(p.bottom_m, [Some(0.0), Some(0.0), Some(50.0), Some(0.0)]);
        assert_eq!(p.lowest_mm, [Some(40.0), Some(40.0), Some(5.0), Some(44.0)]);
        let c = changes(&p);
        assert_eq!(c[0].at, "後ろ");
        assert_eq!(
            c[0].symptom,
            "床が路面に当たっている（50 m、車高 5 mm 以下）"
        );
        assert_eq!(c[1].at, "前後");
        assert_eq!(
            c[1].symptom,
            "高速でレーキが 12 mm 減る（低速 10 → 高速 -2 mm）: 高速でリアが沈む"
        );
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn the_rake_lost_and_gained_from_its_threshold() {
        let p = |slow: (f64, f64), fast: (f64, f64)| Platform {
            bands: [
                Some(Heights {
                    front_mm: slow.0,
                    rear_mm: slow.1,
                    seconds: 1.0,
                }),
                None,
                Some(Heights {
                    front_mm: fast.0,
                    rear_mm: fast.1,
                    seconds: 1.0,
                }),
            ],
            bottom_m: [None; 4],
            lowest_mm: [None; 4],
            dampers: [None; 4],
        };
        let said = |p: Platform| {
            changes(&p)
                .into_iter()
                .map(|c| c.symptom)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            said(p((50.0, 60.0), (40.0, 45.0))),
            ["高速でレーキが 5 mm 減る（低速 10 → 高速 5 mm）: 高速でリアが沈む"]
        );
        assert!(said(p((50.0, 60.0), (40.0, 45.1))).is_empty());
        assert_eq!(
            said(p((50.0, 60.0), (40.0, 55.0))),
            ["高速でレーキが 5 mm 増える（低速 10 → 高速 15 mm）: 高速でフロントが沈む"]
        );
        assert!(said(p((50.0, 60.0), (40.0, 54.9))).is_empty());
    }

    #[test]
    fn a_damper_speed_falls_in_its_bin() {
        assert_eq!(bin(-250.0), 0);
        assert_eq!(bin(-1000.0), 0, "faster: the end bin");
        assert_eq!(bin(-225.1), 0);
        assert_eq!(bin(-225.0), 1);
        assert_eq!(bin(-0.1), 9);
        assert_eq!(bin(0.0), 10);
        assert_eq!(bin(24.9), 10);
        assert_eq!(bin(25.0), 11);
        assert_eq!(bin(249.9), 19);
        assert_eq!(bin(250.0), 19);
        assert_eq!(bin(1000.0), 19);
    }

    #[test]
    fn dampers_by_band_and_way() {
        // Rebound fast, rebound slow, bump slow, bump fast, m/s.
        let speeds = [-0.2, -0.1, -0.01, 0.0, 0.01, 0.099, 0.1, 0.3, 0.05];
        let kmh = vec![100.0; speeds.len() + 1];
        let l = lap(
            &kmh,
            |_, _| 50.0,
            |k, i| {
                if k == 0 {
                    speeds.get(i).copied().unwrap_or(0.0)
                } else {
                    0.0
                }
            },
        );
        let p = platform(&[&l]).unwrap();
        let d = p.dampers[0].unwrap();
        assert_eq!(d.share.map(|s| s * 8.0), [2.0, 1.0, 3.0, 2.0]);
        // -200 -100 -10 | 10 50 99 100 300 (past the end: the last bin).
        let mut bins = [0.0; BINS];
        for b in [2, 6, 9, 10, 12, 13, 14, 19] {
            bins[b] = 1.0;
        }
        assert_eq!(d.histogram.map(|s| s * 8.0), bins);
        assert_eq!((d.lopsided(), d.fast()), (0.25, 0.5));
        assert_eq!(p.dampers[1], None, "never moved");
        let c = changes(&p);
        assert_eq!(c.len(), 1, "{c:?}");
        assert_eq!(c[0].symptom, "ダンパーが縮み側に 25 % 多く動いている");
        assert_eq!(
            c[0].change,
            "車高が下がり続けていないか確かめ、伸び側の減衰を弱める"
        );
        // Rebound: the other way.
        let rebound = Platform {
            bands: [None; 3],
            bottom_m: [None; 4],
            lowest_mm: [None; 4],
            dampers: [
                Some(Damper {
                    share: [0.2, 0.375, 0.3, 0.125],
                    histogram: [0.0; BINS],
                }),
                Some(Damper {
                    share: [0.2, 0.37, 0.3, 0.13],
                    histogram: [0.0; BINS],
                }),
                None,
                None,
            ],
        };
        let c = changes(&rebound);
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].at, c[0].change), ("左前", "伸び側の減衰を強める"));
        // Nothing to read without the channels or the speed.
        let mut bare = l.clone();
        bare.channels.retain(|k, _| k == "speed_kmh");
        assert_eq!(platform(&[&bare]), None);
        let mut still = l.clone();
        still.channels.remove("speed_kmh");
        assert_eq!(platform(&[&still]), None);
    }

    #[test]
    fn rows_that_stand_for_no_time_are_not_read() {
        // A 2 s row on the floor, then a repeated time, an endless speed
        // and a lost time, each lower still: none of those three is read.
        let kmh = [180.0, 180.0, f64::INFINITY, 180.0, 180.0];
        let ride = |k: usize, i: usize| {
            if k == 0 {
                [4.0, 1.0, 2.0, 3.0, 50.0][i]
            } else {
                50.0
            }
        };
        let mut l = lap(&kmh, ride, |_, _| 0.0);
        l.time = vec![0.0, 2.0, 2.0, 3.0, f64::NAN];
        let p = platform(&[&l]).unwrap();
        assert_eq!(p.lowest_mm[0], Some(4.0));
        assert_eq!(p.bottom_m[0], Some(100.0), "50 m/s for 2 s");
        let fast = p.bands[2].unwrap();
        assert_eq!(
            (fast.seconds, fast.front_mm, fast.rear_mm),
            (2.0, 27.0, 50.0),
            "front (4 + 50) / 2"
        );
    }
}
