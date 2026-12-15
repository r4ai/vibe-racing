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
    /// Each gear's changes up over those laps: how they usually go.
    pub usual: Vec<Usual>,
    /// The lap's revs just after each change up, by the gear changed from:
    /// where in the next gear it lands.
    pub after: Vec<(i8, f64)>,
    /// The lap's highest revs: where and in which gear.
    pub peak: Option<Peak>,
}

/// The changes up from one gear over the laps read.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct Usual {
    pub gear: i8,
    pub count: usize,
    pub median_rpm: f64,
    pub min_rpm: f64,
    pub max_rpm: f64,
    /// The middle half of the changes: from the first quarter to the
    /// third. A change inside it is as usual however far from the median.
    pub low_rpm: f64,
    pub high_rpm: f64,
}

/// The highest revs of a lap.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct Peak {
    pub rpm: f64,
    pub gear: i8,
    /// Metres from the line.
    pub at_m: f64,
}

/// Changes up a gear needs over the laps for its usual to be told.
pub const USUAL_COUNT: usize = 3;
/// Points after a change up in which the revs land in the next gear.
const AFTER_POINTS: usize = 3;

impl Shifts {
    pub fn usual(&self, gear: i8) -> Option<&Usual> {
        self.usual.iter().find(|u| u.gear == gear)
    }

    pub fn after(&self, gear: i8) -> Option<f64> {
        self.after.iter().find(|a| a.0 == gear).map(|a| a.1)
    }

    pub fn to_text(&self) -> String {
        let usual: Vec<String> = self
            .usual
            .iter()
            .map(|u| {
                format!(
                    "{}->{} median {:.0} rpm ({:.0}-{:.0}, {} changes)",
                    u.gear,
                    u.gear + 1,
                    u.median_rpm,
                    u.min_rpm,
                    u.max_rpm,
                    u.count
                )
            })
            .collect();
        let after: Vec<String> = self
            .after
            .iter()
            .map(|(g, r)| format!("{}->{} lands at {r:.0} rpm", g, g + 1))
            .collect();
        let peak = self.peak.map_or(String::new(), |p| {
            format!(
                " | highest {:.0} rpm in gear {} at {:.0} m",
                p.rpm, p.gear, p.at_m
            )
        });
        format!(
            "laps read: {} | usual: {} | after: {}{peak} | {}",
            self.laps,
            usual.join(", "),
            after.join(", "),
            self.gearing.to_text()
        )
    }
}

/// How far from its usual a change up came, rpm: below zero earlier;
/// `None` within [`SAME_RPM`], inside the middle half of the changes, or
/// while too few changes tell the usual.
pub fn off_usual(rpm: f64, u: &Usual) -> Option<f64> {
    let d = rpm - u.median_rpm;
    let inside = (u.low_rpm..=u.high_rpm).contains(&rpm);
    (u.count >= USUAL_COUNT && d.abs() >= SAME_RPM && !inside).then_some(d)
}

/// The value a share `p` of the way up sorted `v`, between neighbours.
fn quantile(v: &[f64], p: f64) -> f64 {
    let pos = p * (v.len() - 1) as f64;
    let i = pos.floor() as usize;
    let next = v[(i + 1).min(v.len() - 1)];
    v[i] + (next - v[i]) * (pos - i as f64)
}

fn median(v: &mut [f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    Some(if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    })
}

/// Each change up of `t`: the gear changed from, the revs before and the
/// lowest just after in the next gear.
fn changes(t: &LapTrace) -> Vec<(i8, f64, Option<f64>)> {
    vr_engine::upshift_points(t)
        .into_iter()
        .map(|k| {
            let g = t.gear[k];
            let landed = (1..=AFTER_POINTS)
                .map(|d| k + d)
                .filter(|&i| t.gear.get(i) == Some(&(g + 1)))
                .map(|i| f64::from(t.rpm[i]))
                .reduce(f64::min);
            (g, f64::from(t.rpm[k]), landed)
        })
        .collect()
}

