//! Corners of a track that has none written down, read off a lap: where the
//! car turns tighter than [`TIGHT_RADIUS_M`], from the braking before it.
//! Kept beside the sessions (`tracks/<track>-<length>.tsv`) so that every
//! run of the track is cut at the same places, and taught to
//! [`vr_engine::tracks::learn`] so that every analysis names them.

use std::path::{Path, PathBuf};

use vr_engine::SessionRecord;
use vr_engine::tracks::{self, Bend, NUMBERED};
use vr_server::SessionStore;

use crate::lap::LapData;

/// Metres between two points the lap is read at.
pub const STEP_M: f64 = 5.0;
/// Turning tighter than this is a corner: flat-out kinks are not.
pub const TIGHT_RADIUS_M: f64 = 300.0;
/// Points either side the curvature is averaged over (15 m).
const SMOOTH: usize = 3;
/// Two turns the same way this close are one corner.
const JOIN_M: f64 = 40.0;
/// A turn shorter than this is a wobble of the line.
const SHORT_M: f64 = 15.0;
/// How much faster (m/s) a point is than the next for it to be part of
/// the braking (or lifting) before a corner.
const STILL_BRAKING_MPS: f64 = 0.05;
/// Below this speed the yaw says little of the curvature.
const SLOWEST_MPS: f64 = 5.0;

/// The corners of `lap`, named T1, T2, … from the line: none without its
/// speed and yaw rate.
pub fn detect(lap: &LapData) -> Vec<Bend> {
    let (Some(speed), Some(yaw)) = (lap.channel("speed_kmh"), lap.channel("yaw_dps")) else {
        return Vec::new();
    };
    let length = lap.length_m;
    let mut from = 0;
    let (v, k): (Vec<f64>, Vec<f64>) = (0..(length / STEP_M) as usize)
        .map(|i| {
            let d = i as f64 * STEP_M;
            let s = crate::compare::at(&lap.distance, speed, d, false, &mut from) / 3.6;
            let y = crate::compare::at(&lap.distance, yaw, d, false, &mut from).to_radians();
            (s, y / s.max(SLOWEST_MPS))
        })
        .unzip();
    let parts: Vec<(usize, usize)> = split(&runs(&smooth(&k)), &v)
        .into_iter()
        .filter(|r| (r.1 - r.0) as f64 * STEP_M >= SHORT_M)
        .collect();
    named(&parts, &v, length)
}

/// Speed (m/s) a turn must gain and then lose again for the peak between
/// to part two corners the same way.
const PARTED_MPS: f64 = 3.0;

/// The runs parted at each peak of speed inside them that the car gained
/// [`PARTED_MPS`] up to (from the run's start or the last part) and brakes
/// as much from before its end: two corners the same way, back to back.
fn split(runs: &[(usize, usize)], v: &[f64]) -> Vec<(usize, usize)> {
    let low = |r: &[f64]| r.iter().copied().fold(f64::INFINITY, f64::min);
    let mut out = Vec::new();
    for &(start, end) in runs {
        let mut first = start;
        for (i, w) in v[start..=end].windows(3).enumerate() {
            let j = start + i + 1;
            let peak = w[1] >= w[0] && w[1] > w[2];
            if peak
                && w[1] - low(&v[first..=j]) >= PARTED_MPS
                && w[1] - low(&v[j..=end]) >= PARTED_MPS
            {
                out.push((first, j));
                first = j + 1;
            }
        }
        out.push((first, end));
    }
    out
}

/// The runs of tight turning in `k` (curvature, 1/m, a point every
/// [`STEP_M`]): first and last point. Turns the same way with a short gap
/// between are one.
fn runs(k: &[f64]) -> Vec<(usize, usize)> {
    let tight = 1.0 / TIGHT_RADIUS_M;
    let mut runs: Vec<(usize, usize, bool)> = Vec::new();
    for (i, &c) in k.iter().enumerate() {
        if c.is_nan() || c.abs() <= tight {
            continue;
        }
        let left = c.is_sign_positive();
        match runs.last_mut() {
            Some(r) if r.2 == left && (i - r.1) as f64 * STEP_M <= JOIN_M => r.1 = i,
            _ => runs.push((i, i, left)),
        }
    }
    runs.into_iter().map(|r| (r.0, r.1)).collect()
}

