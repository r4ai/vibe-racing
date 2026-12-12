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
/// A wheel this much slower than the car is locking (or held by ABS).
pub const LOCK_SLIP: f64 = 0.08;
/// Lateral G from which the car is turning while it brakes.
pub const TURN_G: f64 = 0.3;
/// Steering below this many degrees says nothing about the balance.
pub const MIN_STEER_DEG: f64 = 2.0;
/// A rise of the pedal by this many points after falling as far is a
/// second press.
pub const REAPPLY_PCT: f64 = 10.0;

/// The channels the analysis reads: the pedal, speed and G, steering and
/// yaw, and each wheel's speed, load and brake pressure.
pub fn reads(key: &str) -> bool {
    matches!(
        key,
        "brake_pct" | "speed_kmh" | "long_g" | "lat_g" | "steer_deg" | "yaw_dps"
    ) || ["lf_", "rf_", "lr_", "rr_"].iter().any(|w| {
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
    pub peak_decel_g: Option<f64>,
    /// Metres with a front or a rear wheel locking, on the brake.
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
        } else if v > high {
            high = v;
        } else if v <= high - REAPPLY_PCT {
            fell = true;
            low = v;
        }
    }
    count
}

/// Metres (rows of the grid) where an axle's slower wheel turns
/// [`LOCK_SLIP`] slower than the car, on the brake. None where the axle's
/// wheel speeds are not recorded.
fn locked(l: &Aligned, rows: (usize, usize), axle: [&str; 2], step: f64) -> Option<f64> {
    let speed = l.channels.get("speed_kmh")?;
    let brake = l.channels.get("brake_pct")?;
    let wheels: Vec<&Vec<f64>> = axle
        .iter()
        .filter_map(|w| l.channels.get(&format!("{w}_speed_kmh")))
        .collect();
    if wheels.is_empty() {
        return None;
    }
    let n = (rows.0..=rows.1)
        .filter(|&i| {
            brake[i] >= PEDAL_ON_PCT
                && speed[i] > 10.0
                && wheels
                    .iter()
                    .any(|w| w[i].is_finite() && w[i] < speed[i] * (1.0 - LOCK_SLIP))
        })
        .count();
    Some(n as f64 * step)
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
    let step = grid.get(1).map_or(1.0, |s| s - grid[0]);
    let long = l.channels.get("long_g");
    let lat = l.channels.get("lat_g");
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
        peak_decel_g: long.map(|g| {
            g[a..=b]
                .iter()
                .map(|v| -v)
                .fold(f64::NEG_INFINITY, f64::max)
        }),
        front_lock_m: locked(l, (a, b), ["lf", "rf"], step),
        rear_lock_m: locked(l, (a, b), ["lr", "rr"], step),
        turn: turn(l, (first, apex.max(first))),
        front_load: front_share(l, "load_n", (first + last) / 2),
        front_pressure: front_share(l, "brake_bar", (first + last) / 2),
        entry_kmh: l.channels.get("speed_kmh").map(|v| v[a]),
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
    let step = o.grid.get(1).map_or(1.0, |s| s - o.grid[0]);
    let rows = |m: f64| (m / step).round().clamp(0.0, (n - 1) as f64) as usize;
    let mut out: Vec<Zone> = presses(brake)
        .into_iter()
        .map(|(a, b)| {
            let off = (b + 1).min(n - 1);
            let reach = rows(o.grid[off] + APEX_M);
            // Trailing the brake to the apex, the slowest point can come
            // before the pedal is off.
            let apex = speed
                .and_then(|v| (a..=reach).min_by(|&i, &j| v[i].total_cmp(&v[j])))
                .unwrap_or(off);
            let (first, last, _) = peak_rows(brake, (a, b));
            let lead = rows(o.grid[a] - LEAD_M);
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
                    |s| s.name.trim_end_matches(" 手前").to_string(),
                );
            let laps = o
                .laps
                .iter()
                .map(|l| {
                    let losses: Vec<f64> = cuts
                        .windows(2)
                        .map(|c| (l.time[c[1]] - l.time[c[0]]) - (r.time[c[1]] - r.time[c[0]]))
                        .collect();
                    let press = l.channels.get("brake_pct").and_then(|lb| {
                        presses(lb)
                            .into_iter()
                            .filter(|p| (o.grid[p.0] - o.grid[a]).abs() <= REACH_M)
                            .min_by(|p, q| {
                                (o.grid[p.0] - o.grid[a])
                                    .abs()
                                    .total_cmp(&(o.grid[q.0] - o.grid[a]).abs())
                            })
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
    for i in 1..out.len() {
        let n = out[..i]
            .iter()
            .filter(|z| z.corner == out[i].corner)
            .count();
        if n > 0 {
            out[i].corner = format!("{} {} 回目", out[i].corner, n + 1);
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
    let mut from = 0;
    Some(
        (0..n)
            .map(|k| {
                let t = t0 - before + k as f64 * dt;
                // The times rise along the grid.
                while from + 1 < l.time.len() && l.time[from + 1] <= t {
                    from += 1;
                }
                if t < l.time[0] || t > *l.time.last().unwrap_or(&0.0) {
                    return f64::NAN;
                }
                match (l.time.get(from), l.time.get(from + 1)) {
                    (Some(&t1), Some(&t2)) if t2 > t1 => {
                        v[from] + (v[from + 1] - v[from]) * (t - t1) / (t2 - t1)
                    }
                    _ => v[from],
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

/// Share of the best stop a bias gives, in a model where each axle can
/// brake in proportion to the load on it: the axle that runs out first
/// sets the limit. 1 at the ideal (the front share of the load).
pub fn limit(bias: f64, ideal: f64) -> f64 {
    (ideal / bias).min((1.0 - ideal) / (1.0 - bias))
}

/// Front share of the load at the limit where the loads are not recorded:
/// a front-engined GT car (47 % on the front standing) with its centre of
/// gravity at 15 % of its wheelbase high, at `decel_g`.
pub fn assumed_ideal(decel_g: f64) -> f64 {
    ASSUMED_FRONT + ASSUMED_HEIGHT * decel_g
}

/// Front share of the weight standing, assumed.
pub const ASSUMED_FRONT: f64 = 0.47;
/// Height of the centre of gravity over the wheelbase, assumed.
pub const ASSUMED_HEIGHT: f64 = 0.15;
/// The step a bias is moved by: half a point.
pub const BIAS_STEP: f64 = 0.005;

/// How sure an estimate is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Certainty {
    /// Measured from the car and seen in more than one corner.
    Medium,
    /// Leans on assumptions, or seen once.
    Low,
}

/// Moving the brake bias, and what the model says it would do.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BiasTrial {
    /// Front share of the braking now, and where it was read.
    pub now: f64,
    pub now_from: &'static str,
    /// Front share of the load at the limit, and where it was read.
    pub ideal: f64,
    pub ideal_from: &'static str,
    pub suggest: f64,
    /// Metres a lap with a front or rear wheel locking.
    pub front_lock_m: f64,
    pub rear_lock_m: f64,
    /// How the gain is worked out: the load on each end, or the locking.
    pub model: &'static str,
    /// The limit of the stop after against now: 1.01 is 1 % more (1 where
    /// the locking sets the gain).
    pub decel_ratio: f64,
    /// Seconds a lap the model gives back.
    pub gain_s: f64,
    pub certainty: Certainty,
    pub assumptions: Vec<String>,
}

/// What half a point of brake bias would do for lap `lap` (an index of the
/// zones' laps). The end that locks has too much: the bias moves off it.
/// With no locking, it moves toward the front share of the load.
///
/// The gain: where the load agrees with the locking (or nothing locks),
/// by [`limit`], the time held at the peak shortened as the limit rises,
/// in the stops at the limit. Where the load says the other way (the
/// tyres of the end with less load grip more than its load gives them, as
/// wide rear tyres do), the load cannot tell how far: the time locked
/// costs [`LOCK_COST`] of the stop, and half a point halves it.
///
/// None where neither the brake pressures nor `setup_bias` tell the bias.
pub fn try_bias(zones: &[Zone], lap: usize, setup_bias: Option<f64>) -> Option<BiasTrial> {
    let shapes: Vec<&Shape> = zones
        .iter()
        .filter_map(|z| z.laps.get(lap)?.shape.as_ref())
        .collect();
    let (now, now_from) = match median(shapes.iter().filter_map(|s| s.front_pressure).collect()) {
        Some(p) => (p, "ブレーキ圧"),
        None => (setup_bias?, "セットアップ"),
    };
    let decel = median(shapes.iter().filter_map(|s| s.peak_decel_g).collect()).unwrap_or(1.0);
    let (ideal, ideal_from) = match median(shapes.iter().filter_map(|s| s.front_load).collect()) {
        Some(l) => (l, "荷重"),
        None => (assumed_ideal(decel), "仮定"),
    };
    let front: f64 = shapes.iter().filter_map(|s| s.front_lock_m).sum();
    let rear: f64 = shapes.iter().filter_map(|s| s.rear_lock_m).sum();
    let locks = front + rear > 0.0;
    let forward = if front != rear {
        rear > front
    } else {
        ideal > now
    };
    let suggest = if forward {
        now + BIAS_STEP
    } else {
        now - BIAS_STEP
    };
    // The locking of the end that has too much, in each stop.
    let too_much = |s: &Shape| {
        if forward {
            s.rear_lock_m
        } else {
            s.front_lock_m
        }
        .unwrap_or(0.0)
    };
    let at_limit: Vec<&&Shape> = shapes
        .iter()
        .filter(|s| !locks || too_much(s) > 0.0)
        .collect();
    let agrees = !locks || (ideal > now) == forward;
    let mut assumptions = Vec::new();
    let (model, ratio, gain_s) = if agrees {
        assumptions.push("車輪ごとのグリップは荷重に比例し、前後で同じ".to_string());
        assumptions.push("縮むのはピークを保っている時間だけ（踏み込みと抜きは同じ）".to_string());
        let ratio = (limit(suggest, ideal) / limit(now, ideal)).max(1.0);
        let gain = at_limit
            .iter()
            .map(|s| s.hold_s * (1.0 - 1.0 / ratio))
            .sum();
        ("荷重", ratio, gain)
    } else {
        assumptions.push(format!(
            "ロックしている間は減速が {:.0} % 落ちる",
            LOCK_COST * 100.0
        ));
        assumptions.push("半ポイントでロックが半分になる".to_string());
        assumptions.push(
            "荷重の配分ではこのロックを説明できない（ロックしない側のタイヤに余裕がある）"
                .to_string(),
        );
        let gain = at_limit
            .iter()
            .map(|s| {
                let locked = if s.hold_m > 0.0 {
                    (too_much(s) / s.hold_m).min(1.0)
                } else {
                    0.0
                };
                s.hold_s * locked * LOCK_COST * 0.5
            })
            .sum();
        ("ロック", 1.0, gain)
    };
    if !locks {
        assumptions.push("どのブレーキでも限界まで踏めている（ロックの記録がない）".to_string());
    }
    if ideal_from == "仮定" {
        assumptions.push(format!(
            "前の重量配分 {:.0} %、重心の高さはホイールベースの {:.0} %（荷重の記録がない）",
            ASSUMED_FRONT * 100.0,
            ASSUMED_HEIGHT * 100.0
        ));
    }
    if now_from == "セットアップ" {
        assumptions.push("前後の制動力の比はセットアップのブレーキバランスのまま".to_string());
    }
    let certainty = if model == "荷重" && ideal_from == "荷重" && locks && at_limit.len() > 1 {
        Certainty::Medium
    } else {
        Certainty::Low
    };
    Some(BiasTrial {
        now,
        now_from,
        ideal,
        ideal_from,
        suggest,
        front_lock_m: front,
        rear_lock_m: rear,
        model,
        decel_ratio: ratio,
        gain_s,
        certainty,
        assumptions,
    })
}

/// What locking costs of the stop while it lasts, assumed: a tyre past
/// its peak slip grips a little less.
pub const LOCK_COST: f64 = 0.03;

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

/// The part of a stop lap `lap` loses most in against the reference, and
/// what its pedal did there, in words. None where it loses under
/// [`MIN_LOSS_S`] in every part, or has no press near the reference's.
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
    let said = match PHASES[i] {
        "ブレーキ前" if early >= 1.0 => format!("{early:.0} m 早く踏み始めている"),
        "ブレーキ前" => "ブレーキまでの速度が低い（前の立ち上がり）".to_string(),
        "踏み込み" => format!(
            "ピークまで {:.2} s（基準 {:.2} s）。もっと素早く踏み込む",
            s.to_peak_s, r.to_peak_s
        ),
        "保持" if s.peak_pct < r.peak_pct - 5.0 => format!(
            "ピークが {:.0} %（基準 {:.0} %）。もっと強く踏む",
            s.peak_pct, r.peak_pct
        ),
        "保持" => match (s.peak_decel_g, r.peak_decel_g) {
            (Some(a), Some(b)) if a < b - 0.03 => {
                format!("最大減速 {a:.2} G（基準 {b:.2} G）。止める力が足りない")
            }
            _ => format!("ピークを {:.2} s 保持（基準 {:.2} s）", s.hold_s, r.hold_s),
        },
        "抜き" if s.reapplies > 0 => format!("抜く途中で {} 回踏み直している", s.reapplies),
        "抜き" => format!("抜きに {:.2} s（基準 {:.2} s）", s.release_s, r.release_s),
        _ => format!(
            "旋回中のブレーキ {:.0} m（基準 {:.0} m）",
            s.trail_m, r.trail_m
        ),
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
            "speed_kmh",
            "long_g",
            "lat_g",
            "steer_deg",
            "yaw_dps",
            "lf_speed_kmh",
            "rf_load_n",
            "lr_brake_bar",
            "rr_speed_kmh",
        ] {
            assert!(reads(k), "{k}");
        }
        for k in ["throttle_pct", "lf_temp_m_c", "xx_speed_kmh", "rpm"] {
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
        assert_eq!(s.peak_decel_g, Some(2.0));
        assert_eq!((s.front_lock_m, s.rear_lock_m), (Some(0.0), Some(0.0)));
        assert_eq!(s.turn, Some(1.5));
        assert_eq!((s.front_load, s.front_pressure), (None, None));
        assert_eq!(s.entry_kmh, Some(36.0));
        let other = z.laps[1].shape.as_ref().unwrap();
        assert_eq!(other.onset_m, 105.0);
        assert_eq!(other.front_lock_m, Some(16.0));
        assert_eq!(other.rear_lock_m, Some(0.0), "lr turns; rr not recorded");
        assert_eq!(z.laps[1].lap, 2);
        assert!((z.laps[1].total_s - z.laps[1].losses.iter().sum::<f64>()).abs() < 1e-12);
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
            peak_decel_g: Some(2.0),
            front_lock_m: Some(0.0),
            rear_lock_m: Some(0.0),
            turn: None,
            front_load: Some(0.55),
            front_pressure: Some(0.58),
            entry_kmh: None,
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

    #[test]
    fn the_axle_that_runs_out_first_sets_the_limit() {
        assert_eq!(limit(0.5, 0.5), 1.0);
        assert!(
            (limit(0.6, 0.5) - 0.5 / 0.6).abs() < 1e-12,
            "too much front"
        );
        assert!((limit(0.4, 0.5) - 0.5 / 0.6).abs() < 1e-12, "too much rear");
        assert!((assumed_ideal(2.0) - 0.77).abs() < 1e-12);
        assert_eq!(median(vec![3.0, f64::NAN, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(vec![4.0, 1.0]), Some(2.5));
        assert_eq!(median(vec![]), None);
    }

    #[test]
    fn the_end_that_locks_gets_less_brake() {
        let front = |m: f64| shaped(|s| s.front_lock_m = Some(m));
        let z = vec![
            zone(vec![(vec![0.0; 5], front(5.0))]),
            zone(vec![(vec![0.0; 5], front(3.0))]),
            zone(vec![(vec![0.0; 5], front(0.0))]),
        ];
        let t = try_bias(&z, 0, Some(0.6)).unwrap();
        assert_eq!(
            (t.now, t.now_from, t.ideal, t.ideal_from),
            (0.58, "ブレーキ圧", 0.55, "荷重")
        );
        assert!((t.suggest - 0.575).abs() < 1e-12);
        assert_eq!((t.front_lock_m, t.rear_lock_m), (8.0, 0.0));
        let ratio = limit(0.575, 0.55) / limit(0.58, 0.55);
        assert!((t.decel_ratio - ratio).abs() < 1e-12);
        // Two stops lock: a second held at the peak each, shortened.
        assert!(
            (t.gain_s - 2.0 * (1.0 - 1.0 / ratio)).abs() < 1e-12,
            "{}",
            t.gain_s
        );
        assert_eq!(t.certainty, Certainty::Medium);
        assert_eq!(t.assumptions.len(), 2);
        // Seen once: low.
        assert_eq!(
            try_bias(&z[..1], 0, None).unwrap().certainty,
            Certainty::Low
        );
        assert_eq!(t.model, "荷重");
        // The rear locks though the load says the front has too much: the
        // locking sets the way and the gain.
        let rear = vec![
            zone(vec![(vec![0.0; 5], shaped(|s| s.rear_lock_m = Some(10.0)))]),
            zone(vec![(vec![0.0; 5], shaped(|s| s.rear_lock_m = Some(80.0)))]),
            zone(vec![(vec![0.0; 5], shaped(|s| s.hold_m = 0.0))]),
        ];
        let t = try_bias(&rear, 0, None).unwrap();
        assert!((t.suggest - 0.585).abs() < 1e-12);
        assert_eq!((t.model, t.decel_ratio), ("ロック", 1.0));
        // A quarter of a second's hold locked, then all of it.
        let want = (0.25 + 1.0) * LOCK_COST * 0.5;
        assert!((t.gain_s - want).abs() < 1e-12, "{}", t.gain_s);
        assert_eq!(t.assumptions.len(), 3);
        assert_eq!(t.certainty, Certainty::Low);
        assert_eq!(try_bias(&rear, 1, None), None, "no such lap");
    }

    #[test]
    fn with_no_locking_the_load_says_which_way() {
        let z = vec![zone(vec![(
            vec![0.0; 5],
            shaped(|s| {
                s.front_pressure = None;
                s.front_load = None;
            }),
        )])];
        assert_eq!(try_bias(&z, 0, None), None, "no bias known");
        let t = try_bias(&z, 0, Some(0.70)).unwrap();
        assert_eq!((t.now_from, t.ideal_from), ("セットアップ", "仮定"));
        assert!((t.ideal - 0.77).abs() < 1e-12);
        assert!((t.suggest - 0.705).abs() < 1e-12, "toward the ideal");
        assert!(t.gain_s > 0.0, "every stop counts with no locking");
        assert_eq!(t.assumptions.len(), 5);
        assert_eq!(t.certainty, Certainty::Low);
        let back = try_bias(&z, 0, Some(0.80)).unwrap();
        assert!((back.suggest - 0.795).abs() < 1e-12);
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
        assert_eq!(setup_bias(&[row("BrakePressureBias", "-")]), None);
        assert_eq!(setup_bias(&[row("RearWing", "56")]), None);
    }

    #[test]
    fn advice_names_the_part_lost_most_in() {
        let r = shaped(|_| {});
        let z = |losses: Vec<f64>, s: Shape| zone(vec![(vec![0.0; 5], r.clone()), (losses, s)]);
        let said = |losses: Vec<f64>, s: Shape| advice(&z(losses, s), 1).map(|a| (a.phase, a.said));
        assert_eq!(
            said(vec![0.02, 0.0, 0.0, 0.0, 0.0], shaped(|s| s.onset_m = 97.0)),
            Some(("ブレーキ前", "3 m 早く踏み始めている".into()))
        );
        assert_eq!(
            said(
                vec![0.02, 0.0, 0.0, 0.0, 0.0],
                shaped(|s| s.onset_m = 100.0)
            )
            .unwrap()
            .1,
            "ブレーキまでの速度が低い（前の立ち上がり）"
        );
        assert_eq!(
            said(
                vec![0.0, 0.03, 0.01, 0.0, 0.0],
                shaped(|s| s.to_peak_s = 0.25)
            )
            .unwrap()
            .1,
            "ピークまで 0.25 s（基準 0.10 s）。もっと素早く踏み込む"
        );
        assert_eq!(
            said(
                vec![0.0, 0.0, 0.03, 0.0, 0.0],
                shaped(|s| s.peak_pct = 94.9)
            )
            .unwrap()
            .1,
            "ピークが 95 %（基準 100 %）。もっと強く踏む"
        );
        assert_eq!(
            said(
                vec![0.0, 0.0, 0.03, 0.0, 0.0],
                shaped(|s| s.peak_pct = 95.0)
            )
            .unwrap()
            .1,
            "ピークを 1.00 s 保持（基準 1.00 s）"
        );
        assert_eq!(
            said(
                vec![0.0, 0.0, 0.03, 0.0, 0.0],
                shaped(|s| s.peak_decel_g = Some(1.96))
            )
            .unwrap()
            .1,
            "最大減速 1.96 G（基準 2.00 G）。止める力が足りない"
        );
        assert_eq!(
            said(
                vec![0.0, 0.0, 0.03, 0.0, 0.0],
                shaped(|s| s.peak_decel_g = Some(1.97))
            )
            .unwrap()
            .1,
            "ピークを 1.00 s 保持（基準 1.00 s）",
            "3 hundredths of a G is the same"
        );
        assert_eq!(
            said(vec![0.0, 0.0, 0.0, 0.03, 0.0], shaped(|s| s.reapplies = 2))
                .unwrap()
                .1,
            "抜く途中で 2 回踏み直している"
        );
        assert_eq!(
            said(
                vec![0.0, 0.0, 0.0, 0.03, 0.0],
                shaped(|s| s.release_s = 0.8)
            )
            .unwrap()
            .1,
            "抜きに 0.80 s（基準 0.50 s）"
        );
        assert_eq!(
            said(vec![0.0, 0.0, 0.0, 0.0, 0.03], shaped(|s| s.trail_m = 4.0))
                .unwrap()
                .1,
            "旋回中のブレーキ 4 m（基準 10 m）"
        );
        assert_eq!(said(vec![0.0099, 0.0, 0.0, 0.0, 0.0], shaped(|_| {})), None);
        let a = advice(&z(vec![0.01, 0.0, 0.0, 0.0, 0.0], shaped(|_| {})), 1).unwrap();
        assert_eq!(a.loss_s, 0.01);
        let mut none = z(vec![0.5; 5], shaped(|_| {}));
        none.laps[1].shape = None;
        assert_eq!(advice(&none, 1), None);
        assert_eq!(advice(&none, 2), None);
    }
}
