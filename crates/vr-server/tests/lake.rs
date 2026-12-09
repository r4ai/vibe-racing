//! Everything driven is kept and can be asked about in SQL.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};

use tokio::sync::broadcast;
use vr_core::{Capabilities, SourceFactory, TelemetrySource};
use vr_engine::*;
use vr_replay::{SynthConfig, SynthSource};
use vr_server::lake::{self, QueryReport};
use vr_server::*;

/// A short race driven through corners, kept in `dir`.
fn driven(dir: &std::path::Path) -> SessionStore {
    driven_with(
        dir,
        SynthConfig {
            laps: 3,
            balance: Some(Default::default()),
            ..Default::default()
        },
    )
}

/// A race of this kind driven and kept in `dir`.
fn driven_with(dir: &std::path::Path, synth: SynthConfig) -> SessionStore {
    let store = SessionStore::new(dir);
    let st: SharedState = Arc::new(RwLock::new(RaceState::new(
        "synthetic",
        SourceKind::Synthetic,
        Capabilities::default(),
    )));
    let (tx, _rx) = broadcast::channel(10_000);
    let cfg = CollectorConfig {
        sessions: Some(store.clone()),
        ..Default::default()
    };
    let factory: SourceFactory = Box::new(move || {
        Ok(Box::new(SynthSource::new(synth.clone(), 0.0)) as Box<dyn TelemetrySource>)
    });
    spawn_collector(factory, st, tx, cfg, Arc::new(AtomicBool::new(false)))
        .unwrap()
        .join()
        .unwrap();
    store
}

fn ask(store: &SessionStore, sql: &str) -> QueryReport {
    lake::query(store.dir(), sql).unwrap_or_else(|e| panic!("{sql}: {e:#}"))
}

fn number(r: &QueryReport, row: usize, col: usize) -> f64 {
    r.rows[row][col]
        .as_f64()
        .unwrap_or_else(|| panic!("{:?}", r.rows))
}

#[test]
fn every_frame_every_car_and_every_corner_can_be_asked_about() {
    let dir = tempfile::tempdir().unwrap();
    let store = driven(dir.path());
    let id = store.list()[0].id.clone();
    // The frames of the player, in the session's folder.
    let r = ask(
        &store,
        "SELECT count(*), count(DISTINCT lap), max(speed_kmh), min(session), max(session) FROM telemetry",
    );
    assert!(number(&r, 0, 0) > 1000.0, "{r:?}");
    assert!(number(&r, 0, 1) >= 3.0, "{r:?}");
    assert!(number(&r, 0, 2) > 100.0, "{r:?}");
    assert_eq!(r.rows[0][3], r.rows[0][4]);
    assert_eq!(r.rows[0][3].as_str(), Some(id.as_str()));
    let parts = std::fs::read_dir(lake::folder(store.dir(), &id).join("telemetry")).unwrap();
    assert!(
        parts
            .filter_map(|p| p.ok())
            .all(|p| p.path().extension().is_some_and(|x| x == "parquet"))
    );
    // Every car, ten times a second at the most.
    let r = ask(
        &store,
        "SELECT count(DISTINCT idx), max(n) FROM (SELECT idx, count(*) n, max(t) - min(t) span FROM cars GROUP BY idx)",
    );
    assert_eq!(number(&r, 0, 0), 12.0);
    let r = ask(
        &store,
        "SELECT count(*) / (max(t) - min(t)) FROM cars WHERE idx = 0",
    );
    assert!(number(&r, 0, 0) <= 10.5, "{r:?}");
    // The session files: the session, the laps of everyone, the events.
    let r = ask(
        &store,
        "SELECT id, laps_completed, best_lap_s > 0 FROM sessions",
    );
    assert_eq!(
        (r.rows[0][0].as_str(), number(&r, 0, 1)),
        (Some(id.as_str()), 3.0)
    );
    let r = ask(
        &store,
        "SELECT count(DISTINCT car_number), count(*), count(*) FILTER (is_player), count(DISTINCT driver) FROM laps WHERE NOT pit",
    );
    assert_eq!(number(&r, 0, 0), 12.0);
    // The driver's own laps say so, and everyone has a name.
    assert_eq!((number(&r, 0, 2), number(&r, 0, 3)), (3.0, 12.0), "{r:?}");
    let r = ask(
        &store,
        "SELECT count(*) FROM events WHERE type = 'lap_completed'",
    );
    assert!(number(&r, 0, 0) >= 3.0, "{r:?}");
}

