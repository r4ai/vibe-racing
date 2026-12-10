//! Everything driven, at the rate it was driven, for questions nobody thought
//! of in advance: Parquet files next to each session, read with SQL through an
//! embedded DuckDB. Nothing to install and no server of its own.
//!
//! `<sessions>/<id>.lake/telemetry/part-*.parquet`: the player's car, every
//! frame. `cars/part-*.parquet`: every car, ten times a second.
//! `corners/lap-*.parquet`: each corner of each lap.
//! `crossings/part-*.parquet`: the moment each car began each corner, at the
//! rate the game tells it, so every car's corner times compare with yours.
//! Laps, events and the sessions themselves are read from the session files.
//! Each flush writes a `part-<ms>`; every [`MERGE_PARTS`] of them become one
//! `run-<ms>`, so a long session stays a few dozen files a table.

mod columns;
mod query;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use duckdb::types::Value as Db;
use duckdb::{Connection, params};
use vr_core::{Channel, Frame};
use vr_engine::{Corner, LapTrace};

use columns::{CARS, CHANNELS, CONDITIONS, CONTROLS, TELEMETRY};
pub use query::{Live, QueryReport, ROWS, SCHEMA, TIMEOUT, mentions_now, query, query_live};

/// The folder of a session's files.
pub fn folder(sessions: &Path, id: &str) -> PathBuf {
    let safe: String = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    sessions.join(format!("{safe}.lake"))
}

/// The other cars change their place on the lap slowly.
const CARS_EVERY_S: f64 = 0.1;
/// The session and the weather change slowly.
const CONDITIONS_EVERY_S: f64 = 1.0;
/// Written this often: what a crash loses, and how old the newest data is.
pub const FLUSH_EVERY: Duration = Duration::from_secs(5);
/// A table's parts merged into one file once there are this many: a
/// question then opens a few dozen files of a long session, not thousands.
pub const MERGE_PARTS: usize = 64;
/// A session with a part newer than this may still be being written.
pub const QUIET: Duration = Duration::from_secs(60);
/// The tables written a part at each flush.
const FLUSHED: [&str; 6] = [
    "telemetry",
    "cars",
    "conditions",
    "channels",
    "controls",
    "crossings",
];

/// A car beginning a corner.
struct Crossing {
    t: f64,
    idx: i32,
    number: String,
    driver: String,
    is_player: bool,
    lap: Option<i32>,
    corner_no: i32,
    corner: String,
    in_pits: bool,
}

/// Where the corners of a track begin, and their names.
struct Marks {
    key: String,
    at: Vec<f64>,
    names: Vec<String>,
}

impl Marks {
    /// The line, then the start of each named corner; on a track without
    /// names, twenty equal stretches.
    fn of(track: &str, length_m: f64) -> Self {
        let (at, names) = match vr_engine::tracks::bends(track, length_m) {
            Some(b) => (
                std::iter::once(0.0)
                    .chain(b.iter().map(|b| b.from))
                    .collect(),
                std::iter::once(START_STRAIGHT.to_string())
                    .chain(b.iter().map(|b| b.name.to_string()))
                    .collect(),
            ),
            None => (
                (0..STRETCHES)
                    .map(|i| i as f64 / STRETCHES as f64)
                    .collect(),
                (0..STRETCHES)
                    .map(|i| format!("{}%", i * 100 / STRETCHES))
                    .collect(),
            ),
        };
        Self {
            key: format!("{track}|{length_m}"),
            at,
            names,
        }
    }
}

/// Stretches of a lap on a track whose corners have no names.
const STRETCHES: usize = 20;
/// More of the lap than this in one frame is a jump (a tow, a reset), not driving.
const JUMP: f64 = 0.05;

/// The marks passed going from `a` to `b` (shares of the lap, over the line
/// too), each with how far along the way it lies, in order.
fn passed(marks: &[f64], a: f64, b: f64) -> Vec<(usize, f64)> {
    let mut d = b - a;
    if d < -0.5 {
        d += 1.0;
    }
    if d <= 0.0 || d > JUMP {
        return Vec::new();
    }
    let mut out: Vec<(usize, f64)> = marks
        .iter()
        .enumerate()
        .filter_map(|(i, &m)| {
            let mut x = m - a;
            if x <= 0.0 {
                x += 1.0;
            }
            (x <= d).then_some((i, x / d))
        })
        .collect();
    out.sort_by(|x, y| x.1.total_cmp(&y.1));
    out
}

