//! Where each lap puts the car through each corner against a reference:
//! where it turns in, where the tightest point (the apex) is, how tight it
//! gets, and how far inside or outside the reference's line it runs.
//!
//! Turn-in, apex and radius come from the path's curvature (yaw rate over
//! speed), which every game gives and which does not drift. The line
//! itself is integrated from speed and yaw ([`crate::lap::integrate`]):
//! it drifts over a lap, so each lap's line is laid on the reference's
//! around each corner (turned and moved to fit best) before the offsets
//! are read. An offset is then a difference of shape, not of where on the
//! track: a lap a metre wider all the way through reads as the same line.

use serde::Serialize;

use crate::brake::Zone;
use crate::compare::{Aligned, Overlay, row_at};

/// The channels of the line on the grid, put in by [`with_line`].
pub const X: &str = "line_x_m";
pub const Y: &str = "line_y_m";
/// The part of the peak curvature from which the car is turning.
pub const TURNING: f64 = 0.3;
/// The part of the peak curvature in which the car is at its tightest.
pub const TOP: f64 = 0.9;
/// Slower than this the curvature says little.
pub const MIN_KMH: f64 = 30.0;
/// Rows the curvature is averaged over, each side.
pub const SMOOTH_ROWS: usize = 3;
/// Metres the lines are drawn past the reference's exit.
pub const FIT_M: f64 = 50.0;
/// Differences under these are the same: metres along, metres across, a
/// share of the radius.
pub const SAME_M: f64 = 5.0;
/// The apex is less sharp than the turn-in: twice as far.
pub const SAME_APEX_M: f64 = 10.0;
pub const SAME_WIDE_M: f64 = 1.0;
/// Metres before the reference's turn-in the lines are laid on each
/// other over, and the fewest rows that will do.
pub const ANCHOR_M: (f64, f64) = (70.0, 20.0);
pub const ANCHOR_ROWS: usize = 10;
pub const SAME_RADIUS: f64 = 0.05;

/// One lap through a corner.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LapLine {
    pub lap: i32,
    /// Where the car starts to turn, and its tightest point.
    pub turn_in_m: Option<f64>,
    pub apex_m: Option<f64>,
    /// Where it is straight again.
    pub exit_m: Option<f64>,
    /// The tightest radius, metres.
    pub radius_m: Option<f64>,
    /// Metres inside the reference's line (outside below zero) at the
    /// reference's turn-in, apex and exit.
    pub inside_m: [Option<f64>; 3],
}

/// The line of each lap through a corner, and the lines themselves laid
/// on the reference's for drawing.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CornerLine {
    pub corner: String,
    pub from_m: f64,
    pub to_m: f64,
    /// 1 turning left, -1 right.
    pub turn: f64,
    /// The reference first.
    pub laps: Vec<LapLine>,
    /// Metres of the stretch the lines are drawn over: from before the
    /// reference's turn-in to after its exit.
    pub grid: Vec<f64>,
    /// Each lap's metres inside the reference's line over `grid` (NaN
    /// where unknown).
    #[serde(skip)]
    pub inside: Vec<Vec<f64>>,
    /// Each lap's line over `grid`, laid on the reference's: x and y,
    /// empty where the lap has no line.
    #[serde(skip)]
    pub drawn: Vec<(Vec<f64>, Vec<f64>)>,
}

/// The path's curvature at each row, degrees per metre: NaN where slow.
pub fn curvature(l: &Aligned) -> Option<Vec<f64>> {
    let yaw = l.channels.get("yaw_dps")?;
    let speed = l.channels.get("speed_kmh")?;
    Some(
        yaw.iter()
            .zip(speed)
            .map(|(y, v)| {
                if *v >= MIN_KMH {
                    y / (v / 3.6)
                } else {
                    f64::NAN
                }
            })
            .collect(),
    )
}

/// The mean of the finite values of `v` within [`SMOOTH_ROWS`] of `i`.
fn smooth(v: &[f64], i: usize) -> f64 {
    let a = i.saturating_sub(SMOOTH_ROWS);
    let b = (i + SMOOTH_ROWS).min(v.len() - 1);
    let (sum, n) = v[a..=b]
        .iter()
        .filter(|x| x.is_finite())
        .fold((0.0, 0), |(s, n), x| (s + x, n + 1));
    if n == 0 { f64::NAN } else { sum / n as f64 }
}