#[test]
fn only_questions_are_answered_and_answers_are_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path());
    // Nothing kept yet: empty tables, not errors.
    for t in ["telemetry", "cars", "corners", "sessions", "laps", "events"] {
        let r = ask(&store, &format!("SELECT count(*) FROM {t}"));
        assert_eq!(number(&r, 0, 0), 0.0, "{t}");
    }
    for bad in [
        "DROP TABLE laps",
        "COPY laps TO 'x.csv'",
        "SELECT 1; DROP TABLE laps",
        "SELECT ';'; DROP TABLE laps",
        "INSERT INTO laps VALUES (1)",
        "",
    ] {
        assert!(lake::query(store.dir(), bad).is_err(), "{bad}");
    }
    let r = ask(&store, "SELECT * FROM range(1000)");
    assert_eq!((r.rows.len(), r.truncated), (lake::ROWS, true));
    assert!(
        r.to_text()
            .ends_with("(only the first 200 rows; aggregate or LIMIT)\n")
    );
    let r = ask(
        &store,
        "WITH x AS (SELECT 1.5 a, 'b' s, NULL n, true t) SELECT * FROM x;",
    );
    assert_eq!(r.columns, ["a", "s", "n", "t"]);
    assert_eq!(r.to_text(), "a | s | n | t\n1.5 | b |  | true\n");
    // Fractions to three places; whole numbers exactly, however large.
    let r = ask(
        &store,
        "SELECT 1.23456::DOUBLE f, 12345678901234567::BIGINT i",
    );
    assert_eq!(r.to_text(), "f | i\n1.235 | 12345678901234567\n");
    // A `;` in a string is no second statement.
    let r = ask(&store, "SELECT 'a; b' s, \"x;y\" FROM (SELECT 1 \"x;y\")");
    assert_eq!(r.rows[0][0], "a; b");
    let none = ask(&store, "SELECT 1 WHERE false");
    assert!(none.to_text().ends_with("(no rows)\n"));
    assert!(lake::query(store.dir(), "SELECT * FROM nowhere").is_err());
}

/// A lap of Suzuka that slows for the hairpin and for Spoon.
fn suzuka_lap(lap: i32, slow: f64) -> LapTrace {
    let v = |i: usize| {
        let dip = |c: f64, w: f64, d: f64| {
            let x = (i as f64 / TRACE_POINTS as f64 - c) / w;
            d * (-x * x).exp()
        };
        250.0 - dip(0.505, 0.02, 170.0 + slow) - dip(0.684, 0.02, 110.0)
    };
    let mut out = LapTrace {
        lap,
        length_m: 5756.0,
        ..Default::default()
    };
    let mut t = 0.0;
    for i in 0..TRACE_POINTS {
        out.t_ms.push((t * 1000.0) as u32);
        out.speed.push((v(i) * 10.0) as u16);
        out.brake.push(if (470..500).contains(&i) { 80 } else { 0 });
        out.throttle
            .push(if (470..510).contains(&i) { 0 } else { 100 });
        out.gear.push(if (480..520).contains(&i) { 1 } else { 5 });
        t += 5.756 / (v(i) / 3.6);
    }
    out.time_s = t;
    out
}

