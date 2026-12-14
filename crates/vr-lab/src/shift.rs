//! When the driver changes up, against where the next gear begins to pull
//! harder: the reading the live engineer gives (`vr_engine::Gearing`), on
//! the laps of a kept session.
//!
//! The engine reads its laps as traces of [`POINTS`] points; a lap of the
//! lake has a row each frame. Each lap is put onto those points by distance
//! first, so the two read alike and the thresholds stay in one place.

use vr_engine::{Gearing, LapTrace, TRACE_POINTS as POINTS};

use crate::lap::LapData;

/// Revs within this of where the next gear pulls harder: the change up
/// is there. The crossing is read from pooled laps, a few bins wide.
pub const SAME_RPM: f64 = 150.0;

/// How many revs before the next gear pulls harder the change up came:
/// above zero early, below late; `None` while the crossing is not known
/// or the change is within [`SAME_RPM`] of it.
pub fn early_rpm(s: &vr_engine::Shift) -> Option<f64> {
    let d = s.best_rpm? - s.rpm;
    (d.abs() >= SAME_RPM).then_some(d)
}

/// A lap on the [`POINTS`] points of a trace, evenly by distance: `None`
/// without the speed, pedals, gear, revs or times the shifts are read from.
pub fn trace(l: &LapData) -> Option<LapTrace> {
    let n = l.len();
    let length = l.length_m;
    if n < 2 || length <= 0.0 || l.time.iter().any(|t| !t.is_finite()) {
        return None;
    }
    let need = |k: &str| l.channel(k).filter(|v| v.len() == n);
    let (speed, throttle, brake, gear, rpm) = (
        need("speed_kmh")?,
        need("throttle_pct")?,
        need("brake_pct")?,
        need("gear")?,
        need("rpm")?,
    );
    // The row at or before each point, and how far on to the next.
    let at: Vec<(usize, f64)> = (0..POINTS)
        .map(|p| {
            let d = p as f64 * length / POINTS as f64;
            let i = l.distance.partition_point(|x| *x <= d).saturating_sub(1);
            let j = (i + 1).min(n - 1);
            let span = l.distance[j] - l.distance[i];
            let f = if span > 0.0 {
                ((d - l.distance[i]) / span).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (i, f)
        })
        .collect();
    let read = |v: &[f64]| -> Vec<f64> {
        at.iter()
            .map(|&(i, f)| {
                let j = (i + 1).min(n - 1);
                let (a, b) = (v[i], v[j]);
                let x = if b.is_finite() { a + (b - a) * f } else { a };
                if x.is_finite() { x } else { 0.0 }
            })
            .collect()
    };
    // A gear is never between two: the one of the row at or before.
    let held = |v: &[f64]| -> Vec<f64> {
        at.iter()
            .map(|&(i, _)| if v[i].is_finite() { v[i] } else { 0.0 })
            .collect()
    };
    let to = |v: Vec<f64>, k: f64| -> Vec<f64> { v.into_iter().map(|x| x * k).collect() };
    let lat = l
        .channel("lat_g")
        .filter(|v| v.len() == n)
        .map(|v| to(read(v), 100.0));
    let steer = l
        .channel("steer_deg")
        .filter(|v| v.len() == n)
        .map(|v| to(read(v), 10.0));
    Some(LapTrace {
        lap: l.lap,
        time_s: l.time_s.unwrap_or(l.time[n - 1]),
        pit: false,
        length_m: length,
        t_ms: read(&l.time)
            .into_iter()
            .map(|s| (s * 1000.0).round().max(0.0) as u32)
            .collect(),
        speed: to(read(speed), 10.0)
            .into_iter()
            .map(|v| v.round().clamp(0.0, f64::from(u16::MAX)) as u16)
            .collect(),
        throttle: pct(read(throttle)),
        brake: pct(read(brake)),
        gear: held(gear)
            .into_iter()
            .map(|g| g.round().clamp(-1.0, f64::from(i8::MAX)) as i8)
            .collect(),
        steer: small(steer),
        rpm: read(rpm)
            .into_iter()
            .map(|v| v.round().clamp(0.0, f64::from(u16::MAX)) as u16)
            .collect(),
        lat: small(lat),
        x: Vec::new(),
        y: Vec::new(),
    })
}

fn pct(v: Vec<f64>) -> Vec<u8> {
    v.into_iter()
        .map(|x| x.round().clamp(0.0, 100.0) as u8)
        .collect()
}

fn small(v: Option<Vec<f64>>) -> Vec<i16> {
    v.unwrap_or_default()
        .into_iter()
        .map(|x| x.round().clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16)
        .collect()
}

/// The laps of a session kept as traces, out of the pit lane: where the
/// next gear pulls harder is read off as many laps as there are.
pub fn pool(store: &vr_server::SessionStore, id: &str) -> Vec<LapTrace> {
    store
        .traces(id)
        .into_iter()
        .filter_map(|t| store.trace(id, t.lap))
        .filter(|t| !t.pit)
        .collect()
}

/// The changes up and how many laps the pull of each gear was read off.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Shifts {
    #[serde(flatten)]
    pub gearing: Gearing,
    /// Laps read for where the next gear pulls harder.
    pub laps: usize,
}

