//! The run sheet: every lap of a session on one line, the way an engineer
//! reads a run before opening the graphs. Lap and sector times, top and
//! slowest speed, how much of the lap was flat out or on the brakes, the
//! fuel it took and how warm the tyres were.

use anyhow::Result;
use serde::Serialize;
use vr_engine::LapRecord;
use vr_server::SessionStore;

use crate::compare;
use crate::lap::{self, LapData, Want};
use crate::stats;

/// Sectors of the run sheet where the game tells none: the lap in equal
/// thirds of its length, as lap fractions.
pub const THIRDS: [f64; 3] = [0.0, 1.0 / 3.0, 2.0 / 3.0];

/// Where the sheet's sectors begin: the game's lines when they make sense
/// (from 0, rising, short of the line), so the sheet reads like the
/// game's timing screen; else thirds, which compare across every game.
pub fn starts(game: &[f64]) -> Vec<f64> {
    let sound = game.len() >= 2
        && game[0] == 0.0
        && game.windows(2).all(|w| w[0] < w[1])
        && game.last().is_some_and(|l| *l < 1.0);
    if sound {
        game.to_vec()
    } else {
        THIRDS.to_vec()
    }
}

/// Each named corner of a track alone, from its entry to its exit, as lap
/// fractions; `None` on a track without names.
pub fn bend_spans(track: Option<&str>, length_m: f64) -> Option<Vec<(f64, f64)>> {
    let bends = vr_engine::tracks::bends(track?, length_m)?;
    Some(bends.iter().map(|b| (b.from, b.to)).collect())
}

/// The seconds a lap spent in each of `spans` (lap fractions).
pub fn spans(lap: &LapData, spans: &[(f64, f64)]) -> Vec<Option<f64>> {
    let at = |f: f64| time_at(lap, lap.length_m * f);
    spans.iter().map(|(a, b)| Some(at(*b)? - at(*a)?)).collect()
}

/// The corners of a named track as sections of the lap: each from the
/// exit of the corner before (the line for the first) to its own exit,
/// the last to the line. The names and where each begins, as lap
/// fractions; `None` on a track without names.
///
/// A section a corner, not a stretch a corner and a straight: the time is
/// won in the braking before the turn, and a dozen columns read across
/// where thirty would not.
pub fn corner_starts(track: Option<&str>, length_m: f64) -> Option<(Vec<String>, Vec<f64>)> {
    let bends = vr_engine::tracks::bends(track?, length_m)?;
    let names = bends.iter().map(|b| b.name.to_string()).collect();
    let starts = std::iter::once(0.0)
        .chain(bends.iter().map(|b| b.to))
        .take(bends.len())
        .collect();
    Some((names, starts))
}

/// The channels the sheet reads.
pub const CHANNELS: [&str; 21] = [
    "speed_kmh",
    "throttle_pct",
    "brake_pct",
    "lf_temp_m_c",
    "rf_temp_m_c",
    "lr_temp_m_c",
    "rr_temp_m_c",
    "lf_pressure_kpa",
    "rf_pressure_kpa",
    "lr_pressure_kpa",
    "rr_pressure_kpa",
    "lf_hot_kpa",
    "rf_hot_kpa",
    "lr_hot_kpa",
    "rr_hot_kpa",
    // Where the wheels lock or spin.
    "lf_speed_kmh",
    "rf_speed_kmh",
    "lr_speed_kmh",
    "rr_speed_kmh",
    "yaw_dps",
    // What a stop put in.
    "fuel_l",
];

/// Each wheel's tyre temperature, pressure and hot pressure channels.
const TEMPS: [&str; 4] = ["lf_temp_m_c", "rf_temp_m_c", "lr_temp_m_c", "rr_temp_m_c"];
const PRESSURES: [&str; 4] = [
    "lf_pressure_kpa",
    "rf_pressure_kpa",
    "lr_pressure_kpa",
    "rr_pressure_kpa",
];
const HOT: [&str; 4] = ["lf_hot_kpa", "rf_hot_kpa", "lr_hot_kpa", "rr_hot_kpa"];

/// Metres between the points the slides are read on: one, so a point
/// slid is a metre.
const SLIDE_STEP_M: f64 = 1.0;

/// Metres a lap slid: the fronts locked, the rears locked (both on the
/// brake, [`crate::brake::locking`]) and the rears spinning on the
/// throttle ([`crate::exit::spinning`]). None without wheel speeds.
pub fn slides_m(d: &LapData) -> Option<[f64; 3]> {
    let (_, kinds) = slid(d)?;
    // A point a metre: the points slid are its metres.
    Some(kinds.map(|k| k.map_or(0.0, |rows| rows.iter().filter(|r| **r).count() as f64)))
}

/// The points of the grid one kind slid on; None when not recorded.
type Slid = Option<Vec<bool>>;