#[test]
fn each_corner_of_each_lap_is_kept_by_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path());
    let mut w = lake::Writer::new().unwrap();
    let track = Some("Suzuka International Racing Course - Grand Prix");
    for (lap, slow) in [(2, 0.0), (3, 8.0)] {
        w.lap(store.dir(), "s1", &suzuka_lap(lap, slow), track)
            .unwrap();
    }
    let r = ask(
        &store,
        "SELECT lap, corner, round(min_kmh) v, gear, brake_before_m, min_throttle_pct, time_s > 0 FROM corners WHERE corner IN ('ヘアピン', 'スプーン') ORDER BY corner, lap",
    );
    let rows: Vec<String> = r.rows.iter().map(|r| format!("{r:?}")).collect();
    assert_eq!(r.rows.len(), 4, "{rows:?}");
    assert_eq!(r.rows[0][1], "スプーン");
    assert_eq!(number(&r, 0, 2), 140.0);
    assert_eq!(r.rows[2][1], "ヘアピン");
    // Slower by 8 km/h on lap 3, first gear, braking before the slowest point.
    assert_eq!(number(&r, 2, 2) - number(&r, 3, 2), 8.0);
    assert_eq!(number(&r, 2, 3), 1.0);
    assert!(
        number(&r, 2, 4) > 0.0 && number(&r, 2, 5) == 0.0,
        "{rows:?}"
    );
    assert!(
        r.rows[1][4].is_null() && number(&r, 1, 5) == 100.0,
        "{rows:?}"
    );
    assert!(r.rows.iter().all(|r| r[6] == true));
    // Thirteen places of Suzuka and the straight before them, every lap:
    // together the lap.
    let r = ask(
        &store,
        "SELECT lap, count(*), abs(sum(time_s) - any_value(lap_time_s)) < 0.01 FROM corners GROUP BY lap ORDER BY lap",
    );
    assert_eq!((number(&r, 0, 1), number(&r, 1, 1)), (14.0, 14.0));
    assert!(r.rows.iter().all(|r| r[2] == true), "{:?}", r.rows);
    let r = ask(
        &store,
        "SELECT corner, min_throttle_pct, entry_kmh FROM corners WHERE number = 0 LIMIT 1",
    );
    assert_eq!(
        (r.rows[0][0].as_str(), number(&r, 0, 1), number(&r, 0, 2)),
        (Some(lake::START_STRAIGHT), 100.0, 250.0)
    );
    // A lap without corners writes nothing.
    w.lap(store.dir(), "s1", &LapTrace::default(), track)
        .unwrap();
}

/// What the agent is shown works as shown.
#[test]
fn the_examples_of_the_schema_run() {
    let empty = tempfile::tempdir().unwrap();
    let full = tempfile::tempdir().unwrap();
    let driven = driven(full.path());
    let examples: Vec<String> = lake::SCHEMA
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("SELECT") || l.starts_with("WITH"))
        .map(|l| l.replace("<id from sessions>", "x"))
        .collect();
    assert!(examples.len() >= 7, "{examples:?}");
    for sql in &examples {
        ask(&SessionStore::new(empty.path()), sql);
        ask(&driven, sql);
    }
}

/// The summaries agree with the rows they come from.
#[test]
fn the_summaries_are_worked_out_right() {
    let dir = tempfile::tempdir().unwrap();
    let store = driven(dir.path());
    // Every driver once, the driver asking among them; laps 2 and 3 count.
    let r = ask(
        &store,
        "SELECT count(*), count(*) FILTER (is_player), max(laps), bool_and(best_s <= median_s) FROM lap_stats",
    );
    assert_eq!(
        (number(&r, 0, 0), number(&r, 0, 1), number(&r, 0, 2)),
        (12.0, 1.0, 2.0),
        "{r:?}"
    );
    assert_eq!(r.rows[0][3], true);
    let r = ask(
        &store,
        "SELECT abs(s.best_s - (SELECT min(time_s) FROM laps l WHERE l.is_player AND l.lap > 1 AND NOT l.pit)) < 1e-9 FROM lap_stats s WHERE is_player",
    );
    assert_eq!(r.rows[0][0], true);
    // Each event on the driver's lap it happened in.
    let r = ask(
        &store,
        "SELECT bool_and(lap IS NOT NULL) FROM events WHERE type = 'lap_completed'",
    );
    assert_eq!(r.rows[0][0], true);
    // Corners: what was lost against the best, over the laps.
    let mut w = lake::Writer::new().unwrap();
    let track = Some("Suzuka International Racing Course - Grand Prix");
    for (lap, slow) in [(2, 0.0), (3, 8.0), (4, 4.0)] {
        w.lap(store.dir(), "s1", &suzuka_lap(lap, slow), track)
            .unwrap();
    }
    let r = ask(
        &store,
        "SELECT laps, round(lost_s, 6) = round((SELECT sum(time_s) - 3 * min(time_s) FROM corners WHERE session = 's1' AND corner = 'ヘアピン'), 6), min_kmh_high - min_kmh_low, flat_out FROM corner_stats WHERE session = 's1' AND corner = 'ヘアピン'",
    );
    assert_eq!(number(&r, 0, 0), 3.0, "{r:?}");
    assert_eq!(r.rows[0][1], true);
    assert_eq!(number(&r, 0, 2).round(), 8.0);
    assert_eq!(r.rows[0][3], false);
    let r = ask(
        &store,
        "SELECT flat_out FROM corner_stats WHERE session = 's1' AND corner = '130R'",
    );
    assert_eq!(r.rows[0][0], true);
}

