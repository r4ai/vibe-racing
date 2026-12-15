//! Laps side by side on one distance: each channel at the same places, the
//! time each lap gained or lost against a reference, and where.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::lap::LapData;
use crate::stats;

/// Laps on one grid of distances.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Overlay {
    /// Metres from the line.
    pub grid: Vec<f64>,
    pub laps: Vec<Aligned>,
}

/// One lap at the distances of the grid.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Aligned {
    pub session: String,
    pub lap: i32,
    pub time_s: Option<f64>,
    /// Seconds since the line at each distance.
    pub time: Vec<f64>,
    pub channels: BTreeMap<String, Vec<f64>>,
}

/// Metres between two rows of a grid: 1 for a grid of one row.
pub fn step(grid: &[f64]) -> f64 {
    match grid {
        [a, b, ..] => b - a,
        _ => 1.0,
    }
}

/// The row of a grid nearest `m` metres, within the grid.
pub fn row_at(grid: &[f64], m: f64) -> usize {
    let Some(&first) = grid.first() else {
        return 0;
    };
    let last = (grid.len() - 1) as f64;
    ((m - first) / step(grid)).round().clamp(0.0, last) as usize
}

/// Channels that hold a step, not a slope, between two rows.
pub fn stepped(key: &str) -> bool {
    matches!(key, "gear") || key.ends_with("_active") || key.starts_with("pit_")
}

/// The value at `d` between the rows around it.
pub(crate) fn at(xs: &[f64], ys: &[f64], d: f64, step: bool, from: &mut usize) -> f64 {
    let n = xs.len();
    if n == 0 {
        return f64::NAN;
    }
    // Past every row at or before `d` (the rows rise).
    if let Some(rest) = xs.get(*from + 1..) {
        *from += rest.partition_point(|x| *x <= d);
    }
    let i = *from;
    if d <= xs[0] {
        return ys[0];
    }
    if i + 1 >= n {
        return ys[n - 1];
    }
    let (x0, x1) = (xs[i], xs[i + 1]);
    if step || x1 <= x0 {
        return ys[i];
    }
    let f = (d - x0) / (x1 - x0);
    ys[i] + (ys[i + 1] - ys[i]) * f
}

/// A lap's values at each distance of `grid`.
pub fn resample(lap: &LapData, grid: &[f64]) -> Aligned {
    let line = |ys: &[f64], step: bool| -> Vec<f64> {
        let mut from = 0;
        grid.iter()
            .map(|&d| at(&lap.distance, ys, d, step, &mut from))
            .collect()
    };
    Aligned {
        session: lap.session.clone(),
        lap: lap.lap,
        time_s: lap.time_s,
        time: line(&lap.time, false),
        channels: lap
            .channels
            .iter()
            .map(|(k, v)| (k.clone(), line(v, stepped(k))))
            .collect(),
    }
}

/// Distances every `step_m` from the line to the end of the shortest lap.
pub fn grid(laps: &[LapData], step_m: f64) -> Vec<f64> {
    let end = laps
        .iter()
        .map(|l| l.distance.last().copied().unwrap_or(0.0))
        .fold(f64::INFINITY, f64::min);
    if !end.is_finite() || step_m <= 0.0 {
        return Vec::new();
    }
    let n = (end / step_m).floor() as usize;
    (0..=n).map(|i| i as f64 * step_m).collect()
}

/// Laps on a grid of `step_m`.
pub fn overlay(laps: &[LapData], step_m: f64) -> Overlay {
    let grid = grid(laps, step_m);
    Overlay {
        laps: laps.iter().map(|l| resample(l, &grid)).collect(),
        grid,
    }
}

/// How much later `lap` is at each distance than `reference`: + is slower.
pub fn delta(reference: &Aligned, lap: &Aligned) -> Vec<f64> {
    lap.time
        .iter()
        .zip(&reference.time)
        .map(|(t, r)| t - r)
        .collect()
}

/// A stretch of the lap, by name.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Segment {
    pub name: String,
    /// Metres from the line.
    pub from_m: f64,
    pub to_m: f64,
}

/// The stretches of a lap: the named corners of the track and the straights
/// between them, or twenty equal parts on a track without names.
pub fn segments(track: Option<&str>, length_m: f64) -> Vec<Segment> {
    match track.and_then(|t| vr_engine::tracks::bends(t, length_m)) {
        Some(bends) => around(bends, length_m),
        None => {
            const PARTS: usize = 20;
            (0..PARTS)
                .map(|i| Segment {
                    name: format!("{}%", i * 100 / PARTS),
                    from_m: length_m * i as f64 / PARTS as f64,
                    to_m: length_m * (i + 1) as f64 / PARTS as f64,
                })
                .collect()
        }
    }
}

/// A straight shorter than this is no stretch of its own: the corner after
/// it starts where the one before ends, and the last corner runs to the
/// line. A few metres timed alone read as noise (0.1 s at full speed).
const MIN_STRAIGHT_M: f64 = 30.0;

