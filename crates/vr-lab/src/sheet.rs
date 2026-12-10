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

/// Sectors of the run sheet: the lap in equal thirds of its length. Games
/// time their own sectors differently or not at all; equal parts compare
/// across every game.
pub const SECTORS: usize = 3;

/// The channels the sheet reads.
pub const CHANNELS: [&str; 7] = [
    "speed_kmh",
    "throttle_pct",
    "brake_pct",
    "lf_temp_m_c",
    "rf_temp_m_c",
    "lr_temp_m_c",
    "rr_temp_m_c",
];

/// One lap of the sheet.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SheetRow {
    pub lap: i32,
    pub time_s: Option<f64>,
    /// Behind the best clean lap of the session.
    pub gap_s: Option<f64>,
    /// Seconds in each third of the lap.
    pub sectors: Vec<Option<f64>>,
    pub top_kmh: Option<f64>,
    pub min_kmh: Option<f64>,
    /// Shares of the lap's time.
    pub full_throttle: Option<f64>,
    pub braking: Option<f64>,
    /// Neither pedal: rolling.
    pub coasting: Option<f64>,
    /// Fuel the lap took.
    pub fuel_l: Option<f64>,
    /// Mean surface temperature of each tyre (middle of the tread): lf, rf,
    /// lr, rr.
    pub tyres_c: Option<[f64; 4]>,
    pub pit: bool,
    pub invalid: bool,
    pub caution: bool,
    /// The first lap of the session: from the grid or out of the pits, and
    /// not like the laps after it (more fuel, cold tyres).
    pub first: bool,
    pub clean: bool,
}

/// The run sheet of a session.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sheet {
    pub session: String,
    pub rows: Vec<SheetRow>,
    pub best_s: Option<f64>,
    /// The best of each sector among the clean laps.
    pub best_sectors: Vec<Option<f64>>,
    /// The best sectors added up.
    pub ideal_s: Option<f64>,
    /// The best of each corner and straight among the clean laps, added
    /// up: finer than the sectors, so never slower. The session's
    /// theoretical best.
    pub ideal_by_corner_s: Option<f64>,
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

/// The seconds a lap spent in each of `n` equal parts of its length.
pub fn sectors(lap: &LapData, n: usize) -> Vec<Option<f64>> {
    let cut = |k: usize| time_at(lap, lap.length_m * k as f64 / n as f64);
    (0..n)
        .map(|k| match (cut(k), cut(k + 1)) {
            (Some(a), Some(b)) => Some(b - a),
            _ => None,
        })
        .collect()
}

/// The line of the sheet for a lap: what the record tells, and what the
/// lap's data tells when it was kept.
pub fn row(record: &LapRecord, data: Option<&LapData>) -> SheetRow {
    let speed = data
        .and_then(|d| d.channel("speed_kmh"))
        .and_then(stats::stats);
    let pedals = data.and_then(stats::pedals);
    let tyres_c = data.and_then(|d| {
        let mut out = [0.0; 4];
        for (o, k) in out.iter_mut().zip(&CHANNELS[3..]) {
            *o = stats::stats(d.channel(k)?)?.mean;
        }
        Some(out)
    });
    SheetRow {
        lap: record.lap,
        time_s: record.time_s,
        gap_s: None,
        sectors: data.map_or_else(|| vec![None; SECTORS], |d| sectors(d, SECTORS)),
        top_kmh: speed.as_ref().map(|s| s.max),
        min_kmh: speed.as_ref().map(|s| s.min),
        full_throttle: pedals.as_ref().map(|p| p.full_throttle),
        braking: pedals.as_ref().map(|p| p.braking),
        coasting: pedals.as_ref().map(|p| p.coasting),
        fuel_l: record.fuel_used_l,
        tyres_c,
        pit: record.pit,
        invalid: record.invalid,
        caution: record.caution,
        first: false,
        clean: record.is_clean(),
    }
}