/// Every car's corners, timed from the frames, add up to its laps, and the
/// field's best of each corner is found with who drove it.
#[test]
fn every_car_is_timed_through_every_corner() {
    let dir = tempfile::tempdir().unwrap();
    let store = driven(dir.path());
    // The synthetic track has no names: twenty stretches a lap.
    let r = ask(
        &store,
        "SELECT count(DISTINCT car_number), count(DISTINCT number), min(corner), bool_and(time_s > 0) FROM car_corners",
    );
    assert_eq!((number(&r, 0, 0), number(&r, 0, 1)), (12.0, 20.0), "{r:?}");
    assert_eq!(
        (r.rows[0][2].as_str(), &r.rows[0][3]),
        (Some("0%"), &true.into())
    );
    // A whole lap of stretches is the lap the game timed, within a frame
    // (the synthetic game steps a tenth of a second and times laps by steps).
    let r = ask(
        &store,
        "WITH c AS (SELECT car_number, lap, sum(time_s) s, count(*) n FROM car_corners GROUP BY ALL HAVING n = 20)
         SELECT count(*), max(abs(c.s - l.time_s)) FROM c JOIN laps l ON l.car_number = c.car_number AND l.lap = c.lap AND NOT l.pit",
    );
    assert!(number(&r, 0, 0) >= 12.0, "{r:?}");
    assert!(number(&r, 0, 1) < 0.1, "{r:?}");
    // The field against you: the fastest there, and your place among them.
    let r = ask(
        &store,
        "SELECT count(*), bool_and(cars = 12), bool_and(field_best_s <= you_s), bool_and(you_lose_s >= 0),
           bool_and(you_place BETWEEN 1 AND 12), bool_and((you_place = 1) = (you_lose_s = 0)), bool_and(fastest_driver IS NOT NULL) FROM corner_field",
    );
    assert_eq!(number(&r, 0, 0), 20.0, "{r:?}");
    assert!(r.rows[0][1..].iter().all(|v| v == true), "{r:?}");
    let r = ask(
        &store,
        "SELECT f.field_best_s = (SELECT min(time_s) FROM car_corners c WHERE c.number = f.number AND NOT c.pit AND c.car_number = f.fastest_car) FROM corner_field f",
    );
    assert!(r.rows.iter().all(|v| v[0] == true), "{r:?}");
}

/// Each stop of the driver's, from the frames: where the brake went on and
/// off, the slowest point between, and the throttle again after it.
#[test]
fn each_stop_is_found_in_the_frames() {
    let dir = tempfile::tempdir().unwrap();
    let store = driven(dir.path());
    let r = ask(
        &store,
        "SELECT count(*), bool_and(brake_on_m <= brake_off_m), bool_and(brake_on_m <= apex_m),
           bool_and(throttle_on_m IS NULL OR throttle_on_m >= brake_off_m), bool_and(min_kmh <= entry_kmh),
           bool_and(peak_brake_pct > 5), bool_and(brake_s >= 0.15), count(corner) FROM brakes",
    );
    assert!(number(&r, 0, 0) >= 3.0, "{r:?}");
    assert!(r.rows[0][1..7].iter().all(|v| v == true), "{r:?}");
    // The slowest point of a stop is the slowest frame between brake and throttle.
    let r = ask(
        &store,
        "SELECT b.min_kmh = (SELECT min(speed_kmh) FROM telemetry t WHERE t.session = b.session AND t.lap_m = b.apex_m) FROM brakes b",
    );
    assert!(r.rows.iter().all(|v| v[0] == true), "{r:?}");
}

