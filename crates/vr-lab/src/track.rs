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
/// The points a lap of `length` metres is read at, one every [`STEP_M`].
fn points(length: f64) -> usize {
    (length / STEP_M) as usize
}

/// A run of turning from its first point to its last as long as
/// [`SHORT_M`] at least: a corner, not a wobble of the line.
fn long_enough((first, last): (usize, usize)) -> bool {
    (last - first) as f64 * STEP_M >= SHORT_M
}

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
    let throttle = lap.channel("throttle_pct");
    let mut full = Vec::new();
    let (v, k): (Vec<f64>, Vec<f64>) = (0..points(length))
        .map(|i| {
            let d = i as f64 * STEP_M;
            let s = crate::compare::at(&lap.distance, speed, d, false, &mut from) / 3.6;
            let y = crate::compare::at(&lap.distance, yaw, d, false, &mut from).to_radians();
            // Without the throttle, a corner ends where the turning does.
            full.push(throttle.is_none_or(|t| {
                crate::compare::at(&lap.distance, t, d, false, &mut from)
                    >= crate::stats::FULL_THROTTLE_PCT
            }));
            (s, y / s.max(SLOWEST_MPS))
        })
        .unzip();
    let parts: Vec<(usize, usize)> = split(&runs(&smooth(&k)), &v)
        .into_iter()
        .filter(|r| long_enough(*r))
        .collect();
    named(&parts, &v, &full, length)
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

/// Points a corner starts before the braking of the lap read: other laps
/// brake earlier (30 m).
const EARLIER: usize = 6;

/// The runs as corners, each from [`EARLIER`] before the braking for it
/// (while the point before is faster by [`STILL_BRAKING_MPS`]) to where
/// the throttle is full again (`full`, a point each), never into the corner
/// before or after; as shares of the lap to four places.
fn named(runs: &[(usize, usize)], v: &[f64], full: &[bool], length: f64) -> Vec<Bend> {
    let share = |p: usize| ((p as f64 * STEP_M / length).min(1.0) * 1e4).round() / 1e4;
    let mut before = 0;
    runs.iter()
        .enumerate()
        .zip(NUMBERED)
        .map(|((i, &(start, end)), name)| {
            let braking = (before..start)
                .rev()
                .take_while(|&j| v[j] > v[j + 1] + STILL_BRAKING_MPS)
                .last()
                .unwrap_or(start);
            let first = braking.saturating_sub(EARLIER).max(before);
            let next = runs.get(i + 1).map_or(v.len() - 1, |r| r.0);
            let last = (end..next).find(|&j| full[j]).unwrap_or(next);
            before = last;
            Bend {
                name,
                from: share(first),
                to: share(last),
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
    dir.join("tracks").join(tracks::file_name(track, length_m))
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

pub use vr_engine::tracks::{from_lines, to_lines};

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
    if store.learn_corners(track, length) {
        return;
    }
    let file = path(store.dir(), track, length);
    let Some((best, _)) = crate::race::best_counted(record) else {
        return;
    };
    if lap.lap != best || lap.channel("yaw_dps").is_none() {
        // Reading the best lap (with what the corners are read off) teaches
        // it: once a process, as a lap that tells nothing would be read
        // again for every other.
        if first_time(&file) {
            let want = crate::lap::Want::only(&["speed_kmh", "yaw_dps", "throttle_pct"]);
            let _ = crate::lap::load(store, &record.id, best, &want);
        }
        return;
    }
    let read = detect(lap);
    if read.is_empty() {
        return;
    }
    let from = ReadOff {
        session: record.id.clone(),
        lap: best,
    };
    let _ = keep(&file, &read, Some(&from));
    tracks::learn(track, length, &read);
}

/// A change the driver makes to the corners read off a track.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    /// `T3=Eau Rouge`: the corner gets a name of its own.
    Name(String, String),
    /// `T3+T4`: two corners one after the other are one (a chicane, an
    /// esses): `T3-4` when both are numbered, else the first one's name.
    Merge(String, String),
    /// `T7`: not a corner (a lift on a straight): its stretch joins the
    /// straight.
    Drop(String),
}

/// The name of two corners joined: numbered ones keep both numbers, the
/// way tracks name them (`T3-4`); else the first one's name.
fn joined(a: &str, b: &str) -> String {
    let number = |n: &str| {
        let d = n.strip_prefix('T')?;
        let first = d.split('-').next()?;
        let last = d.rsplit('-').next()?;
        (first.parse::<u32>().is_ok() && last.parse::<u32>().is_ok())
            .then(|| (first.to_string(), last.to_string()))
    };
    match (number(a), number(b)) {
        (Some((first, _)), Some((_, last))) => format!("T{first}-{last}"),
        _ => a.to_string(),
    }
}

/// The corners with `edit` made; why not when it cannot be.
pub fn edit(bends: &[Bend], edit: &Edit) -> Result<Vec<Bend>, String> {
    let names = || bends.iter().map(|b| b.name).collect::<Vec<_>>().join(", ");
    let find = |n: &str| {
        bends
            .iter()
            .position(|b| b.name == n)
            .ok_or_else(|| format!("no corner {n}: there are {}", names()))
    };
    let mut out = bends.to_vec();
    match edit {
        Edit::Name(old, new) => {
            let k = find(old)?;
            if new.is_empty() || new.contains(['\t', '\n', '\r']) {
                return Err(format!("{new:?}: a name is one line of text"));
            }
            if bends.iter().any(|b| b.name == new && b.name != old) {
                return Err(format!("{new} is the name of another corner"));
            }
            out[k].name = tracks::named(new);
        }
        Edit::Merge(a, b) => {
            let (i, j) = (find(a)?, find(b)?);
            if j != i + 1 {
                return Err(format!("{b} does not come right after {a}"));
            }
            out[i].to = out[j].to;
            out[i].name = tracks::named(&joined(a, b));
            out.remove(j);
        }
        Edit::Drop(n) => {
            out.remove(find(n)?);
        }
    }
    Ok(out)
}

/// The corners of a track as `vr lab corners` tells them.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Corners {
    pub track: String,
    pub length_m: f64,
    /// Read off the laps (and kept in `file`), not written in the program.
    pub read_off: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    /// The lap they were read off, when the file tells.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_from: Option<ReadOff>,
    pub corners: Vec<Corner>,
}

/// One corner, from where to where on the lap.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Corner {
    pub name: String,
    /// Shares of the lap.
    pub from: f64,
    pub to: f64,
    pub from_m: f64,
    pub to_m: f64,
}

