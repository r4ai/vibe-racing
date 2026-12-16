//! One lap of the player's car, every channel against the distance from the
//! line: from the lake (every frame), or from the lap's trace (1000 points
//! of a few channels) for sessions kept before the lake.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result, bail};
use duckdb::Connection;
use serde::Serialize;
use vr_engine::LapTrace;
use vr_server::SessionStore;

/// The wheels: the prefix of their channels and their names.
pub const WHEELS: [(&str, &str); 4] = [
    ("lf_", "左前"),
    ("rf_", "右前"),
    ("lr_", "左後"),
    ("rr_", "右後"),
];

/// Speed bands, km/h from and to: aero shows in the fast one.
pub const SPEED_BANDS: [(&str, f64, f64); 3] = [
    ("低速", 0.0, 100.0),
    ("中速", 100.0, 160.0),
    ("高速", 160.0, f64::INFINITY),
];

/// The speed band of `kmh`; none below zero or unknown.
pub fn speed_band(kmh: f64) -> Option<usize> {
    SPEED_BANDS
        .iter()
        .position(|&(_, a, b)| kmh >= a && kmh < b)
}

/// The seconds row `i` stands for, up to the next row: none for the last
/// row, a time lost, or a step that does not go forward.
pub fn row_seconds(time: &[f64], i: usize) -> Option<f64> {
    let d = time.get(i + 1)? - time.get(i)?;
    (d.is_finite() && d > 0.0).then_some(d)
}

/// Where a lap was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Every frame the game sent.
    Lake,
    /// The lap's trace: 1000 points, speed, pedals, gear, steering, revs, lateral G.
    Trace,
}

/// One lap: rows in the order driven, each at a distance from the line.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LapData {
    pub session: String,
    pub lap: i32,
    /// The lap's time as the game timed it.
    pub time_s: Option<f64>,
    pub length_m: f64,
    pub source: Source,
    /// Metres from the line, never going back.
    pub distance: Vec<f64>,
    /// Seconds since the line.
    pub time: Vec<f64>,
    /// Each channel, one value per row; NaN where the game did not tell it.
    pub channels: BTreeMap<String, Vec<f64>>,
    /// The line driven, metres, east and north of the start; when known.
    pub x: Vec<f64>,
    pub y: Vec<f64>,
}

impl LapData {
    pub fn len(&self) -> usize {
        self.distance.len()
    }

    pub fn is_empty(&self) -> bool {
        self.distance.is_empty()
    }

    /// The values of a channel, if the lap has it.
    pub fn channel(&self, key: &str) -> Option<&[f64]> {
        match key {
            "time" => Some(&self.time),
            "distance" => Some(&self.distance),
            _ => self.channels.get(key).map(Vec::as_slice),
        }
    }
}

/// What a lap is read for: these channels, or every numeric one (the
/// default).
#[derive(Debug, Clone, Default)]
pub struct Want {
    pub channels: Option<Vec<String>>,
}

impl Want {
    pub fn only(keys: &[&str]) -> Self {
        Self {
            channels: Some(keys.iter().map(|k| k.to_string()).collect()),
        }
    }
}

/// Reads a lap of a kept session: from the lake if it has the lap, else
/// from the lap's trace.
pub fn load(store: &SessionStore, id: &str, lap: i32, want: &Want) -> Result<LapData> {
    let record = store.find(id)?;
    let time_s = record
        .laps
        .iter()
        .find(|l| l.lap == lap)
        .and_then(|l| l.time_s);
    let lake = vr_server::lake::folder(store.dir(), &record.id).join("telemetry");
    let data = match from_lake(&lake, &record.id, lap, want)? {
        Some(mut data) => {
            data.time_s = time_s.or(data.time_s);
            data
        }
        None => {
            let trace = store
                .trace(&record.id, lap)
                .with_context(|| format!("lap {lap} of {} was not kept", record.id))?;
            let mut data = from_trace(&record.id, &trace);
            data.time_s = time_s.or(Some(trace.time_s));
            data
        }
    };
    let mut data = data;
    close(&mut data);
    // A track with no corners written down gets them off its best lap.
    crate::track::learn(store, &record, &data);
    Ok(data)
}

/// [`load`] for each of `laps`, a few at a time on threads of their own:
/// `None` where a lap cannot be read.
pub fn load_many(
    store: &SessionStore,
    id: &str,
    laps: &[i32],
    want: &Want,
) -> Vec<Option<LapData>> {
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(4)
        .min(laps.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut out: Vec<Option<LapData>> = laps.iter().map(|_| None).collect();
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut got = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(&lap) = laps.get(i) else {
                            break got;
                        };
                        got.push((i, load(store, id, lap, want).ok()));
                    }
                })
            })
            .collect();
        for w in workers {
            for (i, d) in w.join().unwrap_or_default() {
                out[i] = d;
            }
        }
    });
    out
}