#[test]
fn every_value_of_the_car_the_weather_and_the_game_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let store = driven_with(
        dir.path(),
        SynthConfig {
            laps: 10,
            ..Default::default()
        },
    );
    // Tyres, engine and the in-car settings of the player, every frame.
    let r = ask(
        &store,
        "SELECT count(*) = count(lf_temp_m_c), min(lf_temp_o_c), max(rr_temp_i_c), max(water_temp_c), \
         round(min(lf_tread_pct)), max(lf_tyre_km) > 0 FROM telemetry",
    );
    assert_eq!(r.rows[0][0], serde_json::json!(true), "{r:?}");
    assert_eq!(
        (number(&r, 0, 1), number(&r, 0, 2), number(&r, 0, 3)),
        (84.0, 90.0, 88.0)
    );
    // Ten laps on one set wear a tenth of the tread at the most.
    assert!((90.0..=100.0).contains(&number(&r, 0, 4)), "{r:?}");
    let r = ask(
        &store,
        "SELECT id, value, count(*) OVER () FROM controls ORDER BY id",
    );
    assert_eq!(
        (r.rows[0][0].as_str(), number(&r, 0, 1), number(&r, 0, 2)),
        (Some("brake_bias"), 54.0, 2.0),
        "settings are written when they change, not every frame"
    );
    // The session and the weather once a second.
    let r = ask(
        &store,
        "SELECT count(*) / (max(t) - min(t)), any_value(kind), count(air_temp_c) > 0 FROM conditions",
    );
    assert!((0.9..=1.1).contains(&number(&r, 0, 0)), "{r:?}");
    assert_eq!(r.rows[0][2], serde_json::json!(true), "{r:?}");
    // The values the game publishes under its own names.
    let r = ask(
        &store,
        "SELECT count(*) > 0, any_value(unit) FROM channels WHERE name = 'SessionTime'",
    );
    assert_eq!(
        r.rows[0],
        vec![serde_json::json!(true), serde_json::json!("s")]
    );
    // Everyone's visits to the pits, and the stints between them.
    let r = ask(
        &store,
        "SELECT car_number, lap, pit_lane_s > 5 FROM pit_stops WHERE is_player AND lap > 1",
    );
    assert_eq!(r.rows.len(), 1, "{r:?}");
    assert_eq!(number(&r, 0, 1), 9.0, "{r:?}");
    let r = ask(
        &store,
        "SELECT stint, first_lap, last_lap FROM stints WHERE is_player ORDER BY stint",
    );
    assert_eq!(r.rows.len(), 2, "{r:?}");
    assert_eq!(number(&r, 1, 0), 2.0, "{r:?}");
    // The car lap by lap.
    let r = ask(
        &store,
        "SELECT round(lf_temp_c), round(water_max_c) FROM lap_health WHERE lap = 3",
    );
    assert_eq!((number(&r, 0, 0), number(&r, 0, 1)), (86.0, 88.0), "{r:?}");
}

#[test]
fn files_written_before_the_newer_columns_read_as_null() {
    let dir = tempfile::tempdir().unwrap();
    let parts = dir.path().join("old.lake").join("telemetry");
    std::fs::create_dir_all(&parts).unwrap();
    let db = duckdb::Connection::open_in_memory().unwrap();
    db.execute_batch(&format!(
        "COPY (SELECT 'old' AS session, 1.0 AS t, 2 AS lap, 150.0 AS speed_kmh) TO '{}' (FORMAT parquet)",
        parts.join("part-1.parquet").to_string_lossy().replace('\\', "/")
    ))
    .unwrap();
    let store = SessionStore::new(dir.path());
    let r = ask(
        &store,
        "SELECT speed_kmh, lf_temp_m_c, water_temp_c FROM telemetry",
    );
    assert_eq!(
        r.rows,
        vec![vec![
            serde_json::json!(150.0),
            serde_json::Value::Null,
            serde_json::Value::Null
        ]]
    );
    let r = ask(&store, "SELECT count(*) FROM lap_health");
    assert_eq!(number(&r, 0, 0), 1.0);
}

