//! Corners of the laps on show: the stops and exits of each, the plots
//! of their pedals, and the line, put together for the views.

use super::*;

/// The pedal and the deceleration of each lap through a stop, against the
/// time since its own brake point: one shape over another.
#[derive(Debug, Clone, PartialEq)]
pub struct BrakePlot {
    /// Seconds from the brake point, every [`PLOT_DT`].
    pub grid: Vec<f64>,
    pub brake: Vec<Vec<f64>>,
    pub decel: Vec<Vec<f64>>,
    /// The same over the metres of the track, where the laps line up by
    /// place (as i2 overlays them) and not by their own brake point.
    pub along: Option<Box<BrakePlot>>,
}

/// Metres drawn before a stop's or an exit's own stretch on the track.
pub const ALONG_BEFORE_M: f64 = 30.0;

/// The earliest of the laps' points (a brake point, a pickup), else
/// `or`: the metres before it are of nothing to compare.
pub(crate) fn earliest(at: impl Iterator<Item = Option<f64>>, or: f64) -> f64 {
    at.flatten().reduce(f64::min).unwrap_or(or)
}

/// A channel of a plot and how its values are turned to be drawn.
pub type Read = (&'static str, fn(f64) -> f64);

/// Each lap's `key` over the metres `from`..`to` of `o` (with
/// [`ALONG_BEFORE_M`] before), changed by `f`; the grid in metres.
pub fn along(o: &Overlay, (from, to): (f64, f64), keys: [Read; 2]) -> BrakePlot {
    let at: Vec<usize> = (0..o.grid.len())
        .filter(|&i| o.grid[i] >= from - ALONG_BEFORE_M && o.grid[i] <= to)
        .collect();
    let read = |(key, f): Read| -> Vec<Vec<f64>> {
        o.laps
            .iter()
            .map(|l| {
                at.iter()
                    .map(|&i| l.channels.get(key).map_or(f64::NAN, |v| f(v[i])))
                    .collect()
            })
            .collect()
    };
    BrakePlot {
        grid: at.iter().map(|&i| o.grid[i]).collect(),
        brake: read(keys[0]),
        decel: read(keys[1]),
        along: None,
    }
}

/// Seconds between two points of a brake plot.
pub const PLOT_DT: f64 = 0.02;
/// Seconds drawn before the brake point.
pub const PLOT_BEFORE: f64 = 0.3;

/// The stops and the exits of laps, and their plots: the exit plot holds
/// the throttle where the brake plot holds the pedal, and the speed where
/// it holds the deceleration. With them, how the car turns in each.
#[derive(Debug, Clone, Default)]
pub struct Corners {
    pub stops: Vec<(vr_lab::brake::Zone, BrakePlot)>,
    pub exits: Vec<(vr_lab::exit::Exit, BrakePlot)>,
    pub balance: Option<vr_lab::balance::Balance>,
    pub lines: Vec<vr_lab::line::CornerLine>,
}

/// The stops and the exits of laps, the first lap the reference.
pub fn corners(data: &[&LapData], segments: &[vr_lab::Segment]) -> Corners {
    let laps: Vec<LapData> = data
        .iter()
        .map(|d| {
            let mut l = d.clone_without_channels();
            for (c, v) in &d.channels {
                if vr_lab::brake::reads(c) {
                    l.channels.insert(c.clone(), v.clone());
                }
            }
            l.x.clone_from(&d.x);
            l.y.clone_from(&d.y);
            vr_lab::line::with_line(l)
        })
        .collect();
    let o = compare::overlay(&laps, 1.0);
    let zones = vr_lab::brake::zones(&o, segments, 0);
    let exits = vr_lab::exit::exits(&o, &zones, 0)
        .into_iter()
        .map(|e| {
            let plot = exit_plot(&o, &e);
            (e, plot)
        })
        .collect();
    let balance = vr_lab::balance::balance(&o, &zones, 0);
    let lines = vr_lab::line::lines(&o, &zones, 0);
    let stops = zones
        .into_iter()
        .map(|z| {
            let plot = brake_plot(&o, &z);
            (z, plot)
        })
        .collect();
    Corners {
        stops,
        exits,
        balance,
        lines,
    }
}

/// The plot of an exit: from [`PLOT_BEFORE`] ahead of each lap's throttle
/// going back on to a second past the longest to full; the throttle and
/// the speed.
pub fn exit_plot(o: &Overlay, e: &vr_lab::exit::Exit) -> BrakePlot {
    let after = e
        .laps
        .iter()
        .filter_map(|l| l.shape.as_ref()?.to_full_s)
        .fold(0.0, f64::max)
        + 1.0;
    let n = ((PLOT_BEFORE + after) / PLOT_DT).round() as usize + 1;
    let grid = (0..n).map(|i| i as f64 * PLOT_DT - PLOT_BEFORE).collect();
    let mut throttle = Vec::new();
    let mut speed = Vec::new();
    for (l, lap) in o.laps.iter().zip(&e.laps) {
        let read = |key: &str| {
            lap.shape
                .as_ref()
                .and_then(|s| {
                    vr_lab::brake::pedal_by_time(
                        l,
                        s.pickup_m,
                        &o.grid,
                        key,
                        (PLOT_BEFORE, after, PLOT_DT),
                    )
                })
                .unwrap_or_else(|| vec![f64::NAN; n])
        };
        throttle.push(read("throttle_pct"));
        speed.push(read("speed_kmh"));
    }
    BrakePlot {
        grid,
        brake: throttle,
        decel: speed,
        along: Some(Box::new(along(
            o,
            (
                earliest(
                    e.laps.iter().map(|l| Some(l.shape.as_ref()?.pickup_m)),
                    e.from_m,
                ),
                e.to_m,
            ),
            [("throttle_pct", |v| v), ("speed_kmh", |v| v)],
        ))),
    }
}

/// The stop for `corner`, else the one in the corner the first lap
/// compared loses most in (the first of equals; the reference's first
/// alone).
pub fn pick_stop(
    stops: &[(vr_lab::brake::Zone, BrakePlot)],
    rows: &[SegmentRow],
    corner: Option<&str>,
) -> Option<usize> {
    if let Some(i) = corner.and_then(|c| stops.iter().position(|(z, _)| z.corner == c)) {
        return Some(i);
    }
    let loss = |i: usize| corner_loss(rows, &stops[i].0.corner).unwrap_or(0.0);
    (0..stops.len()).max_by(|&a, &b| loss(a).total_cmp(&loss(b)).then(b.cmp(&a)))
}

/// The exit after a stop: the one that starts where it ends.
pub fn exit_of<'a>(
    z: &vr_lab::brake::Zone,
    exits: &'a [(vr_lab::exit::Exit, BrakePlot)],
) -> Option<&'a (vr_lab::exit::Exit, BrakePlot)> {
    exits
        .iter()
        .find(|(e, _)| e.corner == z.corner && e.from_m == z.to_m)
}

