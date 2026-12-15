//! How each lap brakes for each corner: the shape of the pedal (how fast
//! it goes on, its peak, how long it is held, how it is let off into the
//! turn), where the time goes in each part against a reference lap, and
//! which end of the car reaches the limit first.
//!
//! The parts of a stop are cut where the reference lap's pedal changes,
//! and the time each lap loses is read off the distance grid between those
//! cuts. Loss in a part is the time spent there against the reference's:
//! the shape of the pedal shows why.

use serde::Serialize;

use crate::compare::{Aligned, Overlay, Segment};
use crate::stats::PEDAL_ON_PCT;

/// Share of its peak the pedal holds while "at its peak".
pub const NEAR_PEAK: f64 = 0.9;
/// Presses of a lower peak are a brush of the pedal, not a stop.
pub const MIN_PEAK_PCT: f64 = 20.0;
/// Two presses closer than this (rows of the grid, metres at 1 m) are one
/// stop with a lift in it.
pub const JOIN_ROWS: usize = 10;
/// The stop starts this far before the reference's brake point: a lap that
/// brakes earlier loses its time there.
pub const LEAD_M: f64 = 100.0;
/// How far another lap's brake point may be from the reference's and still
/// be the same stop.
pub const REACH_M: f64 = 80.0;
/// How far past the release the slowest point of the turn is looked for.
pub const APEX_M: f64 = 200.0;
/// A wheel this much slower than the car is locking: past what ABS holds.
pub const LOCK_SLIP: f64 = 0.20;
/// Slip of a wheel on the brake at its limit: ABS works about here (8 to
/// 15 %), so a wheel this slow is at the limit, not locked.
pub const LIMIT_SLIP: f64 = 0.08;
/// Lateral G from which the car is turning while it brakes.
pub const TURN_G: f64 = 0.3;
/// Steering below this many degrees says nothing about the balance.
pub const MIN_STEER_DEG: f64 = 2.0;
/// A rise of the pedal by this many points after falling as far is a
/// second press.
pub const REAPPLY_PCT: f64 = 10.0;

/// The channels the brake, exit and balance analyses read: the pedals,
/// speed and G, steering and yaw, the car's own speeds (for its slip
/// angle), and each wheel's speed, load and brake pressure.
pub fn reads(key: &str) -> bool {
    matches!(
        key,
        "brake_pct"
            | "throttle_pct"
            | "speed_kmh"
            | "long_g"
            | "lat_g"
            | "steer_deg"
            | "yaw_dps"
            | "vel_x_mps"
            | "vel_y_mps"
    ) || crate::lap::WHEELS.iter().any(|(w, _)| {
        key.strip_prefix(w)
            .is_some_and(|rest| matches!(rest, "speed_kmh" | "load_n" | "brake_bar"))
    })
}

/// The parts of a stop, in order.
pub const PHASES: [&str; 5] = ["ブレーキ前", "踏み込み", "保持", "抜き", "旋回"];

/// A part of the stop, as the reference lap drives it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Phase {
    pub name: &'static str,
    pub from_m: f64,
    pub to_m: f64,
}

/// The pedal of one lap through one stop.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shape {
    pub onset_m: f64,
    /// Where the pedal is off again.
    pub release_m: f64,
    pub peak_pct: f64,
    /// Seconds from the brake point to [`NEAR_PEAK`] of the peak.
    pub to_peak_s: f64,
    /// Seconds at [`NEAR_PEAK`] of the peak or more (first to last), and
    /// the metres it takes.
    pub hold_s: f64,
    pub hold_m: f64,
    /// Seconds from leaving the peak to off.
    pub release_s: f64,
    /// Metres on the brake while turning ([`TURN_G`] or more).
    pub trail_m: f64,
    /// Second presses after a lift.
    pub reapplies: usize,
    /// Mean deceleration while the pedal is held at the peak.
    pub hold_decel_g: Option<f64>,
    /// Metres with a front or a rear wheel at its limit ([`LIMIT_SLIP`]:
    /// ABS working), on the brake.
    pub front_slip_m: Option<f64>,
    pub rear_slip_m: Option<f64>,
    /// Metres with a front or a rear wheel locking ([`LOCK_SLIP`]).
    pub front_lock_m: Option<f64>,
    pub rear_lock_m: Option<f64>,
    /// Yaw rate per degree of steering from the peak to the apex: lower
    /// is the car turning less for the same lock (understeer).
    pub turn: Option<f64>,
    /// Front share of the vertical load at the peak, where the wheel loads
    /// are recorded.
    pub front_load: Option<f64>,
    /// Front share of the brake pressure, where it is recorded.
    pub front_pressure: Option<f64>,
    pub entry_kmh: Option<f64>,
    /// Lowest speed from the brake point to the apex.
    pub min_kmh: Option<f64>,
}

/// One lap through one stop.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LapBrake {
    pub lap: i32,
    /// Seconds lost in each of [`PHASES`] against the reference: + slower.
    pub losses: Vec<f64>,
    pub total_s: f64,
    /// None where the lap has no press near the reference's.
    pub shape: Option<Shape>,
}

/// A stop for a corner: its parts and each lap.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Zone {
    pub corner: String,
    pub from_m: f64,
    pub to_m: f64,
    /// Where the reference's speed is lowest after the release.
    pub apex_m: f64,
    pub min_kmh: Option<f64>,
    pub phases: Vec<Phase>,
    /// The reference first.
    pub laps: Vec<LapBrake>,
}

/// The presses of a pedal: first and last row at [`PEDAL_ON_PCT`] or
/// more, lifts shorter than [`JOIN_ROWS`] joined, brushes left out.
pub fn presses(brake: &[f64]) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut start = None;
    for (i, v) in brake.iter().enumerate() {
        let on = *v >= PEDAL_ON_PCT;
        match (on, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                runs.push((s, i - 1));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        runs.push((s, brake.len() - 1));
    }
    let mut joined: Vec<(usize, usize)> = Vec::new();
    for r in runs {
        match joined.last_mut() {
            Some(last) if r.0 - last.1 - 1 <= JOIN_ROWS => last.1 = r.1,
            _ => joined.push(r),
        }
    }
    joined
        .into_iter()
        .filter(|&(a, b)| brake[a..=b].iter().cloned().fold(0.0, f64::max) >= MIN_PEAK_PCT)
        .collect()
}

/// Rows of a press: where it first and last holds [`NEAR_PEAK`] of its
/// peak, and the peak.
fn peak_rows(brake: &[f64], (a, b): (usize, usize)) -> (usize, usize, f64) {
    let peak = brake[a..=b].iter().cloned().fold(0.0, f64::max);
    let near = |i: &usize| brake[*i] >= peak * NEAR_PEAK;
    let first = (a..=b).find(near).unwrap_or(a);
    let last = (a..=b).rev().find(near).unwrap_or(b);
    (first, last, peak)
}

/// Second presses within rows: the pedal rising [`REAPPLY_PCT`] after
/// falling as far below the highest it was.
pub fn reapplies(brake: &[f64]) -> usize {
    let mut count = 0;
    let mut high = f64::NEG_INFINITY;
    let mut low = f64::INFINITY;
    let mut fell = false;
    for &v in brake {
        if fell {
            low = low.min(v);
            if v >= low + REAPPLY_PCT {
                count += 1;
                fell = false;
                high = v;
            }
        } else {
            high = high.max(v);
            if v <= high - REAPPLY_PCT {
                fell = true;
                low = v;
            }
        }
    }
    count
}

/// Half the track of the car, m: in a turn the inside wheels run this far
/// nearer its middle, so slower with no slip. A GT car's; the games do not
/// tell it.
pub const HALF_TRACK_M: f64 = 0.8;

/// Metres (rows of the grid) where an axle's slower wheel turns `slip`
/// slower than an inside wheel would roll, on the brake. None where the
/// axle's wheel speeds are not recorded.
fn locked(l: &Aligned, rows: (usize, usize), axle: [&str; 2], step: f64, slip: f64) -> Option<f64> {
    let rows_locked = locking(l, axle, slip)?;
    let n = (rows.0..=rows.1)
        .filter(|&i| rows_locked.get(i).copied().unwrap_or(false))
        .count();
    Some(n as f64 * step)
}

