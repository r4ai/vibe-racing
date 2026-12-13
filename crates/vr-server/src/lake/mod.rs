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

/// The numeric columns of the player's car (`telemetry`), in the order
/// written: what an analysis can draw.
pub fn telemetry_numbers() -> Vec<String> {
    TELEMETRY
        .cols
        .iter()
        .filter(|c| matches!(c.ty.read(), "DOUBLE" | "INTEGER" | "BIGINT"))
        .map(|c| c.name.clone())
        .collect()
}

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
/// How the files are written: Parquet 2 packs integers as differences from
/// the row before (`DELTA_BINARY_PACKED`) and splits the bytes of the real
/// numbers that are left (`BYTE_STREAM_SPLIT`) before zstd. No dictionary:
/// it would stand in for the differences on every column with few values. Why, with the
/// sizes measured: `docs/storage.md`.
const WRITE: &str =
    "FORMAT parquet, COMPRESSION zstd, PARQUET_VERSION V2, KV_METADATA {vr_format: '2'}";
/// A session that is over is written once more, as small as zstd makes it:
/// slower, but once, and on the writer's own thread.
const SEAL: &str = "FORMAT parquet, COMPRESSION zstd, COMPRESSION_LEVEL 22, PARQUET_VERSION V2, \
                    DICTIONARY_SIZE_LIMIT 1, KV_METADATA {vr_format: '2'}";
/// The format of the files written now (`vr_format` in the file's metadata).
pub const FORMAT: &str = "2";