impl Shifts {
    pub fn to_text(&self) -> String {
        format!("laps read: {} | {}", self.laps, self.gearing.to_text())
    }
}

/// The changes up of `laps[lap]` against the reference `laps[0]`, with
/// where the next gear pulls harder read off all of them and the laps of
/// `pool`, the traces of session `pool.0` (the laps shown counted once).
pub fn gearing(laps: &[&LapData], lap: usize, pool: Option<(&str, &[LapTrace])>) -> Option<Shifts> {
    let mut traces: Vec<LapTrace> = laps.iter().map(|l| trace(l)).collect::<Option<_>>()?;
    let shown = traces.len();
    if let Some((id, more)) = pool {
        let seen = |t: &LapTrace| laps.iter().any(|l| l.session == id && l.lap == t.lap);
        traces.extend(more.iter().filter(|t| !seen(t)).cloned());
    }
    let reference = traces.first()?;
    let a = traces[..shown].get(lap)?;
    Some(Shifts {
        gearing: vr_engine::gearing(&traces, a, reference)?,
        laps: traces.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lap::Source;
    use std::collections::BTreeMap;

    /// A lap of `n` rows over 1000 m at 36 km/h (10 m/s): 0.1 s a metre.
    fn lap(n: usize) -> LapData {
        let distance: Vec<f64> = (0..n).map(|i| i as f64 * 1000.0 / n as f64).collect();
        let time: Vec<f64> = distance.iter().map(|d| d / 10.0).collect();
        let mut channels = BTreeMap::new();
        channels.insert("speed_kmh".into(), vec![36.0; n]);
        channels.insert("throttle_pct".into(), vec![100.0; n]);
        channels.insert("brake_pct".into(), vec![0.0; n]);
        channels.insert(
            "gear".into(),
            distance
                .iter()
                .map(|d| if *d < 500.0 { 2.0 } else { 3.0 })
                .collect(),
        );
        channels.insert("rpm".into(), distance.iter().map(|d| 4000.0 + d).collect());
        LapData {
            session: "s".into(),
            lap: 4,
            time_s: Some(100.0),
            length_m: 1000.0,
            source: Source::Lake,
            distance,
            time,
            channels,
            x: Vec::new(),
            y: Vec::new(),
        }
    }

    fn shift(rpm: f64, best: Option<f64>) -> vr_engine::Shift {
        vr_engine::Shift {
            gear: 3,
            rpm,
            kmh: 150.0,
            reference_rpm: None,
            reference_kmh: None,
            best_kmh: None,
            best_rpm: best,
        }
    }

    #[test]
    fn the_pool_is_the_laps_kept_out_of_the_pits() {
        let dir = tempfile::tempdir().unwrap();
        let store = vr_server::SessionStore::new(dir.path());
        let mut t = trace(&lap(2000)).unwrap();
        for (n, pit) in [(1, false), (2, true), (3, false)] {
            t.lap = n;
            t.pit = pit;
            store.save_trace("s", &t).unwrap();
        }
        let laps: Vec<i32> = pool(&store, "s").iter().map(|t| t.lap).collect();
        assert_eq!(laps, vec![1, 3]);
        assert!(pool(&store, "other").is_empty());
    }

    #[test]
    fn a_change_up_is_early_or_late_past_the_margin() {
        assert_eq!(early_rpm(&shift(7000.0, Some(7150.0))), Some(150.0));
        assert_eq!(early_rpm(&shift(7000.0, Some(7149.0))), None);
        assert_eq!(early_rpm(&shift(7300.0, Some(7150.0))), Some(-150.0));
        assert_eq!(early_rpm(&shift(7299.0, Some(7150.0))), None);
        assert_eq!(early_rpm(&shift(7000.0, None)), None);
    }

    #[test]
    fn a_lap_lands_on_the_points_by_distance() {
        let t = trace(&lap(4000)).unwrap();
        assert_eq!(t.lap, 4);
        assert_eq!(t.time_s, 100.0);
        assert_eq!(t.speed.len(), POINTS);
        assert_eq!(t.speed[0], 360);
        assert_eq!(t.throttle[10], 100);
        assert_eq!(t.brake[10], 0);
        // Point 250 is at 250 m: 25 s in, 4250 rpm.
        assert_eq!(t.t_ms[250], 25_000);
        assert_eq!(t.rpm[250], 4250);
        // The gear changes at 500 m, never half way.
        assert_eq!(t.gear[499], 2);
        assert_eq!(t.gear[500], 3);
        // No lateral G told: none given, and the engine reads straight on.
        assert!(t.lat.is_empty() && t.steer.is_empty());
    }

    #[test]
    fn between_rows_the_values_are_read_on_the_line() {
        // Two rows a point apart: a point half way between gets half of each.
        let mut l = lap(500);
        l.channels.insert("lat_g".into(), vec![0.0; 500]);
        l.channels.get_mut("lat_g").unwrap()[1] = 1.0;
        let t = trace(&l).unwrap();
        // Point 1 is at 1 m, half way from row 0 (0 m) to row 1 (2 m).
        assert_eq!(t.lat[1], 50);
        assert_eq!(t.lat[2], 100);
        assert_eq!(t.rpm[1], 4001);
    }

    #[test]
    fn a_lap_without_what_the_shifts_need_is_none() {
        let mut l = lap(2000);
        l.channels.remove("rpm");
        assert!(trace(&l).is_none());
        let mut l = lap(2000);
        l.time[3] = f64::NAN;
        assert!(trace(&l).is_none());
        let mut l = lap(2000);
        l.length_m = 0.0;
        assert!(trace(&l).is_none());
        assert!(trace(&lap(1)).is_none());
    }

    #[test]
    fn the_change_up_of_each_lap_is_read() {
        let a = lap(3000);
        let mut b = lap(3000);
        b.lap = 5;
        let read = gearing(&[&a, &b], 1, None).unwrap();
        assert_eq!(read.laps, 2);
        let g = read.gearing;
        assert_eq!(g.shifts.len(), 1);
        let s = &g.shifts[0];
        assert_eq!(s.gear, 2);
        // The last point in 2nd is at 499 m.
        assert_eq!(s.rpm, 4499.0);
        assert_eq!(s.reference_rpm, Some(4499.0));
        assert_eq!(s.kmh, 36.0);
        assert!(gearing(&[&a, &b], 2, None).is_none());
        // A lap of the pool is never the lap read, and the laps shown count once.
        let more = [trace(&b).unwrap()];
        assert!(gearing(&[&a, &b], 2, Some(("s", &more))).is_none());
        assert_eq!(
            gearing(&[&a], 0, Some(("s", &more)))
                .unwrap()
                .gearing
                .shifts[0]
                .rpm,
            4499.0
        );
    }
}