const CORNERS: &str = "CREATE TABLE corners (
    session VARCHAR, lap INTEGER, lap_time_s DOUBLE, pit BOOLEAN, number INTEGER,
    corner VARCHAR, from_pct DOUBLE, to_pct DOUBLE, time_s DOUBLE, entry_kmh DOUBLE,
    min_kmh DOUBLE, exit_kmh DOUBLE, gear INTEGER, brake_before_m DOUBLE,
    min_throttle_pct INTEGER)";

const CROSSINGS: &str = "CREATE TABLE crossings (
    session VARCHAR, t DOUBLE, idx INTEGER, car_number VARCHAR, driver VARCHAR,
    is_player BOOLEAN, lap INTEGER, number INTEGER, corner VARCHAR, in_pits BOOLEAN)";

/// Collects what is driven and writes it out now and then. Lives on the
/// thread the telemetry arrives on.
pub struct Writer {
    db: Connection,
    telemetry: Vec<Vec<Db>>,
    cars: Vec<Vec<Db>>,
    conditions: Vec<Vec<Db>>,
    channels: Vec<Vec<Db>>,
    controls: Vec<(f64, Option<i32>, String, f64)>,
    /// The first moment collected since the last write: names the files.
    first_ms: Option<i64>,
    last_cars: Option<f64>,
    last_conditions: Option<f64>,
    /// Each in-car setting as it was last, in the session it was seen in.
    settings: HashMap<String, f64>,
    settings_session: Option<(String, i32)>,
    crossings: Vec<Crossing>,
    /// Each car's place on the lap at the last frame.
    was: HashMap<i32, (f64, f64)>,
    marks: Option<Marks>,
}

/// Once more after this long, or when time went back (a new session).
fn every(last: Option<f64>, t: f64, period: f64) -> bool {
    last.is_none_or(|l| t - l >= period || t < l)
}

impl Writer {
    pub fn new() -> Result<Self> {
        let db = Connection::open_in_memory()?;
        db.execute_batch(&format!(
            "{}; {}; {}; {}; {CONTROLS}; {CORNERS}; {CROSSINGS};",
            TELEMETRY.create(),
            CARS.create(),
            CONDITIONS.create(),
            CHANNELS.create(),
        ))?;
        Ok(Self {
            db,
            telemetry: Vec::new(),
            cars: Vec::new(),
            conditions: Vec::new(),
            channels: Vec::new(),
            controls: Vec::new(),
            first_ms: None,
            last_cars: None,
            last_conditions: None,
            settings: HashMap::new(),
            settings_session: None,
            crossings: Vec::new(),
            was: HashMap::new(),
            marks: None,
        })
    }

    pub fn push(&mut self, f: &Frame) {
        let t = f.session.time_s;
        self.first_ms.get_or_insert(f.timestamp_ms);
        // Each session starts with every setting as it is, then its changes.
        let session = (f.game.clone(), f.session.session_num);
        if self.settings_session.as_ref() != Some(&session) {
            self.settings.clear();
            self.settings_session = Some(session);
        }
        if let (Some(p), Some(car)) = (&f.player, f.player_car()) {
            self.telemetry.push(TELEMETRY.row(f));
            for c in &p.car.controls {
                if self.settings.insert(c.id.clone(), c.value) != Some(c.value) {
                    self.controls.push((t, car.lap, c.id.clone(), c.value));
                }
            }
        }
        self.cross(f);
        if every(self.last_conditions, t, CONDITIONS_EVERY_S) {
            self.last_conditions = Some(t);
            self.conditions.push(CONDITIONS.row(f));
        }
        if every(self.last_cars, t, CARS_EVERY_S) {
            self.last_cars = Some(t);
            for c in &f.cars {
                let mut row = CARS.row(c);
                row[0] = Db::Double(t);
                self.cars.push(row);
            }
        }
    }

    /// The values the game publishes under its own names, at session time `t`.
    pub fn channels(&mut self, t: f64, channels: &[Channel]) {
        for c in channels {
            let mut row = CHANNELS.row(c);
            row[0] = Db::Double(t);
            self.channels.push(row);
        }
    }