fn usual(traces: &[LapTrace]) -> Vec<Usual> {
    let all: Vec<(i8, f64)> = traces
        .iter()
        .flat_map(changes)
        .map(|(g, r, _)| (g, r))
        .collect();
    let mut gears: Vec<i8> = all.iter().map(|c| c.0).collect();
    gears.sort_unstable();
    gears.dedup();
    gears
        .into_iter()
        .filter_map(|gear| {
            let mut rpm: Vec<f64> = all.iter().filter(|c| c.0 == gear).map(|c| c.1).collect();
            let median_rpm = median(&mut rpm)?;
            // `median` sorted them.
            Some(Usual {
                gear,
                count: rpm.len(),
                min_rpm: rpm[0],
                max_rpm: rpm[rpm.len() - 1],
                low_rpm: quantile(&rpm, 0.25),
                high_rpm: quantile(&rpm, 0.75),
                median_rpm,
            })
        })
        .collect()
}

fn after(t: &LapTrace) -> Vec<(i8, f64)> {
    let all = changes(t);
    let mut gears: Vec<i8> = all.iter().map(|c| c.0).collect();
    gears.sort_unstable();
    gears.dedup();
    gears
        .into_iter()
        .filter_map(|g| {
            let mut v: Vec<f64> = all
                .iter()
                .filter(|c| c.0 == g)
                .filter_map(|c| c.2)
                .collect();
            Some((g, median(&mut v)?))
        })
        .collect()
}