#[test]
fn the_race_as_it_is_now_can_be_asked_about() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path());
    let mut src = SynthSource::new(SynthConfig::default(), 0.0);
    let mut frame = None;
    for _ in 0..120 {
        if let Ok(vr_core::Poll::Frame(f)) = src.poll(std::time::Duration::ZERO) {
            frame = Some(*f);
        }
    }
    let live = lake::Live {
        frame,
        channels: src.extras().unwrap().channels,
        history: None,
    };
    let r = lake::query_live(
        store.dir(),
        "SELECT count(*), count(*) FILTER (is_player) FROM now_cars",
        Some(live.clone()),
    )
    .unwrap();
    assert_eq!((number(&r, 0, 0), number(&r, 0, 1)), (12.0, 1.0));
    let r = lake::query_live(
        store.dir(),
        "SELECT p.car.tyres.lf.temp_c[1], s.kind, c.unit, c.number > 0 \
         FROM now_player p, now_session s, now_channels c WHERE c.name = 'SessionTime'",
        Some(live),
    )
    .unwrap();
    assert_eq!(
        r.rows[0],
        vec![
            serde_json::json!(84.0),
            serde_json::json!("race"),
            serde_json::json!("s"),
            serde_json::json!(true)
        ]
    );
    // Without a server there is no race as it is.
    let e = lake::query(store.dir(), "SELECT * FROM now_cars").unwrap_err();
    assert!(e.to_string().contains("vr serve"), "{e}");
    assert!(!lake::mentions_now("SELECT nowhere FROM laps"));
    assert!(lake::mentions_now("select * from NOW_cars"));
}

#[test]
fn a_stop_across_the_line_is_one_stop_between_two_stints() {
    let dir = tempfile::tempdir().unwrap();
    // Laps 3 and 4 are the in-lap and out-lap of one visit; lap 6 is a
    // stop within one lap.
    let pits = [false, false, true, true, false, true, false];
    let laps: Vec<serde_json::Value> = pits
        .iter()
        .enumerate()
        .map(|(i, pit)| {
            serde_json::json!({
                "lap": i + 1, "time_s": 90.0 + i as f64, "pit": pit,
                "caution": false, "position": 3, "session_time_s": 0.0
            })
        })
        .collect();
    let s = serde_json::json!({
        "id": "s1", "started_ms": 1, "kind": "race",
        "player": {"car": {"number": "23", "driver": "You"}}, "laps": laps,
    });
    std::fs::write(dir.path().join("s1.json"), s.to_string()).unwrap();
    let store = SessionStore::new(dir.path());
    let r = ask(
        &store,
        "SELECT stint, first_lap, last_lap, laps FROM stints ORDER BY stint",
    );
    let rows: Vec<Vec<f64>> = r
        .rows
        .iter()
        .map(|row| row.iter().map(|v| v.as_f64().unwrap()).collect())
        .collect();
    assert_eq!(
        rows,
        vec![
            vec![1.0, 1.0, 3.0, 3.0],
            vec![2.0, 4.0, 6.0, 3.0],
            vec![3.0, 7.0, 7.0, 1.0]
        ]
    );
}

