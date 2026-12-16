//! Numbers of a lap that a race engineer reads off a channel: its spread,
//! how often it sat in each band (damper speeds, tyre temperatures), two
//! channels against each other (G-G, speed against steering), and how the
//! driver used the pedals.

use serde::Serialize;

use crate::lap::LapData;

/// A pedal counts as pressed from here, in percent. Below it is the
/// deadband of the pedal and a foot resting on it. Every screen and report
/// counts with these, so the same lap reads the same everywhere.
pub const PEDAL_ON_PCT: f64 = 5.0;
/// The throttle counts as flat out from here, in percent.
pub const FULL_THROTTLE_PCT: f64 = 95.0;

/// The spread of a channel over a lap, NaN left out.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stats {
    pub count: usize,
    pub min: f64,
    pub max: f64,
    pub mean: f64,
    /// 5 %, 50 % and 95 % of the values are below these.
    pub p05: f64,
    pub p50: f64,
    pub p95: f64,
}

/// The mean of `v`; none of none.
pub fn mean(v: impl IntoIterator<Item = f64>) -> Option<f64> {
    let (n, sum) = v
        .into_iter()
        .fold((0usize, 0.0), |(n, s), x| (n + 1, s + x));
    (n > 0).then(|| sum / n as f64)
}

/// The middle value of `v`, NaN left out; between the two middle ones of
/// an even count. None of none.
pub fn median(v: impl IntoIterator<Item = f64>) -> Option<f64> {
    let mut v: Vec<f64> = v.into_iter().filter(|x| x.is_finite()).collect();
    v.sort_by(f64::total_cmp);
    let n = v.len();
    (n > 0).then(|| (v[(n - 1) / 2] + v[n / 2]) / 2.0)
}

/// The value a share `p` of the way up sorted `v`, between neighbours.
pub fn quantile(v: &[f64], p: f64) -> f64 {
    let pos = p * (v.len() - 1) as f64;
    let i = pos.floor() as usize;
    let next = v[(i + 1).min(v.len() - 1)];
    v[i] + (next - v[i]) * (pos - i as f64)
}

/// The sample standard deviation of `v` about `mean` (over n − 1); none
/// under two values.
pub fn sample_sd(v: &[f64], mean: f64) -> Option<f64> {
    let n = v.len();
    (n >= 2).then(|| (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1) as f64).sqrt())
}

/// The spread of `values`; none when no value is known.
pub fn stats(values: &[f64]) -> Option<Stats> {
    let mut v: Vec<f64> = values.iter().copied().filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let at = |p: f64| quantile(&v, p);
    Some(Stats {
        count: v.len(),
        min: v[0],
        max: v[v.len() - 1],
        mean: v.iter().sum::<f64>() / v.len() as f64,
        p05: at(0.05),
        p50: at(0.5),
        p95: at(0.95),
    })
}

/// A channel over a stretch of the lap.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Span {
    pub min: f64,
    pub max: f64,
    /// Weighted by the time spent at each row: the slow part of a corner
    /// counts for the time the car is there, not for its metres.
    pub mean: f64,
}

/// The spread of `values` over rows at `time`; each row stands until the
/// next one. None when no value is known. Without time passing, the plain
/// mean.
pub fn span(time: &[f64], values: &[f64]) -> Option<Span> {
    let known: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    let min = known.iter().copied().reduce(f64::min)?;
    let max = known.iter().copied().fold(min, f64::max);
    let (mut sum, mut total) = (0.0, 0.0);
    for (i, v) in values.iter().enumerate() {
        let Some(dt) = crate::lap::row_seconds(time, i) else {
            continue;
        };
        if v.is_finite() {
            sum += v * dt;
            total += dt;
        }
    }
    let mean = if total > 0.0 {
        sum / total
    } else {
        known.iter().sum::<f64>() / known.len() as f64
    };
    Some(Span { min, max, mean })
}

/// [`span`] for a value whose sign is a side ([`crate::channels::sided`]):
/// where it swings both ways, the mean of its size, as a signed mean of a
/// left and a right turn is about nothing.
pub fn size_span(time: &[f64], values: &[f64]) -> Option<Span> {
    let s = span(time, values)?;
    // Both sides reached: the ends of opposite signs.
    if s.min * s.max < 0.0 {
        let sizes: Vec<f64> = values.iter().map(|v| v.abs()).collect();
        return Some(Span {
            mean: span(time, &sizes)?.mean,
            ..s
        });
    }
    Some(s)
}