/// The lap on a grid of a metre a point, and where on it each kind of
/// [`slides_m`] slid. None without wheel speeds.
fn slid(d: &LapData) -> Option<(Vec<f64>, [Slid; 3])> {
    use crate::brake::{LOCK_SLIP, locking};
    let grid = crate::compare::grid(std::slice::from_ref(d), SLIDE_STEP_M);
    let a = crate::compare::resample(d, &grid);
    let kinds = [
        locking(&a, ["lf", "rf"], LOCK_SLIP),
        locking(&a, ["lr", "rr"], LOCK_SLIP),
        crate::exit::spinning(&a),
    ];
    if kinds.iter().all(Option::is_none) {
        return None;
    }
    Some((grid, kinds))
}

/// The corner (of `starts`, lap fractions as [`corner_starts`] gives
/// them) a lap slid most in, every kind together, and its metres. None
/// when it did not slide.
pub fn slid_most(d: &LapData, starts: &[f64]) -> Option<(usize, f64)> {
    let (grid, kinds) = slid(d)?;
    let mut metres = vec![0.0; starts.len()];
    for (i, x) in grid.iter().enumerate() {
        let any = kinds
            .iter()
            .flatten()
            .any(|k| k.get(i).copied().unwrap_or(false));
        let at = starts.partition_point(|s| *s * d.length_m <= *x);
        if any && at > 0 {
            metres[at - 1] += SLIDE_STEP_M;
        }
    }
    metres
        .into_iter()
        .enumerate()
        .filter(|(_, m)| *m > 0.0)
        .fold(None, |best: Option<(usize, f64)>, (k, m)| match best {
            Some((_, b)) if b >= m => best,
            _ => Some((k, m)),
        })
}

/// One lap of the sheet.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SheetRow {
    pub lap: i32,
    pub time_s: Option<f64>,
    /// Behind the best clean lap of the session.
    pub gap_s: Option<f64>,
    /// Seconds in each sector of the lap ([`Sheet::sector_starts`]).
    pub sectors: Vec<Option<f64>>,
    /// Seconds in each corner of the lap ([`Sheet::corner_starts`]); empty
    /// on a track without named corners.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub corners: Vec<Option<f64>>,
    /// Seconds in each corner alone, from its entry to its exit
    /// ([`Sheet::bend_spans`]): the turn without the straight before it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bends: Vec<Option<f64>>,
    pub top_kmh: Option<f64>,
    pub min_kmh: Option<f64>,
    /// Shares of the lap's time.
    pub full_throttle: Option<f64>,
    pub braking: Option<f64>,
    /// Neither pedal: rolling.
    pub coasting: Option<f64>,
    /// Fuel the lap took.
    pub fuel_l: Option<f64>,
    /// Surface temperature of each tyre (middle of the tread) in the
    /// corners, as the tyres analysis reads it: lf, rf, lr, rr.
    pub tyres_c: Option<[f64; 4]>,
    /// Pressure of each tyre in the corners, as the tyres analysis reads
    /// it (hot): lf, rf, lr, rr.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressures_kpa: Option<[f64; 4]>,
    /// Metres the lap slid ([`slides_m`]): fronts locked, rears locked,
    /// rears spinning.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slides_m: Option<[f64; 3]>,
    /// The corner of the sheet the lap slid most in, and its metres
    /// ([`slid_most`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slid_most: Option<(usize, f64)>,
    pub pit: bool,
    pub invalid: bool,
    pub caution: bool,
    /// Off the track or in contact on the lap.
    #[serde(default)]
    pub incident: bool,
    /// The first lap of the session: from the grid or out of the pits, and
    /// not like the laps after it (more fuel, cold tyres).
    pub first: bool,
    /// A lap that counts for pace: timed, valid, not in the pits, under no
    /// flag, and not the first.
    pub clean: bool,
}

/// The run sheet of a session.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sheet {
    pub session: String,
    pub rows: Vec<SheetRow>,
    pub best_s: Option<f64>,
    /// Where the sectors begin, as lap fractions.
    pub sector_starts: Vec<f64>,
    /// The sectors are the game's own, not thirds.
    pub game_sectors: bool,
    /// The best of each sector among the clean laps.
    pub best_sectors: Vec<Option<f64>>,
    /// The best sectors added up.
    pub ideal_s: Option<f64>,
    /// The named corners of the track, each from the exit of the one
    /// before to its own exit: the braking, the turn and the run out of
    /// the corner before it ([`corner_starts`]). Empty on a track without
    /// names.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub corner_names: Vec<String>,
    /// Where the corners begin, as lap fractions.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub corner_starts: Vec<f64>,
    /// The best of each corner among the clean laps.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub best_corners: Vec<Option<f64>>,
    /// Each named corner alone, from its entry to its exit, as lap
    /// fractions: the same corners as [`Sheet::corner_names`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bend_spans: Vec<(f64, f64)>,
    /// The best of each corner alone among the clean laps.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub best_bends: Vec<Option<f64>>,
    /// The best of each corner and straight among the clean laps, added
    /// up: finer than the sectors, so never slower. The session's
    /// theoretical best.
    pub ideal_by_corner_s: Option<f64>,
    /// Air and track temperature as the run ended: what a run is told
    /// against another by, besides the setup.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub air_c: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_c: Option<f64>,
    /// The player's stops: lane, standing and fuel put in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stops: Vec<crate::race::Stop>,
}

