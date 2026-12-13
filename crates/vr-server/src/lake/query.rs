//! Questions in SQL over what was kept, and over the race as it is now.

use std::path::Path;
use std::sync::{LazyLock, mpsc};
use std::time::Duration;

use anyhow::{Result, bail};
use duckdb::Connection;
use duckdb::types::Value as Db;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::columns::{CARS, CHANNELS, CONDITIONS, CONTROLS, TELEMETRY};
use super::{CORNERS, CROSSINGS};

/// A path as DuckDB reads it in a string.
pub(super) fn sql_path(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/").replace('\'', "''")
}

/// What a query found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryReport {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    /// More rows were found than are shown.
    pub truncated: bool,
    /// What the asker may have overlooked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl QueryReport {
    pub fn to_text(&self) -> String {
        let cell = |v: &Value| match v {
            Value::Null => "".to_string(),
            Value::String(s) => s.clone(),
            Value::Number(n) => match n.as_f64() {
                Some(f) if n.is_f64() => format!("{f:.3}")
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_string(),
                _ => n.to_string(),
            },
            v => v.to_string(),
        };
        let mut out = self.columns.join(" | ");
        out.push('\n');
        for r in &self.rows {
            let cells: Vec<String> = r.iter().map(cell).collect();
            out.push_str(&cells.join(" | "));
            out.push('\n');
        }
        if self.rows.is_empty() {
            out.push_str("(no rows)\n");
        }
        if self.truncated {
            out.push_str(&format!(
                "(only the first {} rows; aggregate or LIMIT)\n",
                self.rows.len()
            ));
        }
        if let Some(n) = &self.note {
            out.push_str(&format!("({n})\n"));
        }
        out
    }
}