/// Each row of lap `l`: whether an axle's slower wheel turns `slip` slower
/// than an inside wheel would roll, on the brake ([`PEDAL_ON_PCT`]) and
/// over 10 km/h. None where the axle's wheel speeds, the speed or the
/// brake are not recorded.
pub fn locking(l: &Aligned, axle: [&str; 2], slip: f64) -> Option<Vec<bool>> {
    let speed = l.channels.get("speed_kmh")?;
    let yaw = l.channels.get("yaw_dps");
    // An inside wheel's speed with no slip: the car's, less the turn's
    // rate times half the track (km/h).
    let rolling = |i: usize| {
        let turn = yaw.map_or(0.0, |y| y[i].to_radians().abs());
        speed[i]
            - if turn.is_finite() {
                turn * HALF_TRACK_M * 3.6
            } else {
                0.0
            }
    };
    let brake = l.channels.get("brake_pct")?;
    let wheels: Vec<&Vec<f64>> = axle
        .iter()
        .filter_map(|w| l.channels.get(&format!("{w}_speed_kmh")))
        .collect();
    if wheels.is_empty() {
        return None;
    }
    Some(
        (0..speed.len().min(brake.len()))
            .map(|i| {
                brake[i] >= PEDAL_ON_PCT
                    && speed[i] > 10.0
                    && wheels
                        .iter()
                        .any(|w| w[i].is_finite() && w[i] < rolling(i) * (1.0 - slip))
            })
            .collect(),
    )
}

/// Front share of a per-wheel channel at a row, where all four are known.
fn front_share(l: &Aligned, what: &str, i: usize) -> Option<f64> {
    let get = |w: &str| {
        l.channels
            .get(&format!("{w}_{what}"))
            .and_then(|v| v.get(i))
            .copied()
            .filter(|v| v.is_finite())
    };
    let front = get("lf")? + get("rf")?;
    let all = front + get("lr")? + get("rr")?;
    (all > 0.0).then(|| front / all)
}

/// Mean yaw rate per degree of steering over rows with [`MIN_STEER_DEG`]
/// of lock or more.
fn turn(l: &Aligned, (a, b): (usize, usize)) -> Option<f64> {
    let yaw = l.channels.get("yaw_dps")?;
    let steer = l.channels.get("steer_deg")?;
    let ratios: Vec<f64> = (a..=b.min(yaw.len().saturating_sub(1)))
        .filter(|&i| steer[i].abs() >= MIN_STEER_DEG && yaw[i].is_finite())
        .map(|i| yaw[i].abs() / steer[i].abs())
        .collect();
    (!ratios.is_empty()).then(|| ratios.iter().sum::<f64>() / ratios.len() as f64)
}

/// The shape of a press of lap `l` on the grid, the apex at row `apex`.
fn shape(grid: &[f64], l: &Aligned, (a, b): (usize, usize), apex: usize) -> Option<Shape> {
    let brake = l.channels.get("brake_pct")?;
    let (first, last, peak) = peak_rows(brake, (a, b));
    let off = (b + 1).min(grid.len() - 1);
    let secs = |from: usize, to: usize| l.time[to] - l.time[from];
    let step = crate::compare::step(grid);
    let long = l.channels.get("long_g");
    let lat = l.channels.get("lat_g");
    let speed = l.channels.get("speed_kmh");
    let hardest = long.map_or((first + last) / 2, |g| {
        (a..=b).min_by(|&i, &j| g[i].total_cmp(&g[j])).unwrap_or(a)
    });
    Some(Shape {
        onset_m: grid[a],
        release_m: grid[off],
        peak_pct: peak,
        to_peak_s: secs(a, first),
        hold_s: secs(first, last),
        hold_m: grid[last] - grid[first],
        release_s: secs(last, off),
        trail_m: lat.map_or(0.0, |g| {
            (a..=b).filter(|&i| g[i].abs() >= TURN_G).count() as f64 * step
        }),
        reapplies: reapplies(&brake[first..=b]),
        hold_decel_g: long.and_then(|g| {
            let known: Vec<f64> = g[first..=last]
                .iter()
                .copied()
                .filter(|x| x.is_finite())
                .collect();
            (!known.is_empty()).then(|| -known.iter().sum::<f64>() / known.len() as f64)
        }),
        front_slip_m: locked(l, (a, b), ["lf", "rf"], step, LIMIT_SLIP),
        rear_slip_m: locked(l, (a, b), ["lr", "rr"], step, LIMIT_SLIP),
        front_lock_m: locked(l, (a, b), ["lf", "rf"], step, LOCK_SLIP),
        rear_lock_m: locked(l, (a, b), ["lr", "rr"], step, LOCK_SLIP),
        turn: turn(l, (first, apex.max(first))),
        // Where it stops hardest: the load moves forward most there.
        front_load: front_share(l, "load_n", hardest),
        front_pressure: front_share(l, "brake_bar", (first + last) / 2),
        entry_kmh: speed.map(|v| v[a]),
        min_kmh: speed.and_then(|v| {
            v[a..=apex.max(b).min(v.len() - 1)]
                .iter()
                .copied()
                .filter(|v| v.is_finite())
                .min_by(f64::total_cmp)
        }),
    })
}

/// The stops of the reference lap and every lap through each, named by
/// the stretch the slowest point is in (" 手前" left off).
pub fn zones(o: &Overlay, segs: &[Segment], reference: usize) -> Vec<Zone> {
    let Some(r) = o.laps.get(reference) else {
        return Vec::new();
    };
    let Some(brake) = r.channels.get("brake_pct") else {
        return Vec::new();
    };
    let speed = r.channels.get("speed_kmh");
    let n = o.grid.len();
    let rows = |m: f64| crate::compare::row_at(&o.grid, m);
    // The first row with the pedal off.
    let off_of = |b: usize| (b + 1).min(n - 1);
    let all = presses(brake);
    // The slowest point after each press, up to the next press at most:
    // two stops never share metres. Trailing the brake to the apex, the
    // slowest point can come before the pedal is off.
    let apexes: Vec<usize> = all
        .iter()
        .enumerate()
        .map(|(k, &(a, b))| {
            let off = off_of(b);
            let far = rows(o.grid[off] + APEX_M);
            let reach = all
                .get(k + 1)
                .map_or(far, |p| far.min(p.0.saturating_sub(1)))
                .max(off);
            speed
                .and_then(|v| (a..=reach).min_by(|&i, &j| v[i].total_cmp(&v[j])))
                .unwrap_or(off)
        })
        .collect();
    let mut out: Vec<Zone> = all
        .iter()
        .enumerate()
        .map(|(k, &(a, b))| {
            let off = off_of(b);
            let apex = apexes[k];
            let (first, last, _) = peak_rows(brake, (a, b));
            // From where the stop before ends at most.
            let before = k.checked_sub(1).map_or(0, |p| apexes[p].max(all[p].1 + 1));
            let lead = rows(o.grid[a] - LEAD_M).max(before).min(a);
            let cuts = [lead, a, first, last, off, apex.max(off)];
            let phases: Vec<Phase> = PHASES
                .iter()
                .zip(cuts.windows(2))
                .map(|(name, c)| Phase {
                    name,
                    from_m: o.grid[c[0]],
                    to_m: o.grid[c[1]],
                })
                .collect();
            let at = o.grid[apex];
            let corner = segs
                .iter()
                .find(|s| at >= s.from_m && at < s.to_m)
                .map_or_else(
                    || format!("{at:.0} m"),
                    |s| {
                        crate::compare::straight_into(&s.name)
                            .unwrap_or(&s.name)
                            .to_string()
                    },
                );
            let laps = o
                .laps
                .iter()
                .map(|l| {
                    let losses: Vec<f64> = cuts
                        .windows(2)
                        .map(|c| (l.time[c[1]] - l.time[c[0]]) - (r.time[c[1]] - r.time[c[0]]))
                        .collect();
                    let gap = |p: &(usize, usize)| (o.grid[p.0] - o.grid[a]).abs();
                    let press = l.channels.get("brake_pct").and_then(|lb| {
                        presses(lb)
                            .into_iter()
                            .filter(|p| gap(p) <= REACH_M)
                            .min_by(|p, q| gap(p).total_cmp(&gap(q)))
                    });
                    LapBrake {
                        lap: l.lap,
                        total_s: losses.iter().sum(),
                        losses,
                        shape: press.and_then(|p| shape(&o.grid, l, p, apex)),
                    }
                })
                .collect();
            Zone {
                corner,
                from_m: o.grid[lead],
                to_m: o.grid[apex.max(off)],
                apex_m: at,
                min_kmh: speed.map(|v| v[apex]),
                phases,
                laps,
            }
        })
        .collect();
    // A corner braked for twice: `T7`, `T7 2 回目`.
    let names: Vec<String> = out.iter().map(|z| z.corner.clone()).collect();
    for (i, z) in out.iter_mut().enumerate() {
        let n = names[..i].iter().filter(|c| **c == names[i]).count();
        if n > 0 {
            z.corner = format!("{} {} 回目", names[i], n + 1);
        }
    }
    out
}