impl Corners {
    pub fn new(
        track: &str,
        length_m: f64,
        read_off: bool,
        file: Option<PathBuf>,
        bends: &[Bend],
    ) -> Self {
        Corners {
            track: track.to_string(),
            length_m,
            read_off,
            file,
            read_from: None,
            corners: bends
                .iter()
                .map(|b| Corner {
                    name: b.name.to_string(),
                    from: b.from,
                    to: b.to,
                    from_m: b.from * length_m,
                    to_m: b.to * length_m,
                })
                .collect(),
        }
    }
}

/// Makes `edits` to the corners kept for a track and teaches them: the
/// corners as they now are. Only corners read off the laps (kept in
/// `tracks/`) change.
pub fn change(
    store: &SessionStore,
    track: &str,
    length_m: f64,
    edits: &[Edit],
) -> Result<Vec<Bend>, String> {
    let file = store.corners_file(track, length_m).ok_or_else(|| {
        format!("the corners of {track} are written in the program: they are not changed here")
    })?;
    let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let mut bends = from_lines(&text);
    for e in edits {
        bends = edit(&bends, e)?;
    }
    keep(&file, &bends, read_from(&text).as_ref()).map_err(|e| e.to_string())?;
    tracks::relearn(track, length_m, &bends);
    Ok(bends)
}

/// Reads the corners of the session's track off one of its laps again
/// (`lap`, else its best), in place of those kept (and their names), and
/// teaches them.
pub fn again(
    store: &SessionStore,
    record: &SessionRecord,
    lap: Option<i32>,
) -> Result<Vec<Bend>, String> {
    let track = record
        .track
        .as_deref()
        .ok_or("the session has no track named")?;
    let n = match lap {
        Some(n) => n,
        None => {
            crate::race::best_counted(record)
                .ok_or("no lap that counts to read the track off")?
                .0
        }
    };
    let want = crate::lap::Want::only(&["speed_kmh", "yaw_dps", "throttle_pct"]);
    let lap = crate::lap::load(store, &record.id, n, &want).map_err(|e| e.to_string())?;
    let file = store.corners_file(track, lap.length_m);
    if file.is_none() && tracks::bends(track, lap.length_m).is_some() {
        return Err(format!(
            "the corners of {track} are written in the program: they are not changed here"
        ));
    }
    let (_, read) = read_again(store, track, &lap, file.as_deref()).map_err(|e| e.to_string())?;
    tracks::relearn(track, lap.length_m, &read);
    Ok(read)
}

