//! The columns of the tables that are written, each with the way it is read
//! from a frame: one list makes the table, fills its rows and tells its schema.

use std::sync::LazyLock;

use duckdb::types::Value as Db;
use serde::Serialize;
use vr_core::{CarState, Channel, Frame, PlayerTelemetry, Tyre, Wheel};

/// A column's type in DuckDB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ty {
    Double,
    /// A real number kept to this many decimal places: written as a
    /// `DECIMAL(18, places)` (an integer in the file, which Parquet packs
    /// as differences from the row before), read back as `DOUBLE`. See
    /// `docs/storage.md`.
    Fixed(u8),
    Int,
    BigInt,
    Bool,
    Text,
}

impl Ty {
    /// The type in the files that are written.
    fn sql(self) -> String {
        match self {
            Ty::Fixed(places) => format!("DECIMAL(18, {places})"),
            other => other.read().to_string(),
        }
    }

    /// The type a reader sees.
    pub fn read(self) -> &'static str {
        match self {
            Ty::Double | Ty::Fixed(_) => "DOUBLE",
            Ty::Int => "INTEGER",
            Ty::BigInt => "BIGINT",
            Ty::Bool => "BOOLEAN",
            Ty::Text => "VARCHAR",
        }
    }
}

type Get<C> = Box<dyn Fn(&C) -> Db + Send + Sync>;

/// One column and how its value is found.
pub struct Col<C> {
    pub name: String,
    pub ty: Ty,
    get: Get<C>,
}

/// The columns of one table.
pub struct Table<C: 'static> {
    pub name: &'static str,
    pub cols: Vec<Col<C>>,
}

impl<C> Table<C> {
    /// `CREATE TABLE` the way it is written, with `session` first.
    pub fn create(&self) -> String {
        self.create_with(|t| t.sql())
    }

    /// `CREATE TABLE` the way a reader sees it: every real number a `DOUBLE`.
    pub fn create_read(&self) -> String {
        self.create_with(|t| t.read().to_string())
    }

    fn create_with(&self, ty: impl Fn(Ty) -> String) -> String {
        let cols: Vec<String> = std::iter::once("session VARCHAR".to_string())
            .chain(self.cols.iter().map(|c| format!("{} {}", c.name, ty(c.ty))))
            .collect();
        format!("CREATE TABLE {} ({})", self.name, cols.join(", "))
    }

    /// The columns as they are written, over rows of files of any age: a
    /// column written before it was fixed is rounded. Other columns, even
    /// ones no longer written, are kept as they are.
    pub fn replace_written(&self) -> String {
        let fixed: Vec<String> = self
            .cols
            .iter()
            .filter(|c| matches!(c.ty, Ty::Fixed(_)))
            .map(|c| format!("TRY_CAST({0} AS {1}) AS {0}", c.name, c.ty.sql()))
            .collect();
        if fixed.is_empty() {
            "*".to_string()
        } else {
            format!("* REPLACE ({})", fixed.join(", "))
        }
    }

    /// The values of a row, without `session`.
    pub fn row(&self, c: &C) -> Vec<Db> {
        self.cols.iter().map(|col| (col.get)(c)).collect()
    }

    /// The names of the columns, for the schema a reader sees.
    pub fn names(&self) -> String {
        let names: Vec<&str> = self.cols.iter().map(|c| c.name.as_str()).collect();
        names.join(", ")
    }
}

struct Builder<C> {
    cols: Vec<Col<C>>,
}

impl<C: 'static> Builder<C> {
    fn new() -> Self {
        Self { cols: Vec::new() }
    }

    fn col(
        mut self,
        name: impl Into<String>,
        ty: Ty,
        get: impl Fn(&C) -> Db + Send + Sync + 'static,
    ) -> Self {
        self.cols.push(Col {
            name: name.into(),
            ty,
            get: Box::new(get),
        });
        self
    }

    fn f64(
        self,
        name: impl Into<String>,
        get: impl Fn(&C) -> Option<f64> + Send + Sync + 'static,
    ) -> Self {
        let name = name.into();
        match places(&name) {
            Some(n) => self.col(name, Ty::Fixed(n), move |c| fixed(get(c), n)),
            None => self.col(name, Ty::Double, move |c| f(get(c))),
        }
    }

    fn i32(
        self,
        name: impl Into<String>,
        get: impl Fn(&C) -> Option<i32> + Send + Sync + 'static,
    ) -> Self {
        self.col(name, Ty::Int, move |c| get(c).map_or(Db::Null, Db::Int))
    }

    fn bool(
        self,
        name: impl Into<String>,
        get: impl Fn(&C) -> Option<bool> + Send + Sync + 'static,
    ) -> Self {
        self.col(name, Ty::Bool, move |c| {
            get(c).map_or(Db::Null, Db::Boolean)
        })
    }

    fn text(
        self,
        name: impl Into<String>,
        get: impl Fn(&C) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        self.col(name, Ty::Text, move |c| get(c).map_or(Db::Null, Db::Text))
    }

    fn done(self, name: &'static str) -> Table<C> {
        Table {
            name,
            cols: self.cols,
        }
    }
}