/// The time at `m` metres along the lap, between the rows either side.
pub fn time_at(lap: &LapData, m: f64) -> Option<f64> {
    let (d, t) = (&lap.distance, &lap.time);
    let n = d.len().min(t.len());
    if n == 0 || m < d[0] || m > d[n - 1] {
        return None;
    }
    let i = d[..n].partition_point(|x| *x < m);
    if i == 0 {
        return Some(t[0]);
    }
    let (d0, d1) = (d[i - 1], d[i]);
    // d0 < m <= d1 here, so d1 > d0.
    Some(t[i - 1] + (t[i] - t[i - 1]) * (m - d0) / (d1 - d0))
}

/// The seconds a lap spent in each sector, the sectors beginning at
/// `starts` (lap fractions, the first at 0).
pub fn sectors(lap: &LapData, starts: &[f64]) -> Vec<Option<f64>> {
    let cut = |f: f64| time_at(lap, lap.length_m * f);
    let ends = starts.iter().skip(1).copied().chain([1.0]);
    starts
        .iter()
        .zip(ends)
        .map(|(a, b)| match (cut(*a), cut(b)) {
            (Some(a), Some(b)) => Some(b - a),
            _ => None,
        })
        .collect()
}

/// The line of the sheet for a lap: what the record tells, and what the
/// lap's data tells when it was kept.
pub fn row(record: &LapRecord, data: Option<&LapData>, starts: &[f64]) -> SheetRow {
    let speed = data
        .and_then(|d| d.channel("speed_kmh"))
        .and_then(stats::stats);
    let pedals = data.and_then(stats::pedals);
    let tyres_c = data.and_then(|d| {
        let mut out = [0.0; 4];
        for (o, k) in out.iter_mut().zip(TEMPS) {
            // As the tyres tab reads them: in the corners, on track.
            *o = crate::tyres::mean(d, d.channel(k)?)?;
        }
        Some(out)
    });
    let pressures_kpa = data.and_then(|d| {
        let mut out = [0.0; 4];
        for ((o, pressure), hot) in out.iter_mut().zip(PRESSURES).zip(HOT) {
            let read = |key: &str| crate::tyres::mean(d, d.channel(key)?);
            *o = read(pressure).or_else(|| read(hot))?;
        }
        Some(out)
    });
    SheetRow {
        lap: record.lap,
        time_s: record.time_s,
        gap_s: None,
        sectors: data.map_or_else(|| vec![None; starts.len()], |d| sectors(d, starts)),
        corners: Vec::new(),
        bends: Vec::new(),
        top_kmh: speed.as_ref().map(|s| s.max),
        min_kmh: speed.as_ref().map(|s| s.min),
        full_throttle: pedals.as_ref().map(|p| p.full_throttle),
        braking: pedals.as_ref().map(|p| p.braking),
        coasting: pedals.as_ref().map(|p| p.coasting),
        fuel_l: record.fuel_used_l,
        tyres_c,
        pressures_kpa,
        slides_m: data.and_then(slides_m),
        slid_most: None,
        pit: record.pit,
        invalid: record.invalid,
        caution: record.caution,
        incident: false,
        first: false,
        clean: record.is_clean(),
    }
}

/// The sheet from its rows: the gaps to the best lap and the best sectors,
/// both among the clean laps. The first lap is not one: it starts from
/// the grid or the pits, so it is no pace.
pub fn of(session: &str, mut rows: Vec<SheetRow>) -> Sheet {
    if let Some(r) = rows.first_mut() {
        r.first = true;
        r.clean = false;
    }
    let best_s = rows
        .iter()
        .filter(|r| r.clean)
        .filter_map(|r| r.time_s)
        .min_by(f64::total_cmp);
    for r in &mut rows {
        r.gap_s = best_s.zip(r.time_s).map(|(b, t)| t - b);
    }
    let best_sectors = bests(&rows, |r| &r.sectors);
    let best_corners = bests(&rows, |r| &r.corners);
    let best_bends = bests(&rows, |r| &r.bends);
    let ideal_s = if best_sectors.is_empty() {
        None
    } else {
        best_sectors.iter().copied().sum::<Option<f64>>()
    };
    Sheet {
        session: session.to_string(),
        rows,
        best_s,
        sector_starts: THIRDS.to_vec(),
        game_sectors: false,
        best_sectors,
        ideal_s,
        corner_names: Vec::new(),
        corner_starts: Vec::new(),
        best_corners,
        bend_spans: Vec::new(),
        best_bends,
        ideal_by_corner_s: None,
        air_c: None,
        track_c: None,
        stops: Vec::new(),
    }
}