/// Makes the lap run from the line (0 m, 0 s) to the line (its length, its
/// time as the game timed it): the first and last rows are a moment past
/// and before the line, and the time between rows is stretched evenly so
/// that the time at the line is the lap's time. Then the time lost in each
/// stretch adds up to the difference of the lap times.
pub fn close(lap: &mut LapData) {
    let n = lap.distance.len();
    if n < 2 || lap.length_m <= 0.0 {
        return;
    }
    let speed = |i: usize, j: usize| -> Option<f64> {
        let v = (lap.distance[j] - lap.distance[i]) / (lap.time[j] - lap.time[i]);
        // An endless speed (two rows at one time) adds nothing below.
        (v > 0.5).then_some(v)
    };
    let (d0, t0) = (lap.distance[0], lap.time[0]);
    let start = speed(0, 1).map_or(t0, |v| t0 - d0 / v);
    let (dn, tn) = (lap.distance[n - 1], lap.time[n - 1]);
    let tail = (lap.length_m - dn).max(0.0);
    let end = speed(n - 2, n - 1).map_or(tn, |v| tn + tail / v);
    if d0 > 0.0 {
        lap.distance.insert(0, 0.0);
        lap.time.insert(0, start);
        for v in lap.channels.values_mut() {
            let first = v[0];
            v.insert(0, first);
        }
        if lap.x.len() == n {
            let (x, y) = (lap.x[0], lap.y[0]);
            lap.x.insert(0, x);
            lap.y.insert(0, y);
        }
    }
    if tail > 0.0 {
        lap.distance.push(lap.length_m);
        lap.time.push(end);
        for v in lap.channels.values_mut() {
            let last = v[v.len() - 1];
            v.push(last);
        }
        if lap.x.len() + 1 == lap.distance.len() {
            let (x, y) = (lap.x[0], lap.y[0]);
            lap.x.push(x);
            lap.y.push(y);
        }
    }
    let span = end - start;
    let scale = match lap.time_s {
        Some(t) if (t - span).abs() < 0.05 * span => t / span,
        _ => 1.0,
    };
    for t in &mut lap.time {
        *t = (*t - start) * scale;
    }
}

/// The numeric columns the lake's files of a session have.
fn columns(db: &Connection, files: &str) -> Result<Vec<String>> {
    let mut st = db.prepare(&format!("DESCRIBE SELECT * FROM {files}"))?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = Vec::new();
    for r in rows {
        let (name, ty) = r?;
        let numeric = ty.starts_with("DECIMAL")
            || matches!(
                ty.as_str(),
                "DOUBLE" | "FLOAT" | "INTEGER" | "BIGINT" | "SMALLINT" | "TINYINT"
            );
        if numeric {
            out.push(name);
        }
    }
    Ok(out)
}

thread_local! {
    /// One in-memory database a thread: opening one registers every
    /// function DuckDB has, which takes longer than reading a lap.
    static DB: RefCell<Option<Connection>> = const { RefCell::new(None) };
}

/// A connection to this thread's database.
fn db() -> Result<Connection> {
    DB.with(|d| {
        let mut d = d.borrow_mut();
        let open = match d.take() {
            Some(c) => c,
            None => Connection::open_in_memory()?,
        };
        let c = open.try_clone()?;
        *d = Some(open);
        Ok(c)
    })
}

/// What every lap of a lake shares: its numeric columns and the length of
/// the lap its rows tell.
#[derive(Debug, Clone)]
struct Shape {
    columns: Vec<String>,
    told: Option<f64>,
}

thread_local! {
    /// The shapes read so far, by folder and [`stamp`]: reading them scans
    /// the whole session, which a run sheet would otherwise do for each lap.
    static SHAPES: RefCell<HashMap<(PathBuf, u64), Shape>> = RefCell::new(HashMap::new());
}

/// A stamp of the Parquet files in `dir` that changes when one is added
/// or written; `None` when there are none.
fn stamp(dir: &Path) -> Option<u64> {
    let mut files: Vec<(String, u64, Option<SystemTime>)> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "parquet"))
        .map(|e| {
            let meta = e.metadata().ok();
            (
                e.file_name().to_string_lossy().into_owned(),
                meta.as_ref().map_or(0, |m| m.len()),
                meta.and_then(|m| m.modified().ok()),
            )
        })
        .collect();
    if files.is_empty() {
        return None;
    }
    files.sort();
    let mut h = std::hash::DefaultHasher::new();
    files.hash(&mut h);
    Some(h.finish())
}

/// The shape of the lake's files, read once for each [`stamp`].
fn shape(db: &Connection, dir: &Path, files: &str, stamp: u64) -> Result<Shape> {
    let key = (dir.to_path_buf(), stamp);
    if let Some(s) = SHAPES.with(|m| m.borrow().get(&key).cloned()) {
        return Ok(s);
    }
    let s = Shape {
        columns: columns(db, files)?,
        told: told_length(db, files),
    };
    SHAPES.with(|m| m.borrow_mut().insert(key, s.clone()));
    Ok(s)
}