/// A number, or null when the game does not tell it (or tells nonsense).
pub fn f(v: Option<f64>) -> Db {
    v.filter(|v| v.is_finite()).map_or(Db::Null, Db::Double)
}

/// A number kept to `places`: null as well when it does not fit the column
/// (a write would fail, and with it every row of the flush).
pub fn fixed(v: Option<f64>, places: u8) -> Db {
    let limit = 10f64.powi(18 - i32::from(places));
    f(v.filter(|v| v.abs() < limit))
}

/// How many decimal places a real column keeps, from its name (its unit):
/// finer than any game measures, and than a driver or an engineer could
/// tell apart. `None` keeps the full `DOUBLE`: session time, which tables
/// are joined on, and values whose unit is not known. The reasons are in
/// `docs/storage.md`.
pub fn places(name: &str) -> Option<u8> {
    const EXACT: [(&str, u8); 11] = [
        ("lap_pct", 6),
        ("lap_time", 3),
        ("rpm", 0),
        ("steer_deg", 1),
        ("voltage", 2),
        ("ffb", 3),
        ("precipitation", 3),
        ("humidity", 3),
        ("fog", 3),
        ("track_grip", 3),
        ("rubber", 3),
    ];
    const SUFFIX: [(&str, u8); 18] = [
        ("_shock_mps", 3),
        ("_damage_susp", 3),
        ("_kmh", 1),
        ("_pct", 1),
        ("_deg", 2),
        ("_g", 2),
        ("_dps", 1),
        ("_s", 3),
        ("_lph", 2),
        ("_l", 3),
        ("_c", 1),
        ("_kpa", 1),
        ("_bar", 2),
        ("_mm", 1),
        ("_mps", 2),
        ("_km", 3),
        ("_m", 2),
        ("_n", 0),
    ];
    if name == "t" {
        return None;
    }
    if name.starts_with("damage_") {
        return Some(3);
    }
    EXACT
        .iter()
        .find(|(n, _)| *n == name)
        .or_else(|| SUFFIX.iter().find(|(s, _)| name.ends_with(s)))
        .map(|(_, p)| *p)
}

/// A unit-less enum the way it is written in JSON (`practice`, `green`...).
pub fn word<T: Serialize>(v: &T) -> String {
    match serde_json::to_value(v) {
        Ok(serde_json::Value::String(s)) => s,
        Ok(other) => other.to_string(),
        Err(_) => String::new(),
    }
}

/// Words joined, or null when there are none.
fn words<T: Serialize>(v: &[T]) -> Option<String> {
    (!v.is_empty()).then(|| v.iter().map(word).collect::<Vec<_>>().join(","))
}

pub const G: f64 = 9.806_65;

/// What every frame without a player reads as.
static NO_PLAYER: LazyLock<PlayerTelemetry> = LazyLock::new(PlayerTelemetry::default);

/// The player's telemetry of a frame (empty when there is none: such frames
/// are not written).
fn p(f: &Frame) -> &PlayerTelemetry {
    f.player.as_ref().unwrap_or(&NO_PLAYER)
}

fn car(f: &Frame) -> Option<&CarState> {
    f.player_car()
}

fn length(f: &Frame) -> Option<f64> {
    f.session.track.as_ref().and_then(|t| t.length_m)
}

fn wheel(f: &Frame, i: usize) -> Option<&Wheel> {
    p(f).car.wheels.as_ref().map(|w| match i {
        0 => &w.lf,
        1 => &w.rf,
        2 => &w.lr,
        _ => &w.rr,
    })
}

fn tyre(f: &Frame, i: usize) -> &Tyre {
    let t = &p(f).car.tyres;
    match i {
        0 => &t.lf,
        1 => &t.rf,
        2 => &t.lr,
        _ => &t.rr,
    }
}

fn damage(f: &Frame) -> Option<&vr_core::Damage> {
    p(f).car.damage.as_ref()
}

/// The corners of the car, in the order of every per-wheel column.
pub const CORNERS: [&str; 4] = ["lf", "rf", "lr", "rr"];