/// The corner a straight of [`around`] leads into: `T2` of `T1→T2` or of
/// the first one, `T1 手前`. None for a corner.
pub fn straight_into(name: &str) -> Option<&str> {
    name.strip_suffix(" 手前")
        .or_else(|| name.split_once('→').map(|(_, to)| to))
}

/// The corners `bends` and the straights before them and after the last.
fn around(bends: &[vr_engine::tracks::Bend], length_m: f64) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::new();
    let mut at = 0.0;
    let mut before: Option<&str> = None;
    for b in bends {
        let (from, to) = (b.from * length_m, b.to * length_m);
        if from >= at + MIN_STRAIGHT_M {
            // Named by both ends: it holds the exit of the corner before
            // as much as the braking into this one.
            out.push(Segment {
                name: match before {
                    Some(p) => format!("{p}→{}", b.name),
                    None => format!("{} 手前", b.name),
                },
                from_m: at,
                to_m: from,
            });
            at = from;
        }
        out.push(Segment {
            name: b.name.to_string(),
            from_m: at,
            to_m: to,
        });
        at = to;
        before = Some(b.name);
    }
    if at <= length_m - MIN_STRAIGHT_M {
        out.push(Segment {
            name: "ホームストレート".into(),
            from_m: at,
            to_m: length_m,
        });
    } else if let Some(last) = out.last_mut() {
        last.to_m = length_m;
    }
    out
}

/// What one lap did in a stretch, against the reference.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SegmentLap {
    pub lap: i32,
    pub time_s: f64,
    /// + is slower than the reference.
    pub delta_s: f64,
    pub min_kmh: Option<f64>,
    pub exit_kmh: Option<f64>,
    /// Where the brake first went on in the stretch
    /// ([`stats::PEDAL_ON_PCT`] or more), metres from the line.
    pub brake_m: Option<f64>,
    /// Where the throttle was back at [`stats::FULL_THROTTLE_PCT`] after the
    /// slowest point.
    pub throttle_m: Option<f64>,
}

/// Each stretch: what each lap did in it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SegmentRow {
    pub segment: Segment,
    pub laps: Vec<SegmentLap>,
}

/// The time each lap of the overlay spent in each stretch, and its slowest
/// speed there, against the lap `reference` (an index into the laps).
pub fn by_segment(o: &Overlay, segs: &[Segment], reference: usize) -> Vec<SegmentRow> {
    let index = |m: f64| -> Option<usize> {
        if o.grid.is_empty() {
            return None;
        }
        let i = o.grid.partition_point(|g| *g < m);
        Some(i.min(o.grid.len() - 1))
    };
    segs.iter()
        .filter_map(|s| {
            let (a, b) = (index(s.from_m)?, index(s.to_m)?);
            (b > a).then_some((s, a, b))
        })
        .map(|(s, a, b)| {
            let spent = |l: &Aligned| l.time[b] - l.time[a];
            let reference = o.laps.get(reference).map(spent);
            SegmentRow {
                segment: s.clone(),
                laps: o
                    .laps
                    .iter()
                    .map(|l| {
                        let speed = l.channels.get("speed_kmh");
                        let slowest =
                            speed.and_then(|v| (a..=b).min_by(|&i, &j| v[i].total_cmp(&v[j])));
                        let first = |key: &str, from: usize, on: fn(f64) -> bool| {
                            let v = l.channels.get(key)?;
                            (from..=b).find(|&i| on(v[i])).map(|i| o.grid[i])
                        };
                        SegmentLap {
                            lap: l.lap,
                            time_s: spent(l),
                            delta_s: reference.map_or(0.0, |r| spent(l) - r),
                            min_kmh: speed.and_then(|v| {
                                v[a..=b]
                                    .iter()
                                    .copied()
                                    .filter(|x| x.is_finite())
                                    .reduce(f64::min)
                            }),
                            exit_kmh: speed.map(|v| v[b]),
                            // A press: on where the row before was off. A
                            // brake held from the stretch before is no
                            // brake point here.
                            brake_m: l.channels.get("brake_pct").and_then(|v| {
                                let on = |i: usize| v[i] >= stats::PEDAL_ON_PCT;
                                (a..=b)
                                    .find(|&i| on(i) && (i == 0 || !on(i - 1)))
                                    .map(|i| o.grid[i])
                            }),
                            throttle_m: slowest.and_then(|m| {
                                first("throttle_pct", m, |x| x >= stats::FULL_THROTTLE_PCT)
                            }),
                        }
                    })
                    .collect(),
            }
        })
        .collect()
}

/// One stretch over the run: each lap's time there over the quickest any of
/// them went through it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Loss {
    pub segment: Segment,
    /// In the order of the laps.
    pub laps: Vec<f64>,
    pub mean_s: f64,
    /// Standard deviation of the laps' times through it (n - 1), zero for
    /// one lap: a loss under it may be noise.
    pub spread_s: f64,
}