/// Turn-in, apex, exit rows and the tightest radius of `l` in rows
/// `range`, turning `turn`.
fn shape(c: &[f64], (a, b): (usize, usize), turn: f64) -> Option<Shape> {
    let k: Vec<f64> = (a..b).map(|i| into(smooth(c, i), turn)).collect();
    let (apex, peak) = k
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, x)| x.is_finite())
        .max_by(|p, q| p.1.total_cmp(&q.1))?;
    if peak <= 0.0 {
        return None;
    }
    // The rows from `apex` both ways while `on`: where it starts and ends,
    // none past the stretch.
    let around = |on: &dyn Fn(f64) -> bool| {
        (
            k[..=apex].iter().rposition(|x| !on(*x)).map(|i| i + 1),
            k[apex..].iter().position(|x| !on(*x)).map(|i| apex + i - 1),
        )
    };
    let (turn_in, exit) = around(&|x| x >= peak * TURNING);
    // A long corner of one radius has its tightest row anywhere: the
    // middle of the tightest part.
    let (first, last) = around(&|x| x >= peak * TOP);
    let apex = (first.unwrap_or(0) + last.unwrap_or(k.len() - 1)) / 2;
    Some(Shape {
        turn_in: turn_in.map(|i| a + i),
        apex: a + apex,
        exit: exit.map(|i| a + i),
        radius_m: 57.295_78 / peak,
    })
}

/// Rows of a lap through a corner.
#[derive(Debug, Clone, Copy)]
struct Shape {
    turn_in: Option<usize>,
    apex: usize,
    exit: Option<usize>,
    radius_m: f64,
}

/// `v` as seen turning `turn` (1 left, -1 right): above zero into the turn.
fn into(v: f64, turn: f64) -> f64 {
    if turn.is_sign_negative() { -v } else { v }
}

/// The point of `line` nearest to `p`: none where that is an end of it,
/// as `p` is then past it.
fn nearest(line: &[(f64, f64)], p: (f64, f64)) -> Option<usize> {
    let away = |q: &(f64, f64)| (q.0 - p.0).powi(2) + (q.1 - p.1).powi(2);
    let (k, _) = line
        .iter()
        .map(away)
        .enumerate()
        .filter(|(_, d)| d.is_finite())
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    (k > 0 && k + 1 < line.len()).then_some(k)
}

/// `(x, y)` turned by `angle` and moved by `(dx, dy)`.
fn place((x, y): (f64, f64), angle: f64, (dx, dy): (f64, f64)) -> (f64, f64) {
    let (s, c) = angle.sin_cos();
    (x * c - y * s + dx, x * s + y * c + dy)
}

/// The turn and the move that lay `lap`'s points best on `reference`'s,
/// point by point (least squares).
pub fn fit(reference: &[(f64, f64)], lap: &[(f64, f64)]) -> Option<(f64, (f64, f64))> {
    let pairs: Vec<_> = reference
        .iter()
        .zip(lap)
        .filter(|(r, l)| [r.0, r.1, l.0, l.1].iter().all(|v| v.is_finite()))
        .collect();
    if pairs.len() < 2 {
        return None;
    }
    let n = pairs.len() as f64;
    let (mut rx, mut ry, mut lx, mut ly) = (0.0, 0.0, 0.0, 0.0);
    for (r, l) in &pairs {
        rx += r.0 / n;
        ry += r.1 / n;
        lx += l.0 / n;
        ly += l.1 / n;
    }
    let (mut dot, mut cross) = (0.0, 0.0);
    for (r, l) in &pairs {
        // The reference's points less their mean add up to zero, so
        // taking the lap's mean off its points would change no sum.
        let (ax, ay) = *l;
        let (bx, by) = (r.0 - rx, r.1 - ry);
        dot += ax * bx + ay * by;
        cross += ax * by - ay * bx;
    }
    let angle = cross.atan2(dot);
    let (cx, cy) = place((lx, ly), angle, (0.0, 0.0));
    Some((angle, (rx - cx, ry - cy)))
}