/// The line through the corner of a stop.
pub fn line_of<'a>(
    z: &vr_lab::brake::Zone,
    lines: &'a [vr_lab::line::CornerLine],
) -> Option<&'a vr_lab::line::CornerLine> {
    lines.iter().find(|c| c.corner == z.corner)
}

/// What the first lap compared loses in a named corner: the same
/// stretch, and so the same number, as the graphs and the board give it.
/// None where only the reference is shown or the corner has no stretch.
pub fn corner_loss(rows: &[SegmentRow], corner: &str) -> Option<f64> {
    rows.iter()
        .find(|r| r.segment.name == corner)
        .and_then(|r| r.laps.get(1))
        .map(|l| l.delta_s)
}

/// The corner's stretch, its slowest point and what the first lap
/// compared lost over all of it: the number the list and the graphs give;
/// the stop and the exit below are parts of it.
pub fn corner_head(z: &vr_lab::brake::Zone, rows: &[SegmentRow], names: &[String]) -> String {
    let kmh = |k: Option<f64>| k.map_or("--".into(), |k| format!("{k:.0} km/h"));
    let Some(r) = rows.iter().find(|r| r.segment.name == z.corner) else {
        return format!("{:.0}〜{:.0} m · 最低 {}", z.from_m, z.to_m, kmh(z.min_kmh));
    };
    // The slowest point of the whole stretch, as the graphs list it; the
    // stop's own where the stretch was read without the speed.
    let slowest = kmh(r.laps.first().and_then(|l| l.min_kmh).or(z.min_kmh));
    let lost = match (names.get(1), corner_loss(rows, &z.corner)) {
        (Some(n), Some(d)) => format!(" · {n} {}", signed(d)),
        _ => String::new(),
    };
    format!(
        "{:.0}〜{:.0} m · 最低 {slowest}{lost}",
        r.segment.from_m, r.segment.to_m
    )
}

/// The plot of a stop: from [`PLOT_BEFORE`] ahead of each lap's brake
/// point to half a second past the longest press. Laps with no press there
/// are NaN.
pub fn brake_plot(o: &Overlay, z: &vr_lab::brake::Zone) -> BrakePlot {
    let after = z
        .laps
        .iter()
        .filter_map(|l| l.shape.as_ref())
        .map(|s| s.to_peak_s + s.hold_s + s.release_s)
        .fold(0.0, f64::max)
        + 0.5;
    let n = ((PLOT_BEFORE + after) / PLOT_DT).round() as usize + 1;
    let grid = (0..n).map(|i| i as f64 * PLOT_DT - PLOT_BEFORE).collect();
    let mut brake = Vec::new();
    let mut decel = Vec::new();
    for (l, lap) in o.laps.iter().zip(&z.laps) {
        let read = |key: &str| {
            lap.shape
                .as_ref()
                .and_then(|s| {
                    vr_lab::brake::pedal_by_time(
                        l,
                        s.onset_m,
                        &o.grid,
                        key,
                        (PLOT_BEFORE, after, PLOT_DT),
                    )
                })
                .unwrap_or_else(|| vec![f64::NAN; n])
        };
        brake.push(read("brake_pct"));
        decel.push(read("long_g").into_iter().map(|g| -g).collect());
    }
    BrakePlot {
        grid,
        brake,
        decel,
        along: Some(Box::new(along(
            o,
            (
                earliest(
                    z.laps.iter().map(|l| Some(l.shape.as_ref()?.onset_m)),
                    z.from_m,
                ),
                z.to_m,
            ),
            [("brake_pct", |v| v), ("long_g", |g| -g)],
        ))),
    }
}