/// The player's car, every frame.
pub static TELEMETRY: LazyLock<Table<Frame>> = LazyLock::new(|| {
    let mut b = Builder::<Frame>::new()
        .f64("t", |c| Some(c.session.time_s))
        .col("ts_ms", Ty::BigInt, |c| Db::BigInt(c.timestamp_ms))
        .i32("lap", |c| car(c).and_then(|x| x.lap))
        .f64("lap_pct", |c| car(c).and_then(|x| x.lap_dist_pct))
        .f64("lap_m", |c| {
            car(c)
                .and_then(|x| x.lap_dist_pct)
                .zip(length(c))
                .map(|(p, l)| p * l)
        })
        .f64("lap_time", |c| p(c).current_lap_s.filter(|t| *t >= 0.0))
        .f64("speed_kmh", |c| p(c).speed_mps.map(|v| v * 3.6))
        .f64("throttle_pct", |c| p(c).throttle.map(|v| v * 100.0))
        .f64("brake_pct", |c| p(c).brake.map(|v| v * 100.0))
        .f64("clutch_pct", |c| p(c).car.clutch.map(|v| v * 100.0))
        .i32("gear", |c| p(c).gear)
        .f64("rpm", |c| p(c).rpm)
        .f64("steer_deg", |c| p(c).car.steering_rad.map(f64::to_degrees))
        .f64("lat_g", |c| p(c).car.lat_accel_mps2.map(|a| a / G))
        .f64("long_g", |c| p(c).car.long_accel_mps2.map(|a| a / G))
        .f64("yaw_dps", |c| p(c).car.yaw_rate_rps.map(f64::to_degrees))
        .bool("abs", |c| p(c).car.abs_active)
        .f64("fuel_l", |c| p(c).fuel_l)
        .f64("delta_best_s", |c| p(c).delta_to_best_s)
        .bool("on_track", |c| Some(p(c).on_track))
        .bool("in_pits", |c| car(c).map(|x| x.on_pit_road));
    // Written before the rest from the first day: kept in this order.
    type W = fn(&Wheel) -> Option<f64>;
    let early: [(&str, W); 4] = [
        ("speed_kmh", |w| w.speed_mps.map(|v| v * 3.6)),
        ("brake_bar", |w| w.brake_bar),
        ("ride_mm", |w| w.ride_height_m.map(|m| m * 1000.0)),
        ("shock_mps", |w| w.shock_mps),
    ];
    for (suffix, get) in early {
        for (i, corner) in CORNERS.iter().enumerate() {
            b = b.f64(format!("{corner}_{suffix}"), move |c| {
                wheel(c, i).and_then(get)
            });
        }
    }
    b = b
        .f64("fuel_use_lph", |c| p(c).fuel_use_lph)
        .f64("water_temp_c", |c| p(c).water_temp_c)
        .f64("oil_temp_c", |c| p(c).oil_temp_c)
        .f64("oil_press_bar", |c| p(c).car.oil_press_bar)
        .f64("fuel_press_bar", |c| p(c).car.fuel_press_bar)
        .f64("oil_level_l", |c| p(c).car.oil_level_l)
        .f64("water_level_l", |c| p(c).car.water_level_l)
        .f64("voltage", |c| p(c).car.voltage)
        .text("warnings", |c| words(&p(c).car.warnings))
        .i32("incidents", |c| p(c).incidents)
        .i32("team_incidents", |c| p(c).car.team_incidents)
        .f64("delta_session_best_s", |c| p(c).car.delta_to_session_best_s)
        .f64("delta_optimal_s", |c| p(c).car.delta_to_optimal_s)
        .f64("vel_x_mps", |c| p(c).car.velocity_x_mps)
        .f64("vel_y_mps", |c| p(c).car.velocity_y_mps)
        .bool("tc_active", |c| p(c).car.tc_active)
        .bool("drs_available", |c| p(c).car.drs_available)
        .bool("drs_active", |c| p(c).car.drs_active)
        .bool("p2p_active", |c| p(c).car.p2p_active)
        .i32("p2p_count", |c| p(c).car.p2p_count)
        .f64("battery_pct", |c| p(c).car.battery_pct)
        .f64("penalty_s", |c| p(c).car.penalty_s)
        .f64("ffb", |c| p(c).car.ffb)
        .bool("gear_grind", |c| p(c).car.gear_grind)
        .text("alongside", |c| p(c).car.alongside.clone())
        .text("tyre_compound", |c| p(c).car.tyre_compound.clone())
        .text("pit_status", |c| p(c).car.pit.status.clone())
        .bool("pit_open", |c| p(c).car.pit.open)
        .bool("pit_in_stall", |c| p(c).car.pit.in_stall)
        .bool("pit_service", |c| p(c).car.pit.service_active)
        .f64("repair_left_s", |c| p(c).car.pit.repair_left_s)
        .f64("optional_repair_left_s", |c| {
            p(c).car.pit.optional_repair_left_s
        })
        .f64("damage_front", |c| damage(c).and_then(|d| d.front))
        .f64("damage_rear", |c| damage(c).and_then(|d| d.rear))
        .f64("damage_left", |c| damage(c).and_then(|d| d.left))
        .f64("damage_right", |c| damage(c).and_then(|d| d.right))
        .f64("damage_engine", |c| damage(c).and_then(|d| d.engine))
        .f64("damage_aero", |c| damage(c).and_then(|d| d.aero))
        .f64("damage_worst", |c| damage(c).and_then(|d| d.worst()));
    type T = fn(&Tyre) -> Option<f64>;
    let per_tyre: [(&str, T); 9] = [
        ("temp_o_c", |t| t.temp_c[0]),
        ("temp_m_c", |t| t.temp_c[1]),
        ("temp_i_c", |t| t.temp_c[2]),
        ("core_c", |t| t.core_c),
        ("hot_kpa", |t| t.hot_kpa),
        ("cold_kpa", |t| t.cold_kpa),
        ("tread_pct", |t| t.min_tread().map(|v| v * 100.0)),
        ("grip_pct", |t| t.grip.map(|v| v * 100.0)),
        ("tyre_km", |t| t.distance_m.map(|m| m / 1000.0)),
    ];
    for (suffix, get) in per_tyre {
        for (i, corner) in CORNERS.iter().enumerate() {
            b = b.f64(format!("{corner}_{suffix}"), move |c| get(tyre(c, i)));
        }
    }
    let per_wheel: [(&str, W); 6] = [
        ("pressure_kpa", |w| w.pressure_kpa),
        ("brake_temp_c", |w| w.brake_temp_c),
        ("load_n", |w| w.load_n),
        ("camber_deg", |w| w.camber_rad.map(f64::to_degrees)),
        ("travel_mm", |w| w.travel_m.map(|m| m * 1000.0)),
        ("surface_m_c", |w| w.surface_c[1]),
    ];
    for (suffix, get) in per_wheel {
        for (i, corner) in CORNERS.iter().enumerate() {
            b = b.f64(format!("{corner}_{suffix}"), move |c| {
                wheel(c, i).and_then(get)
            });
        }
    }
    for (i, corner) in CORNERS.iter().enumerate() {
        b = b.f64(format!("{corner}_damage_susp"), move |c| {
            damage(c).and_then(|d| d.suspension[i])
        });
    }
    b.done("telemetry")
});