/// The lap from the lake, if the session's lake has rows of it.
pub fn from_lake(dir: &Path, session: &str, lap: i32, want: &Want) -> Result<Option<LapData>> {
    let Some(stamp) = stamp(dir) else {
        return Ok(None);
    };
    let db = db()?;
    let files = format!(
        "read_parquet('{}/*.parquet', union_by_name = true)",
        dir.to_string_lossy().replace('\'', "''")
    );
    let shape = shape(&db, dir, &files, stamp)?;
    let have = &shape.columns;
    for need in ["t", "lap", "lap_m"] {
        if !have.iter().any(|h| h == need) {
            return Ok(None);
        }
    }
    let skip = ["t", "ts_ms", "lap", "lap_m"];
    let keys: Vec<String> = match &want.channels {
        Some(w) => w
            .iter()
            .filter(|k| have.contains(k) && !skip.contains(&k.as_str()))
            .cloned()
            .collect(),
        None => have
            .iter()
            .filter(|k| !skip.contains(&k.as_str()))
            .cloned()
            .collect(),
    };
    // The integration of the line needs these whatever is drawn.
    let line = ["vel_x_mps", "vel_y_mps", "yaw_dps", "speed_kmh"];
    let extra: Vec<&str> = line
        .iter()
        .copied()
        .filter(|k| have.iter().any(|h| h == k) && !keys.iter().any(|x| x == k))
        .collect();
    let select: Vec<String> = ["t", "lap_m"]
        .iter()
        .map(|k| format!("CAST({k} AS DOUBLE)"))
        .chain(keys.iter().map(|k| format!("CAST(\"{k}\" AS DOUBLE)")))
        .chain(extra.iter().map(|k| format!("CAST(\"{k}\" AS DOUBLE)")))
        .collect();
    let sql = format!(
        "SELECT {} FROM {files} WHERE lap = ? AND lap_m IS NOT NULL ORDER BY t",
        select.join(", ")
    );
    let mut st = db.prepare(&sql)?;
    let width = 2 + keys.len() + extra.len();
    let rows = st.query_map([lap], |r| {
        (0..width)
            .map(|i| r.get::<_, Option<f64>>(i).map(|v| v.unwrap_or(f64::NAN)))
            .collect::<Result<Vec<f64>, _>>()
    })?;
    let rows: Vec<Vec<f64>> = rows.collect::<Result<_, _>>()?;
    let length = length_of(shape.told, &rows);
    let keep = forward(&rows.iter().map(|r| r[1]).collect::<Vec<_>>(), length);
    if keep.len() < 2 {
        return Ok(None);
    }
    let col = |i: usize| -> Vec<f64> { keep.iter().map(|&k| rows[k][i]).collect() };
    let t = col(0);
    let distance = col(1);
    // From the first row; `close` puts it on the line.
    let time: Vec<f64> = t.iter().map(|x| x - t[0]).collect();
    let mut channels = BTreeMap::new();
    for (i, k) in keys.iter().enumerate() {
        channels.insert(k.clone(), col(2 + i));
    }
    let named = |k: &str| -> Option<Vec<f64>> {
        keys.iter()
            .position(|x| x == k)
            .map(|i| col(2 + i))
            .or_else(|| {
                extra
                    .iter()
                    .position(|x| *x == k)
                    .map(|i| col(2 + keys.len() + i))
            })
    };
    let (x, y) = integrate(
        &time,
        named("vel_x_mps")
            .or_else(|| named("speed_kmh").map(|v| v.iter().map(|s| s / 3.6).collect()))
            .as_deref(),
        named("vel_y_mps").as_deref(),
        named("yaw_dps").as_deref(),
    );
    let lap_time = time.last().copied();
    Ok(Some(LapData {
        session: session.to_string(),
        lap,
        time_s: lap_time,
        length_m: length,
        source: Source::Lake,
        distance,
        time,
        channels,
        x,
        y,
    }))
}

/// The length of a lap the rows of the lake tell (`lap_m / lap_pct`).
fn told_length(db: &Connection, files: &str) -> Option<f64> {
    db.query_row(
        &format!(
            "SELECT median(CAST(lap_m AS DOUBLE) / CAST(lap_pct AS DOUBLE)) FROM {files} \
             WHERE lap_pct > 0.2 AND lap_m IS NOT NULL"
        ),
        [],
        |r| r.get(0),
    )
    .ok()
    .flatten()
}

/// The length of the lap: from where it is told, else the furthest the lap
/// went.
fn length_of(told: Option<f64>, rows: &[Vec<f64>]) -> f64 {
    let furthest = rows.iter().map(|r| r[1]).fold(0.0, f64::max);
    told.filter(|l| l.is_finite() && *l > 0.0)
        .unwrap_or(furthest)
}