#[test]
fn values_the_game_publishes_keep_their_json_type() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path());
    let channel = |name: &str, value: serde_json::Value| vr_core::Channel {
        name: name.into(),
        unit: String::new(),
        description: String::new(),
        value,
    };
    let live = lake::Live {
        frame: None,
        channels: vec![
            channel("Arr", serde_json::json!([1.5, 2.5])),
            channel("Flag", serde_json::json!(true)),
            channel("Word", serde_json::json!("dry")),
        ],
        history: None,
    };
    let r = lake::query_live(
        store.dir(),
        "SELECT CAST(value->1 AS DOUBLE), json_type(value) FROM now_channels ORDER BY name",
        Some(live),
    )
    .unwrap();
    assert_eq!(
        r.rows,
        vec![
            vec![serde_json::json!(2.5), serde_json::json!("ARRAY")],
            vec![serde_json::Value::Null, serde_json::json!("BOOLEAN")],
            vec![serde_json::Value::Null, serde_json::json!("VARCHAR")],
        ]
    );
}

#[test]
fn every_session_starts_with_the_settings_as_they_are() {
    let dir = tempfile::tempdir().unwrap();
    let mut src = SynthSource::new(SynthConfig::default(), 0.0);
    let mut w = lake::Writer::new().unwrap();
    let mut frames = Vec::new();
    while frames.len() < 3 {
        if let Ok(vr_core::Poll::Frame(f)) = src.poll(std::time::Duration::ZERO) {
            frames.push(*f);
        }
    }
    w.push(&frames[0]);
    w.push(&frames[1]);
    w.flush(dir.path(), "a").unwrap();
    // The same game goes on to its next session with nothing changed.
    let mut next = frames[2].clone();
    next.session.session_num += 1;
    w.push(&next);
    w.flush(dir.path(), "b").unwrap();
    let store = SessionStore::new(dir.path());
    let r = ask(
        &store,
        "SELECT session, count(*) FROM controls WHERE id = 'brake_bias' GROUP BY session ORDER BY session",
    );
    assert_eq!(
        r.rows,
        vec![
            vec![serde_json::json!("a"), serde_json::json!(1)],
            vec![serde_json::json!("b"), serde_json::json!(1)],
        ]
    );
}

#[test]
fn the_tables_of_now_keep_their_columns_when_the_race_has_no_rows() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path());
    let empty = lake::Live {
        frame: None,
        channels: Vec::new(),
        history: None,
    };
    for sql in [
        "SELECT number, driver, extra FROM now_cars",
        "SELECT speed_mps, car FROM now_player",
        "SELECT kind, time_s, laps_remaining FROM now_session",
        "SELECT air_temp_c, track_temp_c FROM now_weather",
        "SELECT name, value, number FROM now_channels",
        "SELECT key, value, unit FROM now_live",
        "SELECT session_time_s, ago_s, key, value FROM now_history",
    ] {
        let r = lake::query_live(store.dir(), sql, Some(empty.clone()))
            .unwrap_or_else(|e| panic!("{sql}: {e:#}"));
        assert!(r.rows.is_empty(), "{sql}: {:?}", r.rows);
    }
    // A frame without weather: the race's rows, the weather's columns.
    let mut src = SynthSource::new(SynthConfig::default(), 0.0);
    let mut frame = None;
    while frame.is_none() {
        if let Ok(vr_core::Poll::Frame(f)) = src.poll(std::time::Duration::ZERO) {
            frame = Some(*f);
        }
    }
    let mut frame = frame.unwrap();
    frame.weather = None;
    let r = lake::query_live(
        store.dir(),
        "SELECT (SELECT count(*) FROM now_cars), (SELECT count(*) FROM now_weather), \
         (SELECT count(track_temp_c) FROM now_weather)",
        Some(lake::Live {
            frame: Some(frame),
            channels: Vec::new(),
            history: None,
        }),
    )
    .unwrap();
    assert_eq!(
        r.rows,
        vec![vec![
            serde_json::json!(12),
            serde_json::json!(0),
            serde_json::json!(0)
        ]]
    );
}