/// The sheet from its rows: the gaps to the best lap and the best sectors,
/// both among the clean laps.
pub fn of(session: &str, mut rows: Vec<SheetRow>) -> Sheet {
    let best_s = rows
        .iter()
        .filter(|r| r.clean)
        .filter_map(|r| r.time_s)
        .min_by(f64::total_cmp);
    if let Some(r) = rows.first_mut() {
        r.first = true;
    }
    for r in &mut rows {
        r.gap_s = best_s.zip(r.time_s).map(|(b, t)| t - b);
    }
    let best_sectors: Vec<Option<f64>> = (0..SECTORS)
        .map(|k| {
            rows.iter()
                .filter(|r| r.clean)
                .filter_map(|r| r.sectors.get(k).copied().flatten())
                .min_by(f64::total_cmp)
        })
        .collect();
    let ideal_s = best_sectors.iter().copied().sum::<Option<f64>>();
    Sheet {
        session: session.to_string(),
        rows,
        best_s,
        best_sectors,
        ideal_s,
        ideal_by_corner_s: None,
    }
}

/// The best of each stretch of the track ([`compare::segments`]) over
/// `laps`, added up; the first lap's length cuts the stretches.
pub fn ideal_by_corner(track: Option<&str>, laps: &[LapData]) -> Option<f64> {
    let first = laps.first()?;
    let o = compare::overlay(laps, 1.0);
    let segments = compare::segments(track, first.length_m);
    compare::ideal(&compare::by_segment(&o, &segments, 0)).map(|i| i.time_s)
}

/// The run sheet of a kept session. Laps whose data was not kept show what
/// their record tells.
pub fn sheet(store: &SessionStore, id: &str) -> Result<Sheet> {
    let record = store.find(id)?;
    let want = Want::only(&CHANNELS);
    let mut clean = Vec::new();
    let mut rows = Vec::new();
    for l in &record.laps {
        let data = lap::load(store, &record.id, l.lap, &want).ok();
        rows.push(row(l, data.as_ref()));
        if let Some(d) = data.filter(|_| l.is_clean()) {
            clean.push(d);
        }
    }
    let mut sheet = of(&record.id, rows);
    sheet.ideal_by_corner_s = ideal_by_corner(record.track.as_deref(), &clean);
    Ok(sheet)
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
    fn a_lap_is_cut_in_equal_thirds() {
        assert_eq!(sectors(&lap(), 3), [Some(10.0), Some(10.0), Some(15.0)]);
        let mut short = lap();
        short.length_m = 400.0;
        assert_eq!(sectors(&short, 2), [Some(20.0), None]);
    }

    #[test]
    fn a_row_tells_the_lap_from_its_record_and_its_data() {
        let r = row(&record(3, Some(35.0)), Some(&lap()));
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
        let r = row(&yellow, None);
        assert!(r.caution && !r.clean);
        let mut no_tyres = lap();
        no_tyres.channels.remove("rr_temp_m_c");
        assert_eq!(row(&record(3, None), Some(&no_tyres)).tyres_c, None);
        let bare = row(&record(4, Some(40.0)), None);
        assert_eq!(bare.sectors, [None, None, None]);
        assert_eq!(
            (bare.top_kmh, bare.full_throttle, bare.tyres_c),
            (None, None, None)
        );
    }

    #[test]
    fn gaps_and_best_sectors_come_from_the_clean_laps() {
        let a = row(&record(1, Some(35.0)), Some(&lap()));
        let mut b = row(&record(2, Some(34.0)), None);
        b.sectors = vec![Some(9.0), Some(11.0), Some(14.0)];
        // Fastest, but in the pits: not the best.
        let mut c = row(&record(3, Some(30.0)), None);
        c.pit = true;
        c.clean = false;
        c.sectors = vec![Some(1.0), Some(1.0), Some(1.0)];
        let s = of("s", vec![a, b, c]);
        assert_eq!(s.best_s, Some(34.0));
        assert_eq!(
            s.rows.iter().map(|r| r.first).collect::<Vec<_>>(),
            [true, false, false]
        );
        assert_eq!(
            s.rows.iter().map(|r| r.gap_s).collect::<Vec<_>>(),
            [Some(1.0), Some(0.0), Some(-4.0)]
        );
        assert_eq!(s.best_sectors, [Some(9.0), Some(10.0), Some(14.0)]);
        assert_eq!(s.ideal_s, Some(33.0));
        assert_eq!(s.ideal_by_corner_s, None);
        let none = of("s", vec![row(&record(1, None), None)]);
        assert_eq!((none.best_s, none.ideal_s), (None, None));
        assert_eq!(none.rows[0].gap_s, None);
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