/// Reads the corners of a track off `lap` again, in place of those kept
/// (`kept`, the file they were in): written to the file for `lap`'s length.
fn read_again(
    store: &SessionStore,
    track: &str,
    lap: &LapData,
    kept: Option<&Path>,
) -> std::io::Result<(PathBuf, Vec<Bend>)> {
    let read = detect(lap);
    let file = path(store.dir(), track, lap.length_m);
    if let Some(old) = kept.filter(|k| *k != file) {
        std::fs::remove_file(old)?;
    }
    let from = ReadOff {
        session: lap.session.clone(),
        lap: lap.lap,
    };
    keep(&file, &read, Some(&from))?;
    Ok((file, read))
}

/// The lap the corners of a track were read off.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ReadOff {
    pub session: String,
    pub lap: i32,
}

/// The lap a kept file's corners were read off, from its first line
/// (`# read off <session> L<lap>`); `None` for a file without one.
pub fn read_from(text: &str) -> Option<ReadOff> {
    let rest = text.lines().next()?.strip_prefix("# read off ")?;
    let (session, lap) = rest.rsplit_once(" L")?;
    Some(ReadOff {
        session: session.to_string(),
        lap: lap.trim().parse().ok()?,
    })
}

/// The lap the corners kept for a track were read off.
pub fn kept_from(store: &SessionStore, track: &str, length_m: f64) -> Option<ReadOff> {
    read_from(&std::fs::read_to_string(store.corners_file(track, length_m)?).ok()?)
}