/// The runs as corners, each from the braking before it (while the point
/// before is faster by [`STILL_BRAKING_MPS`], back to the corner before),
/// as shares of the lap to four places.
fn named(runs: &[(usize, usize)], v: &[f64], length: f64) -> Vec<Bend> {
    let share = |p: usize| ((p as f64 * STEP_M / length).min(1.0) * 1e4).round() / 1e4;
    let mut before = 0;
    runs.iter()
        .zip(NUMBERED)
        .map(|(&(start, end), name)| {
            let first = (before..start)
                .rev()
                .take_while(|&j| v[j] > v[j + 1] + STILL_BRAKING_MPS)
                .last()
                .unwrap_or(start);
            before = end;
            Bend {
                name,
                from: share(first),
                to: share(end),
            }
        })
        .collect()
}

/// Each value averaged with the [`SMOOTH`] either side of it.
fn smooth(k: &[f64]) -> Vec<f64> {
    (0..k.len())
        .map(|i| {
            let w = &k[i.saturating_sub(SMOOTH)..(i + SMOOTH + 1).min(k.len())];
            w.iter().sum::<f64>() / w.len() as f64
        })
        .collect()
}

/// Where the corners read off a track are kept.
pub fn path(dir: &Path, track: &str, length_m: f64) -> PathBuf {
    let slug: String = track
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    dir.join("tracks")
        .join(format!("{slug}-{}.tsv", length_m.round() as i64))
}

/// Whether the best lap of the track kept at `file` is to be read for its
/// corners: the first time asked in this process.
fn first_time(file: &Path) -> bool {
    static ASKED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    if asked.iter().any(|f| f == file) {
        return false;
    }
    asked.push(file.to_path_buf());
    true
}

/// The corners as kept: a line each, name, start and end as shares of the
/// lap.
pub fn to_lines(bends: &[Bend]) -> String {
    bends
        .iter()
        .map(|b| format!("{}\t{:.4}\t{:.4}\n", b.name, b.from, b.to))
        .collect()
}

/// The corners of [`to_lines`]; a line that does not read is left out.
pub fn from_lines(text: &str) -> Vec<Bend> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            let name = f.next()?;
            let name = *NUMBERED.iter().find(|n| **n == name)?;
            let from = f.next()?.parse().ok()?;
            let to = f.next()?.parse().ok()?;
            Some(Bend { name, from, to })
        })
        .collect()
}