/// Every car, ten times a second (`t` is filled in by the writer).
pub static CARS: LazyLock<Table<CarState>> = LazyLock::new(|| {
    let mut b = Builder::<CarState>::new()
        .col("t", Ty::Double, |_| Db::Null)
        .i32("idx", |c| Some(c.idx as i32))
        .text("number", |c| Some(c.number.clone()))
        .text("driver", |c| Some(c.driver.clone()))
        .text("class", |c| c.class_name.clone())
        .i32("position", |c| c.position.map(|p| p as i32))
        .i32("class_position", |c| c.class_position.map(|p| p as i32))
        .i32("lap", |c| c.lap)
        .f64("lap_pct", |c| c.lap_dist_pct)
        .bool("in_pits", |c| Some(c.on_pit_road))
        .text("surface", |c| Some(word(&c.surface)))
        .f64("last_lap_s", |c| c.last_lap_s.filter(|t| *t > 0.0))
        .f64("best_lap_s", |c| c.best_lap_s.filter(|t| *t > 0.0))
        .f64("gap_to_leader_s", |c| c.gap_to_leader_s)
        .bool("is_player", |c| Some(c.is_player))
        .text("car", |c| c.car_name.clone())
        .text("team", |c| c.team.clone())
        .i32("rating", |c| c.rating)
        .text("license", |c| c.extra.license.clone())
        .i32("laps_completed", |c| c.laps_completed)
        .f64("est_lap_s", |c| c.est_lap_s)
        .f64("speed_kmh", |c| c.extra.speed_mps.map(|v| v * 3.6))
        .i32("gear", |c| c.extra.gear)
        .f64("rpm", |c| c.extra.rpm)
        .text("tyre_compound", |c| c.extra.tyre_compound.clone())
        .bool("lap_invalid", |c| c.extra.lap_invalidated)
        .bool("retired", |c| c.extra.retired)
        .text("out_reason", |c| c.extra.out_reason.clone())
        .text("flags", |c| words(&c.extra.flags))
        .i32("p2p_count", |c| c.extra.p2p_count)
        .bool("p2p_active", |c| c.extra.p2p_active)
        .i32("fast_repairs_used", |c| c.extra.fast_repairs_used)
        .i32("laps_led", |c| c.extra.laps_led)
        .i32("best_lap_num", |c| c.extra.best_lap_num);
    for i in 0..3 {
        b = b.f64(format!("s{}_s", i + 1), move |c| {
            c.extra.sector_s.get(i).copied().flatten()
        });
    }
    b.done("cars")
});