/// The laps of `o` through each corner of `zones` (each from its brake
/// point to the next), against the `reference`. Laps without yaw and
/// speed have no corners; without the line, no offsets.
pub fn lines(o: &Overlay, zones: &[Zone], reference: usize) -> Vec<CornerLine> {
    let Some(r) = o.laps.get(reference) else {
        return Vec::new();
    };
    let Some(rc) = curvature(r) else {
        return Vec::new();
    };
    let row = |m: f64| row_at(&o.grid, m);
    let xy = |l: &Aligned, (a, b): (usize, usize)| -> Option<Vec<(f64, f64)>> {
        let (x, y) = (l.channels.get(X)?, l.channels.get(Y)?);
        Some((a..b).map(|i| (x[i], y[i])).collect())
    };
    zones
        .iter()
        .enumerate()
        .filter_map(|(k, z)| {
            let to_m = zones.get(k + 1).map_or(*o.grid.last()?, |n| {
                n.phases.get(1).map_or(n.from_m, |p| p.from_m)
            });
            let onset = z.phases.get(1).map_or(z.from_m, |p| p.from_m);
            let range = (row(onset), row(to_m));
            if range.1 <= range.0 + 1 {
                return None;
            }
            let sum: f64 = rc[range.0..range.1].iter().filter(|x| x.is_finite()).sum();
            // A stretch with no turn has no peak: `shape` finds none.
            let turn = sum.signum();
            let rs = shape(&rc, range, turn)?;
            // Laid on the reference from before the turn-in to after the
            // exit, within the stretch.
            let wide = (
                rs.turn_in
                    .map_or(range.0, |t| row(o.grid[t] - ANCHOR_M.0).max(range.0)),
                rs.exit
                    .map_or(range.1, |e| (row(o.grid[e] + FIT_M) + 1).min(range.1)),
            );
            let reference_xy = xy(r, wide);
            // Laid on the reference by the straight before the turn-in, not
            // the whole corner: a fit over the corner pulls a line wider all
            // the way onto the reference and twists the rest (engineer
            // review). The whole stretch where the straight is too short.
            // `wide` starts where the straight does.
            let anchor = rs
                .turn_in
                .map(|t| row(o.grid[t] - ANCHOR_M.1).clamp(wide.0, wide.1) - wide.0)
                .filter(|&rows| rows >= ANCHOR_ROWS)
                .unwrap_or(wide.1 - wide.0);
            // The reference's heading at each row: the next row, or the
            // one before at the end.
            let across = |rp: &[(f64, f64)], i: usize| -> Option<(f64, f64)> {
                let (p, q) = match (rp.get(i), rp.get(i + 1)) {
                    (Some(p), Some(q)) => (*p, *q),
                    (Some(q), None) => (*rp.get(i.checked_sub(1)?)?, *q),
                    _ => return None,
                };
                let (hx, hy) = (q.0 - p.0, q.1 - p.1);
                // NaN where the reference stood still: no heading.
                let len = hx.hypot(hy);
                Some((-hy / len, hx / len))
            };
            let mut drawn = Vec::new();
            let mut inside_all = Vec::new();
            let laps = o
                .laps
                .iter()
                .map(|l| {
                    let s = curvature(l).and_then(|c| shape(&c, range, turn));
                    let placed = reference_xy.as_ref().zip(xy(l, wide)).and_then(|(rp, lp)| {
                        let (angle, by) = fit(&rp[..anchor], &lp[..anchor])?;
                        Some(lp.iter().map(|p| place(*p, angle, by)).collect::<Vec<_>>())
                    });
                    // Left of the reference is inside a left turn.
                    let inside: Vec<f64> = (0..wide.1 - wide.0)
                        .map(|i| {
                            let (Some(rp), Some(lp)) = (&reference_xy, &placed) else {
                                return f64::NAN;
                            };
                            // Across from the reference's row, the lap's
                            // nearest point: a lap that turns in earlier is
                            // not counted inside for being ahead.
                            let Some(k) = nearest(lp, rp[i]) else {
                                return f64::NAN;
                            };
                            across(rp, i).map_or(f64::NAN, |(nx, ny)| {
                                into((lp[k].0 - rp[i].0) * nx + (lp[k].1 - rp[i].1) * ny, turn)
                            })
                        })
                        .collect();
                    let at =
                        |row: usize| inside.get(row - wide.0).copied().filter(|v| v.is_finite());
                    let line = LapLine {
                        lap: l.lap,
                        turn_in_m: s.and_then(|s| s.turn_in).map(|i| o.grid[i]),
                        apex_m: s.map(|s| o.grid[s.apex]),
                        exit_m: s.and_then(|s| s.exit).map(|i| o.grid[i]),
                        radius_m: s.map(|s| s.radius_m),
                        inside_m: [rs.turn_in.and_then(at), at(rs.apex), rs.exit.and_then(at)],
                    };
                    drawn.push(placed.map(|p| p.into_iter().unzip()).unwrap_or_default());
                    inside_all.push(inside);
                    line
                })
                .collect();
            Some(CornerLine {
                corner: z.corner.clone(),
                from_m: o.grid[range.0],
                to_m: o.grid[range.1],
                turn,
                laps,
                grid: o.grid[wide.0..wide.1].to_vec(),
                inside: inside_all,
                drawn,
            })
        })
        .collect()
}