    /// Every car that began a corner since the last frame.
    fn cross(&mut self, f: &Frame) {
        let Some(track) = &f.session.track else {
            return;
        };
        let Some(length) = track.length_m.filter(|l| *l > 0.0) else {
            return;
        };
        let key = format!("{}|{length}", track.name);
        if self.marks.as_ref().is_none_or(|m| m.key != key) {
            self.marks = Some(Marks::of(&track.name, length));
            self.was.clear();
        }
        let Some(marks) = &self.marks else {
            return;
        };
        let t = f.session.time_s;
        for c in &f.cars {
            let idx = c.idx as i32;
            let Some(now) = c.lap_dist_pct.filter(|p| (0.0..=1.0).contains(p)) else {
                self.was.remove(&idx);
                continue;
            };
            if let Some((t0, before)) = self.was.insert(idx, (t, now))
                && t > t0
            {
                for (i, along) in passed(&marks.at, before, now) {
                    self.crossings.push(Crossing {
                        t: t0 + (t - t0) * along,
                        idx,
                        number: c.number.clone(),
                        driver: c.driver.clone(),
                        is_player: c.is_player,
                        lap: c.lap,
                        corner_no: i as i32,
                        corner: marks.names[i].clone(),
                        in_pits: c.on_pit_road,
                    });
                }
            }
        }
    }

    /// Writes what was collected into the session's folder.
    pub fn flush(&mut self, dir: &Path, session: &str) -> Result<()> {
        let Some(first) = self.first_ms.take() else {
            return Ok(());
        };
        let tables = [
            (TELEMETRY.name, std::mem::take(&mut self.telemetry)),
            (CARS.name, std::mem::take(&mut self.cars)),
            (CONDITIONS.name, std::mem::take(&mut self.conditions)),
            (CHANNELS.name, std::mem::take(&mut self.channels)),
        ];
        for (table, rows) in tables {
            let mut app = self.db.appender(table)?;
            for r in rows {
                app.append_row(duckdb::appender_params_from_iter(
                    std::iter::once(Db::Text(session.to_string())).chain(r),
                ))?;
            }
            app.flush()?;
        }
        {
            let mut app = self.db.appender("controls")?;
            for (t, lap, id, value) in std::mem::take(&mut self.controls) {
                app.append_row(params![session, t, lap, id, value])?;
            }
            app.flush()?;
        }
        {
            let mut app = self.db.appender("crossings")?;
            for c in std::mem::take(&mut self.crossings) {
                app.append_row(params![
                    session,
                    c.t,
                    c.idx,
                    c.number,
                    c.driver,
                    c.is_player,
                    c.lap,
                    c.corner_no,
                    c.corner,
                    c.in_pits,
                ])?;
            }
            app.flush()?;
        }
        let dir = folder(dir, session);
        let name = format!("part-{first}");
        for table in FLUSHED {
            self.copy(table, &dir.join(table), &name)?;
            self.merge(&dir.join(table), MERGE_PARTS)?;
        }
        Ok(())
    }

    /// Each corner of a lap that was just completed.
    pub fn lap(
        &mut self,
        dir: &Path,
        session: &str,
        lap: &LapTrace,
        track: Option<&str>,
    ) -> Result<()> {
        let bends = track.and_then(|t| vr_engine::tracks::bends(t, lap.length_m));
        let corners = vr_engine::compare_laps_on(lap, lap, bends);
        if corners.is_empty() {
            return Ok(());
        }
        {
            let mut app = self.db.appender("corners")?;
            // From the line to the first corner: the rows add up to the lap.
            if let Some(first) = corners.first().filter(|c| c.from > 0.0) {
                let line =
                    |share: f64| lap.t_ms.get(at(lap, share)).map(|m| f64::from(*m) / 1000.0);
                app.append_row(params![
                    session,
                    lap.lap,
                    lap.time_s,
                    lap.pit,
                    0,
                    START_STRAIGHT,
                    0.0,
                    first.from,
                    line(first.from),
                    speed_at(lap, 0.0),
                    lap.speed
                        .get(..at(lap, first.from))
                        .and_then(|s| s.iter().min())
                        .map(|v| f64::from(*v) / 10.0),
                    speed_at(lap, first.from),
                    None::<i32>,
                    None::<f64>,
                    lap.throttle
                        .get(..at(lap, first.from))
                        .and_then(|t| t.iter().min())
                        .map(|t| i32::from(*t)),
                ])?;
            }
            for c in &corners {
                app.append_row(params![
                    session,
                    lap.lap,
                    lap.time_s,
                    lap.pit,
                    c.number as i32,
                    label(c),
                    c.from,
                    c.to,
                    time_in(lap, c),
                    c.reference_entry_kmh,
                    c.reference_min_kmh,
                    speed_at(lap, c.to),
                    c.reference_gear.map(i32::from),
                    c.reference_brake_before_m,
                    i32::from(c.reference_min_throttle),
                ])?;
            }
            app.flush()?;
        }
        self.copy(
            "corners",
            &folder(dir, session).join("corners"),
            &format!("lap-{:03}", lap.lap),
        )
    }