/// The order of a table's rows in its files: each car's values side by
/// side, so that one row differs little from the one before.
fn order(table: &str) -> &'static str {
    match table {
        "cars" | "crossings" => "idx, t",
        "channels" => "name, t",
        "corners" => "lap, number",
        _ => "t",
    }
}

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
            "COPY (SELECT * FROM {table} ORDER BY {}) TO '{}' ({WRITE}); DELETE FROM {table};",
            order(table),
            query::sql_path(&part)
        ))?;
        std::fs::rename(&part, &done).with_context(|| format!("{}", done.display()))?;
        Ok(())
    }

    /// A session no server is writing any more (no file newer than
    /// [`QUIET`]) sealed ([`Writer::seal`]). The files rewritten.
    pub fn merge_session(&self, sessions: &Path, id: &str) -> Result<usize> {
        let lake = folder(sessions, id);
        let fresh = |dir: &Path| {
            files(dir).iter().any(|(_, p)| {
                std::fs::metadata(p)
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| t.elapsed().is_ok_and(|e| e < QUIET))
            })
        };
        if SEALED.iter().any(|t| fresh(&lake.join(t))) {
            return Ok(0);
        }
        self.seal(sessions, id)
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
    /// `run-<first>.parquet`, and the parts gone. The run is written aside
    /// first; between its arrival and the parts going a reader can see both
    /// for a moment.
    fn merge(&self, dir: &Path, at: usize) -> Result<()> {
        let mut parts = parts(dir);
        if parts.len() < at {
            return Ok(());
        }
        parts.sort_by_key(|(n, _)| *n);
        let name = format!("run-{}", parts[0].0);
        let files: Vec<PathBuf> = parts.into_iter().map(|(_, p)| p).collect();
        self.rewrite(dir, &files, &name, WRITE)
    }

    /// The rows of `files` into `<name>.parquet` in the folder of `table`,
    /// each column the way it is written now and in the order of the table,
    /// then the files gone (all but the one written, if it was one of them).
    fn rewrite(&self, dir: &Path, files: &[PathBuf], name: &str, how: &str) -> Result<()> {
        let table = dir
            .file_name()
            .and_then(|n| n.to_str())
            .context("a table's folder")?;
        let list = files
            .iter()
            .map(|p| format!("'{}'", query::sql_path(p)))
            .collect::<Vec<_>>()
            .join(", ");
        let aside = dir.join(format!("{name}.parquet.part"));
        let done = dir.join(format!("{name}.parquet"));
        // Over the empty table too: a column no file has yet reads as null.
        let rows = format!(
            "(SELECT * FROM {table} LIMIT 0) UNION ALL BY NAME \
             SELECT * FROM read_parquet([{list}], union_by_name = true)"
        );
        // A lap's corners written again after a seal replace the old ones.
        let rows = if table == "corners" {
            format!(
                "SELECT * EXCLUDE (filename) FROM ((SELECT *, '' AS filename FROM corners LIMIT 0) \
                 UNION ALL BY NAME SELECT * FROM read_parquet([{list}], union_by_name = true, filename = true)) \
                 QUALIFY row_number() OVER (PARTITION BY session, lap, number \
                 ORDER BY filename LIKE '%lap-%' DESC, filename DESC) = 1"
            )
        } else {
            format!("SELECT * FROM ({rows})")
        };
        let select = match table {
            "telemetry" => TELEMETRY.replace_written(),
            "cars" => CARS.replace_written(),
            "conditions" => CONDITIONS.replace_written(),
            // `channels` has no fixed columns: its values are written as given.
            _ => "*".to_string(),
        };
        self.db.execute_batch(&format!(
            "COPY (SELECT {select} FROM ({rows}) ORDER BY {}) TO '{}' ({how});",
            order(table),
            query::sql_path(&aside)
        ))?;
        std::fs::rename(&aside, &done).with_context(|| format!("{}", done.display()))?;
        for p in files.iter().filter(|p| **p != done) {
            std::fs::remove_file(p).with_context(|| format!("{}", p.display()))?;
        }
        Ok(())
    }

    /// A session that is over, each table into one file written as small as
    /// it goes ([`SEAL`]): its parts, its runs, and files of an older format.
    /// A table already in one such file is left alone. The files rewritten.
    pub fn seal(&self, sessions: &Path, id: &str) -> Result<usize> {
        let lake = folder(sessions, id);
        let mut sealed = 0;
        for table in SEALED {
            let dir = lake.join(table);
            let mut files = files(&dir);
            if files.is_empty() || (files.len() == 1 && self.is_sealed(&files[0].1)?) {
                continue;
            }
            files.sort_by_key(|(n, _)| *n);
            let name = format!("run-{}", files[0].0);
            let paths: Vec<PathBuf> = files.into_iter().map(|(_, p)| p).collect();
            self.rewrite(&dir, &paths, &name, SEAL)?;
            sealed += paths.len();
        }
        Ok(sealed)
    }

    /// Whether a file was written in the format of now, at the end of a
    /// session (one file in its folder, under a `run-` name).
    fn is_sealed(&self, file: &Path) -> Result<bool> {
        let run = file
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("run-"));
        let format: Option<String> = self
            .db
            .query_row(
                &format!(
                    "SELECT decode(value) FROM parquet_kv_metadata('{}') WHERE decode(key) = 'vr_format'",
                    query::sql_path(file)
                ),
                [],
                |r| r.get(0),
            )
            .ok();
        Ok(run && format.as_deref() == Some(FORMAT))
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

/// Every file in a table's folder, by the number in its name (the time of
/// its first row, or the lap of its corners).
fn files(dir: &Path) -> Vec<(i64, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|e| {
            let path = e.ok()?.path();
            let stem = path.file_name()?.to_str()?.strip_suffix(".parquet")?;
            let n = stem.split_once('-')?.1.parse().ok()?;
            Some((n, path))
        })
        .collect()
}

/// The bytes of everything kept under `sessions`: the session files, their
/// laps and their lakes.
pub fn bytes(sessions: &Path) -> u64 {
    fn walk(p: &Path) -> u64 {
        let Ok(m) = std::fs::metadata(p) else {
            return 0;
        };
        if m.is_file() {
            return m.len();
        }
        std::fs::read_dir(p)
            .map(|r| r.flatten().map(|e| walk(&e.path())).sum())
            .unwrap_or(0)
    }
    walk(sessions)
}

/// A size the way a person reads it: `3.4 MB`.
pub fn size_text(bytes: u64) -> String {
    let b = bytes as f64;
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.1} KB", b / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", b / 1e6),
        _ => format!("{:.2} GB", b / 1e9),
    }
}