/// Teaches the corners of the session's track when none are written down:
/// the kept ones, else those of `lap` when it is the run's best, else those
/// of the best lap, read for it. Does nothing on a known track.
pub fn learn(store: &SessionStore, record: &SessionRecord, lap: &LapData) {
    let Some(track) = record.track.as_deref() else {
        return;
    };
    let length = lap.length_m;
    if tracks::bends(track, length).is_some() {
        return;
    }
    let file = path(store.dir(), track, length);
    let kept = std::fs::read_to_string(&file)
        .map(|t| from_lines(&t))
        .unwrap_or_default();
    if !kept.is_empty() {
        tracks::learn(track, length, &kept);
        return;
    }
    let Some((best, _)) = crate::race::best_counted(record) else {
        return;
    };
    if lap.lap != best {
        // Reading the best lap teaches it: once a process, as a lap that
        // tells nothing would be read again for every other.
        if first_time(&file) {
            let want = crate::lap::Want::only(&["speed_kmh", "yaw_dps"]);
            let _ = crate::lap::load(store, &record.id, best, &want);
        }
        return;
    }
    let read = detect(lap);
    if read.is_empty() {
        return;
    }
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&file, to_lines(&read));
    tracks::learn(track, length, &read);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_corners_read_back_and_bad_lines_are_left_out() {
        let b = [
            Bend {
                name: "T1",
                from: 0.1,
                to: 0.2,
            },
            Bend {
                name: "T2",
                from: 0.55,
                to: 0.625,
            },
        ];
        let text = to_lines(&b);
        assert_eq!(text, "T1\t0.1000\t0.2000\nT2\t0.5500\t0.6250\n");
        assert_eq!(from_lines(&text), b);
        assert_eq!(
            from_lines("X\t0.1\t0.2\nT3\tx\t0.2\nT4\t0.1\nT5\t0.3\t0.4"),
            [Bend {
                name: "T5",
                from: 0.3,
                to: 0.4
            }]
        );
        assert_eq!(
            path(Path::new("/s"), "Lime Rock Park / Classic", 2459.6),
            Path::new("/s/tracks/lime-rock-park---classic-2460.tsv")
        );
    }

    #[test]
    fn tight_turning_runs_are_joined_the_same_way() {
        let t = 1.0 / TIGHT_RADIUS_M;
        let (l, r) = (0.01, -0.01);
        let mut k = vec![0.0; 60];
        // 0-3: left, 15 m: kept. 4: exactly tight, not past it.
        k[0..4].fill(l);
        k[4] = t;
        // 11-13 left, 40 m after the last: joined to the first.
        k[11..14].fill(l);
        // 14-17 right: turning the other way is another corner.
        k[14..18].fill(r);
        // 26-29 right: 45 m after, another corner; a NaN inside is no
        // turning.
        k[26..30].fill(r);
        k[30] = f64::NAN;
        // 40-42: 10 m, a wobble (left out later, as short).
        k[40..43].fill(l);
        // 50-53 left, 40 m after the wobble but past a tight right of one
        // point the other way.
        k[46] = r;
        k[50..54].fill(l);
        assert_eq!(
            runs(&k),
            [(0, 13), (14, 17), (26, 29), (40, 42), (46, 46), (50, 53)]
        );
        assert_eq!(runs(&[-t, -t, -t, -t]), [], "exactly tight either way");
    }

    #[test]
    fn two_corners_the_same_way_part_at_the_speed_between() {
        // Up exactly the margin from the start's 17 and down 5 after, the
        // top held a point: parted after the held top.
        let v = [17.0, 18.0, 20.0, 20.0, 16.0, 15.0, 18.0];
        assert_eq!(split(&[(0, 6)], &v), [(0, 3), (4, 6)]);
        // Up 5, down exactly the margin; a run starting further on.
        let v = [9.0, 9.0, 15.0, 20.0, 18.0, 17.0, 19.0];
        assert_eq!(split(&[(2, 6)], &v), [(2, 3), (4, 6)]);
        // A little short of the margin either way: one corner.
        let v = [17.1, 20.0, 15.0, 16.0];
        assert_eq!(split(&[(0, 3)], &v), [(0, 3)]);
        let v = [15.0, 20.0, 17.1, 18.0];
        assert_eq!(split(&[(0, 3)], &v), [(0, 3)]);
        // Two peaks: three corners, the second gain from the first part's
        // end; and runs kept apart.
        let v = [10.0, 14.0, 10.0, 14.0, 10.0, 30.0, 31.0];
        assert_eq!(
            split(&[(0, 4), (5, 6)], &v),
            [(0, 1), (2, 3), (4, 4), (5, 6)]
        );
    }

    #[test]
    fn a_corner_starts_where_the_braking_for_it_does() {
        // 20 m/s steady, braking 1 m/s a point into a turn at 8-9, then a
        // point a little faster than the next (by less than the margin),
        // then braking again into 14-15.
        let mut v = vec![20.0; 20];
        for (i, s) in [19.0, 18.0, 17.0, 16.5].iter().enumerate() {
            v[4 + i] = *s;
        }
        v[8] = 16.0;
        v[9] = 16.0;
        v[10] = 16.0 + STILL_BRAKING_MPS;
        v[11] = 16.0;
        v[12] = 15.0;
        v[13] = 14.0;
        v[14] = 13.0;
        let b = named(&[(8, 9), (14, 15)], &v, 100.0);
        assert_eq!(
            b,
            [
                Bend {
                    name: "T1",
                    from: 0.15,
                    to: 0.45
                },
                Bend {
                    name: "T2",
                    from: 0.55,
                    to: 0.75
                }
            ]
        );
        // Past the end of the lap, the line.
        assert_eq!(named(&[(1, 30)], &[1.0; 31], 100.0)[0].to, 1.0);
        // 1/3 of the lap to four places.
        assert_eq!(named(&[(2, 4)], &[1.0; 5], 30.0)[0].from, 0.3333);
        // A corner from the very first point.
        assert_eq!(named(&[(0, 2)], &[5.0, 4.0, 3.0], 100.0)[0].from, 0.0);
    }

    #[test]
    fn the_best_lap_is_read_once_for_a_track() {
        let (a, b) = (Path::new("/t/first-1.tsv"), Path::new("/t/second-1.tsv"));
        assert!(first_time(a));
        assert!(!first_time(a));
        assert!(first_time(b));
    }

    #[test]
    fn smoothing_averages_the_points_either_side() {
        let k = [0.0, 0.0, 0.0, 7.0, 0.0, 0.0, 0.0, 0.0];
        let s = smooth(&k);
        assert_eq!(s[3], 1.0);
        assert_eq!(s[0], 7.0 / 4.0, "fewer points at the ends");
        assert_eq!(s[7], 0.0);
    }
}