/// The session and the weather, once a second.
pub static CONDITIONS: LazyLock<Table<Frame>> = LazyLock::new(|| {
    let w = |f: &Frame| f.weather.clone().unwrap_or_default();
    Builder::<Frame>::new()
        .f64("t", |f| Some(f.session.time_s))
        .col("ts_ms", Ty::BigInt, |f| Db::BigInt(f.timestamp_ms))
        .text("kind", |f| Some(word(&f.session.kind)))
        .text("phase", |f| Some(word(&f.session.phase)))
        .text("flags", |f| words(&f.session.flags))
        .f64("time_remaining_s", |f| f.session.time_remaining_s)
        .i32("laps_remaining", |f| f.session.laps_remaining)
        .i32("laps_total", |f| f.session.laps_total)
        .f64("time_of_day_s", |f| f.session.time_of_day_s)
        .i32("cautions", |f| f.session.cautions)
        .i32("caution_laps", |f| f.session.caution_laps)
        .text("pace_mode", |f| f.session.pace_mode.clone())
        .f64("air_temp_c", move |f| w(f).air_temp_c)
        .f64("track_temp_c", move |f| w(f).track_temp_c)
        .text("wetness", move |f| {
            w(f).wetness.map(|x| x.as_str().to_string())
        })
        .f64("precipitation", move |f| w(f).precipitation)
        .bool("declared_wet", move |f| w(f).declared_wet)
        .f64("humidity", move |f| w(f).humidity)
        .f64("wind_mps", move |f| w(f).wind_mps)
        .f64("wind_dir_deg", move |f| w(f).wind_dir_deg)
        .text("skies", move |f| w(f).skies)
        .f64("fog", move |f| w(f).fog)
        .f64("track_grip", move |f| w(f).track_grip)
        .f64("rubber", move |f| w(f).rubber)
        .f64("sun_altitude_deg", move |f| w(f).sun_altitude_deg)
        .i32("cars", |f| Some(f.cars.len() as i32))
        .done("conditions")
});

/// Every value the game publishes, once a second (`t` is filled in by the writer).
pub static CHANNELS: LazyLock<Table<Channel>> = LazyLock::new(|| {
    Builder::<Channel>::new()
        .col("t", Ty::Double, |_| Db::Null)
        .text("name", |c| Some(c.name.clone()))
        .text("unit", |c| (!c.unit.is_empty()).then(|| c.unit.clone()))
        .f64("value", |c| number(&c.value))
        .text("text", |c| match &c.value {
            serde_json::Value::Number(_) | serde_json::Value::Bool(_) | serde_json::Value::Null => {
                None
            }
            serde_json::Value::String(t) => Some(t.clone()),
            other => Some(other.to_string()),
        })
        .done("channels")
});

/// A value as a number: booleans are 0 and 1.
pub fn number(v: &serde_json::Value) -> Option<f64> {
    match v {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    }
}