/// Writes the corners to `file`, the lap they were read off first, its
/// folder made when there is none.
pub fn keep(file: &Path, bends: &[Bend], from: Option<&ReadOff>) -> std::io::Result<()> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let head = from.map_or(String::new(), |f| {
        format!("# read off {} L{}\n", f.session, f.lap)
    });
    std::fs::write(file, head + &to_lines(bends))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_driver_names_and_joins_corners() {
        let b = |name, from, to| Bend { name, from, to };
        let all = [b("T1", 0.1, 0.2), b("T2", 0.25, 0.3), b("T3", 0.31, 0.4)];
        let p = |s: &str| match s.split_once('=') {
            Some((a, b)) => Edit::Name(a.into(), b.into()),
            None => {
                let (a, b) = s.split_once('+').unwrap();
                Edit::Merge(a.into(), b.into())
            }
        };
        assert_eq!(
            edit(&all, &p("T2=La Source")).unwrap(),
            [
                b("T1", 0.1, 0.2),
                b("La Source", 0.25, 0.3),
                b("T3", 0.31, 0.4)
            ]
        );
        // Its own name again is no change.
        assert_eq!(edit(&all, &p("T2=T2")).unwrap(), all);
        assert_eq!(
            edit(&all, &p("T2=T3")).unwrap_err(),
            "T3 is the name of another corner"
        );
        assert_eq!(
            edit(&all, &p("T9=X")).unwrap_err(),
            "no corner T9: there are T1, T2, T3"
        );
        assert!(edit(&all, &Edit::Name("T1".into(), String::new())).is_err());
        assert!(edit(&all, &p("T1=a\tb")).is_err());
        assert_eq!(
            edit(&all, &p("T2+T3")).unwrap(),
            [b("T1", 0.1, 0.2), b("T2-3", 0.25, 0.4)]
        );
        // Joined again, the numbers run on; a name keeps its own.
        assert_eq!(joined("T2-3", "T4"), "T2-4");
        assert_eq!(joined("T12", "T13-14"), "T12-14");
        assert_eq!(joined("Paddock", "T2"), "Paddock");
        assert_eq!(joined("T1", "Paddock"), "T1");
        assert_eq!(joined("Tx", "T2"), "Tx");
        assert_eq!(joined("T1-x", "T2"), "T1-x");
        assert_eq!(joined("T", "T2"), "T");
        assert_eq!(
            edit(&all, &Edit::Drop("T2".into())).unwrap(),
            [b("T1", 0.1, 0.2), b("T3", 0.31, 0.4)]
        );
        assert!(edit(&all, &Edit::Drop("T9".into())).is_err());
        assert_eq!(
            edit(&all, &p("T1+T3")).unwrap_err(),
            "T3 does not come right after T1"
        );
        assert!(edit(&all, &p("T2+T1")).is_err());
        let c = Corners::new("X", 1000.0, true, None, &all[..1]);
        assert_eq!(
            (
                c.corners[0].from_m,
                c.corners[0].to_m,
                c.corners[0].name.as_str()
            ),
            (100.0, 200.0, "T1")
        );
    }

    #[test]
    fn a_kept_file_says_the_lap_it_was_read_off() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("t/x.tsv");
        let b = [Bend {
            name: "T1",
            from: 0.1,
            to: 0.2,
        }];
        let from = ReadOff {
            session: "20261215-120000-race x".into(),
            lap: 12,
        };
        keep(&file, &b, Some(&from)).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(
            text,
            "# read off 20261215-120000-race x L12\nT1\t0.1000\t0.2000\n"
        );
        assert_eq!(read_from(&text), Some(from));
        assert_eq!(from_lines(&text), b);
        keep(&file, &b, None).unwrap();
        assert_eq!(read_from(&std::fs::read_to_string(&file).unwrap()), None);
        assert_eq!(read_from("# read off s Lx\n"), None);
        assert_eq!(read_from("# read off s\n"), None);
        assert_eq!(read_from("# other s L3\n"), None);
        assert_eq!(read_from(""), None);
    }

    #[test]
    fn kept_corners_are_in_the_tracks_folder() {
        assert_eq!(
            path(Path::new("/s"), "Lime Rock Park / Classic", 2459.6),
            Path::new("/s/tracks/lime-rock-park-classic-2460.tsv")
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
    fn a_corner_runs_from_before_its_braking_to_full_throttle() {
        // 20 m/s steady, braking into a turn at 12-13, then a point a
        // little faster than the next (by exactly the margin), braking
        // again into 18-19.
        let mut v = vec![20.0; 30];
        for (i, s) in [19.0, 18.0, 17.0, 16.5, 16.0].iter().enumerate() {
            v[8 + i] = *s;
        }
        v[13] = 16.0;
        v[14] = 16.0 + STILL_BRAKING_MPS;
        v[15] = 16.0;
        v[16] = 15.0;
        v[17] = 14.0;
        v[18] = 13.0;
        // Full throttle from 15 on; never after the second turn.
        let mut full = vec![false; 30];
        full[15..19].fill(true);
        let b = named(&[(12, 13), (18, 19)], &v, &full, 100.0);
        assert_eq!(
            b,
            [
                // Braking from 7, 30 m before it: 1; full again at 15.
                Bend {
                    name: "T1",
                    from: 0.05,
                    to: 0.75
                },
                // Braking from 15, but not before the corner before ended.
                Bend {
                    name: "T2",
                    from: 0.75,
                    to: 1.0
                }
            ]
        );
        // Never full after the last: it runs to the last point (29 of a
        // 200 m lap of 5 m points), not past it.
        assert_eq!(named(&[(12, 13), (18, 19)], &v, &full, 200.0)[1].to, 0.725);
        // Full at once: the corner ends where it stops turning; the second
        // runs to the last point.
        let b = named(&[(12, 13), (18, 19)], &v, &[true; 30], 100.0);
        assert_eq!((b[0].to, b[1].to), (0.65, 0.95));
        // 1/3 of the lap to four places; a corner from the very first point.
        assert_eq!(named(&[(2, 4)], &[1.0; 5], &[true; 5], 30.0)[0].to, 0.6667);
        assert_eq!(named(&[(9, 9)], &[1.0; 10], &[true; 10], 30.0)[0].from, 0.5);
        assert_eq!(
            named(&[(0, 2)], &[5.0, 4.0, 3.0], &[true; 3], 100.0)[0].from,
            0.0
        );
    }

    #[test]
    fn a_lap_is_read_every_step_and_a_short_turn_is_no_corner() {
        assert_eq!(points(1000.0), 200);
        assert_eq!(points(1004.9), 200);
        // 15 m from first point to last is a corner; 10 m is not,
        // wherever on the lap.
        assert!(long_enough((100, 103)));
        assert!(long_enough((0, 9)));
        assert!(!long_enough((100, 102)));
    }

    #[test]
    fn a_point_faster_than_the_next_by_exactly_the_margin_is_not_braking() {
        let mut v = vec![20.0; 30];
        v[19] = 16.0 + STILL_BRAKING_MPS;
        v[20..23].fill(16.0);
        // Braking from 20: the corner from 6 points before it.
        assert_eq!(named(&[(20, 21)], &v, &[true; 30], 100.0)[0].from, 0.7);
        v[19] += 0.01;
        assert_eq!(named(&[(20, 21)], &v, &[true; 30], 100.0)[0].from, 0.6);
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