/// One band of a histogram: `[from, to)`, the last one closed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Bin {
    pub from: f64,
    pub to: f64,
    pub count: usize,
    /// Of all the values counted.
    pub share: f64,
}

/// How many values fall in each of `bins` equal bands from `lo` to `hi`
/// (from the smallest to the largest value when not given). Values outside
/// are left out.
pub fn histogram(values: &[f64], bins: usize, range: Option<(f64, f64)>) -> Vec<Bin> {
    let known: Vec<f64> = values.iter().copied().filter(|x| x.is_finite()).collect();
    let Some((lo, hi)) = range.or_else(|| {
        let s = stats(&known)?;
        Some((s.min, s.max))
    }) else {
        return Vec::new();
    };
    if bins == 0 || hi <= lo {
        return Vec::new();
    }
    let width = (hi - lo) / bins as f64;
    let mut count = vec![0usize; bins];
    for x in &known {
        if *x < lo || *x > hi {
            continue;
        }
        let i = (((x - lo) / width) as usize).min(bins - 1);
        count[i] += 1;
    }
    let total: usize = count.iter().sum();
    count
        .into_iter()
        .enumerate()
        .map(|(i, n)| Bin {
            from: lo + width * i as f64,
            to: lo + width * (i + 1) as f64,
            count: n,
            share: if total == 0 {
                0.0
            } else {
                n as f64 / total as f64
            },
        })
        .collect()
}

/// Two channels of a lap row by row, rows where either is unknown left
/// out; at most `max` points, taken evenly.
pub fn scatter(lap: &LapData, x: &str, y: &str, max: usize) -> Vec<(f64, f64)> {
    let (Some(xs), Some(ys)) = (lap.channel(x), lap.channel(y)) else {
        return Vec::new();
    };
    let all: Vec<(f64, f64)> = xs
        .iter()
        .zip(ys)
        .filter(|(a, b)| a.is_finite() && b.is_finite())
        .map(|(a, b)| (*a, *b))
        .collect();
    if max == 0 || all.len() <= max {
        return all;
    }
    (0..max).map(|i| all[i * all.len() / max]).collect()
}

/// How the pedals were used over a lap, by time.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pedals {
    /// Throttle at [`FULL_THROTTLE_PCT`] or more.
    pub full_throttle: f64,
    /// Brake at [`PEDAL_ON_PCT`] or more.
    pub braking: f64,
    /// Neither pedal: rolling.
    pub coasting: f64,
    /// Both pedals at once.
    pub overlap: f64,
    pub gear_changes: usize,
}