/// Where the time goes over many laps, the costliest stretch first. Each
/// stretch is against the quickest of the laps through it, so the means add
/// up to how far a lap is, on average, from the ideal lap of the run: a
/// stretch lost lap after lap stands out from one lost once.
pub fn losses(rows: &[SegmentRow]) -> Vec<Loss> {
    let mut out: Vec<Loss> = rows
        .iter()
        .filter(|r| !r.laps.is_empty())
        .map(|r| {
            let quickest = r
                .laps
                .iter()
                .map(|l| l.time_s)
                .fold(f64::INFINITY, f64::min);
            let laps: Vec<f64> = r.laps.iter().map(|l| l.time_s - quickest).collect();
            let n = laps.len() as f64;
            let mean_s = laps.iter().sum::<f64>() / n;
            let spread_s = if laps.len() < 2 {
                0.0
            } else {
                (laps.iter().map(|l| (l - mean_s).powi(2)).sum::<f64>() / (n - 1.0)).sqrt()
            };
            Loss {
                segment: r.segment.clone(),
                laps,
                mean_s,
                spread_s,
            }
        })
        .collect();
    out.sort_by(|a, b| b.mean_s.total_cmp(&a.mean_s));
    out
}

/// What lap `lap` of the overlay did over `[a, b]` metres: `time`, the
/// seconds through it, or a channel's `min`, `max` or `mean` (weighted by
/// time) there. None where the window holds no distance of the grid, the
/// channel is missing or `stat` is none of these.
pub fn over(
    o: &Overlay,
    lap: usize,
    (a, b): (f64, f64),
    stat: &str,
    channel: Option<&str>,
) -> Option<f64> {
    let l = o.laps.get(lap)?;
    let lo = o.grid.partition_point(|g| *g < a);
    let hi = o.grid.partition_point(|g| *g <= b);
    let time = l.time.get(lo..hi).filter(|t| !t.is_empty())?;
    if stat == "time" {
        return Some(time[time.len() - 1] - time[0]);
    }
    let values = l.channels.get(channel?)?.get(lo..hi)?;
    let s = stats::span(time, values)?;
    match stat {
        "min" => Some(s.min),
        "max" => Some(s.max),
        "mean" => Some(s.mean),
        _ => None,
    }
}

/// The stats [`over`] works out.
pub const STATS: [&str; 4] = ["time", "min", "max", "mean"];

/// How long each lap spent in each band of `channel` over `[a, b]`
/// metres, as a share of its time there. The bands split the range of
/// every lap's values there into `bins` equal parts; their edges come
/// first. None where no lap has a value of the channel in the window.
/// Unlike [`stats::histogram`], which counts rows, this weighs by time.
pub fn histogram(
    o: &Overlay,
    window: (f64, f64),
    channel: &str,
    bins: usize,
) -> Option<(Vec<f64>, Vec<Vec<f64>>)> {
    histogram_of(o, window, channel, bins, f64::NEG_INFINITY)
}

/// [`histogram`] of a pedal over the time it is pressed
/// ([`stats::PEDAL_ON_PCT`] or more): off it says nothing of how it was
/// pressed, and would fill the lowest band.
pub fn pedal_histogram(
    o: &Overlay,
    window: (f64, f64),
    channel: &str,
    bins: usize,
) -> Option<(Vec<f64>, Vec<Vec<f64>>)> {
    histogram_of(o, window, channel, bins, stats::PEDAL_ON_PCT)
}

fn histogram_of(
    o: &Overlay,
    (a, b): (f64, f64),
    channel: &str,
    bins: usize,
    least: f64,
) -> Option<(Vec<f64>, Vec<Vec<f64>>)> {
    let lo = o.grid.partition_point(|g| *g < a);
    let hi = o.grid.partition_point(|g| *g <= b);
    let rows = |l: &Aligned| -> Vec<(f64, f64)> {
        let Some(v) = l.channels.get(channel) else {
            return Vec::new();
        };
        (lo..hi.min(v.len()).min(l.time.len()))
            .filter(|i| v[*i].is_finite() && v[*i] >= least)
            .map(|i| {
                let dt = l
                    .time
                    .get(i + 1)
                    .filter(|_| i + 1 < hi)
                    .map_or(0.0, |t| t - l.time[i]);
                (v[i], dt.max(0.0))
            })
            .collect()
    };
    let all: Vec<Vec<(f64, f64)>> = o.laps.iter().map(rows).collect();
    let values = || all.iter().flatten().map(|(v, _)| *v);
    let min = values().reduce(f64::min)?;
    let max = values().fold(min, f64::max);
    // Round bands (0-20-40, not 0-19.6-39.2): the step is the round
    // number at or above an even split, from a whole step at or below the
    // least value; at most `bins` bands, one more where the floor moved.
    let asked = bins.max(1);
    let (min, width, bins) = match round_step((max - min) / asked as f64) {
        Some(w) => {
            let lo = (min / w).floor() * w;
            (lo, w, (((max - lo) / w).ceil() as usize).max(1))
        }
        None => (min, 0.0, asked),
    };
    let edges = (0..=bins).map(|k| min + width * k as f64).collect();
    let shares = all
        .iter()
        .map(|rows| {
            let mut spent = vec![0.0; bins];
            for (v, dt) in rows {
                // One value only: 0 / 0 is NaN, which falls in the first.
                let i = (((v - min) / width) as usize).min(bins - 1);
                spent[i] += dt;
            }
            let total: f64 = spent.iter().sum();
            if total > 0.0 {
                spent.iter_mut().for_each(|s| *s /= total);
            }
            spent
        })
        .collect();
    Some((edges, shares))
}