#[test]
fn a_stop_lasts_as_long_as_the_samples_say_whatever_their_rate() {
    let dir = tempfile::tempdir().unwrap();
    let parts = dir.path().join("s.lake").join("cars");
    std::fs::create_dir_all(&parts).unwrap();
    let db = duckdb::Connection::open_in_memory().unwrap();
    // On pit road from t=10 to t=20, sampled every 0.2 s (not 0.1), standing
    // still from t=12 to t=18.
    db.execute_batch(&format!(
        "COPY (SELECT 's' AS session, 10.0 + i * 0.2 AS t, 1 AS idx, '7' AS number, 'A' AS driver,
                false AS is_player, 3 AS lap, true AS in_pits,
                CASE WHEN 10.0 + i * 0.2 >= 12.0 - 1e-9 AND 10.0 + i * 0.2 < 18.0 - 1e-9 THEN 0.0 ELSE 60.0 END AS speed_kmh
              FROM range(0, 51) r(i)) TO '{}' (FORMAT parquet)",
        parts.join("part-1.parquet").to_string_lossy().replace('\\', "/")
    ))
    .unwrap();
    let store = SessionStore::new(dir.path());
    let r = ask(
        &store,
        "SELECT round(pit_lane_s, 3), round(stopped_s, 3) FROM pit_stops",
    );
    assert_eq!(
        r.rows,
        vec![vec![serde_json::json!(10.0), serde_json::json!(6.0)]]
    );
}

#[test]
fn the_last_minutes_of_live_values_can_be_asked_about() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path());
    let mut st = RaceState::new("synthetic", SourceKind::Synthetic, Capabilities::ALL);
    let mut src = SynthSource::new(
        SynthConfig {
            dt: 1.0 / 60.0,
            ..Default::default()
        },
        0.0,
    );
    while let Ok(vr_core::Poll::Frame(f)) = src.poll(std::time::Duration::ZERO) {
        if f.session.time_s > 30.0 {
            break;
        }
        st.ingest(*f);
    }
    let history = st
        .live_history(&LiveHistoryParams {
            seconds: Some(HISTORY_S),
            ..Default::default()
        })
        .unwrap();
    let speed_now = *history.values["speed"].last().unwrap();
    let live = lake::Live {
        frame: st.frame().cloned(),
        channels: Vec::new(),
        history: Some(history),
    };
    let r = lake::query_live(
        store.dir(),
        "SELECT value, unit FROM now_live WHERE key = 'speed'",
        Some(live.clone()),
    )
    .unwrap();
    assert_eq!(
        r.rows[0],
        vec![
            serde_json::json!(speed_now.unwrap()),
            serde_json::json!("km/h")
        ]
    );
    // Twenty rows a second of each value; the newest is no time ago.
    let r = lake::query_live(
        store.dir(),
        "SELECT count(*), min(ago_s), round(max(ago_s)) FROM now_history WHERE key = 'speed'",
        Some(live.clone()),
    )
    .unwrap();
    assert!((599.0..=602.0).contains(&number(&r, 0, 0)), "{:?}", r.rows);
    assert_eq!((number(&r, 0, 1), number(&r, 0, 2)), (0.0, 30.0));
    // Pivoted back into columns, the way a question about a moment reads.
    let r = lake::query_live(
        store.dir(),
        "SELECT ago_s, max(value) FILTER (key = 'speed') AS speed, \
         max(value) FILTER (key = 'throttle') AS throttle \
         FROM now_history GROUP BY ago_s ORDER BY ago_s LIMIT 1",
        Some(live),
    )
    .unwrap();
    assert_eq!(r.rows[0][0], serde_json::json!(0.0));
    assert_eq!(r.rows[0][1], serde_json::json!(speed_now.unwrap()));
}

#[test]
fn channel_values_stay_json_when_every_one_is_a_number() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path());
    let live = lake::Live {
        frame: None,
        channels: vec![vr_core::Channel {
            name: "Rpm".into(),
            unit: String::new(),
            description: String::new(),
            value: serde_json::json!(7000.5),
        }],
        history: None,
    };
    let r = lake::query_live(
        store.dir(),
        "SELECT typeof(value), typeof(number), number FROM now_channels",
        Some(live),
    )
    .unwrap();
    assert_eq!(
        r.rows,
        vec![vec![
            serde_json::json!("JSON"),
            serde_json::json!("DOUBLE"),
            serde_json::json!(7000.5)
        ]]
    );
}