/// The tables, as a reader of the data sees them.
const SCHEMA_TEXT: &str = "\
Tables (DuckDB SQL; one row per sample unless said otherwise). `session` is the session id (newest sorts last; `sessions` tells track, kind and time).
sessions: id, started_ms, kind (practice|qualify|warmup|race), track, car, laps_completed, best_lap_s, position, incidents
laps: session, car_number, driver, is_player (true: you, the driver asking), lap, time_s, pit, caution, position, fuel_used_l, session_time_s, invalid (off the track during the lap). Every car's completed laps
events: session, seq, session_time_s, type (incident, flag_raised, position_changed, pit_entered, lap_completed, ...), text
{telemetry}
{cars}
corners (yours, one row per corner per lap): session, lap, lap_time_s, pit, number, corner (name on known tracks: スプーン, S字...; number 0 'ホームストレート' is the line to the first corner, so a lap's rows add up to the lap), from_pct, to_pct, time_s (start of it to start of the next), entry_kmh, min_kmh, exit_kmh, gear, brake_before_m (braking began this far before the slowest point), min_throttle_pct (100 = flat out)
crossings (everyone, at the frame rate): session, t, car_number, driver, is_player, lap, number, corner (as in corners; on a track without names 20 stretches '0%', '5%'...), in_pits: the moment the car began that corner
Summaries (start here; pit laps, caution laps, laps off the track and the first lap left out):
lap_stats: session, car_number, driver, is_player, laps, best_s, median_s, spread_s (stddev: how steady), early_s (laps 2-4), late_s (last 3), fade_s (late - early: + is slower at the end)
corner_stats: session, number, corner, laps, best_s, median_s, lost_s (time lost there over the session against its best), min_kmh_low, min_kmh_high, brake_spread_m, flat_out
car_corners (everyone, one row per corner per lap, from crossings): session, car_number, driver, is_player, lap, number, corner, time_s, pit
corner_field (per corner: you against the whole field, best laps of each): session, number, corner, cars, you_s, field_best_s, fastest_car, fastest_driver, you_lose_s, you_place (1 = the fastest there)
brakes (yours, each stop from the 60 per second telemetry, about a metre apart): session, lap, number, corner, brake_on_m, brake_off_m, brake_s, entry_kmh, peak_brake_pct, min_kmh, apex_m, throttle_on_m (50% throttle again), corner_s (that corner's time on that lap)
events also has lap (the driver's lap it happened on)
{more}
Examples (the current session: session = (SELECT max(id) FROM sessions); leave out pit laps and the first lap for pace):
  -- where the session lost most, and the lap of the best corners together:
  SELECT corner, round(lost_s, 2) lost, round(best_s, 2) best FROM corner_stats WHERE session = (SELECT max(id) FROM sessions) ORDER BY lost DESC LIMIT 3
  SELECT round(sum(best_s), 3) ideal FROM corner_stats WHERE session = (SELECT max(id) FROM sessions)
  -- one corner lap by lap:
  SELECT lap, round(time_s, 2) t, round(min_kmh) v, round(brake_before_m) brake, gear FROM corners WHERE corner = 'スプーン' AND session = (SELECT max(id) FROM sessions) ORDER BY lap
  -- the best lap of everyone, how steady and how they faded:
  SELECT car_number, driver, is_player, round(best_s, 3) best, round(spread_s, 3) spread, round(fade_s, 2) fade FROM lap_stats WHERE session = (SELECT max(id) FROM sessions) ORDER BY best LIMIT 5
  -- a car's pace lap by lap (yours: is_player):
  SELECT lap, time_s FROM laps WHERE session = (SELECT max(id) FROM sessions) AND car_number = '5' ORDER BY lap
  -- incidents lap by lap:
  SELECT lap, count(*) n, string_agg(text, '; ') FROM events WHERE type = 'incident' AND session = (SELECT max(id) FROM sessions) GROUP BY lap ORDER BY lap
  -- this session against an earlier one, corner by corner:
  WITH a AS (SELECT corner, min(time_s) b FROM corners WHERE session = (SELECT max(id) FROM sessions) GROUP BY corner), o AS (SELECT corner, min(time_s) b FROM corners WHERE session = '<id from sessions>' GROUP BY corner) SELECT corner, round(a.b - o.b, 3) slower FROM a JOIN o USING (corner) ORDER BY slower DESC
  -- where the field is faster than you, and who to learn from:
  SELECT corner, round(you_lose_s, 2) lose, fastest_car, fastest_driver, you_place FROM corner_field WHERE session = (SELECT max(id) FROM sessions) ORDER BY lose DESC LIMIT 3
  -- you against the car behind, corner by corner (its best of each corner):
  SELECT corner, round(min(time_s) FILTER (is_player) - min(time_s) FILTER (car_number = '7'), 2) slower FROM car_corners WHERE session = (SELECT max(id) FROM sessions) AND NOT pit GROUP BY number, corner ORDER BY number
  -- the brake point of one corner lap by lap, and what it gave:
  SELECT lap, round(brake_on_m) brake_m, round(entry_kmh) entry, round(min_kmh) apex, round(corner_s, 2) t FROM brakes WHERE corner = 'シケイン' AND session = (SELECT max(id) FROM sessions) ORDER BY lap
  -- the speed through a stretch of one lap:
  SELECT round(lap_m, -1) m, avg(speed_kmh), avg(brake_pct) FROM telemetry WHERE session = (SELECT max(id) FROM sessions) AND lap = 5 AND lap_m BETWEEN 3700 AND 4100 GROUP BY m ORDER BY m";

/// The tables, as a reader of the data sees them: the columns of the tables
/// that are written come from the very lists that write them.
pub static SCHEMA: LazyLock<String> = LazyLock::new(|| {
    let telemetry = format!(
        "telemetry (yours, every frame, 60 per second): session, t (session seconds), ts_ms (wall clock), lap, lap_pct (0-1), lap_m (metres from the line), \
         lap_time, speed_kmh, throttle_pct, brake_pct, clutch_pct, gear, rpm, steer_deg, lat_g, long_g, yaw_dps, abs, fuel_l, delta_best_s, on_track, in_pits, \
         then per corner of the car (lf_ rf_ lr_ rr_): _speed_kmh, _brake_bar, _ride_mm, _shock_mps, tyres _temp_o_c/_temp_m_c/_temp_i_c (outer/middle/inner surface), \
         _core_c, _hot_kpa, _cold_kpa, _tread_pct (left), _grip_pct, _tyre_km, wheels _pressure_kpa, _brake_temp_c, _load_n, _camber_deg, _travel_mm, _surface_m_c, _damage_susp (0-1); \
         and engine, aids, pit and damage: fuel_use_lph, water_temp_c, oil_temp_c, oil_press_bar, fuel_press_bar, oil_level_l, water_level_l, voltage, warnings (comma list), \
         incidents, team_incidents, delta_session_best_s, delta_optimal_s, vel_x_mps, vel_y_mps, tc_active, drs_available, drs_active, p2p_active, p2p_count, battery_pct, \
         penalty_s, ffb, gear_grind, alongside, tyre_compound, pit_status, pit_open, pit_in_stall, pit_service, repair_left_s, optional_repair_left_s, \
         damage_front/_rear/_left/_right/_engine/_aero/_worst (0-1). Null where the game does not tell it ({} columns; DESCRIBE telemetry lists them)",
        TELEMETRY.cols.len() + 1
    );
    let cars = format!(
        "cars (everyone, 10 per second): session, {} (s1_s.. the latest time of each sector; surface: on_track|off_track|pit_lane|pit_stall|not_in_world)",
        CARS.names()
    );
    let more = format!(
        "conditions (session and weather, once a second): session, {}\n\
         channels (every value the game publishes under its own name, once a second; `vr channels` tells what they mean): session, {} (value: numbers, booleans as 0/1; text: words, and arrays as JSON)\n\
         controls (yours, one row each time an in-car setting changed: brake_bias, traction_control, abs, engine_brake...): session, t, lap, id, value\n\
         pit_stops (everyone, from cars: one row per visit to the pit lane; the first may be the start from the pits): session, car_number, driver, is_player, stop, lap, entered_t, exited_t, pit_lane_s, stopped_s (standing in the box; null where the game tells no speed)\n\
         stints (everyone, from laps: the laps between visits to the pits): session, car_number, driver, is_player, stint, first_lap, last_lap, laps, best_s, median_s, fade_per_lap_s (clean laps: + is slower each lap), fuel_used_l\n\
         lap_health (yours, one row per lap, from telemetry): session, lap, water_max_c, oil_max_c, lf_/rf_/lr_/rr_ temp_c (mean middle surface), tread_pct (at the end), brake_max_c, fuel_used_l, damage_worst\n\
         Live, only while `vr serve` runs (the race this instant, nested as in `vr snapshot -f json`; read fields with a dot, e.g. extra.tyre_compound):\n\
         now_cars (one row per car: idx, number, driver, position, class_position, lap, lap_dist_pct, on_pit_road, surface, last_lap_s, best_lap_s, gap_to_leader_s, est_lap_s, extra.*), \
         now_player (one row: speed_mps, rpm, gear, throttle, brake, fuel_l, car.tyres.lf.temp_c, car.pit.*, car.controls, car.damage.*...), \
         now_session (one row: kind, phase, time_s, time_remaining_s, laps_remaining, flags, track.*), now_weather (one row), now_channels (name, unit, value: JSON, number), \
         now_live (key, value, unit: every `vr live` value this instant), \
         now_history (session_time_s, ago_s, key, value: every `vr live` value 20 times a second over the last 120 s; pivot with max(value) FILTER (key = 'speed'))",
        CONDITIONS.names(),
        CHANNELS.names()
    );
    SCHEMA_TEXT
        .replace("{telemetry}", &telemetry)
        .replace("{cars}", &cars)
        .replace("{more}", &more)
});

/// Rows a query returns at the most.
pub const ROWS: usize = 200;
/// Queries that take longer are given up.
pub const TIMEOUT: Duration = Duration::from_secs(20);

/// The race as it is this instant, from a running server.
#[derive(Debug, Clone, Default)]
pub struct Live {
    pub frame: Option<vr_core::Frame>,
    pub channels: Vec<vr_core::Channel>,
    /// The live values of the last minutes (`now_live`, `now_history`).
    pub history: Option<vr_engine::LiveHistoryReport>,
}

/// Answers a question in SQL over the saved sessions. Only reading.
pub fn query(sessions: &Path, sql: &str) -> Result<QueryReport> {
    query_live(sessions, sql, None)
}

/// Answers a question in SQL over the saved sessions and, given the race as
/// it is now, its `now_*` tables. Only reading.
pub fn query_live(sessions: &Path, sql: &str, live: Option<Live>) -> Result<QueryReport> {
    let sql = sql.trim().trim_end_matches(';').trim().to_string();
    let first = sql
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_lowercase();
    if !matches!(
        first.as_str(),
        "select" | "with" | "from" | "describe" | "summarize" | "show"
    ) {
        bail!("only questions: SELECT, WITH, FROM, DESCRIBE, SUMMARIZE or SHOW");
    }
    if statements(&sql) > 1 {
        bail!("one statement at a time");
    }
    if live.is_none() && mentions_now(&sql) {
        bail!("the now_* tables are the race as it is: start `vr serve` first");
    }
    let dir = sessions.to_path_buf();
    let everywhere = every_session(&sql);
    let (tx, rx) = mpsc::channel();
    // A query that runs away is left behind: the process ends anyway.
    std::thread::spawn(move || {
        let ran = std::panic::catch_unwind(|| run(&dir, &sql, live.as_ref()));
        let _ =
            tx.send(ran.unwrap_or_else(|_| Err(anyhow::anyhow!("the query failed inside DuckDB"))));
    });
    let mut r = rx
        .recv_timeout(TIMEOUT)
        .unwrap_or_else(|_| bail!("the query took longer than {TIMEOUT:?}; narrow it"))?;
    r.note = everywhere.then(|| {
        "no session in the query: every session kept is in it; for this one add session = (SELECT max(id) FROM sessions)".to_string()
    });
    Ok(r)
}

/// The query reads one of the live tables.
pub fn mentions_now(sql: &str) -> bool {
    sql.to_lowercase()
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|w| w.starts_with("now_"))
}

/// A scratch folder that goes away with it.
struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The rows of each `now_*` table.
fn live_rows(live: &Live) -> [(&'static str, Vec<Value>); 7] {
    let f = live.frame.as_ref();
    let one = |v: Option<Value>| v.into_iter().collect::<Vec<_>>();
    [
        (
            "now_cars",
            f.map(|f| {
                f.cars
                    .iter()
                    .filter_map(|c| serde_json::to_value(c).ok())
                    .collect()
            })
            .unwrap_or_default(),
        ),
        (
            "now_player",
            one(f
                .and_then(|f| f.player.as_ref())
                .and_then(|p| serde_json::to_value(p).ok())),
        ),
        (
            "now_session",
            one(f.and_then(|f| serde_json::to_value(&f.session).ok())),
        ),
        (
            "now_weather",
            one(f
                .and_then(|f| f.weather.as_ref())
                .and_then(|w| serde_json::to_value(w).ok())),
        ),
        (
            "now_channels",
            live.channels
                .iter()
                .map(|c| {
                    serde_json::json!({
                        "name": c.name,
                        "unit": c.unit,
                        "value": c.value,
                        "number": super::columns::number(&c.value),
                    })
                })
                .collect(),
        ),
        ("now_live", now_live(live.history.as_ref())),
        ("now_history", now_history(live.history.as_ref())),
    ]
}

/// The newest value of each live value, with its unit.
fn now_live(h: Option<&vr_engine::LiveHistoryReport>) -> Vec<Value> {
    let Some(h) = h else { return Vec::new() };
    vr_engine::LIVE_KEYS
        .iter()
        .filter_map(|(key, unit)| {
            let v = h.values.get(*key)?.last().copied().flatten()?;
            Some(serde_json::json!({"key": key, "value": v, "unit": unit}))
        })
        .collect()
}

/// Every live value of the last minutes, a row per value and moment.
fn now_history(h: Option<&vr_engine::LiveHistoryReport>) -> Vec<Value> {
    let Some(h) = h else { return Vec::new() };
    let end = h.t.last().copied().unwrap_or_default();
    h.values
        .iter()
        .flat_map(|(key, col)| {
            h.t.iter().zip(col).filter_map(move |(t, v)| {
                Some(serde_json::json!({
                    "session_time_s": t,
                    "ago_s": ((end - t) * 1000.0).round() / 1000.0,
                    "key": key,
                    "value": (*v)?,
                }))
            })
        })
        .collect()
}

/// A race of the demo, as the shape every `now_*` table has.
static TEMPLATE: std::sync::LazyLock<[(&'static str, Vec<Value>); 7]> =
    std::sync::LazyLock::new(|| {
        let mut src = vr_replay::SynthSource::new(vr_replay::SynthConfig::default(), 0.0);
        let mut frame = None;
        while frame.is_none() {
            if let Ok(vr_core::Poll::Frame(f)) =
                vr_core::TelemetrySource::poll(&mut src, std::time::Duration::ZERO)
            {
                frame = Some(*f);
            }
        }
        let channels = vr_core::TelemetrySource::extras(&mut src)
            .map(|e| e.channels)
            .unwrap_or_default();
        live_rows(&Live {
            frame,
            channels,
            history: None,
        })
    });

/// The `now_*` tables over the race as it is: files DuckDB reads as JSON.
fn live_views(live: &Live) -> Result<(Scratch, String)> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "vr-live-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir)?;
    let scratch = Scratch(dir.clone());
    let mut sql = String::new();
    for (name, rows) in live_rows(live) {
        // A template row gives every column its type, also when the race
        // has none of these rows now or leaves some values out.
        let template = TEMPLATE
            .iter()
            .find(|(n, _)| *n == name)
            .map_or(&[][..], |(_, r)| &r[..]);
        let path = dir.join(format!("{name}.ndjson"));
        let mut text = String::new();
        for (r, is_template) in rows
            .iter()
            .map(|r| (r, false))
            .chain(template.iter().map(|r| (r, true)))
        {
            let mut r = r.clone();
            if let Value::Object(m) = &mut r {
                m.insert("_template".into(), is_template.into());
            }
            text.push_str(&r.to_string());
            text.push('\n');
        }
        std::fs::write(&path, text)?;
        let columns = match name {
            "now_channels" => {
                ", columns = {name: 'VARCHAR', unit: 'VARCHAR', value: 'JSON', number: 'DOUBLE', _template: 'BOOLEAN'}"
            }
            "now_live" => {
                ", columns = {key: 'VARCHAR', value: 'DOUBLE', unit: 'VARCHAR', _template: 'BOOLEAN'}"
            }
            "now_history" => {
                ", columns = {session_time_s: 'DOUBLE', ago_s: 'DOUBLE', key: 'VARCHAR', value: 'DOUBLE', _template: 'BOOLEAN'}"
            }
            _ => "",
        };
        sql.push_str(&format!(
            "CREATE TABLE {name} AS SELECT * EXCLUDE (_template) FROM read_json('{}', \
             format = 'newline_delimited', sample_size = -1, maximum_object_size = 268435456{columns}) \
             WHERE NOT _template;\n",
            sql_path(&path)
        ));
    }
    Ok((scratch, sql))
}

/// A question over tables of many sessions that does not say which.
fn every_session(sql: &str) -> bool {
    const TABLES: [&str; 17] = [
        "telemetry",
        "cars",
        "corners",
        "crossings",
        "laps",
        "events",
        "lap_stats",
        "corner_stats",
        "car_corners",
        "corner_field",
        "brakes",
        "conditions",
        "channels",
        "controls",
        "pit_stops",
        "stints",
        "lap_health",
    ];
    let sql = sql.to_lowercase();
    let words: Vec<&str> = sql
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .collect();
    !words.iter().any(|w| *w == "session" || *w == "id") && words.iter().any(|w| TABLES.contains(w))
}

/// Statements in the text: a `;` within quotes ends none.
fn statements(sql: &str) -> usize {
    let mut quoted = None;
    let mut n = 1;
    for c in sql.chars() {
        match (quoted, c) {
            (None, '\'' | '"') => quoted = Some(c),
            (Some(q), c) if c == q => quoted = None,
            (None, ';') => n += 1,
            _ => {}
        }
    }
    n
}

fn run(dir: &Path, sql: &str, live: Option<&Live>) -> Result<QueryReport> {
    let db = Connection::open_in_memory()?;
    db.execute_batch(&views(dir))?;
    // Read into tables at once: the files go when this ends.
    let _scratch = match live {
        Some(l) => {
            let (scratch, sql) = live_views(l)?;
            db.execute_batch(&sql)?;
            Some(scratch)
        }
        None => None,
    };
    let mut stmt = db.prepare(sql)?;
    let mut rows = stmt.query([])?;
    let columns: Vec<String> = rows.as_ref().map(|s| s.column_names()).unwrap_or_default();
    // A column of no type (a bare NULL) cannot be read: it is null.
    let typeless: Vec<bool> = (0..columns.len())
        .map(|i| {
            rows.as_ref()
                .is_some_and(|s| s.column_type(i) == duckdb::arrow::datatypes::DataType::Null)
        })
        .collect();
    let mut out = Vec::new();
    let mut truncated = false;
    while let Some(r) = rows.next()? {
        if out.len() == ROWS {
            truncated = true;
            break;
        }
        let cell = |i: usize| {
            if typeless[i] {
                return Ok(Value::Null);
            }
            r.get::<_, Db>(i).map(json)
        };
        let row: Vec<Value> = (0..columns.len())
            .map(cell)
            .collect::<duckdb::Result<_>>()?;
        out.push(row);
    }
    Ok(QueryReport {
        columns,
        rows: out,
        truncated,
        note: None,
    })
}

fn json(v: Db) -> Value {
    match v {
        Db::Null => Value::Null,
        Db::Boolean(b) => b.into(),
        Db::TinyInt(i) => i.into(),
        Db::SmallInt(i) => i.into(),
        Db::Int(i) => i.into(),
        Db::BigInt(i) => i.into(),
        Db::HugeInt(i) => (i as f64).into(),
        Db::UTinyInt(i) => i.into(),
        Db::USmallInt(i) => i.into(),
        Db::UInt(i) => i.into(),
        Db::UBigInt(i) => i.into(),
        Db::Float(f) => f64::from(f).into(),
        Db::Double(f) => f.into(),
        Db::Text(s) => s.into(),
        Db::Decimal(d) => d
            .to_string()
            .parse::<f64>()
            .map_or_else(|_| d.to_string().into(), Into::into),
        Db::List(l) | Db::Array(l) => Value::Array(l.into_iter().map(json).collect()),
        other => format!("{other:?}").into(),
    }
}

/// The tables over the files there are; a table without files is empty.
fn views(dir: &Path) -> String {
    let d = sql_path(dir);
    let mut out = String::new();
    let files = |sub: &str| has_files(dir, sub);
    let written = [
        ("telemetry", TELEMETRY.create_read()),
        ("cars", CARS.create_read()),
        ("conditions", CONDITIONS.create_read()),
        ("channels", CHANNELS.create_read()),
        ("controls", CONTROLS.to_string()),
        ("corners", CORNERS.to_string()),
        ("crossings", CROSSINGS.to_string()),
    ];
    for (name, create) in written {
        if files(name) {
            // Older files lack the newer columns: they read as null.
            let empty = create.replacen(
                &format!("CREATE TABLE {name} "),
                &format!("CREATE TABLE _{name} "),
                1,
            );
            out.push_str(&format!(
                "{empty};\nCREATE VIEW {name} AS SELECT * FROM _{name} UNION ALL BY NAME \
                 SELECT * FROM read_parquet('{d}/*.lake/{name}/*.parquet', union_by_name = true);\n"
            ));
        } else {
            out.push_str(&format!("{create};\n"));
        }
    }
    // Sessions are kept compressed; older ones may still be plain JSON.
    let kept = |ext: &str| {
        std::fs::read_dir(dir).is_ok_and(|mut r| {
            r.any(|e| e.is_ok_and(|e| e.file_name().to_string_lossy().ends_with(ext)))
        })
    };
    let globs: Vec<String> = [".json", ".json.zst"]
        .into_iter()
        .filter(|ext| kept(ext))
        .map(|ext| format!("'{d}/*{ext}'"))
        .collect();
    let json = format!(
        "read_json([{}], format = 'auto', union_by_name = true, maximum_object_size = 268435456, \
         columns = {{id: 'VARCHAR', started_ms: 'BIGINT', kind: 'VARCHAR', track: 'VARCHAR', car: 'VARCHAR', \
         laps_completed: 'INTEGER', player: 'JSON', laps: 'JSON', others: 'JSON', events: 'JSON'}})",
        globs.join(", ")
    );
    if !globs.is_empty() {
        out.push_str(&format!(
            "CREATE VIEW raw AS SELECT * FROM {json};
CREATE VIEW sessions AS SELECT id, started_ms, kind, track, car, laps_completed,
    (SELECT min(CAST(l->>'time_s' AS DOUBLE)) FROM (SELECT unnest(CAST(laps AS JSON[])) l) WHERE NOT CAST(l->>'pit' AS BOOLEAN)) AS best_lap_s,
    CAST(player->'car'->>'position' AS INTEGER) AS position,
    CAST(player->>'incidents' AS INTEGER) AS incidents
  FROM raw;
CREATE VIEW laps AS
  SELECT id AS session, coalesce(player->'car'->>'number', '') AS car_number, player->'car'->>'driver' AS driver, true AS is_player, CAST(l->>'lap' AS INTEGER) AS lap, CAST(l->>'time_s' AS DOUBLE) AS time_s,
    CAST(l->>'pit' AS BOOLEAN) AS pit, CAST(l->>'caution' AS BOOLEAN) AS caution, CAST(l->>'position' AS INTEGER) AS position,
    CAST(l->>'fuel_used_l' AS DOUBLE) AS fuel_used_l, CAST(l->>'session_time_s' AS DOUBLE) AS session_time_s,
    coalesce(CAST(l->>'invalid' AS BOOLEAN), false) AS invalid
  FROM (SELECT id, player, unnest(CAST(laps AS JSON[])) l FROM raw)
  UNION ALL
  SELECT id, o->'car'->>'number', o->'car'->>'driver', false, CAST(l->>'lap' AS INTEGER), CAST(l->>'time_s' AS DOUBLE), CAST(l->>'pit' AS BOOLEAN),
    CAST(l->>'caution' AS BOOLEAN), CAST(l->>'position' AS INTEGER), CAST(l->>'fuel_used_l' AS DOUBLE), CAST(l->>'session_time_s' AS DOUBLE),
    coalesce(CAST(l->>'invalid' AS BOOLEAN), false)
  FROM (SELECT id, o, unnest(CAST(o->'laps' AS JSON[])) l FROM (SELECT id, unnest(CAST(others AS JSON[])) o FROM raw));
CREATE VIEW events_raw AS SELECT id AS session, CAST(e->>'seq' AS BIGINT) AS seq,
    CAST(e->>'session_time_s' AS DOUBLE) AS session_time_s, e->>'type' AS type, e->>'text' AS text, e AS detail
  FROM (SELECT id, unnest(CAST(events AS JSON[])) e FROM raw);\n"
        ));
    } else {
        out.push_str(
            "CREATE TABLE sessions (id VARCHAR, started_ms BIGINT, kind VARCHAR, track VARCHAR, car VARCHAR, laps_completed INTEGER, best_lap_s DOUBLE, position INTEGER, incidents INTEGER);
CREATE TABLE laps (session VARCHAR, car_number VARCHAR, driver VARCHAR, is_player BOOLEAN, lap INTEGER, time_s DOUBLE, pit BOOLEAN, caution BOOLEAN, position INTEGER, fuel_used_l DOUBLE, session_time_s DOUBLE, invalid BOOLEAN);
CREATE TABLE events_raw (session VARCHAR, seq BIGINT, session_time_s DOUBLE, type VARCHAR, text VARCHAR, detail JSON);\n",
        );
    }
    out.push_str(SUMMARIES);
    out
}

/// What most questions need, worked out once and right: the laps that count
/// are clean ones, the lap of an event is the driver's lap it fell in.
const SUMMARIES: &str = "
CREATE VIEW events AS SELECT e.*, (SELECT min(l.lap) FROM laps l WHERE l.session = e.session AND l.is_player
    AND l.session_time_s >= e.session_time_s) AS lap FROM events_raw e;
CREATE VIEW lap_stats AS
  WITH clean AS (SELECT *, row_number() OVER (PARTITION BY session, car_number ORDER BY lap DESC) AS from_end
    FROM laps WHERE NOT pit AND NOT caution AND NOT invalid AND lap > 1 AND time_s > 0)
  SELECT session, car_number, driver, is_player, count(*) AS laps, min(time_s) AS best_s, median(time_s) AS median_s,
    stddev(time_s) AS spread_s, avg(time_s) FILTER (lap <= 4) AS early_s, avg(time_s) FILTER (from_end <= 3) AS late_s,
    avg(time_s) FILTER (from_end <= 3) - avg(time_s) FILTER (lap <= 4) AS fade_s
  FROM clean GROUP BY ALL;
CREATE VIEW corner_stats AS
  SELECT session, number, corner, count(*) AS laps, min(time_s) AS best_s, median(time_s) AS median_s,
    sum(time_s) - count(*) * min(time_s) AS lost_s, min(min_kmh) AS min_kmh_low, max(min_kmh) AS min_kmh_high,
    stddev(brake_before_m) AS brake_spread_m, bool_and(min_throttle_pct = 100) AS flat_out
  FROM corners WHERE NOT pit GROUP BY ALL;
CREATE VIEW car_corners AS
  WITH x AS (SELECT *, lead(t) OVER w AS next_t, lead(number) OVER w AS next_no, lead(in_pits) OVER w AS next_pits,
      max(number) OVER (PARTITION BY session) AS last_no
    FROM crossings WINDOW w AS (PARTITION BY session, idx ORDER BY t))
  SELECT session, car_number, driver, is_player, lap, number, corner, next_t - t AS time_s, in_pits OR next_pits AS pit
  FROM x WHERE next_no = CASE WHEN number = last_no THEN 0 ELSE number + 1 END AND next_t - t < 120;
CREATE VIEW corner_field AS
  WITH b AS (SELECT session, number, corner, car_number, driver, is_player, min(time_s) AS best_s,
      rank() OVER (PARTITION BY session, number ORDER BY min(time_s)) AS place
    FROM car_corners WHERE NOT pit GROUP BY session, number, corner, car_number, driver, is_player)
  SELECT session, number, corner, count(*) AS cars, min(best_s) FILTER (is_player) AS you_s, min(best_s) AS field_best_s,
    arg_min(car_number, best_s) AS fastest_car, arg_min(driver, best_s) AS fastest_driver,
    min(best_s) FILTER (is_player) - min(best_s) AS you_lose_s, min(place) FILTER (is_player) AS you_place
  FROM b GROUP BY session, number, corner;
CREATE VIEW brakes AS
  WITH f AS (SELECT session, t, lap, lap_pct, lap_m, speed_kmh, brake_pct, throttle_pct,
      brake_pct > 5 AND coalesce(lag(brake_pct) OVER w, 0) <= 5 AS starts
    FROM telemetry WHERE NOT in_pits WINDOW w AS (PARTITION BY session ORDER BY t)),
  g AS (SELECT *, sum(CAST(starts AS INTEGER)) OVER (PARTITION BY session ORDER BY t) AS stop FROM f),
  s AS (SELECT session, stop, min(t) AS on_t, max(t) FILTER (brake_pct > 5) AS off_t, max(brake_pct) AS peak_brake_pct
    FROM g WHERE stop > 0 GROUP BY session, stop),
  w AS (SELECT s.*, (SELECT min(g.t) FROM g WHERE g.session = s.session AND g.stop = s.stop AND g.t > s.off_t
      AND g.throttle_pct >= 50) AS throttle_t FROM s),
  r AS (SELECT w.session, w.stop, w.peak_brake_pct, w.off_t - w.on_t AS brake_s,
      arg_min(g.lap, g.t) AS lap, arg_min(g.lap_m, g.t) AS brake_on_m, arg_min(g.speed_kmh, g.t) AS entry_kmh,
      arg_min(g.lap_m, abs(g.t - w.off_t)) AS brake_off_m, min(g.speed_kmh) AS min_kmh,
      arg_min(g.lap_m, g.speed_kmh) AS apex_m, arg_min(g.lap_pct, g.speed_kmh) AS apex_pct,
      arg_min(g.lap_m, abs(g.t - w.throttle_t)) FILTER (w.throttle_t IS NOT NULL) AS throttle_on_m
    FROM w JOIN g ON g.session = w.session AND g.stop = w.stop AND g.t <= coalesce(w.throttle_t, w.off_t)
    GROUP BY w.session, w.stop, w.peak_brake_pct, w.on_t, w.off_t, w.throttle_t)
  SELECT r.session, r.lap, c.number, c.corner, r.brake_on_m, r.brake_off_m, r.brake_s, r.entry_kmh, r.peak_brake_pct,
    r.min_kmh, r.apex_m, r.throttle_on_m, c.time_s AS corner_s
  FROM r LEFT JOIN corners c ON c.session = r.session AND c.lap = r.lap AND r.apex_pct >= c.from_pct AND r.apex_pct < c.to_pct
  WHERE r.brake_s >= 0.15;
CREATE VIEW pit_stops AS
  WITH c AS (SELECT session, idx, number, driver, is_player, t, lap, in_pits, speed_kmh,
      in_pits AND NOT coalesce(lag(in_pits) OVER w, false) AS enters,
      -- Until the next sample, whatever the rate; a gap counts a second at most.
      least(coalesce(lead(t) OVER w - t, 0), 1.0) AS dt
    FROM cars WINDOW w AS (PARTITION BY session, idx ORDER BY t)),
  g AS (SELECT *, sum(CAST(enters AS INTEGER)) OVER (PARTITION BY session, idx ORDER BY t) AS stop FROM c)
  SELECT session, number AS car_number, arg_max(driver, t) AS driver, bool_or(is_player) AS is_player, stop,
    min(lap) AS lap, min(t) AS entered_t, max(t) AS exited_t, max(t) - min(t) AS pit_lane_s,
    CASE WHEN count(speed_kmh) > 0 THEN coalesce(sum(dt) FILTER (speed_kmh < 1), 0) END AS stopped_s
  FROM g WHERE in_pits AND stop > 0 GROUP BY session, idx, number, stop;
CREATE VIEW stints AS
  WITH v AS (SELECT *, pit AND NOT coalesce(lag(pit) OVER (PARTITION BY session, car_number ORDER BY lap), false)
      AS visit FROM laps),
  l AS (SELECT *, coalesce(sum(CAST(visit AS INTEGER)) OVER (PARTITION BY session, car_number ORDER BY lap
      ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING), 0) + 1 AS stint,
      NOT pit AND NOT caution AND NOT invalid AND lap > 1 AND time_s > 0 AS clean FROM v)
  SELECT session, car_number, arg_max(driver, lap) AS driver, bool_or(is_player) AS is_player, stint,
    min(lap) AS first_lap, max(lap) AS last_lap, count(*) AS laps, min(time_s) FILTER (clean) AS best_s,
    median(time_s) FILTER (clean) AS median_s, regr_slope(time_s, lap) FILTER (clean) AS fade_per_lap_s,
    sum(fuel_used_l) AS fuel_used_l
  FROM l GROUP BY session, car_number, stint;
CREATE VIEW lap_health AS
  SELECT session, lap, max(water_temp_c) AS water_max_c, max(oil_temp_c) AS oil_max_c,
    avg(lf_temp_m_c) AS lf_temp_c, avg(rf_temp_m_c) AS rf_temp_c, avg(lr_temp_m_c) AS lr_temp_c, avg(rr_temp_m_c) AS rr_temp_c,
    arg_max(lf_tread_pct, t) AS lf_tread_pct, arg_max(rf_tread_pct, t) AS rf_tread_pct,
    arg_max(lr_tread_pct, t) AS lr_tread_pct, arg_max(rr_tread_pct, t) AS rr_tread_pct,
    greatest(max(lf_brake_temp_c), max(rf_brake_temp_c), max(lr_brake_temp_c), max(rr_brake_temp_c)) AS brake_max_c,
    arg_min(fuel_l, t) - arg_max(fuel_l, t) AS fuel_used_l, max(damage_worst) AS damage_worst
  FROM telemetry WHERE lap IS NOT NULL GROUP BY session, lap;
";

fn has_files(dir: &Path, sub: &str) -> bool {
    let Ok(all) = std::fs::read_dir(dir) else {
        return false;
    };
    all.filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "lake"))
        .any(|e| {
            std::fs::read_dir(e.path().join(sub)).is_ok_and(|mut r| {
                r.any(|f| f.is_ok_and(|f| f.path().extension().is_some_and(|x| x == "parquet")))
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scratch_folder_goes_with_it() {
        let dir = std::env::temp_dir().join(format!("vr-scratch-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("inner")).unwrap();
        drop(Scratch(dir.clone()));
        assert!(!dir.exists());
    }

    #[test]
    fn a_question_over_every_session_is_noted() {
        assert!(every_session(
            "SELECT corner, lost_s FROM corner_stats ORDER BY lost_s DESC"
        ));
        assert!(!every_session(
            "SELECT * FROM corner_stats WHERE session = 'x'"
        ));
        assert!(!every_session("SELECT id, track FROM sessions"));
        assert!(!every_session("SELECT 1"));
        // Over every session on purpose, by naming it.
        assert!(!every_session(
            "SELECT session, min(best_s) FROM lap_stats GROUP BY session"
        ));
    }
}