fn peak(t: &LapTrace) -> Option<Peak> {
    let k = (0..t.rpm.len()).max_by_key(|&k| t.rpm[k])?;
    Some(Peak {
        rpm: f64::from(t.rpm[k]),
        gear: *t.gear.get(k)?,
        at_m: k as f64 * t.length_m / POINTS as f64,
    })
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
        usual: usual(&traces),
        after: after(a),
        peak: peak(a),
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
    fn a_change_up_is_off_its_usual_past_the_margin_and_enough_changes() {
        let u = Usual {
            gear: 3,
            count: USUAL_COUNT,
            median_rpm: 8000.0,
            min_rpm: 7800.0,
            max_rpm: 8200.0,
            low_rpm: 7950.0,
            high_rpm: 8050.0,
        };
        assert_eq!(off_usual(7850.0, &u), Some(-150.0));
        assert_eq!(off_usual(7851.0, &u), None);
        assert_eq!(off_usual(8150.0, &u), Some(150.0));
        assert_eq!(off_usual(8149.0, &u), None);
        // Inside a wide middle half, a change far from the median is usual.
        let wide = Usual {
            low_rpm: 7800.0,
            high_rpm: 8200.0,
            ..u
        };
        assert_eq!(off_usual(7800.0, &wide), None);
        assert_eq!(off_usual(8200.0, &wide), None);
        assert_eq!(off_usual(7799.0, &wide), Some(-201.0));
        assert_eq!(off_usual(8201.0, &wide), Some(201.0));
        let few = Usual {
            count: USUAL_COUNT - 1,
            ..u
        };
        assert_eq!(off_usual(7000.0, &few), None);
    }

    #[test]
    fn the_revs_after_a_change_are_the_lowest_in_the_next_gear() {
        let mut t = trace(&lap(3000)).unwrap();
        // The revs dip a point after the change, and a change back to
        // 2nd at once is not 3rd.
        t.rpm[501] = 4100;
        assert_eq!(changes(&t), vec![(2, 4499.0, Some(4100.0))]);
        t.gear[501] = 2;
        t.gear[502] = 2;
        t.gear[503] = 2;
        assert_eq!(changes(&t)[0], (2, 4499.0, Some(4500.0)));
        // Only the points after count, and only the next few: a short spell
        // in 3rd just before (a change up of its own) and a dip past them
        // are not this change's.
        let mut t = trace(&lap(3000)).unwrap();
        t.gear[496..=498].fill(3);
        t.rpm[497] = 3000;
        t.rpm[503] = 3500;
        assert_eq!(
            changes(&t),
            vec![(2, 4495.0, Some(3000.0)), (2, 4499.0, Some(4500.0))]
        );
        let mut skip = trace(&lap(3000)).unwrap();
        skip.gear[500..].fill(4);
        assert!(
            changes(&skip).is_empty(),
            "2nd to 4th is no change up a gear"
        );
        // Points past the end are none.
        let mut end = trace(&lap(3000)).unwrap();
        end.gear = vec![2; POINTS];
        end.gear[POINTS - 1] = 3;
        assert_eq!(
            changes(&end),
            vec![(2, end.rpm[POINTS - 2].into(), Some(4999.0))]
        );
        assert!(after(&end).iter().all(|a| a.0 == 2));
    }

    #[test]
    fn the_usual_of_a_gear_is_over_every_change_of_the_laps() {
        let mut a = trace(&lap(3000)).unwrap();
        let mut b = a.clone();
        b.rpm = b.rpm.iter().map(|r| r + 100).collect();
        let c = {
            let mut c = a.clone();
            c.rpm = c.rpm.iter().map(|r| r + 300).collect();
            c
        };
        a.lap = 1;
        b.lap = 2;
        let u = usual(&[a, b, c]);
        assert_eq!(
            u,
            vec![Usual {
                gear: 2,
                count: 3,
                median_rpm: 4599.0,
                min_rpm: 4499.0,
                max_rpm: 4799.0,
                low_rpm: 4549.0,
                high_rpm: 4699.0,
            }]
        );
        assert_eq!(median(&mut [1.0, 4.0, 2.0, 3.0]), Some(2.5));
        assert_eq!(median(&mut []), None);
        assert_eq!(quantile(&[1.0, 2.0, 3.0, 5.0, 9.0], 0.25), 2.0);
        assert_eq!(quantile(&[1.0, 2.0, 3.0, 5.0, 9.0], 0.75), 5.0);
        assert_eq!(quantile(&[0.0, 10.0], 0.25), 2.5);
        assert_eq!(quantile(&[4.0], 0.75), 4.0);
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
        // Point 3 is at 3 m, half way from row 1 (2 m) to row 2 (4 m).
        assert_eq!(t.rpm[3], 4003);
    }

    #[test]
    fn steering_and_reverse_are_kept() {
        let mut l = lap(2000);
        l.channels.insert("steer_deg".into(), vec![-4.5; 2000]);
        l.channels.get_mut("gear").unwrap()[0] = -1.0;
        let t = trace(&l).unwrap();
        // Tenths of a degree.
        assert_eq!(t.steer[0], -45);
        assert_eq!(t.steer.len(), POINTS);
        assert_eq!(t.gear[0], -1);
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
        // Two rows are enough for a line; on the last row (500 m) and
        // past it, its value holds.
        let two = trace(&lap(2)).unwrap();
        assert_eq!((two.rpm[500], two.rpm[750]), (4500, 4500));
    }

    #[test]
    fn the_change_up_of_each_lap_is_read() {
        let a = lap(3000);
        let mut b = lap(3000);
        b.lap = 5;
        let read = gearing(&[&a, &b], 1, None).unwrap();
        assert_eq!(read.laps, 2);
        assert_eq!(
            read.usual,
            vec![Usual {
                gear: 2,
                count: 2,
                median_rpm: 4499.0,
                min_rpm: 4499.0,
                max_rpm: 4499.0,
                low_rpm: 4499.0,
                high_rpm: 4499.0,
            }]
        );
        // The revs just after, in 3rd: the lowest of the next points.
        assert_eq!(read.after, vec![(2, 4500.0)]);
        assert_eq!(read.after(2), Some(4500.0));
        assert_eq!(read.after(3), None);
        assert_eq!(read.usual(2).map(|u| u.count), Some(2));
        assert!(read.usual(3).is_none());
        assert_eq!(
            read.peak,
            Some(Peak {
                rpm: 4999.0,
                gear: 3,
                at_m: 999.0
            })
        );
        assert!(read.to_text().starts_with(
            "laps read: 2 | usual: 2->3 median 4499 rpm (4499-4499, 2 changes) | \
             after: 2->3 lands at 4500 rpm | highest 4999 rpm in gear 3 at 999 m | changes up:"
        ));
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
        // A lap shown is not read again from the pool of its session...
        assert_eq!(gearing(&[&a, &b], 1, Some(("s", &more))).unwrap().laps, 2);
        // ...though the same lap number of another session is,
        assert_eq!(gearing(&[&a, &b], 1, Some(("t", &more))).unwrap().laps, 3);
        // and so is another lap of the same session.
        let mut c = trace(&b).unwrap();
        c.lap = 7;
        assert_eq!(gearing(&[&a, &b], 1, Some(("s", &[c]))).unwrap().laps, 3);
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