/// The rows of a lap that go forward: from the first one in the first half
/// of the lap, never back, and none after the line.
fn forward(distance: &[f64], length: f64) -> Vec<usize> {
    let Some(start) = distance.iter().position(|d| *d < length * 0.5) else {
        return Vec::new();
    };
    let mut out = vec![start];
    let mut last = distance[start];
    for (i, &d) in distance.iter().enumerate().skip(start) {
        if d.is_nan() {
            continue;
        }
        if d + length * 0.5 < last {
            break;
        }
        if d > last {
            out.push(i);
            last = d;
        }
    }
    out
}

/// The line driven from the speed (forward and sideways, in the car) and
/// the yaw rate, the end joined back to the start. Empty without them.
pub fn integrate(
    time: &[f64],
    vx: Option<&[f64]>,
    vy: Option<&[f64]>,
    yaw_dps: Option<&[f64]>,
) -> (Vec<f64>, Vec<f64>) {
    let (Some(vx), Some(yaw)) = (vx, yaw_dps) else {
        return (Vec::new(), Vec::new());
    };
    let n = time.len();
    if n < 2 || vx.iter().all(|v| v.is_nan()) || yaw.iter().all(|v| v.is_nan()) {
        return (Vec::new(), Vec::new());
    }
    let zero = |v: f64| if v.is_nan() { 0.0 } else { v };
    let (mut x, mut y) = (vec![0.0; n], vec![0.0; n]);
    let mut h = 0.0_f64;
    for i in 1..n {
        let dt = time[i] - time[i - 1];
        h += zero(yaw[i - 1]).to_radians() * dt;
        let (f, s) = (zero(vx[i - 1]), vy.map_or(0.0, |v| zero(v[i - 1])));
        x[i] = x[i - 1] + (f * h.cos() - s * h.sin()) * dt;
        y[i] = y[i - 1] + (f * h.sin() + s * h.cos()) * dt;
    }
    // What is left at the end is spread over the lap.
    let (ex, ey) = (x[n - 1], y[n - 1]);
    let total = time[n - 1] - time[0];
    if total > 0.0 {
        for i in 0..n {
            let share = (time[i] - time[0]) / total;
            x[i] -= ex * share;
            y[i] -= ey * share;
        }
    }
    (x, y)
}

/// A lap's trace as a lap: 1000 points of a few channels.
pub fn from_trace(session: &str, t: &LapTrace) -> LapData {
    let n = t.speed.len();
    let length = t.length_m;
    let distance: Vec<f64> = (0..n).map(|i| i as f64 * length / n as f64).collect();
    let time: Vec<f64> = t.t_ms.iter().map(|m| f64::from(*m) / 1000.0).collect();
    let mut channels = BTreeMap::new();
    let mut put = |k: &str, v: Vec<f64>| {
        if v.len() == n {
            channels.insert(k.to_string(), v);
        }
    };
    put(
        "speed_kmh",
        t.speed.iter().map(|v| f64::from(*v) / 10.0).collect(),
    );
    put(
        "throttle_pct",
        t.throttle.iter().map(|v| f64::from(*v)).collect(),
    );
    put("brake_pct", t.brake.iter().map(|v| f64::from(*v)).collect());
    put("gear", t.gear.iter().map(|v| f64::from(*v)).collect());
    put(
        "steer_deg",
        t.steer.iter().map(|v| f64::from(*v) / 10.0).collect(),
    );
    put("rpm", t.rpm.iter().map(|v| f64::from(*v)).collect());
    put(
        "lat_g",
        t.lat.iter().map(|v| f64::from(*v) / 100.0).collect(),
    );
    let line = |v: &[i32]| -> Vec<f64> { v.iter().map(|d| f64::from(*d) / 10.0).collect() };
    let (x, y) = if t.x.len() == n && t.y.len() == n {
        (line(&t.x), line(&t.y))
    } else {
        (Vec::new(), Vec::new())
    };
    LapData {
        session: session.to_string(),
        lap: t.lap,
        time_s: Some(t.time_s),
        length_m: length,
        source: Source::Trace,
        distance,
        time: if time.len() == n {
            time
        } else {
            vec![f64::NAN; n]
        },
        channels,
        x,
        y,
    }
}

/// The laps of a session there is something to draw for: in the lake or as
/// a trace.
pub fn laps(store: &SessionStore, id: &str) -> Result<Vec<i32>> {
    Ok(kept(store, id)?.into_iter().map(|(n, _)| n).collect())
}