/// The tables sealed at the end of a session.
const SEALED: [&str; 7] = [
    "telemetry",
    "cars",
    "conditions",
    "channels",
    "controls",
    "crossings",
    "corners",
];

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

    /// [`frame_at`] with the one car the player's.
    fn player_at(t: f64, pct: f64, length: f64) -> Frame {
        let mut f = frame_at(t, pct, length);
        f.player_car_idx = Some(f.cars[0].idx);
        f.cars[0].is_player = true;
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
        age(&lake);
        let n = w.merge_session(tmp.path(), "s").unwrap();
        assert!(n >= 3, "the cars' run and two parts at least: {n}");
        assert_eq!(files(&tel), ["run-1000.parquet"], "sealed into one");
        assert_eq!(w.merge_session(tmp.path(), "s").unwrap(), 0, "none left");
        assert_eq!(w.merge_session(tmp.path(), "none").unwrap(), 0);
    }

    /// Every file of a lake older than [`QUIET`].
    fn age(lake: &Path) {
        let old = std::time::SystemTime::now() - QUIET - Duration::from_secs(1);
        for (_, p) in SEALED.iter().flat_map(|t| super::files(&lake.join(t))) {
            std::fs::File::options()
                .write(true)
                .open(&p)
                .unwrap()
                .set_modified(old)
                .unwrap();
        }
    }

    fn one<T: duckdb::types::FromSql>(w: &Writer, sql: &str) -> T {
        w.db.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn real_numbers_are_kept_to_their_places_and_read_back_as_doubles() {
        let tmp = tempfile::tempdir().unwrap();
        let mut w = Writer::new().unwrap();
        let mut f = player_at(1.0, 0.123_456_789, 4000.0);
        let p = f.player.as_mut().unwrap();
        p.speed_mps = Some(100.0 / 3.6 + 0.000_01);
        p.rpm = Some(7123.6);
        p.car.lat_accel_mps2 = Some(f64::NAN);
        w.push(&f);
        w.flush(tmp.path(), "s").unwrap();
        let tel = folder(tmp.path(), "s").join("telemetry");
        let part = super::files(&tel).remove(0).1;
        let file = query::sql_path(&part);
        let ty: String = one(
            &w,
            &format!("SELECT typeof(speed_kmh) FROM read_parquet('{file}')"),
        );
        assert_eq!(ty, "DECIMAL(18,1)");
        assert_eq!(
            one::<String>(&w, &format!("SELECT typeof(t) FROM read_parquet('{file}')")),
            "DOUBLE",
            "time stays a double"
        );
        let (speed, pct, rpm): (f64, f64, f64) = w
            .db
            .query_row(
                &format!(
                    "SELECT speed_kmh::DOUBLE, lap_pct::DOUBLE, rpm::DOUBLE FROM read_parquet('{file}')"
                ),
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!((speed, pct, rpm), (100.0, 0.123_457, 7124.0));
        assert_eq!(
            one::<Option<f64>>(
                &w,
                &format!("SELECT lat_g::DOUBLE FROM read_parquet('{file}')")
            ),
            None,
            "not a number: null"
        );
        let format: String = one(
            &w,
            &format!(
                "SELECT decode(value) FROM parquet_kv_metadata('{file}') WHERE decode(key) = 'vr_format'"
            ),
        );
        assert_eq!(format, FORMAT);
        // A reader sees doubles.
        let r = query::query(
            tmp.path(),
            "SELECT typeof(speed_kmh) ty, speed_kmh FROM telemetry",
        )
        .unwrap();
        assert_eq!(
            r.rows[0],
            [serde_json::json!("DOUBLE"), serde_json::json!(100.0)]
        );
    }

    #[test]
    fn a_session_over_is_sealed_into_one_file_a_table_once() {
        let tmp = tempfile::tempdir().unwrap();
        let mut w = Writer::new().unwrap();
        for i in 0..3 {
            let mut f = player_at(f64::from(i), 0.1 * f64::from(i), 4000.0);
            f.timestamp_ms = 2_000 + i64::from(i);
            w.push(&f);
            w.flush(tmp.path(), "s").unwrap();
        }
        let lake = folder(tmp.path(), "s");
        // A file of the first format: doubles, zstd only, no metadata.
        let tel = lake.join("telemetry");
        let old = tel.join("part-1500.parquet");
        w.db.execute_batch(&format!(
            "COPY (SELECT 's' AS session, -1.0::DOUBLE AS t, 1.23456::DOUBLE AS speed_kmh, 99.0::DOUBLE AS gone) \
             TO '{}' (FORMAT parquet, COMPRESSION zstd)",
            query::sql_path(&old)
        ))
        .unwrap();
        let n = w.seal(tmp.path(), "s").unwrap();
        assert_eq!(files(&tel), ["run-1500.parquet"]);
        assert!(
            n >= 4 + 3,
            "telemetry's four files and the cars' three: {n}"
        );
        let run = query::sql_path(&tel.join("run-1500.parquet"));
        let rows: Vec<(f64, f64, Option<f64>)> =
            w.db.prepare(&format!(
                "SELECT t, speed_kmh::DOUBLE, gone FROM read_parquet('{run}') ORDER BY t"
            ))
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(rows.len(), 4);
        assert_eq!(
            rows[0],
            (-1.0, 1.2, Some(99.0)),
            "the old file rounded, its column no longer written kept"
        );
        assert_eq!(rows[1].2, None);
        assert_eq!(w.seal(tmp.path(), "s").unwrap(), 0, "sealed once");
        // The same session goes on after a reconnection: sealed again.
        let mut f = player_at(9.0, 0.9, 4000.0);
        f.timestamp_ms = 3_000;
        w.push(&f);
        w.flush(tmp.path(), "s").unwrap();
        assert_eq!(files(&tel), ["part-3000.parquet", "run-1500.parquet"]);
        let again = w.seal(tmp.path(), "s").unwrap();
        assert!(again >= 2 + 2, "telemetry and cars at least: {again}");
        assert_eq!(files(&tel), ["run-1500.parquet"]);
        let cars = query::sql_path(&lake.join("cars").join("run-2000.parquet"));
        let order: Vec<(i32, f64)> =
            w.db.prepare(&format!("SELECT idx, t FROM read_parquet('{cars}')"))
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .map(Result::unwrap)
                .collect();
        let mut sorted = order.clone();
        sorted.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        assert_eq!(order, sorted, "each car's rows together");
    }

    #[test]
    fn a_seal_puts_old_doubles_of_every_table_to_their_places() {
        let tmp = tempfile::tempdir().unwrap();
        let mut w = Writer::new().unwrap();
        let mut f = player_at(1.0, 0.1, 4000.0);
        f.timestamp_ms = 2_000;
        w.push(&f);
        w.flush(tmp.path(), "s").unwrap();
        let lake = folder(tmp.path(), "s");
        // Files of the first format, all doubles, beside the parts.
        let old = |table: &str, select: &str| {
            let path = lake.join(table).join("part-1500.parquet");
            w.db.execute_batch(&format!(
                "COPY (SELECT 's' AS session, -1.0::DOUBLE AS t, {select}) TO '{}' (FORMAT parquet)",
                query::sql_path(&path)
            ))
            .unwrap();
        };
        old("cars", "1 AS idx, 123.456::DOUBLE AS speed_kmh");
        old("conditions", "21.27::DOUBLE AS air_temp_c");
        assert!(w.seal(tmp.path(), "s").unwrap() >= 4);
        let run = |table: &str| query::sql_path(&lake.join(table).join("run-1500.parquet"));
        let cars: Vec<(i32, String, f64)> =
            w.db.prepare(&format!(
                "SELECT idx, typeof(speed_kmh), speed_kmh::DOUBLE FROM read_parquet('{}')",
                run("cars")
            ))
            .unwrap()
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get::<_, Option<f64>>(2)?.unwrap_or(-1.0),
                ))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(cars.len(), 2);
        assert_eq!(cars[0].0, 0, "each car's rows together, by number");
        assert_eq!(cars[1], (1, "DECIMAL(18,1)".into(), 123.5));
        let air: (String, f64) = w
            .db
            .query_row(
                &format!(
                    "SELECT typeof(air_temp_c), air_temp_c::DOUBLE FROM read_parquet('{}') WHERE t < 0",
                    run("conditions")
                ),
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(air, ("DECIMAL(18,1)".into(), 21.3));
    }

    #[test]
    fn a_single_part_is_sealed_too() {
        let tmp = tempfile::tempdir().unwrap();
        let mut w = Writer::new().unwrap();
        let mut f = player_at(1.0, 0.1, 4000.0);
        f.timestamp_ms = 2_000;
        w.push(&f);
        w.flush(tmp.path(), "s").unwrap();
        let lake = folder(tmp.path(), "s");
        assert_eq!(files(&lake.join("cars")), ["part-2000.parquet"]);
        // Written in the format of now, but not yet the run of a session.
        assert!(w.seal(tmp.path(), "s").unwrap() >= 3);
        assert_eq!(files(&lake.join("cars")), ["run-2000.parquet"]);
        assert_eq!(files(&lake.join("telemetry")), ["run-2000.parquet"]);
        assert_eq!(w.seal(tmp.path(), "s").unwrap(), 0);
    }

    #[test]
    fn rows_are_ordered_so_that_each_differs_little_from_the_one_before() {
        assert_eq!(order("cars"), "idx, t");
        assert_eq!(order("crossings"), "idx, t");
        assert_eq!(order("channels"), "name, t");
        assert_eq!(order("corners"), "lap, number");
        assert_eq!(order("telemetry"), "t");
        let numbers = telemetry_numbers();
        assert_eq!(
            numbers[..6],
            ["t", "ts_ms", "lap", "lap_pct", "lap_m", "lap_time"]
        );
        assert!(numbers.iter().any(|n| n == "speed_kmh"));
        assert!(!numbers.iter().any(|n| n == "session" || n == "surface"));
    }

    #[test]
    fn a_laps_corners_written_after_the_seal_replace_the_old_ones() {
        let tmp = tempfile::tempdir().unwrap();
        let w = Writer::new().unwrap();
        let dir = folder(tmp.path(), "s").join("corners");
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, lap: i32, time: f64| {
            w.db.execute_batch(&format!(
                "COPY (SELECT 's' AS session, {lap} AS lap, {time}::DOUBLE AS lap_time_s, 1 AS number) \
                 TO '{}' ({WRITE})",
                query::sql_path(&dir.join(name))
            ))
            .unwrap();
        };
        write("run-1.parquet", 1, 90.0);
        write("lap-002.parquet", 2, 91.0);
        w.seal(tmp.path(), "s").unwrap();
        write("lap-002.parquet", 2, 89.5);
        w.seal(tmp.path(), "s").unwrap();
        assert_eq!(files(&dir), ["run-1.parquet"]);
        let laps: Vec<(i32, f64)> =
            w.db.prepare(&format!(
                "SELECT lap, lap_time_s FROM read_parquet('{}') ORDER BY lap",
                query::sql_path(&dir.join("run-1.parquet"))
            ))
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(laps, [(1, 90.0), (2, 89.5)]);
    }

    #[test]
    fn sizes_read_the_way_a_person_reads_them() {
        assert_eq!(size_text(999), "999 B");
        assert_eq!(size_text(1_000), "1.0 KB");
        assert_eq!(size_text(999_949), "999.9 KB");
        assert_eq!(size_text(1_000_000), "1.0 MB");
        assert_eq!(size_text(2_500_000_000), "2.50 GB");
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("a.lake/t")).unwrap();
        std::fs::write(tmp.path().join("a.lake/t/x"), [0; 10]).unwrap();
        std::fs::write(tmp.path().join("a.json.zst"), [0; 5]).unwrap();
        assert_eq!(bytes(tmp.path()), 15);
        assert_eq!(bytes(&tmp.path().join("none")), 0);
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
            age(&folder(tmp.path(), id));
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