/// Shares of the lap's time; none without throttle and brake.
pub fn pedals(lap: &LapData) -> Option<Pedals> {
    let (t, b) = (lap.channel("throttle_pct")?, lap.channel("brake_pct")?);
    let n = lap.time.len().min(t.len()).min(b.len());
    if n < 2 {
        return None;
    }
    let (mut full, mut braking, mut coasting, mut overlap, mut total) = (0.0, 0.0, 0.0, 0.0, 0.0);
    // Each row holds until the next time; the last time has no next.
    for i in 0..n {
        let Some(dt) = crate::lap::row_seconds(&lap.time, i) else {
            continue;
        };
        if t[i].is_nan() || b[i].is_nan() {
            continue;
        }
        total += dt;
        let (on, brake) = (t[i] >= PEDAL_ON_PCT, b[i] >= PEDAL_ON_PCT);
        if t[i] >= FULL_THROTTLE_PCT {
            full += dt;
        }
        if brake {
            braking += dt;
        }
        if !on && !brake {
            coasting += dt;
        }
        if on && brake {
            overlap += dt;
        }
    }
    if total <= 0.0 {
        return None;
    }
    let gear_changes = lap.channel("gear").map_or(0, |g| {
        g.windows(2)
            .filter(|w| w[0].is_finite() && w[1].is_finite() && w[0] != w[1])
            .count()
    });
    Some(Pedals {
        full_throttle: full / total,
        braking: braking / total,
        coasting: coasting / total,
        overlap: overlap / total,
        gear_changes,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_middle_value() {
        assert_eq!(median(vec![5.0, 1.0, 4.0, 2.0, 3.0]), Some(3.0));
        assert_eq!(median(vec![3.0, f64::NAN, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(vec![4.0, 1.0]), Some(2.5));
        assert_eq!(median(vec![]), None);
    }

    #[test]
    fn a_mean_a_quantile_and_a_sample_sd() {
        assert_eq!(mean([1.0, 2.0, 6.0]), Some(3.0));
        assert_eq!(mean([]), None);
        let v = [1.0, 2.0, 4.0, 8.0, 9.0];
        assert_eq!((quantile(&v, 0.0), quantile(&v, 0.25)), (1.0, 2.0));
        assert_eq!((quantile(&v, 0.375), quantile(&v, 1.0)), (3.0, 9.0));
        // Over n − 1: 1, 2, 3 about 2 is 1.
        assert_eq!(sample_sd(&[1.0, 2.0, 3.0], 2.0), Some(1.0));
        assert_eq!(sample_sd(&[1.0], 1.0), None);
        assert_eq!(quantile(&[1.0, 2.0, 3.0, 5.0, 9.0], 0.75), 5.0);
        assert_eq!(quantile(&[0.0, 10.0], 0.25), 2.5);
        assert_eq!(quantile(&[4.0], 0.75), 4.0);
    }

    #[test]
    fn a_value_that_swings_both_ways_is_averaged_by_its_size() {
        let time = [0.0, 1.0, 2.0, 3.0];
        let s = size_span(&time, &[-2.0, 2.0, -2.0, 2.0]).unwrap();
        assert_eq!((s.min, s.max, s.mean), (-2.0, 2.0, 2.0));
        // One way only, or touching zero: the plain mean.
        let s = size_span(&time, &[0.0, 2.0, 4.0, 4.0]).unwrap();
        assert_eq!(s.mean, 2.0);
        let s = size_span(&time, &[-4.0, -2.0, 0.0, 0.0]).unwrap();
        assert_eq!(s.mean, -2.0);
        assert_eq!(size_span(&time, &[f64::NAN; 4]), None);
    }

    use std::collections::BTreeMap;

    use super::*;
    use crate::lap::Source;

    #[test]
    fn the_spread_of_a_channel_leaves_unknown_values_out() {
        let v: Vec<f64> = (0..=100).map(f64::from).chain([f64::NAN]).collect();
        let s = stats(&v).unwrap();
        assert_eq!((s.count, s.min, s.max, s.mean), (101, 0.0, 100.0, 50.0));
        assert_eq!((s.p05, s.p50, s.p95), (5.0, 50.0, 95.0));
        assert_eq!(stats(&[1.0, 2.0]).unwrap().p50, 1.5);
        let p95 = stats(&[0.0, 10.0, 20.0]).unwrap().p95;
        assert!((p95 - 19.0).abs() < 1e-9, "between the top two: {p95}");
        assert!(stats(&[f64::NAN]).is_none());
    }

    #[test]
    fn a_histogram_counts_each_band_and_the_top_edge_in_the_last() {
        let h = histogram(
            &[0.0, 0.5, 1.0, 1.5, 2.0, 9.0, f64::NAN],
            2,
            Some((0.0, 2.0)),
        );
        assert_eq!(h.len(), 2);
        assert_eq!((h[0].from, h[0].to, h[0].count), (0.0, 1.0, 2));
        assert_eq!((h[1].from, h[1].to, h[1].count), (1.0, 2.0, 3));
        assert_eq!(h[1].share, 0.6);
        let auto = histogram(&[1.0, 3.0], 4, None);
        assert_eq!((auto[0].from, auto[3].to), (1.0, 3.0));
        assert!(histogram(&[1.0, 1.0], 4, None).is_empty());
        assert!(histogram(&[], 4, None).is_empty());
    }

    fn lap() -> LapData {
        LapData {
            session: "s".into(),
            lap: 1,
            time_s: Some(4.0),
            length_m: 4.0,
            source: Source::Lake,
            distance: vec![0.0, 1.0, 2.0, 3.0, 4.0],
            time: vec![0.0, 1.0, 2.0, 3.0, 4.0],
            channels: BTreeMap::from([
                ("throttle_pct".into(), vec![100.0, 50.0, 0.0, 10.0, 100.0]),
                ("brake_pct".into(), vec![0.0, 0.0, 0.0, 80.0, 0.0]),
                ("gear".into(), vec![4.0, 4.0, 3.0, 3.0, 3.0]),
                ("lat_g".into(), vec![0.0, f64::NAN, 1.0, 2.0, 0.5]),
            ]),
            x: Vec::new(),
            y: Vec::new(),
        }
    }

    #[test]
    fn pedals_are_shares_of_the_time() {
        let p = pedals(&lap()).unwrap();
        assert_eq!(p.full_throttle, 0.25);
        assert_eq!(p.braking, 0.25);
        assert_eq!(p.coasting, 0.25);
        assert_eq!(p.overlap, 0.25);
        assert_eq!(p.gear_changes, 1);
        let mut none = lap();
        none.channels.remove("brake_pct");
        assert!(pedals(&none).is_none());
    }

    #[test]
    fn pedals_skip_unknown_rows_and_time_going_back() {
        let mut l = lap();
        l.time = vec![0.0, 1.0, 2.0, 3.0, 2.5, 4.0];
        l.distance = l.time.clone();
        l.channels = BTreeMap::from([
            // On the edge of both pedals; unknown throttle; unknown brake;
            // time going back; rolling for 1.5 s.
            (
                "throttle_pct".into(),
                vec![5.0, f64::NAN, 50.0, 95.0, 0.0, 0.0],
            ),
            ("brake_pct".into(), vec![50.0, 0.0, f64::NAN, 0.0, 4.9, 0.0]),
        ]);
        let p = pedals(&l).unwrap();
        assert_eq!(
            (
                p.full_throttle,
                p.braking,
                p.overlap,
                p.coasting,
                p.gear_changes
            ),
            (0.0, 0.4, 0.4, 0.6, 0)
        );
        // Just under each line counts as off.
        l.channels
            .insert("throttle_pct".into(), vec![4.9, 0.0, 94.9, 0.0, 0.0, 0.0]);
        l.channels
            .insert("brake_pct".into(), vec![4.9, 0.0, 0.0, 0.0, 0.0, 0.0]);
        let p = pedals(&l).unwrap();
        assert_eq!(
            (p.full_throttle, p.braking, p.coasting),
            (0.0, 0.0, 3.5 / 4.5)
        );
        // Pedals cut short: their last row still holds until the next time.
        l.time = vec![0.0, 1.0, 3.0];
        l.channels.insert("throttle_pct".into(), vec![100.0, 0.0]);
        l.channels.insert("brake_pct".into(), vec![0.0, 0.0]);
        let p = pedals(&l).unwrap();
        assert_eq!((p.full_throttle, p.coasting), (1.0 / 3.0, 2.0 / 3.0));
        let mut two = lap();
        two.time.truncate(2);
        assert_eq!(pedals(&two).unwrap().full_throttle, 1.0);
        let mut empty = lap();
        empty.time.clear();
        assert!(pedals(&empty).is_none());
    }

    #[test]
    fn a_span_weights_each_row_by_the_time_until_the_next() {
        // 1 s at 10, 3 s at 20; the last row stands for no time.
        let s = span(&[0.0, 1.0, 4.0], &[10.0, 20.0, 90.0]).unwrap();
        assert_eq!((s.min, s.max, s.mean), (10.0, 90.0, 17.5));
        // Unknown values and time going back or standing are left out.
        let s = span(&[0.0, 1.0, 1.0, 0.5, 2.0], &[f64::NAN, 4.0, 8.0, 6.0, 1.0]).unwrap();
        assert_eq!((s.min, s.max, s.mean), (1.0, 8.0, 6.0));
        // No time passing: the plain mean.
        let s = span(&[3.0, 3.0], &[2.0, 4.0]).unwrap();
        assert_eq!(s.mean, 3.0);
        let s = span(&[], &[2.0, 4.0]).unwrap();
        assert_eq!(s.mean, 3.0);
        assert!(span(&[0.0, 1.0], &[f64::NAN, f64::NAN]).is_none());
        assert!(span(&[0.0, 1.0], &[]).is_none());
    }

    #[test]
    fn a_histogram_leaves_values_past_the_top_out_and_bands_start_at_the_bottom() {
        let h = histogram(&[0.0, 2.0, 9.0, 9.5], 2, Some((0.0, 2.0)));
        assert_eq!((h[0].count, h[1].count), (1, 1));
        let h = histogram(&[11.0, 16.0, 19.0], 2, Some((10.0, 20.0)));
        assert_eq!((h[0].count, h[1].count), (1, 2));
    }

    #[test]
    fn a_scatter_pairs_known_values_and_thins_them_evenly() {
        let l = lap();
        assert_eq!(
            scatter(&l, "throttle_pct", "lat_g", 0),
            [(100.0, 0.0), (0.0, 1.0), (10.0, 2.0), (100.0, 0.5)]
        );
        assert_eq!(scatter(&l, "time", "lat_g", 2), [(0.0, 0.0), (3.0, 2.0)]);
        assert!(scatter(&l, "nope", "lat_g", 0).is_empty());
    }
}