/// An in-car setting that changed.
pub const CONTROLS: &str =
    "CREATE TABLE controls (session VARCHAR, t DOUBLE, lap INTEGER, id VARCHAR, value DOUBLE)";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_start_with_session_and_keep_the_first_columns_in_order() {
        let sql = TELEMETRY.create();
        assert!(sql.starts_with(
            "CREATE TABLE telemetry (session VARCHAR, t DOUBLE, ts_ms BIGINT, lap INTEGER, lap_pct DECIMAL(18, 6)"
        ));
        assert!(
            sql.contains(
                "in_pits BOOLEAN, lf_speed_kmh DECIMAL(18, 1), rf_speed_kmh DECIMAL(18, 1)"
            )
        );
        assert!(sql.contains("rr_shock_mps DECIMAL(18, 3), fuel_use_lph DECIMAL(18, 2)"));
        // A reader sees doubles, in the same order.
        let read = TELEMETRY.create_read();
        assert!(read.starts_with(
            "CREATE TABLE telemetry (session VARCHAR, t DOUBLE, ts_ms BIGINT, lap INTEGER, lap_pct DOUBLE"
        ));
        assert!(read.contains("rr_shock_mps DOUBLE, fuel_use_lph DOUBLE"));
        assert!(!read.contains("DECIMAL"));
        assert!(CARS.create().starts_with(
            "CREATE TABLE cars (session VARCHAR, t DOUBLE, idx INTEGER, number VARCHAR, driver VARCHAR, class VARCHAR, position INTEGER"
        ));
    }

    #[test]
    fn numbers_from_the_game() {
        assert_eq!(number(&serde_json::json!(2.5)), Some(2.5));
        assert_eq!(number(&serde_json::json!(true)), Some(1.0));
        assert_eq!(number(&serde_json::json!(false)), Some(0.0));
        assert_eq!(number(&serde_json::json!("x")), None);
        assert_eq!(f(Some(f64::NAN)), Db::Null);
        assert_eq!(f(Some(1.5)), Db::Double(1.5));
        assert_eq!(word(&vr_core::SessionKind::Race), "race");
        assert_eq!(words::<vr_core::Flag>(&[]), None);
        assert_eq!(
            words(&[vr_core::Flag::Green, vr_core::Flag::Yellow]).as_deref(),
            Some("green,yellow")
        );
    }

    /// A frame with a different value in every place a column reads.
    fn full() -> Frame {
        use vr_core::{Poll, TelemetrySource};
        use vr_replay::{SynthConfig, SynthSource};
        let mut src = SynthSource::new(SynthConfig::default(), 0.0);
        let mut f = loop {
            if let Ok(Poll::Frame(f)) = src.poll(std::time::Duration::ZERO) {
                break *f;
            }
        };
        let pidx = f.player_car_idx.unwrap();
        let car = f.cars.iter_mut().find(|c| c.idx == pidx).unwrap();
        car.lap = Some(4);
        car.lap_dist_pct = Some(0.25);
        car.on_pit_road = true;
        f.session.track.as_mut().unwrap().length_m = Some(4000.0);
        let p = f.player.as_mut().unwrap();
        p.current_lap_s = Some(-1.0);
        p.speed_mps = Some(10.0);
        p.throttle = Some(0.5);
        p.brake = Some(0.25);
        p.fuel_use_lph = Some(30.0);
        let c = &mut p.car;
        c.clutch = Some(0.2);
        c.steering_rad = Some(std::f64::consts::PI);
        c.lat_accel_mps2 = Some(G);
        c.long_accel_mps2 = Some(-G / 2.0);
        c.yaw_rate_rps = Some(std::f64::consts::FRAC_PI_2);
        c.warnings = vec![vr_core::Warning::WaterTemp, vr_core::Warning::OilTemp];
        let tyre = |k: f64| Tyre {
            cold_kpa: Some(150.0 + k),
            hot_kpa: Some(170.0 + k),
            temp_c: [Some(80.0 + k), Some(85.0 + k), Some(90.0 + k)],
            tread: [Some(0.9 - k / 10.0), Some(0.5 - k / 10.0), Some(0.8)],
            distance_m: Some(1000.0 * (k + 1.0)),
            core_c: Some(95.0 + k),
            grip: Some(0.99 - k / 100.0),
        };
        c.tyres.lf = tyre(0.0);
        c.tyres.rf = tyre(1.0);
        c.tyres.lr = tyre(2.0);
        c.tyres.rr = tyre(3.0);
        let wheel = |k: f64| Wheel {
            speed_mps: Some(10.0 + k),
            pressure_kpa: Some(180.0 + k),
            surface_c: [None, Some(70.0 + k), None],
            ride_height_m: Some(0.05 + k / 1000.0),
            shock_mps: Some(0.1 * (k + 1.0)),
            brake_bar: Some(20.0 + k),
            load_n: Some(3000.0 + k),
            camber_rad: Some(-0.05 * (k + 1.0)),
            travel_m: Some(0.02 + k / 1000.0),
            brake_temp_c: Some(400.0 + k),
        };
        c.wheels = Some(vr_core::Wheels {
            lf: wheel(0.0),
            rf: wheel(1.0),
            lr: wheel(2.0),
            rr: wheel(3.0),
        });
        c.damage = Some(vr_core::Damage {
            front: Some(0.1),
            rear: Some(0.2),
            left: Some(0.3),
            right: Some(0.4),
            suspension: [Some(0.01), Some(0.02), Some(0.03), Some(0.04)],
            engine: Some(0.5),
            aero: Some(0.6),
            brakes: [None; 4],
        });
        f
    }

    fn value(table: &Table<Frame>, f: &Frame, name: &str) -> Db {
        let i = table
            .cols
            .iter()
            .position(|c| c.name == name)
            .unwrap_or_else(|| panic!("no column {name}"));
        table.row(f).swap_remove(i)
    }

    fn close(table: &Table<Frame>, f: &Frame, name: &str, want: f64) {
        match value(table, f, name) {
            Db::Double(v) => assert!((v - want).abs() < 1e-9, "{name}: {v} != {want}"),
            other => panic!("{name}: {other:?}"),
        }
    }

    #[test]
    fn a_car_has_lap_times_only_once_set_and_its_speed_in_kmh() {
        let mut car = full().cars.remove(0);
        let at = |car: &CarState, name: &str| {
            let i = CARS.cols.iter().position(|c| c.name == name).unwrap();
            CARS.row(car).swap_remove(i)
        };
        car.extra.speed_mps = Some(10.0);
        assert_eq!(at(&car, "speed_kmh"), Db::Double(36.0));
        for (t, want) in [
            (Some(0.0), Db::Null),
            (Some(-1.0), Db::Null),
            (None, Db::Null),
            (Some(0.5), Db::Double(0.5)),
            (Some(90.25), Db::Double(90.25)),
        ] {
            car.last_lap_s = t;
            car.best_lap_s = t;
            assert_eq!(at(&car, "last_lap_s"), want, "last {t:?}");
            assert_eq!(at(&car, "best_lap_s"), want, "best {t:?}");
        }
    }

    #[test]
    fn every_column_reads_its_own_value_in_its_own_unit() {
        let f = full();
        let t = &*TELEMETRY;
        assert_eq!(t.row(&f).len(), t.cols.len());
        for (name, want) in [
            ("lap_pct", 0.25),
            ("lap_m", 1000.0),
            ("speed_kmh", 36.0),
            ("throttle_pct", 50.0),
            ("brake_pct", 25.0),
            ("clutch_pct", 20.0),
            ("steer_deg", 180.0),
            ("lat_g", 1.0),
            ("long_g", -0.5),
            ("yaw_dps", 90.0),
            ("fuel_use_lph", 30.0),
            ("damage_front", 0.1),
            ("damage_rear", 0.2),
            ("damage_left", 0.3),
            ("damage_right", 0.4),
            ("damage_engine", 0.5),
            ("damage_aero", 0.6),
            ("damage_worst", 0.6),
        ] {
            close(t, &f, name, want);
        }
        assert_eq!(value(t, &f, "lap"), Db::Int(4));
        assert_eq!(value(t, &f, "in_pits"), Db::Boolean(true));
        assert_eq!(
            value(t, &f, "lap_time"),
            Db::Null,
            "a negative lap time is none"
        );
        assert_eq!(
            value(t, &f, "warnings"),
            Db::Text("water_temp,oil_temp".into())
        );
        for (i, corner) in CORNERS.iter().enumerate() {
            let k = i as f64;
            for (suffix, want) in [
                ("speed_kmh", (10.0 + k) * 3.6),
                ("brake_bar", 20.0 + k),
                ("ride_mm", 50.0 + k),
                ("shock_mps", 0.1 * (k + 1.0)),
                ("temp_o_c", 80.0 + k),
                ("temp_m_c", 85.0 + k),
                ("temp_i_c", 90.0 + k),
                ("core_c", 95.0 + k),
                ("hot_kpa", 170.0 + k),
                ("cold_kpa", 150.0 + k),
                ("tread_pct", 50.0 - 10.0 * k),
                ("grip_pct", 99.0 - k),
                ("tyre_km", k + 1.0),
                ("pressure_kpa", 180.0 + k),
                ("brake_temp_c", 400.0 + k),
                ("load_n", 3000.0 + k),
                ("camber_deg", (-0.05 * (k + 1.0)).to_degrees()),
                ("travel_mm", 20.0 + k),
                ("surface_m_c", 70.0 + k),
                ("damage_susp", 0.01 * (k + 1.0)),
            ] {
                close(t, &f, &format!("{corner}_{suffix}"), want);
            }
        }
        // Without wheels or damage, those columns are null.
        let mut bare = f.clone();
        let p = bare.player.as_mut().unwrap();
        p.car.wheels = None;
        p.car.damage = None;
        assert_eq!(value(t, &bare, "rr_load_n"), Db::Null);
        assert_eq!(value(t, &bare, "damage_worst"), Db::Null);
        // Every car, and the conditions.
        let me = f.player_car().unwrap();
        let cars = CARS.row(me);
        let at = |n: &str| CARS.cols.iter().position(|c| c.name == n).unwrap();
        assert_eq!(cars[at("t")], Db::Null, "the writer fills in the time");
        assert_eq!(cars[at("is_player")], Db::Boolean(true));
        assert_eq!(cars[at("in_pits")], Db::Boolean(true));
        assert_eq!(cars[at("surface")], Db::Text(word(&me.surface)));
        assert_eq!(value(&CONDITIONS, &f, "kind"), Db::Text("race".into()));
        assert_eq!(value(&CONDITIONS, &f, "cars"), Db::Int(f.cars.len() as i32));
    }

    #[test]
    fn each_real_column_keeps_the_places_of_its_unit() {
        for (name, want) in [
            ("t", None),
            ("value", None),
            ("lap_pct", Some(6)),
            ("lap_time", Some(3)),
            ("rpm", Some(0)),
            ("speed_kmh", Some(1)),
            ("steer_deg", Some(1)),
            ("lf_camber_deg", Some(2)),
            ("lf_shock_mps", Some(3)),
            ("vel_x_mps", Some(2)),
            ("lr_damage_susp", Some(3)),
            ("damage_front", Some(3)),
            ("lat_g", Some(2)),
            ("lap_m", Some(2)),
            ("lf_ride_mm", Some(1)),
            ("rr_temp_m_c", Some(1)),
            ("lf_tyre_km", Some(3)),
            ("rr_load_n", Some(0)),
            ("fuel_l", Some(3)),
            ("fuel_use_lph", Some(2)),
            ("best_lap_s", Some(3)),
            ("humidity", Some(3)),
            ("unknown", None),
        ] {
            assert_eq!(places(name), want, "{name}");
        }
        // Every real number written is fixed but the time and the game's own values.
        let doubles = |names: Vec<(&str, Ty)>| -> Vec<String> {
            names
                .into_iter()
                .filter(|(_, t)| *t == Ty::Double)
                .map(|(n, _)| n.to_string())
                .collect()
        };
        fn cols(t: &Table<Frame>) -> Vec<(&str, Ty)> {
            t.cols.iter().map(|c| (c.name.as_str(), c.ty)).collect()
        }
        assert_eq!(doubles(cols(&TELEMETRY)), ["t"]);
        assert_eq!(doubles(cols(&CONDITIONS)), ["t"]);
        let cars = CARS.cols.iter().map(|c| (c.name.as_str(), c.ty)).collect();
        assert_eq!(doubles(cars), ["t"]);
        let ch = CHANNELS
            .cols
            .iter()
            .map(|c| (c.name.as_str(), c.ty))
            .collect();
        assert_eq!(doubles(ch), ["t", "value"]);
    }

    #[test]
    fn a_number_too_big_for_its_column_is_null() {
        // DECIMAL(18, 2) holds less than 10^16.
        assert_eq!(fixed(Some(9.9e15), 2), Db::Double(9.9e15));
        assert_eq!(fixed(Some(1e16), 2), Db::Null);
        assert_eq!(fixed(Some(-1e16), 2), Db::Null);
        assert_eq!(fixed(Some(-9.9e15), 2), Db::Double(-9.9e15));
        assert_eq!(fixed(Some(1e17), 0), Db::Double(1e17));
        assert_eq!(fixed(Some(1e18), 0), Db::Null);
        assert_eq!(fixed(Some(f64::INFINITY), 0), Db::Null);
        assert_eq!(fixed(Some(f64::NAN), 3), Db::Null);
        assert_eq!(fixed(None, 3), Db::Null);
        assert_eq!(
            TELEMETRY.replace_written().split(" AS lap_pct, ").next(),
            Some("* REPLACE (TRY_CAST(lap_pct AS DECIMAL(18, 6))")
        );
        assert_eq!(CHANNELS.replace_written(), "*", "nothing fixed");
    }

    #[test]
    fn a_channel_is_a_number_or_text() {
        let ch = |v: serde_json::Value| Channel {
            name: "X".into(),
            unit: String::new(),
            description: String::new(),
            value: v,
        };
        let row = CHANNELS.row(&ch(serde_json::json!(true)));
        assert_eq!(row[1], Db::Text("X".into()));
        assert_eq!(row[2], Db::Null, "no unit");
        assert_eq!((&row[3], &row[4]), (&Db::Double(1.0), &Db::Null));
        let row = CHANNELS.row(&ch(serde_json::json!("dry")));
        assert_eq!((&row[3], &row[4]), (&Db::Null, &Db::Text("dry".into())));
        let row = CHANNELS.row(&ch(serde_json::json!([1, 2])));
        assert_eq!(row[4], Db::Text("[1,2]".into()));
        assert!(CHANNELS.names().starts_with("t, name, unit, value, text"));
    }
}