/// Each corner's best of `now` against its best of `before`, a run of
/// the same track: the name and the seconds, - faster. What a change of
/// the setup did, corner by corner. Empty when the corners are not the
/// same.
pub fn corner_change(now: &Sheet, before: &Sheet) -> Vec<(String, Option<f64>)> {
    if now.corner_names != before.corner_names {
        return Vec::new();
    }
    now.corner_names
        .iter()
        .zip(now.best_corners.iter().zip(&before.best_corners))
        .map(|(n, (a, b))| (n.clone(), a.zip(*b).map(|(a, b)| a - b)))
        .collect()
}

/// What the clean laps leave in each corner on average: their mean less
/// the best. Where the time goes lap after lap, ranked by time and not by
/// how long the corner is.
pub fn corner_losses(sheet: &Sheet) -> Vec<Option<f64>> {
    losses(&sheet.rows, &sheet.best_corners, |r| &r.corners)
}

/// The same for each corner alone ([`SheetRow::bends`]).
pub fn bend_losses(sheet: &Sheet) -> Vec<Option<f64>> {
    losses(&sheet.rows, &sheet.best_bends, |r| &r.bends)
}

/// The mean of the clean laps less the best, column by column of `parts`.
fn losses(
    rows: &[SheetRow],
    best: &[Option<f64>],
    parts: impl Fn(&SheetRow) -> &[Option<f64>],
) -> Vec<Option<f64>> {
    best.iter()
        .enumerate()
        .map(|(k, best)| {
            let times: Vec<f64> = rows
                .iter()
                .filter(|r| r.clean)
                .filter_map(|r| parts(r).get(k).copied().flatten())
                .collect();
            let mean = (!times.is_empty()).then(|| times.iter().sum::<f64>() / times.len() as f64);
            mean.zip(*best).map(|(m, b)| m - b)
        })
        .collect()
}

/// The best of each column of `parts` among the clean laps.
fn bests(rows: &[SheetRow], parts: impl Fn(&SheetRow) -> &[Option<f64>]) -> Vec<Option<f64>> {
    let n = rows.iter().map(|r| parts(r).len()).max().unwrap_or(0);
    (0..n)
        .map(|k| {
            rows.iter()
                .filter(|r| r.clean)
                .filter_map(|r| parts(r).get(k).copied().flatten())
                .min_by(f64::total_cmp)
        })
        .collect()
}

/// The best of each stretch of the track ([`compare::segments`]) over
/// `laps`, added up; the first lap's length cuts the stretches.
pub fn ideal_by_corner(track: Option<&str>, laps: &[LapData]) -> Option<f64> {
    let first = laps.first()?;
    let o = compare::overlay(laps, 1.0);
    let segments = compare::segments(track, first.length_m);
    compare::ideal(&compare::by_segment(&o, &segments, 0)).map(|i| i.time_s)
}

/// Whether each lap of a session counts for pace, the rule of every
/// screen: timed, not the first, not the one out of the pits (cold tyres,
/// full tank, like the first), and nothing on it
/// ([`LapLog::compromised`]: the pits, a flag, an incident, a time taken
/// away).
///
/// [`LapLog::compromised`]: crate::race::LapLog::compromised
pub fn counts(r: &vr_engine::SessionRecord) -> Vec<bool> {
    let log = crate::race::log(r);
    log.iter()
        .take(r.laps.len())
        .enumerate()
        .map(|(k, l)| {
            k > 0
                && !crate::race::out_lap(k, |j| log[j].pit)
                && l.time_s.is_some()
                && !l.compromised()
        })
        .collect()
}