/// The round number (1, 2, 2.5 or 5 times a power of ten) at or above
/// `raw`; none for nothing to split.
pub fn round_step(raw: f64) -> Option<f64> {
    if !(raw > 0.0 && raw.is_finite()) {
        return None;
    }
    let p = 10f64.powf(raw.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .map(|k| k * p)
        .find(|s| *s >= raw * (1.0 - 1e-9))
}

/// The best of each stretch over the laps: the lap a driver could drive.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Ideal {
    pub time_s: f64,
    /// Each stretch: the lap that was fastest there.
    pub from: Vec<(String, i32)>,
}

pub fn ideal(rows: &[SegmentRow]) -> Option<Ideal> {
    let mut time = 0.0;
    let mut from = Vec::new();
    for r in rows {
        let best = r
            .laps
            .iter()
            .filter(|l| l.time_s.is_finite())
            .min_by(|a, b| a.time_s.total_cmp(&b.time_s))?;
        time += best.time_s;
        from.push((r.segment.name.clone(), best.lap));
    }
    Some(Ideal { time_s: time, from })
}

/// The laps of `o` as CSV, a row a point of the grid, for a spreadsheet
/// or another tool: the distance, then for each lap (named by `names`,
/// in order) its time from the line, its time behind the first lap and
/// each channel of `keys` any lap has. A value missing is left empty.
pub fn csv(o: &Overlay, names: &[String], keys: &[&str]) -> String {
    let keys: Vec<&str> = keys
        .iter()
        .copied()
        .filter(|k| o.laps.iter().any(|l| l.channels.contains_key(*k)))
        .collect();
    let field = |s: String| {
        if s.contains([',', '"', '\n']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s
        }
    };
    let value = |v: Option<f64>, places: usize| match v {
        Some(v) if v.is_finite() => {
            let t = format!("{v:.places$}");
            let t = if t.contains('.') {
                t.trim_end_matches('0').trim_end_matches('.').to_string()
            } else {
                t
            };
            if t == "-0" { "0".to_string() } else { t }
        }
        _ => String::new(),
    };
    let mut head = vec!["distance_m".to_string()];
    for (k, _) in o.laps.iter().enumerate() {
        let name = names
            .get(k)
            .cloned()
            .unwrap_or_else(|| format!("lap{}", k + 1));
        head.push(field(format!("{name} time_s")));
        head.push(field(format!("{name} delta_s")));
        for c in &keys {
            head.push(field(format!("{name} {c}")));
        }
    }
    let deltas: Vec<Vec<f64>> = match o.laps.first() {
        Some(first) => o.laps.iter().map(|l| delta(first, l)).collect(),
        None => Vec::new(),
    };
    let mut out = head.join(",");
    out.push('\n');
    for (i, m) in o.grid.iter().enumerate() {
        let mut row = vec![value(Some(*m), 2)];
        for (l, d) in o.laps.iter().zip(&deltas) {
            row.push(value(l.time.get(i).copied(), 3));
            row.push(value(d.get(i).copied(), 3));
            for c in &keys {
                row.push(value(l.channels.get(*c).and_then(|v| v.get(i).copied()), 4));
            }
        }
        out.push_str(&row.join(","));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_lost_lap_after_lap_comes_first() {
        let row = |name: &str, times: &[f64]| SegmentRow {
            segment: Segment {
                name: name.into(),
                from_m: 0.0,
                to_m: 1.0,
            },
            laps: times
                .iter()
                .enumerate()
                .map(|(k, t)| SegmentLap {
                    lap: k as i32 + 1,
                    time_s: *t,
                    delta_s: 0.0,
                    min_kmh: None,
                    exit_kmh: None,
                    brake_m: None,
                    throttle_m: None,
                })
                .collect(),
        };
        // T1 lost once, by a lot; T2 a little every lap but one.
        let got = losses(&[
            row("T1", &[10.0, 10.6, 10.0, 10.0]),
            row("T2", &[5.3, 5.2, 5.0, 5.2]),
            row("T3", &[]),
        ]);
        let names: Vec<&str> = got.iter().map(|l| l.segment.name.as_str()).collect();
        assert_eq!(names, ["T2", "T1"]);
        let near = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9);
        assert!(
            near(&got[0].laps, &[0.3, 0.2, 0.0, 0.2]),
            "{:?}",
            got[0].laps
        );
        assert!((got[0].mean_s - 0.175).abs() < 1e-9);
        assert!(near(&got[1].laps, &[0.0, 0.6, 0.0, 0.0]));
        assert!((got[1].mean_s - 0.15).abs() < 1e-9);
        // The spread of the times: 0.0475 / 3 and 0.27 / 3 squared off.
        assert!((got[0].spread_s - (0.0475_f64 / 3.0).sqrt()).abs() < 1e-9);
        assert!((got[1].spread_s - 0.3).abs() < 1e-9);
        let one = losses(&[row("T1", &[10.0])]);
        assert_eq!((one[0].mean_s, one[0].spread_s), (0.0, 0.0));
        // Two laps: 0.0 and 0.2 about their mean, over one.
        let two = losses(&[row("T1", &[10.0, 10.2])]);
        assert!((two[0].spread_s - 0.02_f64.sqrt()).abs() < 1e-9);
    }

    #[test]
    fn rows_of_a_grid_from_metres() {
        let grid = [100.0, 102.0, 104.0, 106.0];
        assert_eq!(step(&grid), 2.0);
        assert_eq!(step(&[5.0]), 1.0);
        assert_eq!(step(&[]), 1.0);
        assert_eq!(row_at(&grid, 102.0), 1);
        assert_eq!(row_at(&grid, 104.9), 2);
        assert_eq!(row_at(&grid, 105.0), 3, "half way rounds up");
        assert_eq!(row_at(&grid, 50.0), 0);
        assert_eq!(row_at(&grid, 500.0), 3);
        assert_eq!(row_at(&[], 5.0), 0);
    }

    #[test]
    fn steps_are_held_and_slopes_drawn_between_rows() {
        assert!(stepped("gear") && stepped("abs_active") && stepped("pit_limiter"));
        assert!(!stepped("speed_kmh") && !stepped("gear_ratio"));
        let xs = [0.0, 10.0, 10.0, 20.0];
        let ys = [0.0, 1.0, 5.0, 9.0];
        let mut from = 0;
        assert_eq!(at(&xs, &ys, -1.0, false, &mut from), 0.0);
        assert_eq!(at(&xs, &ys, 5.0, false, &mut from), 0.5);
        assert_eq!(from, 0);
        // A step holds the row before.
        let mut from = 0;
        assert_eq!(at(&xs, &ys, 5.0, true, &mut from), 0.0);
        // Two rows at one distance: the later one, held.
        let mut from = 0;
        assert_eq!(at(&xs, &ys, 10.0, false, &mut from), 5.0);
        assert_eq!(from, 2);
        assert_eq!(at(&xs, &ys, 15.0, false, &mut from), 7.0);
        assert_eq!(at(&xs, &ys, 25.0, false, &mut from), 9.0);
        assert_eq!(from, 3);
        let mut from = 0;
        assert_eq!(at(&xs[..3], &ys[..3], 10.0, false, &mut from), 5.0);
        assert!(at(&[], &[], 1.0, false, &mut 0).is_nan());
    }
    #[test]
    fn time_is_shared_out_by_band() {
        let lap = |n, v: Vec<f64>| Aligned {
            session: "s".into(),
            lap: n,
            time_s: None,
            time: vec![0.0, 1.0, 3.0, 4.0],
            channels: BTreeMap::from([("v".to_string(), v)]),
        };
        let o = Overlay {
            grid: vec![0.0, 10.0, 20.0, 30.0],
            laps: vec![
                lap(1, vec![0.0, 10.0, 10.0, 20.0]),
                lap(2, vec![20.0, 20.0, f64::NAN, 0.0]),
                Aligned {
                    channels: BTreeMap::new(),
                    ..lap(3, vec![])
                },
            ],
        };
        // 1 s at 0, 2 s and 1 s at 10; the last row has no time after it.
        let (edges, shares) = histogram(&o, (0.0, 30.0), "v", 2).unwrap();
        assert_eq!(edges, [0.0, 10.0, 20.0]);
        assert_eq!(shares[0], [0.25, 0.75]);
        assert_eq!(shares[1], [0.0, 1.0], "a gap holds no time");
        assert_eq!(shares[2], [0.0, 0.0], "no channel, no time");
        let (_, shares) = histogram(&o, (0.0, 30.0), "v", 4).unwrap();
        assert_eq!(shares[0], [0.25, 0.0, 0.75, 0.0]);
        // The time after the window's last row is not the window's.
        let (_, shares) = histogram(&o, (0.0, 20.0), "v", 2).unwrap();
        assert_eq!(shares[0][0] * 3.0, 1.0);
        // The window's last row stops the time.
        let (edges, shares) = histogram(&o, (10.0, 20.0), "v", 4).unwrap();
        assert_eq!(edges, [10.0, 12.5, 15.0, 17.5, 20.0]);
        assert_eq!(shares[0], [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(
            shares[1],
            [0.0, 0.0, 0.0, 1.0],
            "the top value in the top band"
        );
        // One value: the first band holds it all.
        let one = Overlay {
            grid: o.grid.clone(),
            laps: vec![o.laps[0].clone()],
        };
        // A pedal over the time it is pressed: the zeros left out.
        let (edges, shares) = pedal_histogram(&o, (0.0, 30.0), "v", 2).unwrap();
        assert_eq!(edges, [10.0, 15.0, 20.0]);
        assert_eq!(shares, [[1.0, 0.0], [0.0, 1.0], [0.0, 0.0]]);
        // Anything else keeps every value, below zero too.
        let mut below = o.clone();
        below.laps[0]
            .channels
            .insert("v".into(), vec![-10.0, 0.0, 10.0, 20.0]);
        assert_eq!(
            histogram(&below, (0.0, 30.0), "v", 2).unwrap().0,
            [-20.0, 0.0, 20.0]
        );
        let flat = histogram(&one, (10.0, 20.0), "v", 3).unwrap();
        assert_eq!(flat.0, [10.0, 10.0, 10.0, 10.0]);
        assert_eq!(flat.1[0], [1.0, 0.0, 0.0]);
        assert_eq!(histogram(&o, (0.0, 30.0), "w", 2), None);
        assert_eq!(histogram(&o, (0.0, 30.0), "v", 0).unwrap().0, [0.0, 20.0]);
        assert_eq!(
            histogram(&o, (0.0, 30.0), "v", 3).unwrap().0,
            [0.0, 10.0, 20.0]
        );
    }

    #[test]
    fn bands_are_round_numbers() {
        assert_eq!(round_step(19.6), Some(20.0));
        assert_eq!(round_step(20.0), Some(20.0));
        assert_eq!(round_step(2.1), Some(2.5));
        assert_eq!(round_step(0.3), Some(0.5));
        assert_eq!(round_step(6.0), Some(10.0));
        assert_eq!(round_step(1.0), Some(1.0));
        assert_eq!(round_step(0.0), None);
        assert_eq!(round_step(f64::NAN), None);
        // A pedal from 0 to 98 in five: 0-20 … 80-100.
        let o = Overlay {
            grid: vec![0.0, 1.0, 2.0],
            laps: vec![Aligned {
                session: "s".into(),
                lap: 1,
                time_s: None,
                time: vec![0.0, 1.0, 2.0],
                channels: BTreeMap::from([("b".to_string(), vec![0.0, 98.0, 3.0])]),
            }],
        };
        let (edges, _) = histogram(&o, (0.0, 2.0), "b", 5).unwrap();
        assert_eq!(edges, [0.0, 20.0, 40.0, 60.0, 80.0, 100.0]);
        // Counted from a whole step at or below the least value.
        let mut up = o.clone();
        up.laps[0]
            .channels
            .insert("b".into(), vec![15.0, 98.0, 30.0]);
        let (edges, _) = histogram(&up, (0.0, 2.0), "b", 5).unwrap();
        assert_eq!(edges, [0.0, 20.0, 40.0, 60.0, 80.0, 100.0]);
    }

    #[test]
    fn a_stretch_is_measured_from_its_first_to_its_last_distance() {
        let o = Overlay {
            grid: vec![0.0, 10.0, 20.0, 30.0],
            laps: vec![Aligned {
                session: "s".into(),
                lap: 1,
                time_s: Some(4.0),
                time: vec![0.0, 1.0, 3.0, 4.0],
                channels: BTreeMap::from([("v".to_string(), vec![100.0, 50.0, 80.0, 90.0])]),
            }],
        };
        let at = |w: (f64, f64), stat: &str, c: Option<&str>| over(&o, 0, w, stat, c);
        // Both ends are in.
        assert_eq!(at((10.0, 20.0), "time", None), Some(2.0));
        assert_eq!(at((5.0, 25.0), "time", None), Some(2.0));
        assert_eq!(at((10.0, 10.0), "time", None), Some(0.0));
        assert_eq!(at((11.0, 19.0), "time", None), None);
        assert_eq!(at((10.0, 30.0), "min", Some("v")), Some(50.0));
        assert_eq!(at((10.0, 30.0), "max", Some("v")), Some(90.0));
        // 50 for 2 s, 80 for 1 s.
        assert_eq!(at((10.0, 30.0), "mean", Some("v")), Some(60.0));
        assert_eq!(at((10.0, 30.0), "median", Some("v")), None);
        assert_eq!(at((10.0, 30.0), "min", Some("w")), None);
        assert_eq!(at((10.0, 30.0), "min", None), None);
        assert_eq!(over(&o, 1, (0.0, 30.0), "time", None), None);
    }

    use crate::lap::Source;

    /// A lap at a constant speed, except slower between 40 and 60 m.
    fn lap(n: i32, slow_kmh: f64) -> LapData {
        let mut distance = Vec::new();
        let mut time = Vec::new();
        let mut speed = Vec::new();
        let mut gear = Vec::new();
        let (mut d, mut t) = (0.0, 0.0);
        while d <= 100.0 {
            let kmh = if (40.0..60.0).contains(&d) {
                slow_kmh
            } else {
                72.0
            };
            distance.push(d);
            time.push(t);
            speed.push(kmh);
            gear.push(if d < 50.0 { 3.0 } else { 4.0 });
            d += 0.5;
            t += 0.5 / (kmh / 3.6);
        }
        LapData {
            session: "s".into(),
            lap: n,
            time_s: time.last().copied(),
            length_m: 100.0,
            source: Source::Lake,
            distance,
            time,
            channels: BTreeMap::from([
                ("speed_kmh".to_string(), speed),
                ("gear".to_string(), gear),
            ]),
            x: Vec::new(),
            y: Vec::new(),
        }
    }

    #[test]
    fn laps_are_put_on_one_distance_and_their_difference_grows_where_one_is_slower() {
        // 72 km/h is 20 m/s; 36 km/h is 10 m/s: 20 m take 2 s instead of 1.
        // A stretch of 5 m takes 0.5 s instead of 0.25.
        let o = overlay(&[lap(1, 72.0), lap(2, 36.0)], 10.0);
        assert_eq!(o.grid.len(), 11);
        assert_eq!(o.grid[4], 40.0);
        let d = delta(&o.laps[0], &o.laps[1]);
        assert!(d[4].abs() < 1e-9, "the same up to 40 m: {}", d[4]);
        assert!((d[6] - 1.0).abs() < 0.03, "a second lost by 60 m: {}", d[6]);
        assert!((d[10] - d[6]).abs() < 1e-9, "and no more after");
        // Gears step, speeds slope.
        assert_eq!(o.laps[0].channels["gear"][5], 4.0);
        let r = resample(&lap(1, 72.0), &[45.25]);
        assert_eq!(r.channels["gear"], [3.0]);
    }

    #[test]
    fn each_stretch_tells_who_lost_there_and_the_best_of_each_makes_the_ideal() {
        let o = overlay(&[lap(1, 72.0), lap(2, 36.0)], 1.0);
        let segs = segments(None, 100.0);
        assert_eq!(segs.len(), 20);
        assert_eq!((segs[8].name.as_str(), segs[8].from_m), ("40%", 40.0));
        let rows = by_segment(&o, &segs, 0);
        let slow = &rows[8];
        assert_eq!(slow.laps[0].delta_s, 0.0);
        assert!(
            (slow.laps[1].delta_s - 0.25).abs() < 0.02,
            "{:?}",
            slow.laps[1]
        );
        assert_eq!(slow.laps[1].min_kmh, Some(36.0));
        // No speed read in the stretch: none, not +inf.
        let mut blind = o.clone();
        let v = blind.laps[1].channels.get_mut("speed_kmh").unwrap();
        v.iter_mut().for_each(|x| *x = f64::NAN);
        assert_eq!(by_segment(&blind, &segs, 0)[8].laps[1].min_kmh, None);
        assert_eq!(
            (slow.laps[1].brake_m, slow.laps[1].throttle_m),
            (None, None)
        );
        // Held on from the stretch before, off, then pressed again at 43.
        let mut pressed = o.clone();
        let brake: Vec<f64> = (0..o.grid.len())
            .map(|i| {
                if (38..=41).contains(&i) || (43..=44).contains(&i) {
                    50.0
                } else {
                    0.0
                }
            })
            .collect();
        pressed.laps[1]
            .channels
            .insert("brake_pct".into(), brake.clone());
        assert_eq!(
            by_segment(&pressed, &segs, 0)[8].laps[1].brake_m,
            Some(43.0)
        );
        let mut held = pressed.clone();
        let only_held: Vec<f64> = (0..brake.len())
            .map(|i| if (38..=41).contains(&i) { 50.0 } else { 0.0 })
            .collect();
        held.laps[1].channels.insert("brake_pct".into(), only_held);
        assert_eq!(by_segment(&held, &segs, 0)[8].laps[1].brake_m, None);
        // On from the first row of the lap: a press there.
        let mut start = pressed;
        let from_start: Vec<f64> = (0..brake.len())
            .map(|i| if i < 3 { 50.0 } else { 0.0 })
            .collect();
        start.laps[1]
            .channels
            .insert("brake_pct".into(), from_start);
        assert_eq!(by_segment(&start, &segs, 0)[0].laps[1].brake_m, Some(0.0));
        assert!(rows[2].laps[1].delta_s.abs() < 1e-9);
        let best = ideal(&rows).unwrap();
        assert!((best.time_s - 5.0).abs() < 0.03, "{}", best.time_s);
        assert!(best.from.iter().all(|(_, l)| *l == 1 || *l == 2));
        assert_eq!(ideal(&[]).map(|i| i.time_s), Some(0.0));
    }

    #[test]
    fn named_corners_and_the_straights_between_them() {
        let s = segments(
            Some("Suzuka International Racing Course - Grand Prix"),
            5756.0,
        );
        assert_eq!(s[0].name, "1コーナー 手前");
        assert_eq!(s[1].name, "1コーナー");
        assert_eq!(s.last().unwrap().name, "ホームストレート");
        // A straight is known by the corner it leads into.
        assert_eq!(straight_into("1コーナー 手前"), Some("1コーナー"));
        assert_eq!(straight_into("T5→T6"), Some("T6"));
        assert_eq!(straight_into("T6"), None);
        assert_eq!(straight_into("ホームストレート"), None);
        assert!(s.windows(2).all(|w| (w[0].to_m - w[1].from_m).abs() < 1e-6));
    }

    #[test]
    fn a_straight_needs_its_length() {
        use vr_engine::tracks::Bend;
        // 1024 m: shares of 1/1024 are whole metres, exactly.
        let m = 1.0 / 1024.0;
        let bend = |name, from: f64, to: f64| Bend {
            name,
            from: from * m,
            to: to * m,
        };
        let bends = [
            bend("A", 100.0, 200.0),
            // A metre short of a straight after A, then exactly one.
            bend("B", 229.0, 300.0),
            bend("C", 330.0, 994.0),
        ];
        let names = |bends: &[Bend]| -> Vec<(String, f64, f64)> {
            around(bends, 1024.0)
                .into_iter()
                .map(|s| (s.name, s.from_m, s.to_m))
                .collect()
        };
        assert_eq!(
            names(&bends),
            [
                ("A 手前".to_string(), 0.0, 100.0),
                ("A".to_string(), 100.0, 200.0),
                ("B".to_string(), 200.0, 300.0),
                ("B→C".to_string(), 300.0, 330.0),
                ("C".to_string(), 330.0, 994.0),
                ("ホームストレート".to_string(), 994.0, 1024.0),
            ]
        );
        // 29 m to the line: the last corner runs to it.
        let short = [bend("A", 100.0, 200.0), bend("C", 330.0, 995.0)];
        assert_eq!(names(&short)[3], ("C".to_string(), 330.0, 1024.0));
    }

    #[test]
    fn values_between_rows_are_on_the_line_between_them() {
        let mut l = lap(1, 72.0);
        l.distance = vec![10.0, 20.0, 30.0];
        l.time = vec![1.0, 2.0, 3.0];
        l.channels = BTreeMap::from([("speed_kmh".to_string(), vec![5.0, 9.0, 1.0])]);
        let r = resample(&l, &[5.0, 15.0, 25.0, 40.0]);
        assert_eq!(r.channels["speed_kmh"], [5.0, 7.0, 5.0, 1.0]);
        assert_eq!(r.time, [1.0, 1.5, 2.5, 3.0]);
    }

    #[test]
    fn no_grid_without_a_step_or_laps() {
        assert!(grid(&[lap(1, 72.0)], 0.0).is_empty());
        assert!(grid(&[], 1.0).is_empty());
        assert_eq!(grid(&[lap(1, 72.0)], 25.0), [0.0, 25.0, 50.0, 75.0, 100.0]);
    }

    #[test]
    fn a_stretch_off_the_grid_is_left_out() {
        let o = overlay(&[lap(1, 72.0)], 1.0);
        let segs = [
            Segment {
                name: "in".into(),
                from_m: 0.0,
                to_m: 50.0,
            },
            Segment {
                name: "off".into(),
                from_m: 200.0,
                to_m: 300.0,
            },
        ];
        let rows = by_segment(&o, &segs, 0);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].segment.name, "in");
    }

    #[test]
    fn the_brake_counts_from_five_percent_and_the_throttle_from_ninety_five() {
        let mut l = lap(2, 36.0);
        let d = l.distance.clone();
        l.channels.insert(
            "brake_pct".into(),
            d.iter()
                .map(|m| if (30.0..45.0).contains(m) { 5.0 } else { 4.9 })
                .collect(),
        );
        l.channels.insert(
            "throttle_pct".into(),
            d.iter()
                .map(|m| if *m >= 60.0 { 95.0 } else { 94.9 })
                .collect(),
        );
        let o = overlay(&[l], 1.0);
        let seg = [Segment {
            name: "x".into(),
            from_m: 20.0,
            to_m: 80.0,
        }];
        let row = &by_segment(&o, &seg, 0)[0].laps[0];
        assert_eq!((row.brake_m, row.throttle_m), (Some(30.0), Some(60.0)));
    }

    #[test]
    fn laps_go_out_as_csv_a_row_a_point() {
        let lap = |time: Vec<f64>, speed: Option<Vec<f64>>| Aligned {
            session: "s".into(),
            lap: 1,
            time_s: None,
            time,
            channels: speed
                .map(|v| BTreeMap::from([("speed_kmh".to_string(), v)]))
                .unwrap_or_default(),
        };
        let o = Overlay {
            grid: vec![0.0, 10.0, 20.5],
            laps: vec![
                lap(vec![0.0, 0.5, 1.0], Some(vec![100.0, 101.25, f64::NAN])),
                // A hair below zero reads as zero.
                lap(vec![-0.00001, 0.625, 1.1], None),
            ],
        };
        let names = ["L3".to_string(), "a, \"b\"".to_string()];
        assert_eq!(
            csv(&o, &names, &["speed_kmh", "rpm"]),
            "distance_m,L3 time_s,L3 delta_s,L3 speed_kmh,\"a, \"\"b\"\" time_s\",\"a, \"\"b\"\" delta_s\",\"a, \"\"b\"\" speed_kmh\"\n\
             0,0,0,100,0,0,\n\
             10,0.5,0,101.25,0.625,0.125,\n\
             20.5,1,0,,1.1,0.1,\n"
        );
        // A lap past the names given is numbered.
        assert!(csv(&o, &[], &[]).starts_with("distance_m,lap1 time_s,lap1 delta_s,lap2 time_s,"));
        let none = Overlay {
            grid: vec![],
            laps: vec![],
        };
        assert_eq!(csv(&none, &[], &["x"]), "distance_m\n");
    }
}