/// A lap's pedal against the time since its own brake point: rows every
/// `dt` seconds from `-before` to `after`, NaN outside the lap.
pub fn pedal_by_time(
    l: &Aligned,
    onset_m: f64,
    grid: &[f64],
    key: &str,
    (before, after, dt): (f64, f64, f64),
) -> Option<Vec<f64>> {
    let v = l.channels.get(key)?;
    let i = grid
        .partition_point(|g| *g < onset_m)
        .min(grid.len().checked_sub(1)?);
    let t0 = l.time[i];
    let n = ((before + after) / dt).round() as usize + 1;
    Some(
        (0..n)
            .map(|k| {
                let t = t0 - before + k as f64 * dt;
                // Outside the lap, or no clock to read: unknown.
                let last = *l.time.last().unwrap_or(&f64::NAN);
                if !(t >= l.time[0] && t <= last) {
                    return f64::NAN;
                }
                // The last row at `t` or before: the next is after it.
                let from = l.time.partition_point(|&x| x <= t) - 1;
                match l.time.get(from + 1) {
                    Some(&t2) => {
                        let t1 = l.time[from];
                        v[from] + (v[from + 1] - v[from]) * (t - t1) / (t2 - t1)
                    }
                    None => v[from],
                }
            })
            .collect(),
    )
}

/// The middle value; none of none.
fn median(mut v: Vec<f64>) -> Option<f64> {
    v.retain(|x| x.is_finite());
    v.sort_by(f64::total_cmp);
    let n = v.len();
    match n {
        0 => None,
        _ if n % 2 == 1 => Some(v[n / 2]),
        _ => Some((v[n / 2 - 1] + v[n / 2]) / 2.0),
    }
}

/// The step a bias is moved by: half a point.
pub const BIAS_STEP: f64 = 0.005;

/// How sure an estimate is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Certainty {
    /// Seen the same way in several corners.
    Medium,
    /// Seen in few stops, or both ends reach the limit.
    Low,
}

/// Which end of the car runs out of grip first on the brakes, and what
/// half a point of bias off it would do.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BiasTrial {
    /// Front share of the braking now, and where it was read.
    pub now: f64,
    pub now_from: &'static str,
    /// Front share of the load where it stops hardest, where recorded: for
    /// reading only (the pressure and the load are not the same quantity:
    /// a bar makes a different torque front and rear).
    pub load: Option<f64>,
    /// Stops where only the front wheels, or only the rear, reach the limit.
    pub front_first: usize,
    pub rear_first: usize,
    /// Stops in all, over every lap.
    pub stops: usize,
    /// Metres locked ([`LOCK_SLIP`]) front and rear, over every lap.
    pub front_lock_m: f64,
    pub rear_lock_m: f64,
    /// None where neither end reaches the limit clearly first.
    pub suggest: Option<f64>,
    /// Seconds a lap at most, the mean over the laps; only where the
    /// certainty is medium.
    pub gain_s: Option<f64>,
    pub certainty: Certainty,
    pub assumptions: Vec<String>,
}

/// The bias for the session: over every stop of every lap, the end that
/// reaches the limit ([`LIMIT_SLIP`]) alone has too much, and the bias
/// moves [`BIAS_STEP`] off it where it does so at least twice as often as
/// the other end, and twice or more.
///
/// The gain, an upper bound: the end at its limit keeps its force and the
/// other end adds the step, so the stop is `now / (now - step)` (front
/// first) harder, held at the peak; until the other end reaches its limit
/// too. Medium certainty where it is seen in 3 stops or more of 2
/// corners or more, and the other end never reaches the limit first.
///
/// None where neither the brake pressures nor `setup_bias` tell the bias.
pub fn try_bias(zones: &[Zone], setup_bias: Option<f64>) -> Option<BiasTrial> {
    let stops: Vec<(usize, &Shape)> = zones
        .iter()
        .enumerate()
        .flat_map(|(z, zone)| {
            zone.laps
                .iter()
                .filter_map(move |l| Some((z, l.shape.as_ref()?)))
        })
        .collect();
    let laps = zones.iter().map(|z| z.laps.len()).max().unwrap_or(0).max(1);
    // A share of the front, strictly between none and all: a pressure
    // channel that reads zero says nothing of the balance.
    let share = |p: &f64| *p > 0.0 && *p < 1.0;
    let pressures = stops.iter().filter_map(|(_, s)| s.front_pressure).collect();
    let (now, now_from) = match median(pressures).filter(share) {
        Some(p) => (p, "ブレーキ圧"),
        None => (setup_bias.filter(share)?, "セットアップ"),
    };
    let load = median(stops.iter().filter_map(|(_, s)| s.front_load).collect());
    // At its limit while the other end, read too, is not.
    let alone =
        |mine: Option<f64>, other: Option<f64>| mine.is_some_and(|m| m > 0.0) && other == Some(0.0);
    let front: Vec<&(usize, &Shape)> = stops
        .iter()
        .filter(|(_, s)| alone(s.front_slip_m, s.rear_slip_m))
        .collect();
    let rear: Vec<&(usize, &Shape)> = stops
        .iter()
        .filter(|(_, s)| alone(s.rear_slip_m, s.front_slip_m))
        .collect();
    let clear = |a: usize, b: usize| a >= 2 && a >= 2 * b;
    let (limited, other, suggest, per_s) = if clear(front.len(), rear.len()) {
        (&front, rear.len(), Some(now - BIAS_STEP), BIAS_STEP / now)
    } else if clear(rear.len(), front.len()) {
        (
            &rear,
            front.len(),
            Some(now + BIAS_STEP),
            BIAS_STEP / (1.0 - now),
        )
    } else {
        (&front, 0, None, 0.0)
    };
    let corners = {
        let mut z: Vec<usize> = limited.iter().map(|(z, _)| *z).collect();
        z.dedup();
        z.len()
    };
    let certainty = if suggest.is_some() && limited.len() >= 3 && corners >= 2 && other == 0 {
        Certainty::Medium
    } else {
        Certainty::Low
    };
    let gain_s = (certainty == Certainty::Medium)
        .then(|| limited.iter().map(|(_, s)| s.hold_s * per_s).sum::<f64>() / laps as f64);
    let mut assumptions = Vec::new();
    if suggest.is_some() {
        assumptions.push(
            "片方だけが限界（ABS が効く）なら、もう片方のタイヤにはグリップが残っている"
                .to_string(),
        );
        assumptions.push(
            "限界の側の力はそのまま、もう片方が増やした分だけ減速が増える（上限: もう片方も限界に達すると止まる）"
                .to_string(),
        );
        assumptions.push("縮むのはピークを保っている時間だけ".to_string());
    }
    if now_from == "セットアップ" {
        assumptions.push("前後の制動力の比はセットアップのブレーキバランスのまま".to_string());
    }
    Some(BiasTrial {
        now,
        now_from,
        load,
        front_first: front.len(),
        rear_first: rear.len(),
        stops: stops.len(),
        front_lock_m: stops.iter().filter_map(|(_, s)| s.front_lock_m).sum(),
        rear_lock_m: stops.iter().filter_map(|(_, s)| s.rear_lock_m).sum(),
        suggest,
        gain_s,
        certainty,
        assumptions,
    })
}