/// The run sheet of a kept session. Laps whose data was not kept show what
/// their record tells.
pub fn sheet(store: &SessionStore, id: &str) -> Result<Sheet> {
    let record = store.find(id)?;
    let starts = starts(&record.sectors);
    let want = Want::only(&CHANNELS);
    let numbers: Vec<i32> = record.laps.iter().map(|l| l.lap).collect();
    let data: Vec<Option<LapData>> = lap::load_many(store, &record.id, &numbers, &want);
    let length = data.iter().flatten().map(|d| d.length_m).next();
    let corners = length.and_then(|m| corner_starts(record.track.as_deref(), m));
    let alone = length
        .and_then(|m| bend_spans(record.track.as_deref(), m))
        .unwrap_or_default();
    let log = crate::race::log(&record);
    let counts = counts(&record);
    let mut rows = Vec::new();
    for (((l, d), counts), told) in record.laps.iter().zip(&data).zip(&counts).zip(&log) {
        let mut r = row(l, d.as_ref(), &starts);
        r.incident = told.incident;
        r.clean = *counts;
        if let Some((_, at)) = &corners {
            r.corners = d
                .as_ref()
                .map_or_else(|| vec![None; at.len()], |d| sectors(d, at));
            r.bends = d
                .as_ref()
                .map_or_else(|| vec![None; alone.len()], |d| spans(d, &alone));
            r.slid_most = d.as_ref().and_then(|d| slid_most(d, at));
        }
        rows.push(r);
    }
    let mut stops = crate::race::stops(
        &record,
        &data.iter().map(Option::as_ref).collect::<Vec<_>>(),
    );
    for s in &mut stops {
        s.lost_s = crate::pace::stop_lost_s(&rows, s);
    }
    let clean: Vec<LapData> = data
        .into_iter()
        .zip(&counts)
        .filter_map(|(d, c)| d.filter(|_| *c))
        .collect();
    let mut sheet = of(&record.id, rows);
    sheet.game_sectors = starts != THIRDS;
    sheet.sector_starts = starts;
    if let Some((names, at)) = corners {
        sheet.corner_names = names;
        sheet.corner_starts = at;
        sheet.bend_spans = alone;
    }
    sheet.ideal_by_corner_s = ideal_by_corner(record.track.as_deref(), &clean);
    sheet.stops = stops;
    if let Some(w) = &record.weather {
        sheet.air_c = w.air_temp_c;
        sheet.track_c = w.track_temp_c;
    }
    Ok(sheet)
}

/// Lap times over the run, as (lap, seconds): the clean laps, which show
/// the pace and how it fades with tyres and fuel, then the others (the
/// first lap, pits, flags), which are drawn but are no pace.
pub fn trend(rows: &[SheetRow]) -> [Vec<(f64, f64)>; 2] {
    over_laps(rows, |r| r.time_s)
}