/// Where lap `lap` turns in and where it is tightest, on its drawn line.
pub fn marks(c: &CornerLine, lap: usize) -> [Option<(f64, f64)>; 2] {
    let (Some(l), Some((x, y))) = (c.laps.get(lap), c.drawn.get(lap)) else {
        return [None; 2];
    };
    let (first, last) = (c.grid.first().copied(), c.grid.last().copied());
    [l.turn_in_m, l.apex_m].map(|m| {
        let m = m.filter(|m| first.is_some_and(|a| *m >= a) && last.is_some_and(|b| *m <= b))?;
        let i = row_at(&c.grid, m);
        Some((*x.get(i)?, *y.get(i)?))
    })
}

/// What lap `lap` does with its line in a corner against the reference:
/// the first that differs, in the order the corner is driven.
pub fn advice(c: &CornerLine, lap: usize) -> Option<String> {
    let (r, s) = (c.laps.first()?, c.laps.get(lap)?);
    let along = |a: Option<f64>, b: Option<f64>, same: f64| {
        a.zip(b).map(|(a, b)| a - b).filter(|d| d.abs() >= same)
    };
    // Never zero here: `along` keeps only differences that count.
    let word = |d: f64| {
        if d.is_sign_negative() {
            "早い"
        } else {
            "遅い"
        }
    };
    if let Some(d) = along(s.turn_in_m, r.turn_in_m, SAME_M) {
        return Some(format!(
            "切り始めが {:.0} m {}。基準の {:.0} m で切り始める",
            d.abs(),
            word(d),
            r.turn_in_m?
        ));
    }
    if let Some(d) = s.inside_m[1].filter(|d| d.abs() >= SAME_WIDE_M) {
        let (side, back) = if d.is_sign_positive() {
            ("内", "外")
        } else {
            ("外", "内")
        };
        return Some(format!(
            "頂点が基準より {:.1} m {side}。基準に合わせるなら {:.1} m {back}へ",
            d.abs(),
            d.abs()
        ));
    }
    if let Some(d) = along(s.apex_m, r.apex_m, SAME_APEX_M) {
        return Some(format!(
            "頂点が {:.0} m {}。基準は {:.0} m",
            d.abs(),
            word(d),
            r.apex_m?
        ));
    }
    let (a, b) = (s.radius_m?, r.radius_m?);
    if (a - b).abs() >= b * SAME_RADIUS {
        return Some(format!(
            "最小半径 {a:.0} m（基準 {b:.0} m）。{}",
            if a < b {
                "ラインがきつい: 大きく回る"
            } else {
                "膨らんでいる"
            }
        ));
    }
    None
}