/// The bias of a setup, as a front share: `56.5 %`, `56.5` and `0.565`
/// read the same. None where the setup has no brake bias.
pub fn setup_bias(rows: &[crate::race::SetupRow]) -> Option<f64> {
    let row = rows
        .iter()
        .find(|r| crate::race::label(&r.name) == "ブレーキバランス")?;
    let num: String = row
        .value
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let v: f64 = num.parse().ok()?;
    Some(if v > 1.0 { v / 100.0 } else { v })
}

/// Where a lap loses most in a stop, and what its pedal did there.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Advice {
    pub phase: &'static str,
    pub loss_s: f64,
    pub said: String,
}

/// Losses under this are noise.
pub const MIN_LOSS_S: f64 = 0.01;
/// Differences of the pedal under these are the same: seconds to the
/// peak or off it, seconds held, metres on the brake turning, G held.
pub const SAME_S: f64 = 0.03;
pub const SAME_M: f64 = 5.0;
pub const SAME_G: f64 = 0.03;
/// Peaks of the pedal this close are the same press.
pub const SAME_PCT: f64 = 1.0;

/// What a lap says where its pedal is the reference's.
pub const SAME_PEDAL: &str = "踏み方は基準と同じ。差は速度かライン";

/// The part of a stop lap `lap` loses most in against the reference, and
/// what to do with the pedal there, as a target. None where it loses
/// under [`MIN_LOSS_S`] in every part, or has no press near the
/// reference's.
pub fn advice(z: &Zone, lap: usize) -> Option<Advice> {
    let l = z.laps.get(lap)?;
    let (r, s) = (z.laps.first()?.shape.as_ref()?, l.shape.as_ref()?);
    let (i, loss) = l
        .losses
        .iter()
        .copied()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    if loss < MIN_LOSS_S {
        return None;
    }
    let early = r.onset_m - s.onset_m;
    let same = SAME_PEDAL.to_string();
    let said = match PHASES[i] {
        "ブレーキ前" if early >= 1.0 => format!(
            "{early:.0} m 早く踏み始めている。基準の {:.0} m まで待つ",
            r.onset_m
        ),
        "ブレーキ前" => {
            "ブレーキまでの速度が低い: 前のコーナーの立ち上がりで失っている".to_string()
        }
        "踏み込み" if s.to_peak_s - r.to_peak_s >= SAME_S => format!(
            "ピークまで {:.2} s（基準 {:.2} s）。{:.2} s でピークまで踏み込む",
            s.to_peak_s, r.to_peak_s, r.to_peak_s
        ),
        "保持" if s.peak_pct < r.peak_pct - 5.0 => format!(
            "ピークが {:.0} %（基準 {:.0} %）。{:.0} % まで踏む",
            s.peak_pct, r.peak_pct, r.peak_pct
        ),
        "保持" if r.hold_s - s.hold_s >= SAME_S => format!(
            "ピークの保持 {:.2} s（基準 {:.2} s）。{:.2} s まで保つ",
            s.hold_s, r.hold_s, r.hold_s
        ),
        "保持" => match (s.hold_decel_g, r.hold_decel_g) {
            (Some(a), Some(b)) if a < b - SAME_G && s.peak_pct < r.peak_pct - SAME_PCT => {
                format!(
                    "保持中の減速 {a:.2} G（基準 {b:.2} G）。ピークも {:.0} %（基準 {:.0} %）と弱い: {:.0} % まで踏む",
                    s.peak_pct, r.peak_pct, r.peak_pct
                )
            }
            (Some(a), Some(b)) if a < b - SAME_G => format!(
                "保持中の減速 {a:.2} G（基準 {b:.2} G）。踏力は同じ: 進入の速度かラインの差"
            ),
            _ => same,
        },
        "抜き" if s.reapplies > 0 => format!(
            "抜く途中で {} 回踏み直している。一度で滑らかに抜く",
            s.reapplies
        ),
        "抜き" if (s.release_s - r.release_s).abs() >= SAME_S => format!(
            "抜きに {:.2} s（基準 {:.2} s）。{:.0} m で離し終える",
            s.release_s, r.release_s, r.release_m
        ),
        "旋回" if r.trail_m - s.trail_m >= SAME_M => format!(
            "旋回中のブレーキ {:.0} m（基準 {:.0} m）。頂点の近くまで少し残す",
            s.trail_m, r.trail_m
        ),
        "旋回" if s.trail_m - r.trail_m >= SAME_M => format!(
            "旋回中のブレーキ {:.0} m（基準 {:.0} m）。もっと早く抜く",
            s.trail_m, r.trail_m
        ),
        _ => same,
    };
    Some(Advice {
        phase: PHASES[i],
        loss_s: loss,
        said,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn presses_join_short_lifts_and_leave_out_brushes() {
        let mut b = vec![0.0; 60];
        // A stop with a lift of 5 rows in it.
        for v in &mut b[5..15] {
            *v = 80.0;
        }
        for v in &mut b[20..25] {
            *v = 40.0;
        }
        // A brush.
        for v in &mut b[40..44] {
            *v = 15.0;
        }
        // On to the end.
        for v in &mut b[55..] {
            *v = 20.0;
        }
        assert_eq!(presses(&b), [(5, 24), (55, 59)]);
        let mut apart = vec![0.0; 40];
        for v in &mut apart[0..5] {
            *v = 30.0;
        }
        for v in &mut apart[16..20] {
            *v = 30.0;
        }
        assert_eq!(presses(&apart), [(0, 4), (16, 19)], "a gap of 11 rows");
        apart[15] = 30.0;
        assert_eq!(presses(&apart), [(0, 19)], "a gap of 10 rows");
        assert_eq!(presses(&[4.9, 100.0, 4.9]), [(1, 1)]);
        assert_eq!(presses(&[19.9, 19.9]), Vec::<(usize, usize)>::new());
        assert_eq!(presses(&[20.0]), [(0, 0)]);
    }

    #[test]
    fn it_reads_the_pedal_the_car_and_each_wheel() {
        for k in [
            "brake_pct",
            "throttle_pct",
            "speed_kmh",
            "long_g",
            "lat_g",
            "steer_deg",
            "yaw_dps",
            "vel_x_mps",
            "vel_y_mps",
            "lf_speed_kmh",
            "rf_load_n",
            "lr_brake_bar",
            "rr_speed_kmh",
        ] {
            assert!(reads(k), "{k}");
        }
        for k in ["gear", "lf_temp_m_c", "xx_speed_kmh", "rpm"] {
            assert!(!reads(k), "{k}");
        }
    }

    #[test]
    fn a_second_press_rises_ten_points_after_falling_ten() {
        assert_eq!(reapplies(&[90.0, 80.0, 90.0]), 1);
        assert_eq!(reapplies(&[90.0, 80.1, 90.0]), 0, "fell 9.9");
        assert_eq!(reapplies(&[90.0, 80.0, 89.9]), 0, "rose 9.9");
        assert_eq!(reapplies(&[90.0, 80.0, 70.0, 80.0]), 1, "from the lowest");
        assert_eq!(reapplies(&[90.0, 80.0, 90.0, 80.0, 90.0]), 2);
        assert_eq!(reapplies(&[50.0, 90.0, 60.0, 40.0]), 0, "a release");
        assert_eq!(reapplies(&[90.0, 85.0, 95.0]), 0, "never fell 10");
        assert_eq!(reapplies(&[]), 0);
    }

    fn lap(n: usize, lap: i32, f: impl Fn(usize) -> [(&'static str, f64); 9]) -> Aligned {
        let mut channels: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        for i in 0..n {
            for (k, v) in f(i) {
                channels.entry(k.to_string()).or_default().push(v);
            }
        }
        // 1 m a row at 25 m/s, slowed to 10 m/s between rows 100 and 140.
        let mut time = vec![0.0];
        for i in 1..n {
            let v = if (100..140).contains(&i) { 10.0 } else { 25.0 };
            time.push(time[i - 1] + 1.0 / v);
        }
        Aligned {
            session: "s".into(),
            lap,
            time_s: None,
            time,
            channels,
        }
    }

    fn stop(onset: usize, lock: bool) -> impl Fn(usize) -> [(&'static str, f64); 9] {
        move |i| {
            let on = (onset..onset + 30).contains(&i);
            let brake = if !on {
                0.0
            } else if i < onset + 5 {
                20.0 * (i - onset + 1) as f64
            } else if i < onset + 20 {
                100.0
            } else {
                100.0 - 9.0 * (i - onset - 19) as f64
            };
            let speed = if (100..140).contains(&i) { 36.0 } else { 90.0 };
            let wheel = if lock && on && brake >= 100.0 {
                speed * 0.9
            } else {
                speed
            };
            [
                ("brake_pct", brake),
                ("speed_kmh", speed + if i == 135 { -10.0 } else { 0.0 }),
                ("long_g", if on { -brake / 50.0 } else { 0.0 }),
                ("lat_g", if i >= onset + 20 { 0.5 } else { 0.0 }),
                ("steer_deg", if i >= onset + 20 { 10.0 } else { 0.0 }),
                ("yaw_dps", if i >= onset + 20 { 15.0 } else { 0.0 }),
                ("lf_speed_kmh", wheel),
                ("rf_speed_kmh", speed),
                ("lr_speed_kmh", speed),
            ]
        }
    }

    #[test]
    fn a_stop_is_cut_where_the_reference_pedal_changes() {
        let grid: Vec<f64> = (0..200).map(|i| i as f64).collect();
        let o = Overlay {
            grid: grid.clone(),
            laps: vec![lap(200, 1, stop(110, false)), lap(200, 2, stop(105, true))],
        };
        let segs = [
            Segment {
                name: "T1 手前".into(),
                from_m: 0.0,
                to_m: 120.0,
            },
            Segment {
                name: "T1".into(),
                from_m: 120.0,
                to_m: 200.0,
            },
        ];
        let z = zones(&o, &segs, 0);
        assert_eq!(z.len(), 1);
        let z = &z[0];
        assert_eq!(z.corner, "T1");
        assert_eq!((z.from_m, z.apex_m, z.to_m), (10.0, 135.0, 140.0));
        assert_eq!(z.min_kmh, Some(26.0));
        let cuts: Vec<(f64, f64)> = z.phases.iter().map(|p| (p.from_m, p.to_m)).collect();
        // Onset 110, 90 % of the peak from 114, held to 130, off at 140;
        // the apex at 135 is before the pedal is off: no turn part.
        assert_eq!(
            cuts,
            [
                (10.0, 110.0),
                (110.0, 114.0),
                (114.0, 130.0),
                (130.0, 140.0),
                (140.0, 140.0)
            ]
        );
        let r = &z.laps[0];
        assert_eq!(r.losses, [0.0; 5]);
        let s = r.shape.as_ref().unwrap();
        assert_eq!((s.onset_m, s.release_m, s.peak_pct), (110.0, 140.0, 100.0));
        assert!((s.to_peak_s - 0.4).abs() < 1e-9, "{}", s.to_peak_s);
        assert!((s.hold_s - 1.6).abs() < 1e-9, "{}", s.hold_s);
        assert!((s.release_s - 0.94).abs() < 1e-9, "{}", s.release_s);
        assert_eq!(s.trail_m, 10.0);
        // Held from 114 to 130: 100 % for 16 rows, then 91 %.
        let held = (16.0 * 100.0 + 91.0) / 17.0 / 50.0;
        assert!((s.hold_decel_g.unwrap() - held).abs() < 1e-12);
        // A row of G lost in the hold is left out, not the whole mean.
        let mut gap = o.clone();
        gap.laps[0].channels.get_mut("long_g").unwrap()[120] = f64::NAN;
        let z2 = zones(&gap, &segs, 0);
        let g = z2[0].laps[0].shape.as_ref().unwrap().hold_decel_g.unwrap();
        assert!(g.is_finite() && (g - held).abs() < 0.1, "{g}");
        assert_eq!((s.front_slip_m, s.rear_slip_m), (Some(0.0), Some(0.0)));
        assert_eq!((s.front_lock_m, s.rear_lock_m), (Some(0.0), Some(0.0)));
        assert_eq!(s.min_kmh, Some(26.0));
        assert_eq!(s.turn, Some(1.5));
        assert_eq!((s.front_load, s.front_pressure), (None, None));
        assert_eq!(s.entry_kmh, Some(36.0));
        let other = z.laps[1].shape.as_ref().unwrap();
        assert_eq!(other.onset_m, 105.0);
        assert_eq!(other.front_slip_m, Some(16.0), "10 % slow: ABS, not locked");
        assert_eq!(other.front_lock_m, Some(0.0));
        assert_eq!(other.rear_slip_m, Some(0.0), "lr turns; rr not recorded");
        assert_eq!(z.laps[1].lap, 2);
        assert!((z.laps[1].total_s - z.laps[1].losses.iter().sum::<f64>()).abs() < 1e-12);
    }

    #[test]
    fn two_stops_for_one_corner_never_share_metres() {
        // Brakes at 60 and again at 110; the slowest point is at 135,
        // after the second.
        let l = lap(200, 1, |i| {
            let mut v = stop(110, false)(i);
            if (60..70).contains(&i) {
                v[0].1 = 50.0;
            }
            v
        });
        let o = Overlay {
            grid: (0..200).map(|i| i as f64).collect(),
            laps: vec![l],
        };
        let z = zones(&o, &[], 0);
        assert_eq!(z.len(), 2);
        // Every row from 100 to 109 is as slow: the first is the apex.
        assert_eq!((z[0].from_m, z[0].apex_m, z[0].to_m), (0.0, 100.0, 100.0));
        assert_eq!(
            (z[1].from_m, z[1].apex_m),
            (100.0, 135.0),
            "from the stop before"
        );
    }

    #[test]
    fn a_lap_with_no_press_near_has_no_shape() {
        let grid: Vec<f64> = (0..300).map(|i| i as f64).collect();
        let o = Overlay {
            grid,
            laps: vec![lap(300, 1, stop(110, false)), lap(300, 2, stop(191, false))],
        };
        let z = zones(&o, &[], 0);
        assert_eq!(z[0].corner, "135 m");
        assert!(z[0].laps[1].shape.is_none(), "81 m away");
        let near = Overlay {
            grid: (0..300).map(|i| i as f64).collect(),
            laps: vec![lap(300, 1, stop(110, false)), lap(300, 2, stop(190, false))],
        };
        assert_eq!(
            zones(&near, &[], 0)[0].laps[1]
                .shape
                .as_ref()
                .unwrap()
                .onset_m,
            190.0
        );
        assert!(zones(&near, &[], 5).is_empty());
    }

    #[test]
    fn the_pedal_against_the_time_since_the_brake_point() {
        let l = lap(200, 1, stop(110, false));
        let grid: Vec<f64> = (0..200).map(|i| i as f64).collect();
        let v = pedal_by_time(&l, 110.0, &grid, "brake_pct", (0.08, 0.2, 0.04)).unwrap();
        // 0.1 s a row here: 0.08 s back is a fifth of the way from the
        // row before.
        assert_eq!(v.len(), 8);
        assert!((v[0] - 4.0).abs() < 1e-9, "{}", v[0]);
        assert_eq!(v[2], 20.0, "the brake point");
        assert!((v[7] - 60.0).abs() < 1e-9, "{}", v[7]);
        assert!(pedal_by_time(&l, 110.0, &grid, "nope", (0.1, 0.1, 0.1)).is_none());
        let early = pedal_by_time(&l, 0.0, &grid, "brake_pct", (1.0, 0.0, 0.5)).unwrap();
        assert!(early[0].is_nan() && early[2] == 0.0);
        // A lap with no clock (a trace kept without times): unknown, not a
        // crash.
        let mut lost = l.clone();
        lost.time = vec![f64::NAN; lost.time.len()];
        let v = pedal_by_time(&lost, 110.0, &grid, "brake_pct", (0.08, 0.2, 0.04)).unwrap();
        assert!(v.iter().all(|x| x.is_nan()));
    }

    fn shaped(f: impl Fn(&mut Shape)) -> Shape {
        let mut s = Shape {
            onset_m: 100.0,
            release_m: 150.0,
            peak_pct: 100.0,
            to_peak_s: 0.1,
            hold_s: 1.0,
            hold_m: 40.0,
            release_s: 0.5,
            trail_m: 10.0,
            reapplies: 0,
            hold_decel_g: Some(2.0),
            front_slip_m: Some(0.0),
            rear_slip_m: Some(0.0),
            front_lock_m: Some(0.0),
            rear_lock_m: Some(0.0),
            turn: None,
            front_load: Some(0.55),
            front_pressure: Some(0.58),
            entry_kmh: None,
            min_kmh: None,
        };
        f(&mut s);
        s
    }

    fn zone(laps: Vec<(Vec<f64>, Shape)>) -> Zone {
        Zone {
            corner: "T1".into(),
            from_m: 0.0,
            to_m: 200.0,
            apex_m: 160.0,
            min_kmh: None,
            phases: Vec::new(),
            laps: laps
                .into_iter()
                .enumerate()
                .map(|(i, (losses, shape))| LapBrake {
                    lap: i as i32 + 1,
                    total_s: losses.iter().sum(),
                    losses,
                    shape: Some(shape),
                })
                .collect(),
        }
    }

    /// A lap from its channels on a grid of 2 m rows, 0.1 s apart.
    fn channels(rows: &[(&str, Vec<f64>)]) -> (Vec<f64>, Aligned) {
        let n = rows[0].1.len();
        let l = Aligned {
            session: "s".into(),
            lap: 1,
            time_s: None,
            time: (0..n).map(|i| i as f64 * 0.1).collect(),
            channels: rows
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        };
        ((0..n).map(|i| i as f64 * 2.0).collect(), l)
    }

    #[test]
    fn a_press_read_at_its_edges() {
        let n = 20;
        let mut brake = vec![0.0; n];
        for (i, v) in [
            50.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0, 60.0, 30.0,
        ]
        .into_iter()
        .enumerate()
        {
            brake[5 + i] = v;
        }
        let mut speed = vec![100.0; n];
        speed[9] = 10.0;
        let mut lf = speed.clone();
        lf[7] = 100.0 * (1.0 - LIMIT_SLIP);
        lf[8] = 91.0;
        lf[9] = 0.0;
        let mut lr = speed.clone();
        lr[10] = 79.9;
        let at9 = |x: f64, y: f64| {
            let mut v = vec![y; n];
            v[9] = x;
            v
        };
        let mut lat = vec![0.0; n];
        for v in &mut lat[12..=14] {
            *v = TURN_G;
        }
        let (grid, l) = channels(&[
            ("brake_pct", brake),
            ("speed_kmh", speed.clone()),
            ("lat_g", lat),
            ("lf_speed_kmh", lf),
            ("rf_speed_kmh", speed.clone()),
            ("lr_speed_kmh", lr),
            ("rr_speed_kmh", speed),
            ("lf_load_n", at9(300.0, 250.0)),
            ("rf_load_n", at9(300.0, 250.0)),
            ("lr_load_n", at9(200.0, 250.0)),
            ("rr_load_n", at9(200.0, 250.0)),
            ("lf_brake_bar", at9(70.0, 50.0)),
            ("rf_brake_bar", at9(70.0, 50.0)),
            ("lr_brake_bar", at9(30.0, 50.0)),
            ("rr_brake_bar", at9(30.0, 50.0)),
        ]);
        let s = shape(&grid, &l, (5, 14), 16).unwrap();
        // Near the peak from 6 to 12; off at 15.
        assert_eq!((s.onset_m, s.release_m, s.hold_m), (10.0, 30.0, 12.0));
        assert_eq!(s.trail_m, 6.0, "3 rows of 2 m at the turning G");
        // 92 is not under 8 % slow; 91 is; at 10 km/h nothing counts.
        assert_eq!((s.front_slip_m, s.front_lock_m), (Some(2.0), Some(0.0)));
        assert_eq!((s.rear_slip_m, s.rear_lock_m), (Some(2.0), Some(2.0)));
        // Without long G the hardest is the middle of the hold.
        assert_eq!(s.front_load, Some(0.6));
        assert_eq!(s.front_pressure, Some(0.7));
        assert_eq!(s.hold_decel_g, None);
        assert_eq!(front_share(&l, "load_n", 99), None);
        let (_, zero) = channels(&[
            ("lf_x", vec![0.0]),
            ("rf_x", vec![0.0]),
            ("lr_x", vec![0.0]),
            ("rr_x", vec![0.0]),
        ]);
        assert_eq!(front_share(&zero, "x", 0), None);
        // A press to the end of the lap, the apex past it.
        let end = shape(&grid, &l, (15, 19), 25).unwrap();
        assert_eq!((end.release_m, end.min_kmh), (38.0, Some(100.0)));
    }

    #[test]
    fn stops_at_the_edges_of_the_lap_and_of_the_stretches() {
        // Presses at 20-29, 60-69 and 290-299 (to the end). The slowest
        // after the first at 35; after the second at 100, within APEX_M
        // of its pedal off, not the 10 km/h at 280 past it.
        let n = 300;
        let mut brake = vec![0.0; n];
        for r in [20..30, 60..70, 290..300] {
            for v in &mut brake[r] {
                *v = 100.0;
            }
        }
        let mut speed = vec![200.0; n];
        speed[35] = 50.0;
        speed[100] = 60.0;
        speed[280] = 10.0;
        let (_, l) = channels(&[("brake_pct", brake), ("speed_kmh", speed)]);
        let o = Overlay {
            grid: (0..n).map(|i| i as f64).collect(),
            laps: vec![l],
        };
        let segs = [
            Segment {
                name: "A".into(),
                from_m: 0.0,
                to_m: 35.0,
            },
            Segment {
                name: "B".into(),
                from_m: 35.0,
                to_m: 300.0,
            },
        ];
        let z = zones(&o, &segs, 0);
        let names: Vec<&str> = z.iter().map(|z| z.corner.as_str()).collect();
        assert_eq!(names, ["B", "B 2 回目", "B 3 回目"]);
        assert_eq!(z[0].apex_m, 35.0, "on the stretch's first metre");
        // The second is led in from the first's slowest point.
        assert_eq!((z[1].from_m, z[1].apex_m, z[1].to_m), (35.0, 100.0, 100.0));
        assert_eq!(z[2].from_m, 190.0, "100 m ahead");
        assert_eq!(z[2].to_m, 299.0, "off at the end of the lap");
        let mut brake = vec![0.0; 100];
        for v in &mut brake[10..30] {
            *v = 100.0;
        }
        for v in &mut brake[50..60] {
            *v = 100.0;
        }
        let (_, l) = channels(&[("brake_pct", brake), ("speed_kmh", vec![100.0; 100])]);
        let o = Overlay {
            grid: (0..100).map(|i| i as f64).collect(),
            laps: vec![l],
        };
        // The stop before ends at its pedal off, its slowest point earlier.
        assert_eq!(zones(&o, &[], 0)[1].from_m, 30.0);
    }

    #[test]
    fn each_lap_is_read_at_its_press_nearest_the_reference() {
        let press = |at: &[usize]| {
            let mut b = vec![0.0; 300];
            for &a in at {
                for v in &mut b[a..a + 10] {
                    *v = 100.0;
                }
            }
            channels(&[("brake_pct", b), ("speed_kmh", vec![100.0; 300])]).1
        };
        let o = Overlay {
            grid: (0..300).map(|i| i as f64).collect(),
            laps: vec![press(&[150]), press(&[110, 160])],
        };
        let z = zones(&o, &[], 0);
        assert_eq!(z[0].laps[1].shape.as_ref().unwrap().onset_m, 160.0);
    }

    #[test]
    fn the_pedal_between_rows_and_past_the_lap() {
        // A curve, so a line through the wrong rows does not land on it.
        let v: Vec<f64> = (0..10).map(|i| (i * i) as f64).collect();
        let (grid, l) = channels(&[("brake_pct", v)]);
        let p = pedal_by_time(&l, 4.0, &grid, "brake_pct", (0.05, 0.75, 0.05)).unwrap();
        assert!((p[0] - 2.5).abs() < 1e-9, "{}", p[0]);
        assert!((p[1] - 4.0).abs() < 1e-9, "{}", p[1]);
        // 0.9 s is the last row: its value; past it, nothing.
        assert!((p[15] - 81.0).abs() < 1e-9, "{}", p[15]);
        assert!(p[16].is_nan());
        // Two rows at the same time: the later.
        let (grid, mut l) = channels(&[("brake_pct", vec![0.0, 10.0, 20.0, 30.0])]);
        l.time = vec![0.0, 0.1, 0.1, 0.2];
        let p = pedal_by_time(&l, 0.0, &grid, "brake_pct", (0.0, 0.1, 0.1)).unwrap();
        assert_eq!(p, [0.0, 20.0]);
    }

    #[test]
    fn an_inside_wheel_is_slower_without_slipping() {
        // 36 km/h on the brake, turning 1.25 rad/s (8 m radius): the inside
        // wheel rolls at 10 - 1.25 * 0.8 = 9 m/s, 32.4 km/h.
        let rows = |inside: f64, yaw: f64| {
            let mut ch: BTreeMap<String, Vec<f64>> = BTreeMap::new();
            for (k, v) in [
                ("speed_kmh", 36.0),
                ("brake_pct", 50.0),
                ("yaw_dps", yaw),
                ("lf_speed_kmh", inside),
                ("rf_speed_kmh", 39.6),
            ] {
                ch.insert(k.into(), vec![v; 3]);
            }
            Aligned {
                session: "s".into(),
                lap: 1,
                time_s: None,
                time: vec![0.0, 0.1, 0.2],
                channels: ch,
            }
        };
        let turning = 1.25_f64.to_degrees();
        let front = |l: &Aligned, slip: f64| locked(l, (0, 2), ["lf", "rf"], 1.0, slip);
        assert_eq!(front(&rows(32.4, turning), LIMIT_SLIP), Some(0.0));
        assert_eq!(
            front(&rows(32.4, 0.0), LIMIT_SLIP),
            Some(3.0),
            "straight: slipping"
        );
        // Locking still shows inside the turn: 8 % under its rolling speed.
        assert_eq!(front(&rows(32.4 * 0.919, turning), LIMIT_SLIP), Some(3.0));
        assert_eq!(front(&rows(32.4 * 0.921, turning), LIMIT_SLIP), Some(0.0));
        assert_eq!(
            front(&rows(32.4, f64::NAN), LIMIT_SLIP),
            Some(3.0),
            "no yaw read"
        );
    }

    #[test]
    fn the_middle_value() {
        assert_eq!(median(vec![5.0, 1.0, 4.0, 2.0, 3.0]), Some(3.0));
        assert_eq!(median(vec![3.0, f64::NAN, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(vec![4.0, 1.0]), Some(2.5));
        assert_eq!(median(vec![]), None);
    }

    /// A stop where the front (`f`) or the rear reaches the limit for
    /// `m` metres.
    fn slips(f: f64, r: f64) -> Shape {
        shaped(|s| {
            s.front_slip_m = Some(f);
            s.rear_slip_m = Some(r);
        })
    }

    #[test]
    fn the_end_that_reaches_the_limit_alone_gets_less_brake() {
        let laps = |a: Shape, b: Shape| zone(vec![(vec![0.0; 5], a), (vec![0.0; 5], b)]);
        let z = vec![
            laps(slips(5.0, 0.0), slips(3.0, 0.0)),
            laps(slips(4.0, 0.0), slips(0.0, 0.0)),
            laps(slips(2.0, 2.0), shaped(|s| s.front_lock_m = Some(6.0))),
        ];
        let t = try_bias(&z, Some(0.6)).unwrap();
        assert_eq!(
            (t.now, t.now_from, t.load),
            (0.58, "ブレーキ圧", Some(0.55))
        );
        assert_eq!((t.front_first, t.rear_first, t.stops), (3, 0, 6));
        assert_eq!((t.front_lock_m, t.rear_lock_m), (6.0, 0.0));
        assert!((t.suggest.unwrap() - 0.575).abs() < 1e-12);
        assert_eq!(t.certainty, Certainty::Medium);
        // Three stops held a second each, a step of 0.5 / 58 harder, over
        // two laps.
        let want = 3.0 * (0.005 / 0.58) / 2.0;
        assert!((t.gain_s.unwrap() - want).abs() < 1e-12, "{:?}", t.gain_s);
        assert_eq!(t.assumptions.len(), 3);
        // One corner only: low, and no seconds.
        let one = try_bias(&z[..1], None).unwrap();
        assert_eq!((one.front_first, one.certainty), (2, Certainty::Low));
        assert_eq!(one.suggest.map(|b| (b * 1000.0).round()), Some(575.0));
        assert_eq!(one.gain_s, None);
        // Twice as often is enough; less is not.
        let rear = vec![
            laps(slips(0.0, 3.0), slips(0.0, 3.0)),
            laps(slips(1.0, 0.0), slips(0.0, 0.0)),
        ];
        let t = try_bias(&rear, None).unwrap();
        assert!((t.suggest.unwrap() - 0.585).abs() < 1e-12, "off the rear");
        assert_eq!(t.certainty, Certainty::Low, "the front was first once");
        let even = vec![
            laps(slips(0.0, 3.0), slips(0.0, 3.0)),
            laps(slips(1.0, 0.0), slips(1.0, 0.0)),
        ];
        let t = try_bias(&even, None).unwrap();
        assert_eq!((t.suggest, t.gain_s), (None, None));
        assert!(t.assumptions.is_empty());
        // Off the rear, sure: 3 stops in 2 corners, the front never first.
        let rear = vec![
            laps(slips(0.0, 3.0), slips(0.0, 3.0)),
            laps(slips(0.0, 1.0), slips(0.0, 0.0)),
        ];
        let t = try_bias(&rear, None).unwrap();
        assert_eq!(t.certainty, Certainty::Medium);
        let want = 3.0 * (0.005 / (1.0 - 0.58)) / 2.0;
        assert!((t.gain_s.unwrap() - want).abs() < 1e-12, "{:?}", t.gain_s);
        // 2 stops in 2 corners are not enough.
        let two = vec![
            laps(slips(0.0, 3.0), slips(0.0, 0.0)),
            laps(slips(0.0, 1.0), slips(0.0, 0.0)),
        ];
        assert_eq!(try_bias(&two, None).unwrap().certainty, Certainty::Low);
        let once = vec![laps(slips(1.0, 0.0), slips(0.0, 0.0))];
        assert_eq!(try_bias(&once, None).unwrap().suggest, None, "seen once");
    }

    #[test]
    fn with_no_pressure_the_setup_tells_the_bias() {
        let z = vec![zone(vec![(
            vec![0.0; 5],
            shaped(|s| {
                s.front_pressure = None;
                s.front_load = None;
            }),
        )])];
        assert_eq!(try_bias(&z, None), None, "no bias known");
        let t = try_bias(&z, Some(0.70)).unwrap();
        assert_eq!((t.now, t.now_from, t.load), (0.70, "セットアップ", None));
        assert_eq!(t.suggest, None, "nothing at the limit");
        assert_eq!(t.assumptions.len(), 1);
        assert_eq!(try_bias(&[], Some(0.5)).unwrap().stops, 0);
        // A share of none or all is no balance: the setup's, if sound.
        for p in [0.0, 1.0] {
            let z = vec![zone(vec![(
                vec![0.0; 5],
                shaped(|s| s.front_pressure = Some(p)),
            )])];
            assert_eq!(try_bias(&z, Some(0.7)).unwrap().now_from, "セットアップ");
            assert_eq!(try_bias(&z, Some(1.0)), None);
            assert_eq!(try_bias(&z, Some(0.0)), None);
        }
    }

    #[test]
    fn an_end_not_read_is_not_the_other_at_its_limit() {
        let laps = |a: Shape, b: Shape| zone(vec![(vec![0.0; 5], a), (vec![0.0; 5], b)]);
        let front_only = |f: f64| {
            shaped(|s| {
                s.front_slip_m = Some(f);
                s.rear_slip_m = None;
            })
        };
        let z = vec![
            laps(front_only(5.0), front_only(3.0)),
            laps(front_only(4.0), front_only(2.0)),
        ];
        let t = try_bias(&z, None).unwrap();
        assert_eq!((t.front_first, t.rear_first, t.suggest), (0, 0, None));
    }

    #[test]
    fn a_setup_bias_reads_as_a_front_share() {
        let row = |name: &str, value: &str| crate::race::SetupRow {
            group: "Brakes".into(),
            name: name.into(),
            value: value.into(),
            before: None,
            delta: None,
        };
        assert_eq!(
            setup_bias(&[row("BrakePressureBias", "56.5%")]),
            Some(0.565)
        );
        assert_eq!(setup_bias(&[row("BrakeBias", "0.565")]), Some(0.565));
        assert_eq!(setup_bias(&[row("BrakeBias", "1.0")]), Some(1.0));
        assert_eq!(setup_bias(&[row("BrakePressureBias", "-")]), None);
        assert_eq!(setup_bias(&[row("RearWing", "56")]), None);
    }

    #[test]
    fn advice_names_the_part_lost_most_in() {
        let r = shaped(|_| {});
        let z = |losses: Vec<f64>, s: Shape| zone(vec![(vec![0.0; 5], r.clone()), (losses, s)]);
        let said = |losses: Vec<f64>, s: Shape| {
            advice(&z(losses, s), 1).map(|a| a.said).unwrap_or_default()
        };
        let part = |i: usize| {
            let mut v = vec![0.0; 5];
            v[i] = 0.03;
            v
        };
        assert_eq!(
            advice(&z(part(0), shaped(|s| s.onset_m = 99.0)), 1).map(|a| (a.phase, a.said)),
            Some((
                "ブレーキ前",
                "1 m 早く踏み始めている。基準の 100 m まで待つ".into()
            ))
        );
        assert_eq!(
            said(part(0), shaped(|s| s.onset_m = 99.1)),
            "ブレーキまでの速度が低い: 前のコーナーの立ち上がりで失っている"
        );
        assert_eq!(
            said(part(1), shaped(|s| s.to_peak_s = 0.13)),
            "ピークまで 0.13 s（基準 0.10 s）。0.10 s でピークまで踏み込む"
        );
        assert_eq!(said(part(1), shaped(|s| s.to_peak_s = 0.129)), SAME_PEDAL);
        assert_eq!(
            said(part(2), shaped(|s| s.peak_pct = 94.9)),
            "ピークが 95 %（基準 100 %）。100 % まで踏む"
        );
        assert_eq!(
            said(
                part(2),
                shaped(|s| {
                    s.peak_pct = 95.0;
                    s.hold_s = 0.97;
                })
            ),
            "ピークの保持 0.97 s（基準 1.00 s）。1.00 s まで保つ"
        );
        assert_eq!(
            said(part(2), shaped(|s| s.hold_decel_g = Some(1.969))),
            "保持中の減速 1.97 G（基準 2.00 G）。踏力は同じ: 進入の速度かラインの差"
        );
        // A peak a little under the reference's is the reason, not the line.
        let weak = |pct| {
            said(
                part(2),
                shaped(|s| {
                    s.hold_decel_g = Some(1.969);
                    s.peak_pct = pct;
                }),
            )
        };
        assert_eq!(
            weak(98.9),
            "保持中の減速 1.97 G（基準 2.00 G）。ピークも 99 %（基準 100 %）と弱い: 100 % まで踏む"
        );
        assert_eq!(
            weak(99.0),
            "保持中の減速 1.97 G（基準 2.00 G）。踏力は同じ: 進入の速度かラインの差"
        );
        // Exactly the margin less, or less than it: the same.
        for g in [2.0 - SAME_G, 1.99] {
            assert_eq!(
                said(
                    part(2),
                    shaped(|s| {
                        s.hold_decel_g = Some(g);
                        s.peak_pct = 98.9;
                    })
                ),
                SAME_PEDAL
            );
        }
        assert_eq!(
            said(
                part(2),
                shaped(|s| {
                    s.hold_decel_g = Some(1.971);
                    s.hold_s = 0.971;
                })
            ),
            SAME_PEDAL,
            "under 3 hundredths of a G and of a second"
        );
        assert_eq!(
            said(
                part(2),
                shaped(|s| {
                    s.hold_decel_g = Some(2.0 - SAME_G);
                    s.hold_s = 0.971;
                })
            ),
            SAME_PEDAL,
            "exactly 3 hundredths of a G"
        );
        assert_eq!(said(part(2), shaped(|s| s.hold_decel_g = None)), SAME_PEDAL);
        assert_eq!(
            said(part(3), shaped(|s| s.reapplies = 2)),
            "抜く途中で 2 回踏み直している。一度で滑らかに抜く"
        );
        assert_eq!(
            said(part(3), shaped(|s| s.release_s = 0.47)),
            "抜きに 0.47 s（基準 0.50 s）。150 m で離し終える"
        );
        assert_eq!(said(part(3), shaped(|s| s.release_s = 0.471)), SAME_PEDAL);
        assert_eq!(
            said(part(4), shaped(|s| s.trail_m = 5.0)),
            "旋回中のブレーキ 5 m（基準 10 m）。頂点の近くまで少し残す"
        );
        assert_eq!(
            said(part(4), shaped(|s| s.trail_m = 15.0)),
            "旋回中のブレーキ 15 m（基準 10 m）。もっと早く抜く"
        );
        assert_eq!(said(part(4), shaped(|s| s.trail_m = 14.9)), SAME_PEDAL);
        assert_eq!(said(part(4), shaped(|s| s.trail_m = 5.1)), SAME_PEDAL);
        assert_eq!(
            advice(&z(vec![0.0099, 0.0, 0.0, 0.0, 0.0], shaped(|_| {})), 1),
            None
        );
        let a = advice(&z(vec![0.01, 0.0, 0.0, 0.0, 0.0], shaped(|_| {})), 1).unwrap();
        assert_eq!(a.loss_s, 0.01);
        let mut none = z(vec![0.5; 5], shaped(|_| {}));
        none.laps[1].shape = None;
        assert_eq!(advice(&none, 1), None);
        assert_eq!(advice(&none, 2), None);
    }

    fn rows_of(cols: &[(&str, Vec<f64>)]) -> Aligned {
        Aligned {
            session: "s".into(),
            lap: 1,
            time_s: None,
            time: (0..cols[0].1.len()).map(|i| i as f64 * 0.1).collect(),
            channels: cols
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        }
    }

    #[test]
    fn each_row_says_whether_an_axle_locks() {
        // 100 km/h straight on the brake: rolling 100, LOCK_SLIP 20 % is
        // under 80. 79.9 locks, 80 does not; off the brake or at 10 km/h
        // nothing does.
        let l = rows_of(&[
            ("speed_kmh", vec![100.0, 100.0, 100.0, 10.0, 100.0]),
            (
                "brake_pct",
                vec![50.0, 50.0, PEDAL_ON_PCT - 0.1, 50.0, PEDAL_ON_PCT],
            ),
            ("lf_speed_kmh", vec![79.9, 80.0, 50.0, 1.0, 79.0]),
            ("rf_speed_kmh", vec![100.0; 5]),
        ]);
        assert_eq!(
            locking(&l, ["lf", "rf"], LOCK_SLIP),
            Some(vec![true, false, false, false, true])
        );
        assert_eq!(locking(&l, ["lr", "rr"], LOCK_SLIP), None);
        let no_brake = rows_of(&[("speed_kmh", vec![100.0]), ("lf_speed_kmh", vec![1.0])]);
        assert_eq!(locking(&no_brake, ["lf", "rf"], LOCK_SLIP), None);
        let no_speed = rows_of(&[("brake_pct", vec![100.0]), ("lf_speed_kmh", vec![1.0])]);
        assert_eq!(locking(&no_speed, ["lf", "rf"], LOCK_SLIP), None);
    }
}