/// Each lap kept and where [`load`] reads it from: the lake first.
pub fn kept(store: &SessionStore, id: &str) -> Result<Vec<(i32, Source)>> {
    let record = store.find(id)?;
    let mut out: Vec<(i32, Source)> = Vec::new();
    let lake = vr_server::lake::folder(store.dir(), &record.id).join("telemetry");
    if lake.is_dir() {
        let db = db()?;
        let files = format!(
            "read_parquet('{}/*.parquet', union_by_name = true)",
            lake.to_string_lossy().replace('\'', "''")
        );
        if let Ok(mut st) = db.prepare(&format!(
            "SELECT DISTINCT lap FROM {files} WHERE lap IS NOT NULL AND lap > 0 ORDER BY lap"
        )) {
            let rows = st.query_map([], |r| r.get::<_, i32>(0))?;
            out.extend(rows.flatten().map(|n| (n, Source::Lake)));
        }
    }
    for t in store.traces(&record.id) {
        if !out.iter().any(|&(n, _)| n == t.lap) {
            out.push((t.lap, Source::Trace));
        }
    }
    out.sort_unstable_by_key(|&(n, _)| n);
    if out.is_empty() {
        bail!("no lap of {} was kept", record.id);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_stands_for_the_time_to_the_next() {
        assert_eq!(row_seconds(&[0.0, 0.25], 0), Some(0.25));
        assert_eq!(row_seconds(&[0.0, 0.25], 1), None, "the last row");
        assert_eq!(row_seconds(&[0.0, 0.25], 2), None);
        assert_eq!(row_seconds(&[1.0, 1.0], 0), None, "no time passes");
        assert_eq!(row_seconds(&[1.0, 0.5], 0), None);
        assert_eq!(row_seconds(&[0.0, f64::NAN], 0), None);
        assert_eq!(row_seconds(&[0.0, f64::INFINITY], 0), None);
    }

    #[test]
    fn speed_bands_from_their_edges() {
        assert_eq!(speed_band(-0.1), None);
        assert_eq!(speed_band(0.0), Some(0));
        assert_eq!(speed_band(99.9), Some(0));
        assert_eq!(speed_band(100.0), Some(1));
        assert_eq!(speed_band(160.0), Some(2));
        assert_eq!(speed_band(f64::NAN), None);
    }

    #[test]
    fn a_lap_goes_forward_from_its_start_to_the_line() {
        let length = 1000.0;
        // Rows of the lap before the line, a step back, the end, then the next lap.
        let d = [
            990.0,
            999.0,
            2.0,
            10.0,
            9.5,
            20.0,
            f64::NAN,
            900.0,
            995.0,
            3.0,
        ];
        assert_eq!(forward(&d, length), [2, 3, 5, 7, 8]);
        assert!(forward(&[900.0, 950.0], length).is_empty());
        // Half way is not the first half; 5 m after 90 m is the next lap,
        // and nothing after it counts.
        let d = [50.0, 10.0, 20.0, 15.0, 30.0, f64::NAN, 90.0, 5.0, 95.0];
        assert_eq!(forward(&d, 100.0), [1, 2, 4, 6]);
        // Exactly half a lap back is still this lap; a row at the same
        // distance adds nothing.
        assert_eq!(forward(&[10.0, 90.0, 40.0, 95.0], 100.0), [0, 1, 3]);
        assert_eq!(forward(&[10.0, 10.0, 20.0], 100.0), [0, 2]);
    }

    /// A lake folder with one Parquet file of the rows `select` gives.
    fn lake(select: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.parquet");
        Connection::open_in_memory()
            .unwrap()
            .execute_batch(&format!(
                "COPY ({select}) TO '{}' (FORMAT parquet)",
                file.to_string_lossy()
            ))
            .unwrap();
        dir
    }

    /// Five rows of lap 1 a second apart, 10 m/s, turning 90 °/s: a square
    /// of 10 m sides that ends where it began.
    const SQUARE: &str = "SELECT 100 + i::DOUBLE AS t, 1 AS lap, 5 + 10 * i::DOUBLE AS lap_m, \
         (5 + 10 * i::DOUBLE) / 100 AS lap_pct, 36.0 AS speed_kmh, 90.0 AS yaw_dps, \
         i * 2.0 AS rpm, CASE WHEN i = 2 THEN NULL ELSE 50.0 END AS throttle_pct \
         FROM range(5) r(i)";

    #[test]
    fn a_file_added_to_the_lake_is_read_on_the_next_load() {
        let dir = lake(SQUARE);
        let one = from_lake(dir.path(), "s", 1, &Want::default())
            .unwrap()
            .unwrap();
        assert_eq!(one.length_m, 100.0);
        // Five rows of lap 2 that tell a 200 m lap outvote the three of lap 1.
        let file = dir.path().join("b.parquet");
        Connection::open_in_memory()
            .unwrap()
            .execute_batch(&format!(
                "COPY (SELECT 200 + i::DOUBLE AS t, 2 AS lap, 50 + 10 * i::DOUBLE AS lap_m, \
                 (50 + 10 * i::DOUBLE) / 200 AS lap_pct FROM range(5) r(i)) TO '{}' (FORMAT parquet)",
                file.to_string_lossy()
            ))
            .unwrap();
        let again = from_lake(dir.path(), "s", 1, &Want::default())
            .unwrap()
            .unwrap();
        assert_eq!(again.length_m, 200.0);
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(stamp(empty.path()), None);
        assert!(
            from_lake(empty.path(), "s", 1, &Want::default())
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_lap_from_the_lake_has_the_channels_asked_for_and_its_line() {
        let dir = lake(SQUARE);
        let want = Want::only(&["throttle_pct", "rpm", "t", "nope"]);
        let l = from_lake(dir.path(), "s", 1, &want).unwrap().unwrap();
        assert_eq!(l.distance, [5.0, 15.0, 25.0, 35.0, 45.0]);
        assert_eq!(l.time, [0.0, 1.0, 2.0, 3.0, 4.0]);
        assert!((l.length_m - 100.0).abs() < 1e-9, "{}", l.length_m);
        assert_eq!((l.time_s, l.len()), (Some(4.0), 5));
        assert!(!l.is_empty());
        assert_eq!(
            l.channels.keys().collect::<Vec<_>>(),
            ["rpm", "throttle_pct"]
        );
        assert_eq!(l.channels["rpm"], [0.0, 2.0, 4.0, 6.0, 8.0]);
        assert!(l.channels["throttle_pct"][2].is_nan());
        assert_eq!(l.channel("distance"), Some(&l.distance[..]));
        assert_eq!(l.channel("time"), Some(&l.time[..]));
        // The line from the speed (no vel_x) and the yaw.
        assert!((l.y[1] - 10.0).abs() < 1e-9, "{:?}", l.y);
        assert!((l.x[2] + 10.0).abs() < 1e-9, "{:?}", l.x);
        let all = from_lake(dir.path(), "s", 1, &Want::default())
            .unwrap()
            .unwrap();
        assert!((all.y[1] - 10.0).abs() < 1e-9, "{:?}", all.y);
        assert!((all.x[2] + 10.0).abs() < 1e-9, "{:?}", all.x);
        let one = from_lake(dir.path(), "s", 1, &Want::only(&["rpm"]))
            .unwrap()
            .unwrap();
        assert!((one.y[1] - 10.0).abs() < 1e-9, "{:?}", one.y);
        assert_eq!(
            all.channels.keys().collect::<Vec<_>>(),
            ["lap_pct", "rpm", "speed_kmh", "throttle_pct", "yaw_dps"]
        );
        assert!(from_lake(dir.path(), "s", 2, &want).unwrap().is_none());
    }

    #[test]
    fn two_rows_make_a_lap_and_one_does_not() {
        let two = lake("SELECT i::DOUBLE AS t, 1 AS lap, 10.0 * i AS lap_m FROM range(2) r(i)");
        let l = from_lake(two.path(), "s", 1, &Want::default())
            .unwrap()
            .unwrap();
        assert_eq!((l.distance.len(), l.length_m), (2, 10.0));
        assert!(l.x.is_empty());
        let one = lake("SELECT 0.0 AS t, 1 AS lap, 10.0 AS lap_m");
        assert!(
            from_lake(one.path(), "s", 1, &Want::default())
                .unwrap()
                .is_none()
        );
        // Every row in the second half: nothing goes forward from the start.
        let late = lake(
            "SELECT i::DOUBLE AS t, 1 AS lap, 90.0 + i AS lap_m, (90.0 + i) / 100 AS lap_pct \
             FROM range(3) r(i)",
        );
        assert!(
            from_lake(late.path(), "s", 1, &Want::default())
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_length_told_as_nothing_or_less_is_not_believed() {
        // Lap 9 tells a length of 0, then of -100; lap 1 goes to 30 m.
        for told in ["0.0", "-50.0"] {
            let dir = lake(&format!(
                "SELECT i::DOUBLE AS t, 1 AS lap, 10.0 * i AS lap_m, NULL::DOUBLE AS lap_pct \
                 FROM range(4) r(i) \
                 UNION ALL SELECT 9.0, 9, {told}, 0.5"
            ));
            let l = from_lake(dir.path(), "s", 1, &Want::default())
                .unwrap()
                .unwrap();
            assert_eq!(l.length_m, 30.0, "told {told}");
        }
    }

    #[test]
    fn no_lap_without_parquet_files_or_the_columns_it_needs() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.txt"), "x").unwrap();
        assert!(
            from_lake(dir.path(), "s", 1, &Want::default())
                .unwrap()
                .is_none()
        );
        let missing = dir.path().join("missing");
        assert!(
            from_lake(&missing, "s", 1, &Want::default())
                .unwrap()
                .is_none()
        );
        let no_m = lake("SELECT 0.0 AS t, 1 AS lap");
        assert!(
            from_lake(no_m.path(), "s", 1, &Want::default())
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_lap_is_closed_at_both_lines_and_takes_the_time_the_game_timed() {
        let mut lap = from_trace(
            "s",
            &LapTrace {
                lap: 1,
                time_s: 10.2,
                pit: false,
                length_m: 100.0,
                t_ms: vec![1000, 5000, 9000],
                speed: vec![1000, 1000, 1000],
                throttle: vec![100, 100, 100],
                brake: vec![0, 0, 0],
                gear: vec![3, 3, 3],
                steer: vec![0, 0, 0],
                rpm: vec![6000, 6000, 6000],
                lat: vec![0, 0, 0],
                x: vec![],
                y: vec![],
            },
        );
        // 10 m/s from 10 m to 90 m: 10 s from line to line by the rows,
        // 10.2 s as the game timed it.
        lap.distance = vec![10.0, 50.0, 90.0];
        close(&mut lap);
        assert_eq!(lap.distance, [0.0, 10.0, 50.0, 90.0, 100.0]);
        assert_eq!(lap.time[0], 0.0);
        assert!((lap.time[4] - 10.2).abs() < 1e-9, "{:?}", lap.time);
        assert!((lap.time[2] - 5.1).abs() < 1e-9, "stretched evenly");
        assert!(lap.time.windows(2).all(|w| w[1] > w[0]));
        assert_eq!(lap.channel("gear").unwrap().len(), 5);
    }

    /// A lap of `time` seconds at `distance` metres, 100 m long.
    fn rows(distance: &[f64], time: &[f64], time_s: Option<f64>) -> LapData {
        LapData {
            session: "s".into(),
            lap: 1,
            time_s,
            length_m: 100.0,
            source: Source::Lake,
            distance: distance.to_vec(),
            time: time.to_vec(),
            channels: BTreeMap::from([("gear".into(), vec![3.0; distance.len()])]),
            x: vec![1.0; distance.len()],
            y: vec![2.0; distance.len()],
        }
    }

    #[test]
    fn the_line_is_driven_from_the_speeds_and_the_yaw_and_closed() {
        let time = [10.0, 11.0, 12.5, 13.0];
        let (x, y) = integrate(
            &time,
            Some(&[10.0, 12.0, 14.0, 16.0]),
            Some(&[1.0, 2.0, 3.0, 4.0]),
            Some(&[30.0, 20.0, -10.0, 0.0]),
        );
        let want_x = [0.0, 2.3774257663394174, 0.10510714772864738, 0.0];
        let want_y = [0.0, -3.9836118083668435, -1.6696103584738715, 0.0];
        for i in 0..4 {
            assert!((x[i] - want_x[i]).abs() < 1e-9, "{x:?}");
            assert!((y[i] - want_y[i]).abs() < 1e-9, "{y:?}");
        }
        // Without sideways speed, unknown values as nothing.
        let (x, _) = integrate(
            &time,
            Some(&[10.0, f64::NAN, 10.0, 10.0]),
            None,
            Some(&[0.0; 4]),
        );
        assert_eq!(x.len(), 4);
        // The unknown speed drives nothing, and the end error is spread by
        // share of time.
        for (got, want) in x.iter().zip([0.0, 5.0, -2.5, 0.0]) {
            assert!((got - want).abs() < 1e-9, "{x:?}");
        }
        // No time passing: nothing to spread.
        let (x, y) = integrate(&[5.0, 5.0], Some(&[10.0, 10.0]), None, Some(&[0.0, 0.0]));
        assert_eq!((x, y), (vec![0.0, 0.0], vec![0.0, 0.0]));
    }

    #[test]
    fn no_line_without_the_speed_the_yaw_or_two_rows() {
        let t = [0.0, 1.0];
        let none = (Vec::new(), Vec::new());
        assert_eq!(integrate(&t, None, None, Some(&[1.0, 1.0])), none);
        assert_eq!(integrate(&t, Some(&[1.0, 1.0]), None, None), none);
        assert_eq!(integrate(&[0.0], Some(&[1.0]), None, Some(&[1.0])), none);
        assert_eq!(integrate(&[], Some(&[]), None, Some(&[])), none);
        let nan = [f64::NAN, f64::NAN];
        assert_eq!(integrate(&t, Some(&nan), None, Some(&[1.0, 1.0])), none);
        assert_eq!(integrate(&t, Some(&[1.0, 1.0]), None, Some(&nan)), none);
        assert_eq!(
            integrate(&t, Some(&[1.0, 1.0]), None, Some(&[1.0, f64::NAN]))
                .0
                .len(),
            2
        );
        assert_eq!(
            integrate(&t, Some(&[f64::NAN, 1.0]), None, Some(&[1.0, 1.0]))
                .0
                .len(),
            2
        );
    }

    #[test]
    fn a_lap_on_the_lines_already_gets_no_extra_rows() {
        let mut l = rows(&[0.0, 50.0, 100.0], &[3.0, 8.0, 13.0], None);
        close(&mut l);
        assert_eq!(l.distance, [0.0, 50.0, 100.0]);
        assert_eq!(l.time, [0.0, 5.0, 10.0], "from the first row, as timed");
        assert_eq!(l.x.len(), 3);
        // Rows a moment past and before the lines: the line copies the ends.
        let mut l = rows(&[10.0, 90.0], &[1.0, 9.0], None);
        close(&mut l);
        assert_eq!(l.distance, [0.0, 10.0, 90.0, 100.0]);
        assert_eq!(l.time, [0.0, 1.0, 9.0, 10.0]);
        assert_eq!((l.x.len(), l.y.len()), (4, 4));
        assert_eq!(l.channels["gear"].len(), 4);
    }

    #[test]
    fn a_lap_too_short_or_without_a_length_is_left() {
        let mut one = rows(&[10.0], &[1.0], Some(9.0));
        close(&mut one);
        assert_eq!((one.distance.len(), one.time[0]), (1, 1.0));
        let mut none = rows(&[10.0, 90.0], &[1.0, 9.0], Some(9.0));
        none.length_m = 0.0;
        close(&mut none);
        assert_eq!(none.distance, [10.0, 90.0]);
        assert_eq!(none.time, [1.0, 9.0]);
    }

    #[test]
    fn creeping_is_not_a_speed_to_reach_the_line_with() {
        // 0.5 m/s: the first row is taken as on the line.
        let mut l = rows(&[1.0, 1.5, 100.0], &[10.0, 11.0, 20.0], None);
        close(&mut l);
        assert_eq!(l.time[..2], [0.0, 0.0]);
        let mut l = rows(&[1.0, 1.6, 100.0], &[10.0, 11.0, 20.0], None);
        close(&mut l);
        assert!(l.time[1] > 1.0, "{:?}", l.time);
    }

    #[test]
    fn only_a_time_within_five_percent_stretches_the_lap() {
        let stretched = |t: Option<f64>| {
            let mut l = rows(&[0.0, 100.0], &[0.0, 20.0], t);
            close(&mut l);
            l.time[1]
        };
        assert_eq!(stretched(Some(20.5)), 20.5);
        assert_eq!(stretched(Some(19.5)), 19.5);
        assert_eq!(stretched(Some(21.0)), 20.0, "5 % off: another lap's time");
        assert_eq!(stretched(Some(19.0)), 20.0);
        assert_eq!(stretched(None), 20.0);
    }

    #[test]
    fn a_trace_without_both_coordinates_has_no_line() {
        let t = LapTrace {
            lap: 1,
            time_s: 10.0,
            pit: false,
            length_m: 100.0,
            t_ms: vec![0, 5000],
            speed: vec![1000, 1000],
            throttle: vec![100, 100],
            brake: vec![0, 0],
            gear: vec![3, 3],
            steer: vec![0, 0],
            rpm: vec![6000, 6000],
            lat: vec![0, 0],
            x: vec![10, 20],
            y: vec![],
        };
        let l = from_trace("s", &t);
        assert!(l.x.is_empty() && l.y.is_empty());
        let both = from_trace(
            "s",
            &LapTrace {
                y: vec![30, 40],
                ..t
            },
        );
        assert_eq!((both.x, both.y), (vec![1.0, 2.0], vec![3.0, 4.0]));
        let empty = LapData {
            distance: Vec::new(),
            ..rows(&[], &[], None)
        };
        assert!(empty.is_empty());
    }

    #[test]
    fn a_circle_driven_is_a_closed_line() {
        // 20 m/s, turning 18°/s: a full circle in 20 s, radius 63.7 m.
        let time: Vec<f64> = (0..=2000).map(|i| f64::from(i) * 0.01).collect();
        let vx = vec![20.0; time.len()];
        let yaw = vec![18.0; time.len()];
        let (x, y) = integrate(&time, Some(&vx), None, Some(&yaw));
        let r = 20.0 / 18f64.to_radians();
        let far = x
            .iter()
            .zip(&y)
            .map(|(a, b)| (a * a + b * b).sqrt())
            .fold(0.0, f64::max);
        assert!((far - 2.0 * r).abs() < 0.5, "{far} vs {}", 2.0 * r);
        let n = x.len() - 1;
        assert!(x[n].abs() < 1e-9 && y[n].abs() < 1e-9);
        assert_eq!(integrate(&time, None, None, Some(&yaw)).0.len(), 0);
    }

    #[test]
    fn a_trace_is_a_lap_of_a_few_channels() {
        let t = LapTrace {
            lap: 3,
            time_s: 2.0,
            pit: false,
            length_m: 100.0,
            t_ms: vec![0, 1000],
            speed: vec![1000, 2000],
            throttle: vec![50, 100],
            brake: vec![0, 10],
            gear: vec![3, 4],
            steer: vec![15, -15],
            rpm: vec![6000, 7000],
            lat: vec![150, -20],
            x: vec![0, 10],
            y: vec![5, 15],
        };
        let lap = from_trace("s", &t);
        assert_eq!(lap.distance, [0.0, 50.0]);
        assert_eq!(lap.time, [0.0, 1.0]);
        assert_eq!(lap.channel("speed_kmh"), Some(&[100.0, 200.0][..]));
        assert_eq!(lap.channel("steer_deg"), Some(&[1.5, -1.5][..]));
        assert_eq!(lap.channel("lat_g"), Some(&[1.5, -0.2][..]));
        assert_eq!(
            (lap.x.clone(), lap.y.clone()),
            (vec![0.0, 1.0], vec![0.5, 1.5])
        );
        assert_eq!(lap.source, Source::Trace);
        assert_eq!(lap.channel("rr_load_n"), None);
    }
}