/// `l` with its line as channels ([`X`], [`Y`]) so that the overlay lays
/// it on the grid like the rest; as it is where the line is unknown.
pub fn with_line(mut l: crate::lap::LapData) -> crate::lap::LapData {
    if l.x.len() == l.len() && !l.x.is_empty() {
        l.channels.insert(X.into(), l.x.clone());
        l.channels.insert(Y.into(), l.y.clone());
    }
    l
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::brake::Phase;

    /// A lap at 20 m/s on 1 m rows, turning left from 150 to 250 m, its
    /// curvature a peak at `apex` of `peak` degrees a metre; its line
    /// integrated, then moved by `(dx, dy)` and turned by `angle`.
    fn lap(n: i32, apex: f64, peak: f64, angle: f64, (dx, dy): (f64, f64)) -> Aligned {
        let rows = 400;
        let k: Vec<f64> = (0..rows)
            .map(|i| {
                let d = (i as f64 - apex).abs();
                if d < 50.0 {
                    peak * (1.0 - d / 50.0)
                } else {
                    0.0
                }
            })
            .collect();
        let (mut x, mut y, mut h) = (vec![0.0; rows], vec![0.0; rows], 0.0_f64);
        for i in 1..rows {
            h += k[i - 1].to_radians();
            x[i] = x[i - 1] + h.cos();
            y[i] = y[i - 1] + h.sin();
        }
        let (x, y): (Vec<f64>, Vec<f64>) = x
            .iter()
            .zip(&y)
            .map(|(a, b)| place((*a, *b), angle, (dx, dy)))
            .unzip();
        let mut ch = BTreeMap::new();
        ch.insert("yaw_dps".to_string(), k.iter().map(|k| k * 20.0).collect());
        ch.insert("speed_kmh".to_string(), vec![72.0; rows]);
        ch.insert(X.to_string(), x);
        ch.insert(Y.to_string(), y);
        Aligned {
            session: "s".into(),
            lap: n,
            time_s: None,
            time: (0..rows).map(|i| i as f64 / 20.0).collect(),
            channels: ch,
        }
    }

    fn zone(from_m: f64, onset_m: f64) -> Zone {
        Zone {
            corner: "T1".into(),
            from_m,
            to_m: onset_m + 50.0,
            apex_m: onset_m + 50.0,
            min_kmh: None,
            phases: vec![
                Phase {
                    name: "ブレーキ前",
                    from_m,
                    to_m: onset_m,
                },
                Phase {
                    name: "踏み込み",
                    from_m: onset_m,
                    to_m: onset_m,
                },
            ],
            laps: Vec::new(),
        }
    }

    #[test]
    fn turn_in_apex_and_radius_from_the_curvature() {
        let o = Overlay {
            grid: (0..400).map(f64::from).collect(),
            laps: vec![
                lap(1, 200.0, 2.0, 0.0, (0.0, 0.0)),
                lap(2, 210.0, 2.5, 0.0, (0.0, 0.0)),
                // The same line, drifted: turned and moved.
                lap(3, 200.0, 2.0, 0.3, (40.0, -25.0)),
            ],
        };
        let c = lines(&o, &[zone(20.0, 120.0)], 0);
        assert_eq!(c.len(), 1);
        let c = &c[0];
        assert_eq!(
            (c.corner.as_str(), c.from_m, c.to_m, c.turn),
            ("T1", 120.0, 399.0, 1.0)
        );
        let r = &c.laps[0];
        // 30 % of the peak 35 m either side of it.
        assert_eq!(
            (r.turn_in_m, r.apex_m, r.exit_m),
            (Some(165.0), Some(200.0), Some(235.0))
        );
        // The peak averaged with 3 rows either side: 12/350 under it.
        let peak = 2.0 * (1.0 - 12.0 / 350.0);
        assert!((r.radius_m.unwrap() - 57.295_78 / peak).abs() < 1e-9);
        let s = &c.laps[1];
        assert_eq!((s.turn_in_m, s.apex_m), (Some(175.0), Some(210.0)));
        assert_eq!(r.inside_m, [Some(0.0), Some(0.0), Some(0.0)]);
        let drift = &c.laps[2];
        assert!(
            drift.inside_m.iter().all(|d| d.unwrap().abs() < 1e-6),
            "{drift:?}"
        );
        assert_eq!(c.drawn.len(), 3);
        let (rx, ry) = (&o.laps[0].channels[X], &o.laps[0].channels[Y]);
        let apex = marks(c, 0)[1].unwrap();
        assert!((apex.0 - rx[200]).abs() < 1e-6 && (apex.1 - ry[200]).abs() < 1e-6);
        assert_eq!(marks(c, 5), [None, None]);
        assert_eq!(
            advice(c, 1).unwrap(),
            "切り始めが 10 m 遅い。基準の 165 m で切り始める"
        );
        assert_eq!(advice(c, 2), None);
    }

    #[test]
    fn a_later_turn_in_runs_outside_and_a_right_turn_reads_the_other_way() {
        let flip = |mut l: Aligned| {
            for k in ["yaw_dps", Y] {
                for v in l.channels.get_mut(k).unwrap() {
                    *v = -*v;
                }
            }
            l
        };
        let laps = vec![
            lap(1, 200.0, 2.0, 0.0, (0.0, 0.0)),
            lap(2, 210.0, 2.0, 0.0, (0.0, 0.0)),
        ];
        let o = Overlay {
            grid: (0..400).map(f64::from).collect(),
            laps: laps.clone(),
        };
        let left = &lines(&o, &[zone(20.0, 120.0)], 0)[0];
        let o = Overlay {
            grid: (0..400).map(f64::from).collect(),
            laps: laps.into_iter().map(flip).collect(),
        };
        let right = &lines(&o, &[zone(20.0, 120.0)], 0)[0];
        assert_eq!((left.turn, right.turn), (1.0, -1.0));
        let (a, b) = (
            left.laps[1].inside_m[1].unwrap(),
            right.laps[1].inside_m[1].unwrap(),
        );
        assert!(a < -SAME_WIDE_M, "10 m later is outside at the apex: {a}");
        assert!((a - b).abs() < 1e-9, "the same either way: {a} {b}");
        assert_eq!(left.laps[1].turn_in_m, Some(175.0));
        // Past the ends of the reference's stretch nothing is read.
        assert_eq!(
            nearest(&[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0)], (5.0, 0.0)),
            None
        );
        assert_eq!(
            nearest(&[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0)], (-1.0, 0.0)),
            None
        );
        assert_eq!(
            nearest(&[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0)], (1.2, 3.0)),
            Some(1)
        );
        assert_eq!(fit(&[(0.0, 0.0)], &[(1.0, 1.0)]), None);
    }

    #[test]
    fn nothing_without_the_reference_its_yaw_or_room() {
        let o = Overlay {
            grid: (0..400).map(f64::from).collect(),
            laps: vec![lap(1, 200.0, 2.0, 0.0, (0.0, 0.0))],
        };
        assert!(lines(&o, &[zone(20.0, 120.0)], 1).is_empty());
        let mut bare = o.clone();
        bare.laps[0].channels.remove("yaw_dps");
        assert!(lines(&bare, &[zone(20.0, 120.0)], 0).is_empty());
        // A stretch a row long, and one with no turn.
        assert!(lines(&o, &[zone(20.0, 120.0), zone(20.0, 121.0)], 0).len() == 1);
        let mut flat = o.clone();
        flat.laps[0]
            .channels
            .insert("yaw_dps".into(), vec![0.0; 400]);
        assert!(lines(&flat, &[zone(20.0, 120.0)], 0).is_empty());
        // Too slow to read, from the threshold up.
        let mut slow = o.laps[0].clone();
        let v = slow.channels.get_mut("speed_kmh").unwrap();
        v[0] = MIN_KMH - 0.1;
        v[1] = MIN_KMH;
        let c = curvature(&slow).unwrap();
        assert!(c[0].is_nan() && c[1].is_finite());
        assert_eq!(smooth(&[f64::NAN, 1.0, 3.0], 0), 2.0);
        assert!(smooth(&[f64::NAN; 3], 2).is_nan());
        assert_eq!(smooth(&[0.0, 0.0, 0.0, 0.0, 0.0, 9.0], 2), 1.5);
        assert_eq!(smooth(&[0.0, 0.0, 0.0, 0.0, 0.0, 9.0], 5), 2.25);
        assert_eq!(smooth(&[0.0, 0.0, 0.0, 0.0, 0.0, 9.0], 1), 0.0);
    }

    fn corner(laps: &[(f64, f64, f64, f64)]) -> CornerLine {
        CornerLine {
            corner: "T1".into(),
            from_m: 0.0,
            to_m: 400.0,
            turn: 1.0,
            laps: laps
                .iter()
                .enumerate()
                .map(|(i, &(turn_in, apex, radius, inside))| LapLine {
                    lap: i as i32 + 1,
                    turn_in_m: Some(turn_in),
                    apex_m: Some(apex),
                    exit_m: None,
                    radius_m: Some(radius),
                    inside_m: [None, Some(inside), None],
                })
                .collect(),
            grid: (100..300).map(f64::from).collect(),
            inside: Vec::new(),
            drawn: Vec::new(),
        }
    }

    #[test]
    fn advice_says_the_first_difference_as_driven() {
        let c = corner(&[
            (150.0, 200.0, 40.0, 0.0),
            (145.0, 200.0, 40.0, 0.0),
            (154.9, 200.0, 40.0, 0.9),
            (150.0, 200.0, 40.0, -1.0),
            (150.0, 200.0, 40.0, 1.0),
            (150.0, 210.0, 40.0, 0.0),
            (150.0, 190.1, 40.0, 0.0),
            (150.0, 200.0, 38.0, 0.0),
            (150.0, 200.0, 42.0, 0.0),
            (150.0, 200.0, 41.9, 0.0),
        ]);
        let said: Vec<Option<String>> = (1..10).map(|i| advice(&c, i)).collect();
        assert_eq!(
            said,
            [
                Some("切り始めが 5 m 早い。基準の 150 m で切り始める".into()),
                None,
                Some("頂点が基準より 1.0 m 外。基準に合わせるなら 1.0 m 内へ".into()),
                Some("頂点が基準より 1.0 m 内。基準に合わせるなら 1.0 m 外へ".into()),
                Some("頂点が 10 m 遅い。基準は 200 m".into()),
                None,
                Some("最小半径 38 m（基準 40 m）。ラインがきつい: 大きく回る".into()),
                Some("最小半径 42 m（基準 40 m）。膨らんでいる".into()),
                None,
            ]
        );
        assert_eq!(advice(&c, 10), None);
        // Marks only on the drawn stretch.
        let mut c = corner(&[(50.0, 200.0, 40.0, 0.0)]);
        c.drawn = vec![((100..300).map(f64::from).collect(), vec![0.0; 200])];
        assert_eq!(marks(&c, 0), [None, Some((200.0, 0.0))]);
        c.laps[0].apex_m = Some(300.0);
        assert_eq!(marks(&c, 0), [None, None]);
    }

    #[test]
    fn the_line_goes_in_as_channels_only_when_it_fits_the_lap() {
        let l = crate::lap::LapData {
            session: "s".into(),
            lap: 1,
            time_s: None,
            length_m: 2.0,
            source: crate::lap::Source::Lake,
            distance: vec![0.0, 1.0],
            time: vec![0.0, 0.1],
            channels: BTreeMap::new(),
            x: vec![5.0, 6.0],
            y: vec![7.0, 8.0],
        };
        let w = with_line(l.clone());
        assert_eq!((&w.channels[X], &w.channels[Y]), (&l.x, &l.y));
        let mut short = l.clone();
        short.x.pop();
        assert!(with_line(short).channels.is_empty(), "not a row each");
        let mut none = l;
        none.x.clear();
        none.y.clear();
        none.distance.clear();
        none.time.clear();
        assert!(with_line(none).channels.is_empty(), "no rows, no line");
    }

    #[test]
    fn a_lap_is_laid_on_the_reference_by_its_turn_and_move() {
        let lap = [(0.0, 0.0), (10.0, 1.0), (14.0, -6.0), (3.0, 8.0)];
        let reference: Vec<_> = lap.iter().map(|p| place(*p, 0.3, (5.0, -7.0))).collect();
        let (angle, (dx, dy)) = fit(&reference, &lap).unwrap();
        assert!((angle - 0.3).abs() < 1e-12, "{angle}");
        assert!(
            (dx - 5.0).abs() < 1e-9 && (dy + 7.0).abs() < 1e-9,
            "{dx} {dy}"
        );
        // A pair with any coordinate unknown is left out; two pairs fit.
        let nan = f64::NAN;
        let mut r = reference.clone();
        let mut l = lap.to_vec();
        r.extend([(nan, 0.0), (0.0, nan), (1.0, 1.0), (1.0, 1.0)]);
        l.extend([(1.0, 1.0), (1.0, 1.0), (nan, 0.0), (0.0, nan)]);
        let (a, (x, y)) = fit(&r, &l).unwrap();
        assert!((a - 0.3).abs() < 1e-12 && (x - 5.0).abs() < 1e-9 && (y + 7.0).abs() < 1e-9);
        let two = fit(&reference[..2], &lap[..2]).unwrap();
        assert!((two.0 - 0.3).abs() < 1e-12, "{two:?}");
        assert_eq!(fit(&reference[..1], &lap[..1]), None);
    }

    #[test]
    fn the_nearest_point_is_by_distance_unknown_points_left_out() {
        let line = [(0.0, 9.0), (1.0, 1.0), (2.0, 3.0), (9.0, 9.0)];
        assert_eq!(nearest(&line, (2.0, 0.0)), Some(1));
        let gap = [
            (0.0, 9.0),
            (1.0, 1.0),
            (2.0, f64::NAN),
            (f64::NAN, 0.0),
            (9.0, 9.0),
        ];
        assert_eq!(nearest(&gap, (2.0, 0.0)), Some(1));
        assert_eq!(nearest(&[(f64::NAN, 0.0)], (0.0, 0.0)), None);
    }

    #[test]
    fn a_corner_of_one_radius_has_its_apex_in_the_middle() {
        // Up over 20 rows, 2 °/m for 30, down over 20.
        let c: Vec<f64> = (0..100)
            .map(|i| match i {
                0..20 => 0.0,
                20..40 => (i - 20) as f64 * 0.1,
                40..70 => 2.0,
                70..90 => (90 - i) as f64 * 0.1,
                _ => 0.0,
            })
            .collect();
        // 30 % of the peak at 26 and 84; 90 % from 39 to 70 (smoothed).
        let s = shape(&c, (0, 100), 1.0).unwrap();
        assert_eq!((s.turn_in, s.apex, s.exit), (Some(26), 55, Some(84)));
        assert!((s.radius_m - 57.295_78 / 2.0).abs() < 1e-12);
        // Still tightest at the end of the stretch: to its last row.
        let end = shape(&c, (10, 61), 1.0).unwrap();
        assert_eq!((end.turn_in, end.apex, end.exit), (Some(26), 49, None));
        let right: Vec<f64> = c.iter().map(|x| -x).collect();
        let r = shape(&right, (0, 100), -1.0).unwrap();
        assert_eq!((r.turn_in, r.apex, r.exit), (Some(26), 55, Some(84)));
        assert!(shape(&right, (0, 100), 1.0).is_none(), "no left turn");
    }

    #[test]
    fn the_same_laps_turned_and_moved_read_the_same() {
        // Turned, moved, and drawn `scale` times as large.
        let laps = |angle: f64, by: (f64, f64), scale: f64| {
            let mut laps = vec![
                lap(1, 200.0, 2.0, angle, by),
                lap(2, 210.0, 2.0, angle, by),
                lap(3, 195.0, 2.4, angle, by),
            ];
            for l in &mut laps {
                for k in [X, Y] {
                    for v in l.channels.get_mut(k).unwrap() {
                        *v *= scale;
                    }
                }
            }
            Overlay {
                grid: (0..400).map(f64::from).collect(),
                laps,
            }
        };
        let read = |o: &Overlay, onset: f64| lines(o, &[zone(20.0, onset)], 0).remove(0);
        let flat = read(&laps(0.0, (0.0, 0.0), 1.0), 60.0);
        // From 70 m before the turn-in (165 m) to 50 m after the exit.
        assert_eq!((flat.grid[0], flat.grid.last()), (95.0, Some(&285.0)));
        let near = |got: [Option<f64>; 3], want: [f64; 3]| {
            for (g, w) in got.iter().zip(want) {
                assert!((g.unwrap() - w).abs() < 1e-9, "{got:?} {want:?}");
            }
        };
        near(
            flat.laps[1].inside_m,
            [-0.376264110627297, -6.581138247537, -9.948807088287893],
        );
        near(
            flat.laps[2].inside_m,
            [0.7225879855907076, 6.741056673325213, 13.327374293575723],
        );
        // The last row is read along the reference's heading before it.
        assert!((flat.inside[2].last().unwrap() - 27.482291609202395).abs() < 1e-9);
        let moved = read(&laps(0.7, (30.0, 40.0), 1.0), 60.0);
        let large = read(&laps(0.7, (30.0, 40.0), 2.0), 60.0);
        for ((a, b), c) in flat.laps.iter().zip(&moved.laps).zip(&large.laps) {
            for ((x, y), z) in a.inside_m.iter().zip(&b.inside_m).zip(&c.inside_m) {
                let (x, y, z) = (x.unwrap(), y.unwrap(), z.unwrap());
                assert!(
                    (x - y).abs() < 1e-9 && (2.0 * x - z).abs() < 1e-9,
                    "{x} {y} {z}"
                );
            }
        }
        assert_eq!((&flat.grid, &flat.grid), (&moved.grid, &large.grid));
        for ((fx, fy), (mx, my)) in flat.drawn.iter().zip(&moved.drawn) {
            for i in 0..fx.len() {
                let p = place((fx[i], fy[i]), 0.7, (30.0, 40.0));
                assert!((p.0 - mx[i]).abs() < 1e-9 && (p.1 - my[i]).abs() < 1e-9);
            }
        }
        // Braking 15 m before the turn-in: no straight to lay the laps
        // on, so the whole stretch.
        let late = read(&laps(0.0, (0.0, 0.0), 1.0), 150.0);
        assert_eq!((late.grid[0], late.grid.last()), (150.0, Some(&285.0)));
        near(
            late.laps[1].inside_m,
            [1.484707093951039, 0.5925328437711138, -2.4371275166283732],
        );
        // Inside a corner, a stretch too short to read, then one that
        // ends before the corner does.
        let o = laps(0.0, (0.0, 0.0), 1.0);
        let short = lines(
            &o,
            &[zone(20.0, 199.0), zone(20.0, 200.0), zone(20.0, 230.0)],
            0,
        );
        let ends: Vec<_> = short
            .iter()
            .map(|c| {
                (
                    c.from_m,
                    c.to_m,
                    c.grid[0],
                    c.grid.last().copied(),
                    c.laps[0].exit_m,
                )
            })
            .collect();
        assert_eq!(
            ends,
            [
                (200.0, 230.0, 200.0, Some(229.0), None),
                (230.0, 399.0, 230.0, Some(294.0), Some(244.0))
            ]
        );
    }
}