    /// The table's rows into a Parquet file of their own, then gone from it.
    /// Written aside first: a reader never sees half a file.
    fn copy(&self, table: &str, dir: &Path, name: &str) -> Result<()> {
        let n: i64 = self
            .db
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?;
        if n == 0 {
            return Ok(());
        }
        std::fs::create_dir_all(dir)?;
        let part = dir.join(format!("{name}.parquet.part"));
        let done = dir.join(format!("{name}.parquet"));
        self.db.execute_batch(&format!(
            "COPY {table} TO '{}' (FORMAT parquet, COMPRESSION zstd); DELETE FROM {table};",
            query::sql_path(&part)
        ))?;
        std::fs::rename(&part, &done).with_context(|| format!("{}", done.display()))?;
        Ok(())
    }

    /// Every table of a session written before runs: its parts into one
    /// run each. Not while a server may still be writing it (a file newer
    /// than [`QUIET`]). The parts merged.
    pub fn merge_session(&self, sessions: &Path, id: &str) -> Result<usize> {
        let lake = folder(sessions, id);
        let fresh = |dir: &Path| {
            parts(dir).iter().any(|(_, p)| {
                std::fs::metadata(p)
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| t.elapsed().is_ok_and(|e| e < QUIET))
            })
        };
        if FLUSHED.iter().any(|t| fresh(&lake.join(t))) {
            return Ok(0);
        }
        let mut merged = 0;
        for table in FLUSHED {
            let dir = lake.join(table);
            let n = parts(&dir).len();
            if n >= 2 {
                self.merge(&dir, 2)?;
                merged += n;
            }
        }
        Ok(merged)
    }

    /// [`Writer::merge_session`] for each of the sessions: the parts merged
    /// in all.
    pub fn merge_sessions<'a>(
        &self,
        sessions: &Path,
        ids: impl IntoIterator<Item = &'a str>,
    ) -> Result<usize> {
        let mut merged = 0;
        for id in ids {
            merged += self.merge_session(sessions, id)?;
        }
        Ok(merged)
    }

    /// With at least `at` parts in the folder, their rows into one
    /// `run-<first>.parquet`, in the order written, and the parts gone. The
    /// run is written aside first; between its arrival and the parts going a
    /// reader can see both for a moment.
    fn merge(&self, dir: &Path, at: usize) -> Result<()> {
        let mut parts = parts(dir);
        if parts.len() < at {
            return Ok(());
        }
        parts.sort_by_key(|(n, _)| *n);
        let list = parts
            .iter()
            .map(|(_, p)| format!("'{}'", query::sql_path(p)))
            .collect::<Vec<_>>()
            .join(", ");
        let name = format!("run-{}", parts[0].0);
        let aside = dir.join(format!("{name}.parquet.part"));
        let done = dir.join(format!("{name}.parquet"));
        self.db.execute_batch(&format!(
            "SET preserve_insertion_order = true; \
             COPY (SELECT * FROM read_parquet([{list}], union_by_name = true)) \
             TO '{}' (FORMAT parquet, COMPRESSION zstd);",
            query::sql_path(&aside)
        ))?;
        std::fs::rename(&aside, &done).with_context(|| format!("{}", done.display()))?;
        for (_, p) in parts {
            std::fs::remove_file(&p).with_context(|| format!("{}", p.display()))?;
        }
        Ok(())
    }
}

/// The parts written in a table's folder, by the time of their first row.
fn parts(dir: &Path) -> Vec<(i64, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|e| {
            let path = e.ok()?.path();
            let n = path
                .file_name()?
                .to_str()?
                .strip_prefix("part-")?
                .strip_suffix(".parquet")?
                .parse()
                .ok()?;
            Some((n, path))
        })
        .collect()
}

/// The row of the straight from the line to the first corner.
pub const START_STRAIGHT: &str = "ホームストレート";

fn label(c: &Corner) -> String {
    c.name
        .clone()
        .unwrap_or_else(|| format!("corner {}", c.number))
}

fn at(lap: &LapTrace, share: f64) -> usize {
    ((share * lap.speed.len() as f64) as usize).min(lap.speed.len().saturating_sub(1))
}