/// Any figure of the sheet over the run, as [`trend`] gives the times:
/// (lap, value) for the clean laps, then the others.
pub fn over_laps(rows: &[SheetRow], f: impl Fn(&SheetRow) -> Option<f64>) -> [Vec<(f64, f64)>; 2] {
    let mut out = [Vec::new(), Vec::new()];
    for r in rows {
        if let Some(v) = f(r) {
            out[usize::from(!r.clean)].push((f64::from(r.lap), v));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::lap::Source;

    /// 300 m in 30 s at a steady 10 m/s, except 15 s for the last third.
    fn lap() -> LapData {
        let distance = vec![0.0, 100.0, 200.0, 300.0];
        LapData {
            session: "s".into(),
            lap: 3,
            time_s: Some(35.0),
            length_m: 300.0,
            source: Source::Lake,
            time: vec![0.0, 10.0, 20.0, 35.0],
            channels: BTreeMap::from([
                ("speed_kmh".into(), vec![36.0, 72.0, 24.0, 36.0]),
                ("throttle_pct".into(), vec![100.0, 0.0, 100.0, 100.0]),
                ("brake_pct".into(), vec![0.0, 50.0, 0.0, 0.0]),
                ("lf_temp_m_c".into(), vec![80.0, 90.0, 100.0, 90.0]),
                ("rf_temp_m_c".into(), vec![70.0; 4]),
                ("lr_temp_m_c".into(), vec![60.0; 4]),
                ("rr_temp_m_c".into(), vec![50.0; 4]),
            ]),
            distance,
            x: Vec::new(),
            y: Vec::new(),
        }
    }

    fn record(lap: i32, time_s: Option<f64>) -> LapRecord {
        LapRecord {
            lap,
            time_s,
            fuel_used_l: Some(2.5),
            pit: false,
            caution: false,
            position: None,
            session_time_s: 0.0,
            invalid: false,
        }
    }

    #[test]
    fn every_tyre_channel_read_is_loaded() {
        for k in TEMPS.iter().chain(&PRESSURES).chain(&HOT) {
            assert!(CHANNELS.contains(k), "{k}");
        }
    }

    #[test]
    fn a_lap_tells_the_metres_its_wheels_slid() {
        // No wheel speeds: nothing to tell.
        assert_eq!(slides_m(&lap()), None);
        // A metre a row: braking on rows 10 to 19, the fronts locked on
        // five of them; on the throttle after 50, the rears spinning on
        // three.
        let n = 101;
        let rows = |f: &dyn Fn(usize) -> f64| (0..n).map(f).collect::<Vec<f64>>();
        let mut l = lap();
        l.distance = rows(&|i| i as f64);
        l.time = rows(&|i| i as f64 / 10.0);
        l.length_m = 100.0;
        l.channels = BTreeMap::from([
            ("speed_kmh".into(), rows(&|_| 100.0)),
            (
                "brake_pct".into(),
                rows(&|i| if (10..20).contains(&i) { 50.0 } else { 0.0 }),
            ),
            (
                "throttle_pct".into(),
                rows(&|i| if i >= 50 { 100.0 } else { 0.0 }),
            ),
            (
                "lf_speed_kmh".into(),
                rows(&|i| if (10..15).contains(&i) { 50.0 } else { 100.0 }),
            ),
            ("rf_speed_kmh".into(), rows(&|_| 100.0)),
        ]);
        // The fronts alone recorded: the rears' kinds read none.
        assert_eq!(slides_m(&l), Some([5.0, 0.0, 0.0]));
        let rear = rows(&|i| if (60..63).contains(&i) { 120.0 } else { 100.0 });
        l.channels.insert("lr_speed_kmh".into(), rear.clone());
        l.channels.insert("rr_speed_kmh".into(), rear);
        assert_eq!(slides_m(&l), Some([5.0, 0.0, 3.0]));
        // On the sheet's row too.
        assert_eq!(
            row(&record(3, Some(10.0)), Some(&l), &THIRDS).slides_m,
            Some([5.0, 0.0, 3.0])
        );
        // Corners from 0, 40 and 55 m: the first slid 5 m, the third 3.
        assert_eq!(slid_most(&l, &[0.0, 0.4, 0.55]), Some((0, 5.0)));
        // A corner from 12 m: 2 m slid before it, 3 in it, 3 in the last.
        assert_eq!(slid_most(&l, &[0.0, 0.12, 0.55]), Some((1, 3.0)));
        // From 60 m: the spin falls in the last.
        assert_eq!(slid_most(&l, &[0.0, 0.6]), Some((0, 5.0)));
        assert_eq!(slid_most(&l, &[0.2, 0.6]), Some((1, 3.0)));
        // Before the first corner begins: none counted.
        assert_eq!(slid_most(&l, &[0.7]), None);
        assert_eq!(slid_most(&lap(), &[0.0]), None);
    }

    #[test]
    fn the_time_at_a_distance_is_on_the_line_between_rows() {
        let l = lap();
        assert_eq!(time_at(&l, 0.0), Some(0.0));
        assert_eq!(time_at(&l, 50.0), Some(5.0));
        assert_eq!(time_at(&l, 250.0), Some(27.5));
        assert_eq!(time_at(&l, 300.0), Some(35.0));
        assert_eq!(time_at(&l, 301.0), None);
        assert_eq!(time_at(&l, -1.0), None);
        let mut twice = lap();
        twice.distance = vec![0.0, 100.0, 100.0, 300.0];
        assert_eq!(time_at(&twice, 100.0), Some(10.0));
        let mut late = lap();
        late.distance[0] = 10.0;
        assert_eq!(time_at(&late, 10.0), Some(0.0));
        let mut empty = lap();
        empty.distance.clear();
        assert_eq!(time_at(&empty, 0.0), None);
    }

    #[test]
    fn the_trend_parts_clean_laps_from_the_rest() {
        let mut pit = record(3, Some(95.0));
        pit.pit = true;
        let rows = vec![
            row(&record(1, Some(92.0)), None, &THIRDS),
            row(&record(2, Some(90.5)), None, &THIRDS),
            row(&pit, None, &THIRDS),
            row(&record(4, None), None, &THIRDS),
            row(&record(5, Some(90.25)), None, &THIRDS),
        ];
        let sheet = of("s", rows);
        assert_eq!(
            trend(&sheet.rows),
            [
                vec![(2.0, 90.5), (5.0, 90.25)],
                vec![(1.0, 92.0), (3.0, 95.0)]
            ]
        );
    }

    #[test]
    fn a_lap_is_cut_at_the_sector_lines() {
        assert_eq!(
            sectors(&lap(), &THIRDS),
            [Some(10.0), Some(10.0), Some(15.0)]
        );
        assert_eq!(sectors(&lap(), &[0.0, 0.5]), [Some(15.0), Some(20.0)]);
        let mut short = lap();
        short.length_m = 400.0;
        assert_eq!(sectors(&short, &[0.0, 0.5]), [Some(20.0), None]);
        assert!(sectors(&lap(), &[]).is_empty());
    }

    #[test]
    fn the_game_sectors_are_used_when_they_make_sense() {
        assert_eq!(starts(&[0.0, 0.3, 0.6, 0.8]), [0.0, 0.3, 0.6, 0.8]);
        assert_eq!(starts(&[0.0, 0.5]), [0.0, 0.5]);
        assert_eq!(starts(&[]), THIRDS);
        assert_eq!(starts(&[0.0]), THIRDS, "one sector is the lap");
        assert_eq!(starts(&[0.1, 0.5]), THIRDS, "not from the line");
        assert_eq!(starts(&[0.0, 0.5, 0.5]), THIRDS, "not rising");
        assert_eq!(starts(&[0.0, 0.6, 0.5]), THIRDS, "not rising");
        assert_eq!(starts(&[0.0, 1.0]), THIRDS, "at the line");
        assert_eq!(starts(&[0.0, f64::NAN]), THIRDS);
    }

    #[test]
    fn a_row_tells_the_lap_from_its_record_and_its_data() {
        let r = row(&record(3, Some(35.0)), Some(&lap()), &THIRDS);
        assert_eq!(r.sectors, [Some(10.0), Some(10.0), Some(15.0)]);
        assert_eq!((r.top_kmh, r.min_kmh), (Some(72.0), Some(24.0)));
        assert_eq!(r.tyres_c, Some([90.0, 70.0, 60.0, 50.0]));
        assert_eq!(r.fuel_l, Some(2.5));
        // 15 s of 35 at full throttle after the brakes, 10 s braking.
        assert_eq!(r.full_throttle, Some(25.0 / 35.0));
        assert_eq!(r.braking, Some(10.0 / 35.0));
        assert_eq!(r.coasting, Some(0.0));
        assert!(r.clean && !r.pit && !r.invalid && !r.caution && !r.first);
        let mut yellow = record(3, Some(35.0));
        yellow.caution = true;
        let y = row(&yellow, None, &THIRDS);
        assert!(y.caution && !y.clean);
        let mut no_tyres = lap();
        no_tyres.channels.remove("rr_temp_m_c");
        assert_eq!(
            row(&record(3, None), Some(&no_tyres), &THIRDS).tyres_c,
            None
        );
        // The pressures as the tyres tab reads them, the hot reading where
        // the game tells no other.
        assert_eq!(r.pressures_kpa, None, "none recorded");
        let mut pumped = lap();
        for (k, v) in [
            ("lf_pressure_kpa", 180.0),
            ("rf_pressure_kpa", 182.0),
            ("lr_hot_kpa", 185.0),
            ("rr_pressure_kpa", 186.0),
            ("rr_hot_kpa", 200.0),
        ] {
            pumped.channels.insert(k.into(), vec![v; 4]);
        }
        let p = row(&record(3, None), Some(&pumped), &THIRDS).pressures_kpa;
        assert_eq!(p, Some([180.0, 182.0, 185.0, 186.0]));
        pumped.channels.remove("lr_hot_kpa");
        assert_eq!(
            row(&record(3, None), Some(&pumped), &THIRDS).pressures_kpa,
            None
        );
        let bare = row(&record(4, Some(40.0)), None, &THIRDS);
        assert_eq!(bare.sectors, [None, None, None]);
        assert_eq!(
            (bare.top_kmh, bare.full_throttle, bare.tyres_c),
            (None, None, None)
        );
    }

    #[test]
    fn gaps_and_best_sectors_come_from_the_clean_laps() {
        // Fastest, but the first lap: no pace, so not the best either.
        let a = row(&record(1, Some(33.5)), Some(&lap()), &THIRDS);
        let mut b = row(&record(2, Some(34.0)), None, &THIRDS);
        b.sectors = vec![Some(9.0), Some(11.0), Some(14.0)];
        // Fastest, but in the pits: not the best.
        let mut c = row(&record(3, Some(30.0)), None, &THIRDS);
        c.pit = true;
        c.clean = false;
        c.sectors = vec![Some(1.0), Some(1.0), Some(1.0)];
        let s = of("s", vec![a, b, c]);
        assert_eq!(s.best_s, Some(34.0));
        assert_eq!(
            s.rows
                .iter()
                .map(|r| (r.first, r.clean))
                .collect::<Vec<_>>(),
            [(true, false), (false, true), (false, false)]
        );
        assert_eq!(
            s.rows.iter().map(|r| r.gap_s).collect::<Vec<_>>(),
            [Some(-0.5), Some(0.0), Some(-4.0)]
        );
        assert_eq!(s.best_sectors, [Some(9.0), Some(11.0), Some(14.0)]);
        assert_eq!(s.ideal_s, Some(34.0));
        assert_eq!(s.ideal_by_corner_s, None);
        let none = of("s", vec![row(&record(1, None), None, &THIRDS)]);
        assert_eq!((none.best_s, none.ideal_s), (None, None));
        assert_eq!(none.rows[0].gap_s, None);
        let empty = of("s", vec![]);
        assert_eq!((empty.best_sectors.len(), empty.ideal_s), (0, None));
        assert!(!empty.game_sectors && empty.sector_starts == THIRDS);
    }

    #[test]
    fn any_figure_runs_over_the_laps_as_the_times_do() {
        let rows = (1..=3)
            .map(|l| row(&record(l, Some(92.0)), None, &THIRDS))
            .collect();
        let mut sheet = of("s", rows);
        sheet.rows[0].fuel_l = Some(2.5);
        sheet.rows[1].fuel_l = Some(2.25);
        sheet.rows[2].fuel_l = None;
        assert_eq!(
            over_laps(&sheet.rows, |r| r.fuel_l),
            [vec![(2.0, 2.25)], vec![(1.0, 2.5)]]
        );
    }

    #[test]
    fn a_named_track_is_cut_at_each_corner_exit() {
        let (names, starts) = corner_starts(Some("Demo Raceway GP"), 4602.0).unwrap();
        assert_eq!(
            names,
            ["T1", "T2", "T3", "T4", "T5", "T6", "T7", "T8", "T9", "T10"]
        );
        assert_eq!(
            starts,
            [
                0.0, 0.234, 0.334, 0.397, 0.425, 0.604, 0.728, 0.762, 0.791, 0.865
            ]
        );
        assert_eq!(corner_starts(Some("Demo Raceway GP"), 4500.0), None);
        assert_eq!(corner_starts(None, 4602.0), None);
    }

    #[test]
    fn the_best_corner_is_among_the_clean_laps() {
        let mut rows: Vec<SheetRow> = (1..=3)
            .map(|l| row(&record(l, Some(92.0)), None, &THIRDS))
            .collect();
        rows[0].corners = vec![Some(9.0), Some(20.0)];
        rows[1].corners = vec![Some(10.0), Some(21.0)];
        rows[2].corners = vec![Some(10.5), None];
        // The first lap is no pace, however fast.
        let sheet = of("s", rows);
        assert_eq!(sheet.best_corners, [Some(10.0), Some(21.0)]);
        assert_eq!(of("s", Vec::new()).best_corners, []);
    }

    #[test]
    fn a_corner_loses_the_mean_of_the_clean_laps_less_the_best() {
        let mut rows: Vec<SheetRow> = (1..=4)
            .map(|l| row(&record(l, Some(92.0)), None, &THIRDS))
            .collect();
        rows[0].corners = vec![Some(1.0), Some(1.0)];
        rows[1].corners = vec![Some(10.0), None];
        rows[2].corners = vec![Some(10.5), None];
        rows[3].corners = vec![Some(11.0), None];
        // The first lap is no pace: its 1.0 is neither best nor in the mean.
        let s = of("s", rows);
        assert_eq!(corner_losses(&s), [Some(0.5), None]);
        assert!(corner_losses(&of("s", Vec::new())).is_empty());
    }

    #[test]
    fn a_corner_alone_runs_from_its_entry_to_its_exit() {
        let b = bend_spans(Some("Demo Raceway GP"), 4602.0).unwrap();
        assert_eq!(b.len(), 10);
        assert_eq!((b[0], b[9]), ((0.185, 0.234), (0.952, 0.999)));
        assert_eq!(bend_spans(None, 4602.0), None);
        assert_eq!(bend_spans(Some("Demo Raceway GP"), 4500.0), None);
        // 300 m: 10 s to 100 m, 20 s at 200 m, 35 s at 300 m.
        let l = lap();
        assert_eq!(
            spans(&l, &[(0.0, 1.0 / 3.0), (0.5, 1.0), (0.9, 1.1)]),
            [Some(10.0), Some(20.0), None]
        );
        let mut rows: Vec<SheetRow> = (1..=3)
            .map(|l| row(&record(l, Some(92.0)), None, &THIRDS))
            .collect();
        for (r, t) in rows.iter_mut().zip([1.0, 3.0, 3.5]) {
            r.bends = vec![Some(t)];
        }
        let s = of("s", rows);
        assert_eq!(s.best_bends, [Some(3.0)]);
        assert_eq!(bend_losses(&s), [Some(0.25)]);
    }

    #[test]
    fn a_change_is_read_corner_by_corner() {
        let named = |best: [Option<f64>; 2]| {
            let mut s = of("s", Vec::new());
            s.corner_names = vec!["T1".into(), "T2".into()];
            s.best_corners = best.to_vec();
            s
        };
        let now = named([Some(10.0), None]);
        assert_eq!(
            corner_change(&now, &named([Some(10.25), Some(21.0)])),
            [("T1".to_string(), Some(-0.25)), ("T2".to_string(), None)]
        );
        let mut other = named([Some(10.0), Some(21.0)]);
        other.corner_names[1] = "T3".into();
        assert!(corner_change(&now, &other).is_empty());
    }

    #[test]
    fn the_ideal_by_corner_takes_each_stretch_from_its_fastest_lap() {
        // Faster to 100 m, then the same to 200 m, then slower.
        let mut a = lap();
        a.time = vec![0.0, 9.0, 20.0, 35.0];
        let mut b = lap();
        b.time = vec![0.0, 10.0, 20.0, 31.0];
        // Twenty stretches of 15 m without a named track.
        let i = ideal_by_corner(None, &[a, b]).unwrap();
        assert!((i - 30.05).abs() < 1e-9, "{i}");
        assert_eq!(ideal_by_corner(None, &[]), None);
    }
}