/// Seconds from the start of a corner to the start of the next.
fn time_in(lap: &LapTrace, c: &Corner) -> Option<f64> {
    let ms = |share: f64| -> Option<f64> {
        if share >= 1.0 {
            return Some(lap.time_s * 1000.0);
        }
        lap.t_ms.get(at(lap, share)).map(|m| f64::from(*m))
    };
    Some((ms(c.to)? - ms(c.from)?) / 1000.0)
}

fn speed_at(lap: &LapTrace, share: f64) -> f64 {
    lap.speed
        .get(at(lap, share))
        .map_or(0.0, |v| f64::from(*v) / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_passed_between_two_frames() {
        let m = [0.0, 0.25, 0.5];
        let p = passed(&m, 0.24, 0.26);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].0, 1);
        assert!((p[0].1 - 0.5).abs() < 1e-9);
        // Exactly on a mark counts once: on arriving, not on leaving.
        assert_eq!(passed(&m, 0.23, 0.25), vec![(1, 1.0)]);
        assert_eq!(passed(&m, 0.25, 0.26), vec![]);
        // Over the line.
        let over = passed(&m, 0.99, 0.01);
        assert_eq!(over.len(), 1);
        assert_eq!(over[0].0, 0);
        assert!((over[0].1 - 0.5).abs() < 1e-9);
        // Backwards, standing still or jumping: nothing passed.
        assert_eq!(passed(&m, 0.26, 0.24), vec![]);
        assert_eq!(passed(&m, 0.30, 0.30), vec![]);
        assert_eq!(passed(&m, 0.20, 0.20 + JUMP + 0.01), vec![]);
        assert_eq!(passed(&m, 0.24, 0.24 + JUMP).len(), 1);
        // A jump's worth exactly is still driving.
        assert_eq!(passed(&[0.025], 0.0, JUMP), vec![(0, 0.5)]);
    }

    #[test]
    fn once_a_period_or_when_time_went_back() {
        assert!(every(None, 5.0, 1.0));
        assert!(!every(Some(5.0), 5.0, 1.0), "the same moment");
        assert!(!every(Some(5.0), 5.9, 1.0));
        assert!(every(Some(5.0), 6.0, 1.0));
        assert!(every(Some(5.0), 4.0, 1.0), "time went back");
    }

    /// A frame at `t` of one car at `pct` of a lap of `length` metres.
    fn frame_at(t: f64, pct: f64, length: f64) -> Frame {
        let mut f = vr_replay::synth_frames(Default::default(), Some(1.0))
            .pop()
            .unwrap();
        f.session.time_s = t;
        f.session.track = Some(vr_core::TrackInfo {
            name: "Nowhere".into(),
            config: None,
            length_m: Some(length),
            sectors: Vec::new(),
        });
        f.cars.truncate(1);
        f.cars[0].lap_dist_pct = Some(pct);
        f
    }

    #[test]
    fn a_mark_is_crossed_at_the_moment_between_two_frames() {
        let mut w = Writer::new().unwrap();
        w.push(&frame_at(10.0, 0.04, 4000.0));
        w.push(&frame_at(11.0, 0.06, 4000.0));
        let times: Vec<f64> = w.crossings.iter().map(|c| c.t).collect();
        assert_eq!(times.len(), 1);
        assert!((times[0] - 10.5).abs() < 1e-9, "{times:?}");
        assert_eq!(w.crossings[0].corner, "5%");
        // The same moment again: no time to have crossed in.
        w.push(&frame_at(11.0, 0.11, 4000.0));
        assert_eq!(w.crossings.len(), 1);
        // A track without a length has no marks.
        w.push(&frame_at(20.0, 0.14, 0.0));
        w.push(&frame_at(21.0, 0.16, 0.0));
        assert_eq!(w.crossings.len(), 1);
    }

    /// The `.parquet` files in a folder, by name.
    fn files(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn parts_are_merged_into_a_run_in_their_order() {
        let tmp = tempfile::tempdir().unwrap();
        let mut w = Writer::new().unwrap();
        let dir = tmp.path().join("none");
        // Three flushes of two frames each; a part's name is its first frame.
        for i in 0..3 {
            for k in 0..2 {
                let mut f = frame_at(f64::from(i * 2 + k), 0.5, 4000.0);
                f.timestamp_ms = 1_000 + i64::from(i * 2 + k);
                w.push(&f);
            }
            w.flush(tmp.path(), "s").unwrap();
        }
        let lake = folder(tmp.path(), "s");
        let tel = lake.join("cars");
        assert_eq!(
            files(&tel),
            [
                "part-1000.parquet",
                "part-1002.parquet",
                "part-1004.parquet"
            ]
        );
        // Under the count: nothing merged.
        w.merge(&tel, 4).unwrap();
        assert_eq!(files(&tel).len(), 3);
        w.merge(&tel, 3).unwrap();
        assert_eq!(files(&tel), ["run-1000.parquet"]);
        let times: Vec<f64> =
            w.db.prepare(&format!(
                "SELECT t FROM read_parquet('{}')",
                query::sql_path(&tel.join("run-1000.parquet"))
            ))
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(times, [0.0, 1.0, 2.0, 3.0, 4.0, 5.0]);
        // New parts after a run: the run stays, the parts come.
        let mut f = frame_at(6.0, 0.5, 4000.0);
        f.timestamp_ms = 1_006;
        w.push(&f);
        w.flush(tmp.path(), "s").unwrap();
        assert_eq!(files(&tel), ["part-1006.parquet", "run-1000.parquet"]);
        // Only `part-<ms>.parquet` files count.
        std::fs::write(tel.join("part-x.parquet"), b"").unwrap();
        std::fs::write(tel.join("part-7.parquet.part"), b"").unwrap();
        assert_eq!(parts(&tel), [(1006, tel.join("part-1006.parquet"))]);
        assert!(parts(&dir).is_empty(), "no folder");
        std::fs::remove_file(tel.join("part-x.parquet")).unwrap();
        std::fs::remove_file(tel.join("part-7.parquet.part")).unwrap();
        // An earlier session: just written, left alone; quiet, merged.
        let mut f = frame_at(7.0, 0.5, 4000.0);
        f.timestamp_ms = 1_007;
        w.push(&f);
        w.flush(tmp.path(), "s").unwrap();
        assert_eq!(w.merge_session(tmp.path(), "s").unwrap(), 0, "fresh");
        let old = std::time::SystemTime::now() - QUIET - Duration::from_secs(1);
        for (_, p) in FLUSHED.iter().flat_map(|t| parts(&lake.join(t))) {
            std::fs::File::options()
                .write(true)
                .open(&p)
                .unwrap()
                .set_modified(old)
                .unwrap();
        }
        let n = w.merge_session(tmp.path(), "s").unwrap();
        assert!(n >= 2, "{n}");
        assert_eq!(
            files(&tel),
            ["run-1000.parquet", "run-1006.parquet"],
            "the two parts are a run"
        );
        assert_eq!(w.merge_session(tmp.path(), "s").unwrap(), 0, "none left");
        assert_eq!(w.merge_session(tmp.path(), "none").unwrap(), 0);
    }

    #[test]
    fn the_parts_of_every_session_are_counted_together() {
        let tmp = tempfile::tempdir().unwrap();
        let mut w = Writer::new().unwrap();
        // Three sessions written alike, all quiet.
        for id in ["a", "b", "c"] {
            for i in 0..3 {
                let mut f = frame_at(f64::from(i), 0.5, 4000.0);
                f.timestamp_ms = 1_000 + i64::from(i);
                w.push(&f);
                w.flush(tmp.path(), id).unwrap();
            }
            let lake = folder(tmp.path(), id);
            let old = std::time::SystemTime::now() - QUIET - Duration::from_secs(1);
            for (_, p) in FLUSHED.iter().flat_map(|t| parts(&lake.join(t))) {
                std::fs::File::options()
                    .write(true)
                    .open(&p)
                    .unwrap()
                    .set_modified(old)
                    .unwrap();
            }
        }
        let one = w.merge_session(tmp.path(), "c").unwrap();
        assert!(one > 2, "{one}");
        assert_eq!(
            w.merge_sessions(tmp.path(), ["a", "none", "b"]).unwrap(),
            2 * one
        );
        assert_eq!(w.merge_sessions(tmp.path(), ["a", "b", "c"]).unwrap(), 0);
    }

    #[test]
    fn marks_are_the_corners_or_twenty_stretches() {
        let s = Marks::of("Suzuka International Racing Course - Grand Prix", 5756.0);
        assert_eq!((s.at.len(), s.at[0], s.at[1]), (14, 0.0, 0.120));
        assert_eq!(
            (s.names[0].as_str(), s.names[10].as_str()),
            (START_STRAIGHT, "スプーン")
        );
        let u = Marks::of("Nowhere", 4000.0);
        assert_eq!(
            (u.at.len(), u.at[1], u.names[19].as_str()),
            (20, 0.05, "95%")
        );
    }
}
