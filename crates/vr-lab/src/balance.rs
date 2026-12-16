//! How much the car turns for the steering it is given: understeer and
//! oversteer by part of the corner and by speed, and what in the setup a
//! lean of the balance asks for.
//!
//! A car that grips turns as its geometry says: the steering needed is the
//! steering ratio times the wheelbase times the curvature of its path (yaw
//! rate over speed). Steering more than that is understeer, less (or
//! against the turn) is oversteer. Games do not publish the ratio or the
//! wheelbase, so their product is fitted on the reference lap, together
//! with the lap's understeer gradient: steering = gain × curvature +
//! gradient × lateral G. Different speeds tell the two apart, as a slow
//! corner turns tight at little G and a fast one wide at much. The fit
//! takes the middle of the slow corners only (of all but the fast ones
//! where too few), the car off the pedals and with little downforce: there
//! the balance is the mechanical one, and the rest is read against it. The angle is at the
//! steering wheel, in degrees.

use crate::lap::SPEED_BANDS;
use serde::Serialize;

use crate::brake::Zone;
use crate::compare::{Aligned, Overlay};
use crate::stats::PEDAL_ON_PCT;

/// The parts of a corner: on the brakes, off both pedals or balancing on
/// the throttle, on the power.
pub const PHASES: [&str; 3] = ["進入", "旋回", "立ち上がり"];
/// Throttle from which the car is on the power, and the push forward that
/// it must give where recorded: flat out through a fast turn the car is in
/// the middle of it, not leaving it.
pub const POWER_PCT: f64 = 50.0;
pub const POWER_G: f64 = 0.05;
/// Slower than this the geometry says little; less G is not a corner.
pub const MIN_KMH: f64 = 54.0;
pub const CORNER_G: f64 = 0.3;
/// Rows a fit needs.
pub const FIT_ROWS: usize = 50;
/// The spread of speeds a fit needs, km/h: at one speed curvature and G
/// rise together and the steering cannot be split between them.
pub const FIT_SPREAD_KMH: f64 = 10.0;
/// Seconds a cell of the table needs, a part of a corner.
pub const CELL_S: f64 = 0.5;
pub const PART_S: f64 = 0.2;
/// Gradients (steering degrees per G) apart by this, and by
/// [`LEAN_SHARE`] of the middle of the slow corners, lean the car.
pub const LEAN_DEG_PER_G: f64 = 3.0;
pub const LEAN_SHARE: f64 = 0.25;
/// A corner's gradient within this of the reference is the same.
pub const SAME_PER_G: f64 = 3.0;
/// A lap leaning the same way in this share of the corners has the car or
/// the tyres changed, not the driving: said once for the lap.
pub const SHIFT_SHARE: f64 = 0.6;

/// The car's steering against its path, fitted on one lap.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Gain {
    /// Steering degrees per degree of path curvature per metre: steering
    /// ratio × wheelbase.
    pub gain: f64,
    /// Steering degrees more per G of cornering: the lap's understeer
    /// gradient.
    pub gradient: f64,
    /// -1 where the steering and the yaw rate count left the other way.
    pub sign: f64,
    /// -1 where the lateral G and the yaw rate do.
    pub lat_sign: f64,
}

/// A part of the corners in a speed band.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Cell {
    /// Time-weighted mean understeer, steering degrees: below zero is
    /// oversteer.
    pub deg: f64,
    /// The same per G of cornering.
    pub per_g: f64,
    pub lat_g: f64,
    pub seconds: f64,
}

/// One lap: by part (rows) and speed band (columns), then each part over
/// all speeds.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LapBalance {
    pub lap: i32,
    pub cells: [[Option<Cell>; 3]; 3],
    pub parts: [Option<Cell>; 3],
}

/// One corner: each lap's understeer per G in each part.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CornerBalance {
    pub corner: String,
    pub from_m: f64,
    pub to_m: f64,
    /// The reference first.
    pub laps: Vec<[Option<f64>; 3]>,
    /// Each lap's largest body slip angle in each part, degrees: how far
    /// the car pointed off the way it went. None without the car's
    /// sideways speed.
    pub slip: Vec<[Option<f64>; 3]>,
}

/// A lean of the balance and the change that answers it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Setup {
    pub symptom: &'static str,
    pub change: &'static str,
    /// The numbers it rests on.
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Balance {
    pub fit: Gain,
    /// The reference first.
    pub laps: Vec<LapBalance>,
    /// All laps together.
    pub all: LapBalance,
    pub corners: Vec<CornerBalance>,
    pub setup: Vec<Setup>,
}

struct Rows<'a> {
    steer: &'a [f64],
    yaw: &'a [f64],
    speed: &'a [f64],
    lat: &'a [f64],
}

fn rows(l: &Aligned) -> Option<Rows<'_>> {
    Some(Rows {
        steer: l.channels.get("steer_deg")?,
        yaw: l.channels.get("yaw_dps")?,
        speed: l.channels.get("speed_kmh")?,
        lat: l.channels.get("lat_g")?,
    })
}

/// Rows in a corner fast enough to read: path curvature (degrees per
/// metre, unsigned), steering into the turn and lateral G. The G must pull
/// the way the car yaws: where they disagree the car is changing
/// direction, and the steering says nothing of its balance.
fn cornering(r: &Rows, i: usize, sign: f64, lat_sign: f64) -> Option<(f64, f64, f64)> {
    let (s, y, v, g) = (r.steer[i], r.yaw[i], r.speed[i], r.lat[i]);
    if !(s.is_finite() && y.is_finite() && v.is_finite() && g.is_finite()) {
        return None;
    }
    // The signs are ±1: compared rather than multiplied.
    if v < MIN_KMH
        || g.abs() < CORNER_G
        || y == 0.0
        || (g.signum() == lat_sign) != (y.signum() == 1.0)
    {
        return None;
    }
    let into = if y.signum() == sign { s } else { -s };
    Some((y.abs() / (v / 3.6), into, g.abs()))
}

/// The gain and gradient of `l`, fitted in the middle of the slow
/// corners, or of all but the fast ones where too few: none without steering, yaw, speed and
/// lateral G, or with too few corners to fit.
pub fn fit(l: &Aligned) -> Option<Gain> {
    let r = rows(l)?;
    let n = r.steer.len();
    let against = |a: &[f64]| {
        let sum: f64 = (0..n)
            .filter(|&i| a[i].is_finite() && r.yaw[i].is_finite())
            .map(|i| a[i] * r.yaw[i])
            .sum();
        sum.signum()
    };
    let (sign, lat_sign) = (against(r.steer), against(r.lat));
    // The middle of the slow corners, or of all but the fast ones where
    // too few: on the pedals and with downforce the balance changes with
    // what is measured.
    let mid = |top: f64| -> Vec<(usize, (f64, f64, f64))> {
        (0..n)
            .filter(|&i| part(l, i) == 1 && r.speed[i] < top)
            .filter_map(|i| cornering(&r, i, sign, lat_sign).map(|p| (i, p)))
            .collect()
    };
    let slow = mid(SPEED_BANDS[0].2);
    let pts = if slow.len() >= FIT_ROWS {
        slow
    } else {
        mid(SPEED_BANDS[1].2)
    };
    if pts.len() < FIT_ROWS {
        return None;
    }
    let speeds = pts.iter().map(|(i, _)| r.speed[*i]);
    let spread =
        speeds.clone().fold(f64::NEG_INFINITY, f64::max) - speeds.fold(f64::INFINITY, f64::min);
    if spread < FIT_SPREAD_KMH {
        return None;
    }
    let (mut xx, mut xg, mut gg, mut xy, mut gy) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for &(_, (x, y, g)) in &pts {
        xx += x * x;
        xg += x * g;
        gg += g * g;
        xy += x * y;
        gy += g * y;
    }
    let det = xx * gg - xg * xg;
    Some(Gain {
        gain: (xy * gg - gy * xg) / det,
        gradient: (gy * xx - xy * xg) / det,
        sign,
        lat_sign,
    })
}

/// The part of the corner a row is in.
fn part(l: &Aligned, i: usize) -> usize {
    let at = |k: &str| l.channels.get(k).map(|c| c[i]);
    if at("brake_pct").unwrap_or(0.0) >= PEDAL_ON_PCT {
        0
    } else if at("throttle_pct").unwrap_or(0.0) >= POWER_PCT
        && at("long_g").is_none_or(|g| g.is_nan() || g >= POWER_G)
    {
        2
    } else {
        1
    }
}

/// The largest body slip angle of `l` in each part between rows `range`,
/// degrees, fast enough to read ([`MIN_KMH`]).
pub fn slip(l: &Aligned, range: (usize, usize)) -> [Option<f64>; 3] {
    let mut out = [None; 3];
    let (Some(vx), Some(vy), Some(v)) = (
        l.channels.get("vel_x_mps"),
        l.channels.get("vel_y_mps"),
        l.channels.get("speed_kmh"),
    ) else {
        return out;
    };
    for i in range.0..range.1.min(v.len()) {
        if !(v[i] >= MIN_KMH && vx[i] > 0.0) {
            continue;
        }
        let b = vy[i].abs().atan2(vx[i]).to_degrees();
        if b.is_finite() {
            let p = &mut out[part(l, i)];
            *p = Some(p.map_or(b, |m: f64| m.max(b)));
        }
    }
    out
}

/// The speed band of `kmh`; an unknown speed counts as fast.
fn band(kmh: f64) -> usize {
    crate::lap::speed_band(kmh).unwrap_or(2)
}

/// Understeer at each row of `l` in steering degrees: NaN off the corners.
pub fn understeer(l: &Aligned, fit: &Gain) -> Vec<f64> {
    let Some(r) = rows(l) else {
        return vec![f64::NAN; l.time.len()];
    };
    (0..r.steer.len())
        .map(|i| {
            cornering(&r, i, fit.sign, fit.lat_sign).map_or(f64::NAN, |(x, y, _)| y - fit.gain * x)
        })
        .collect()
}

#[derive(Default, Clone, Copy)]
struct Sum {
    deg: f64,
    lat: f64,
    s: f64,
}

impl Sum {
    fn add(&mut self, u: f64, g: f64, dt: f64) {
        self.deg += u * dt;
        self.lat += g * dt;
        self.s += dt;
    }

    fn cell(&self, need: f64) -> Option<Cell> {
        (self.s >= need && self.lat > 0.0).then(|| Cell {
            deg: self.deg / self.s,
            per_g: self.deg / self.lat,
            lat_g: self.lat / self.s,
            seconds: self.s,
        })
    }
}

fn sums(laps: &[&Aligned], fit: &Gain, range: (usize, usize)) -> ([[Sum; 3]; 3], [Sum; 3]) {
    let mut cells = [[Sum::default(); 3]; 3];
    let mut parts = [Sum::default(); 3];
    for l in laps {
        let u = understeer(l, fit);
        let (Some(v), Some(g)) = (l.channels.get("speed_kmh"), l.channels.get("lat_g")) else {
            continue;
        };
        for i in range.0..range.1.min(u.len()) {
            if u[i].is_nan() {
                continue;
            }
            let (p, d) = (
                part(l, i),
                crate::lap::row_seconds(&l.time, i).unwrap_or(0.0),
            );
            cells[p][band(v[i])].add(u[i], g[i].abs(), d);
            parts[p].add(u[i], g[i].abs(), d);
        }
    }
    (cells, parts)
}

fn lap_balance(lap: i32, laps: &[&Aligned], fit: &Gain) -> LapBalance {
    let (cells, parts) = sums(laps, fit, (0, usize::MAX));
    LapBalance {
        lap,
        cells: cells.map(|row| row.map(|c| c.cell(CELL_S))),
        parts: parts.map(|c| c.cell(CELL_S)),
    }
}

/// The balance of every lap of `o` against the steering of the
/// `reference`, in the corners of `zones`; none where the reference has
/// no steering to fit.
pub fn balance(o: &Overlay, zones: &[Zone], reference: usize) -> Option<Balance> {
    let fit = fit(o.laps.get(reference)?)?;
    let laps: Vec<LapBalance> = o
        .laps
        .iter()
        .map(|l| lap_balance(l.lap, &[l], &fit))
        .collect();
    let every: Vec<&Aligned> = o.laps.iter().collect();
    let all = lap_balance(0, &every, &fit);
    let row = |m: f64| crate::compare::row_at(&o.grid, m);
    let corners = zones
        .iter()
        .enumerate()
        .map(|(k, z)| {
            let to_m = zones
                .get(k + 1)
                .map_or(o.grid.last().copied().unwrap_or(z.to_m), |n| n.from_m);
            let range = (row(z.from_m), row(to_m));
            CornerBalance {
                corner: z.corner.clone(),
                from_m: z.from_m,
                to_m,
                laps: o
                    .laps
                    .iter()
                    .map(|l| {
                        sums(&[l], &fit, range)
                            .1
                            .map(|s| s.cell(PART_S).map(|c| c.per_g))
                    })
                    .collect(),
                slip: o.laps.iter().map(|l| slip(l, range)).collect(),
            }
        })
        .collect();
    let setup = setup(&all);
    Some(Balance {
        fit,
        laps,
        all,
        corners,
        setup,
    })
}

/// The difference in gradient that leans the car: [`LEAN_DEG_PER_G`], or
/// [`LEAN_SHARE`] of the middle of the slow corners where more.
fn lean(base: f64) -> f64 {
    LEAN_DEG_PER_G.max(base.abs() * LEAN_SHARE)
}

/// What the lean of `b` asks of the setup: the fast corners against the
/// slow ones in the middle of the turn; more understeer on the brakes or
/// the power than in the middle; oversteer (below zero) on either. Less
/// understeer on the brakes than in the middle is the car rotating on its
/// load, not a fault.
pub fn setup(b: &LapBalance) -> Vec<Setup> {
    let mut out = Vec::new();
    let per_g = |c: &Option<Cell>| c.map(|c| c.per_g);
    let mid = &b.cells[1];
    let slow = per_g(&mid[0]).or(per_g(&mid[1]));
    if let (Some(lo), Some(hi)) = (slow, per_g(&mid[2])) {
        let why = format!("旋回中 高速 {hi:.1}°/G、低速 {lo:.1}°/G");
        if hi - lo >= lean(lo) {
            out.push(Setup {
                symptom: "高速コーナーほどアンダー",
                change: "空力バランスを前へ（前の車高を下げる、またはリアウイングを 1 段寝かせる）。リアが落ち着いている時だけ、1 段ずつ。全体のダウンフォースは減る",
                why,
            });
        } else if lo - hi >= lean(lo) {
            out.push(Setup {
                symptom: "高速コーナーほどリアが軽い",
                change: "リアウイングを 1 段立てる。直線は遅くなる",
                why,
            });
        }
    }
    let base = slow.unwrap_or(0.0);
    if let Some((e, m)) = against(&b.cells[0], mid) {
        let why = format!("進入 {e:.1}°/G、旋回 {m:.1}°/G");
        if e <= 0.0 {
            out.push(Setup {
                symptom: "進入でオーバー",
                change: "ブレーキバランスを前へ 0.5 % ずつ、またはエンジンブレーキを弱く",
                why,
            });
        } else if e - m >= lean(base) {
            out.push(Setup {
                symptom: "進入でアンダー",
                change: "ブレーキバランスを後ろへ 0.5 % ずつ。後輪のロックに注意",
                why,
            });
        }
    }
    if let Some((p, m)) = against(&b.cells[2], mid) {
        let why = format!("立ち上がり {p:.1}°/G、旋回 {m:.1}°/G");
        if p <= 0.0 {
            out.push(Setup {
                symptom: "立ち上がりでオーバー",
                change: "リアのアンチロールバーを柔らかく、またはトラクションコントロールを 1 段上げる",
                why,
            });
        } else if p - m >= lean(base) {
            out.push(Setup {
                symptom: "立ち上がりでアンダー",
                change: "デフのプリロードを下げる",
                why,
            });
        }
    }
    out
}

/// Gradients of a part and of the middle of the corner, in the speed
/// bands both have, weighted by the part's time in each: a car pushes
/// more at speed, and a part driven mostly slow is read against the
/// middle of the slow corners.
fn against(part: &[Option<Cell>; 3], mid: &[Option<Cell>; 3]) -> Option<(f64, f64)> {
    let (mut a, mut b, mut w) = (0.0, 0.0, 0.0);
    for (p, m) in part.iter().zip(mid) {
        if let (Some(p), Some(m)) = (p, m) {
            a += p.per_g * p.seconds;
            b += m.per_g * p.seconds;
            w += p.seconds;
        }
    }
    (w > 0.0).then(|| (a / w, b / w))
}

/// Which way lap `lap` differs from the reference in a part of a corner:
/// more understeer, oversteer (below zero where the reference is not), or
/// nothing to say. Less understeer alone is a line or a speed, not a
/// fault.
fn differs(r: f64, s: f64) -> Option<bool> {
    if s - r >= SAME_PER_G {
        Some(true)
    } else if s < 0.0 && r - s >= SAME_PER_G {
        Some(false)
    } else {
        None
    }
}

/// The parts in which lap `lap` differs the same way in [`SHIFT_SHARE`]
/// of the corners or more (of at least 3): the car or the tyres, not the
/// driving. With each, whether it is more understeer.
pub fn shifts(corners: &[CornerBalance], lap: usize) -> Vec<(usize, bool)> {
    (0..3)
        .flat_map(|p| [true, false].map(|more| (p, more)))
        .filter(|&(p, more)| {
            let both: Vec<Option<bool>> = corners
                .iter()
                .filter_map(|c| Some(differs(c.laps.first()?[p]?, c.laps.get(lap)?[p]?)))
                .collect();
            let same = both.iter().filter(|d| **d == Some(more)).count();
            both.len() >= 3 && same as f64 >= both.len() as f64 * SHIFT_SHARE
        })
        .collect()
}

/// The words for a part that lap `lap` differs in over most corners.
pub fn shift_text(p: usize, more: bool) -> String {
    format!(
        "ほとんどのコーナーの{}で{}。運転より車かタイヤの違い",
        PHASES[p],
        if more {
            "アンダーが強い"
        } else {
            "オーバー"
        }
    )
}

/// What lap `lap` does differently in a corner from the reference: the
/// part that differs most, leaving out the parts in `skip` (said once for
/// the lap by [`shifts`]).
pub fn advice(
    c: &CornerBalance,
    lap: usize,
    skip: &[(usize, bool)],
) -> Option<(&'static str, String)> {
    let (r, s) = (c.laps.first()?, c.laps.get(lap)?);
    let (p, more, a, b) = (0..3)
        .filter_map(|p| {
            let (a, b) = (s[p]?, r[p]?);
            let more = differs(b, a)?;
            (!skip.contains(&(p, more))).then_some((p, more, a, b))
        })
        .max_by(|x, y| (x.2 - x.3).abs().total_cmp(&(y.2 - y.3).abs()))?;
    let what = match (p, more) {
        (0, true) => "前が逃げている。ブレーキを少し残し、前に荷重を乗せたまま切り始める",
        (1, true) => "切り足しても曲がっていない。舵を少し戻して前輪のグリップを戻す",
        (2, true) => "踏むのが早く前が逃げている。舵が戻ってから踏み増す",
        (0, false) => "リアが出ている。ブレーキをゆるやかに抜く",
        (1, false) => "リアが出ている。アクセルで荷重を後ろに残す",
        _ => "踏んでリアが出ている。踏み込みをゆるやかに",
    };
    let kind = if more {
        "アンダーが強い"
    } else {
        "オーバー"
    };
    Some((
        PHASES[p],
        format!("{kind}（{a:.1}°/G、基準 {b:.1}°/G）。{what}"),
    ))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    /// A lap of 400 rows in 4 corners of 100: braking, turning, on the
    /// power, then straight; each faster than the one before. The
    /// steering is 40 × curvature plus `us(part, band)` per G.
    fn lap(us: impl Fn(usize, usize) -> f64, sign: f64) -> Aligned {
        let mut ch: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        let mut push = |k: &str, v: f64| ch.entry(k.into()).or_default().push(v);
        for i in 0..400 {
            let corner = i / 100;
            let at = i % 100;
            let kmh = [80.0, 130.0, 200.0, 90.0][corner];
            let turn = if corner % 2 == 0 { 1.0 } else { -1.0 };
            let p = [0, 1, 2, 3][at / 25];
            let g = if p == 3 {
                0.0
            } else {
                1.0 + 0.5 * corner as f64
            };
            let curve = g * 9.80665 / (kmh / 3.6) / (kmh / 3.6) * 57.29578;
            let yaw = turn * curve * kmh / 3.6;
            let steer = if p == 3 {
                0.0
            } else {
                turn * sign * (40.0 * curve + us(p, band(kmh)) * g)
            };
            push("steer_deg", steer);
            push("yaw_dps", yaw);
            push("speed_kmh", kmh);
            push("lat_g", turn * g);
            push("brake_pct", if p == 0 { 80.0 } else { 0.0 });
            push("throttle_pct", if p == 2 { 100.0 } else { 20.0 });
        }
        Aligned {
            session: "s".into(),
            lap: 1,
            time_s: None,
            time: (0..400).map(|i| i as f64 * 0.05).collect(),
            channels: ch,
        }
    }

    #[test]
    fn the_slip_angle_is_the_largest_of_each_part() {
        let mut l = lap(|_, _| 5.0, 1.0);
        assert_eq!(slip(&l, (0, 100)), [None; 3], "no sideways speed");
        // Rows 0-24 braking, 25-49 turning, 50-74 on the power: 1°, 2°
        // and 3° with one row each more, sideways either way.
        let angle = |i: usize| {
            let p = (i % 100) / 25;
            let more = if i % 25 == 10 { 0.5 } else { 0.0 };
            [1.0, 2.0, 3.0, 0.0][p] + more
        };
        let vx: Vec<f64> = l.channels["speed_kmh"].iter().map(|v| v / 3.6).collect();
        let vy: Vec<f64> = (0..400)
            .map(|i| {
                let side = if i % 2 == 0 { 1.0 } else { -1.0 };
                side * vx[i] * f64::to_radians(angle(i)).tan()
            })
            .collect();
        l.channels.insert("vel_x_mps".into(), vx);
        l.channels.insert("vel_y_mps".into(), vy);
        let got = slip(&l, (0, 100)).map(|b| b.map(|b| (b * 1e6).round() / 1e6));
        assert_eq!(got, [Some(1.5), Some(2.5), Some(3.5)]);
        // Only the rows asked for.
        assert_eq!(slip(&l, (0, 25))[1], None);
        assert_eq!(
            slip(&l, (0, 10))[0].map(|b| (b * 1e6).round() / 1e6),
            Some(1.0)
        );
        // Too slow, or going backwards: not read.
        l.channels.get_mut("speed_kmh").unwrap()[10] = MIN_KMH - 0.1;
        l.channels.get_mut("vel_x_mps").unwrap()[35] = 0.0;
        let got = slip(&l, (0, 50)).map(|b| b.map(|b| (b * 1e6).round() / 1e6));
        assert_eq!(got, [Some(1.0), Some(2.0), None]);
        l.channels.get_mut("speed_kmh").unwrap()[11] = MIN_KMH;
        l.channels.get_mut("vel_y_mps").unwrap()[11] = l.channels["vel_x_mps"][11];
        assert_eq!(slip(&l, (11, 12))[0].map(f64::round), Some(45.0));
    }

    #[test]
    fn the_fit_finds_the_gain_and_the_gradient() {
        let f = fit(&lap(|_, _| 5.0, 1.0)).unwrap();
        assert!((f.gain - 40.0).abs() < 1e-9, "{f:?}");
        assert!((f.gradient - 5.0).abs() < 1e-9, "{f:?}");
        assert_eq!(f.sign, 1.0);
        let f = fit(&lap(|_, _| 5.0, -1.0)).unwrap();
        assert!((f.gain - 40.0).abs() < 1e-9, "{f:?}");
        assert_eq!(f.sign, -1.0);
        // Fitted in the slow corners: their gradient, whatever the others.
        let mut l = lap(|_, b| if b == 0 { 6.0 } else { 9.0 }, 1.0);
        assert!((fit(&l).unwrap().gradient - 6.0).abs() < 1e-9);
        // With one slow corner, all but the fast ones.
        for v in &mut l.channels.get_mut("steer_deg").unwrap()[300..] {
            *v = f64::NAN;
        }
        let f = fit(&l).unwrap();
        assert!(f.gradient > 6.5, "{f:?}");
        // Straight on: nothing to fit.
        let mut l = lap(|_, _| 0.0, 1.0);
        l.channels.insert("lat_g".into(), vec![0.0; 400]);
        assert_eq!(fit(&l), None);
        l.channels.remove("lat_g");
        assert_eq!(fit(&l), None);
    }

    #[test]
    fn understeer_is_read_by_part_and_speed() {
        // More in the fast corner's middle, loose on the brakes, pushing
        // on the power.
        let us = |p: usize, b: usize| match (p, b) {
            (0, _) => -1.0,
            (1, 2) => 12.0,
            (1, _) => 6.0,
            _ => 11.0,
        };
        let l = lap(us, 1.0);
        let f = fit(&l).unwrap();
        let u = understeer(&l, &f);
        assert!(u[90].is_nan(), "straight");
        // G counted the other way round is found; G against the yaw is a
        // change of direction, not a corner.
        let mut flip = l.clone();
        for g in flip.channels.get_mut("lat_g").unwrap() {
            *g = -*g;
        }
        let f2 = fit(&flip).unwrap();
        assert_eq!(f2.lat_sign, -1.0);
        assert!((f2.gain - 40.0).abs() < 1e-9);
        flip.channels.get_mut("lat_g").unwrap()[60] *= -1.0;
        let u2 = understeer(&flip, &f2);
        assert!(u2[60].is_nan() && !u2[61].is_nan());
        // On the power only while pushing forward, where that is recorded.
        let mut flat = l.clone();
        flat.channels.insert("long_g".into(), vec![0.0; 400]);
        assert!(lap_balance(1, &[&flat], &f).parts[2].is_none());
        flat.channels.insert("long_g".into(), vec![POWER_G; 400]);
        assert!(lap_balance(1, &[&flat], &f).parts[2].is_some());
        let o = Overlay {
            grid: (0..400).map(f64::from).collect(),
            laps: vec![l.clone(), l],
        };
        let zone = |corner: &str, from_m: f64| Zone {
            corner: corner.into(),
            from_m,
            to_m: from_m + 50.0,
            apex_m: from_m + 50.0,
            min_kmh: None,
            phases: Vec::new(),
            laps: Vec::new(),
        };
        let b = balance(&o, &[zone("T1", 0.0), zone("T2", 200.0)], 0).unwrap();
        // Corners run to the next one, the last to the end of the lap;
        // per G in each part, the faster and harder corner weighing more.
        let t: Vec<_> = b.corners.iter().map(|c| (c.from_m, c.to_m)).collect();
        assert_eq!(t, [(0.0, 200.0), (200.0, 399.0)]);
        let mid = |k: usize| b.corners[k].laps[0][1].unwrap();
        assert!((mid(0) - 6.0).abs() < 1e-9, "{}", mid(0));
        assert!((mid(1) - 39.0 / 4.5).abs() < 1e-9, "{}", mid(1));
        let c = b.laps[0].cells;
        // Lateral G: 1.0 slow (80), 1.5 mid (130), 2.0 fast (200), 2.5
        // slow again (90). Each corner's parts last 25 rows of 0.05 s.
        let mid_slow = c[1][0].unwrap();
        assert!((mid_slow.seconds - 2.5).abs() < 1e-9, "{mid_slow:?}");
        assert!((mid_slow.lat_g - 1.75).abs() < 1e-9);
        let per = |c: Cell| c.per_g;
        // Fitted where the gradient is 6, the gain is right and the
        // angles are the gradients times the G.
        assert!((f.gain - 40.0).abs() < 1e-9, "{f:?}");
        assert!((mid_slow.deg - 6.0 * 1.75).abs() < 1e-9, "{mid_slow:?}");
        assert!((per(mid_slow) - 6.0).abs() < 1e-9);
        assert!((per(c[1][2].unwrap()) - 12.0).abs() < 1e-9);
        assert!((per(b.laps[0].parts[0].unwrap()) + 1.0).abs() < 1e-9);
        assert!((per(b.laps[0].parts[2].unwrap()) - 11.0).abs() < 1e-9);
        let s = &b.setup;
        let names: Vec<_> = s.iter().map(|s| s.symptom).collect();
        assert_eq!(
            names,
            [
                "高速コーナーほどアンダー",
                "進入でオーバー",
                "立ち上がりでアンダー"
            ]
        );
        assert!(s[0].why.starts_with("旋回中 高速 "), "{}", s[0].why);
        // A neutral car asks for nothing.
        let o = Overlay {
            grid: (0..400).map(f64::from).collect(),
            laps: vec![lap(|_, _| 4.0, 1.0)],
        };
        assert!(balance(&o, &[], 0).unwrap().setup.is_empty());
    }

    #[test]
    fn the_lean_counts_from_its_threshold() {
        let cell = |per_g| {
            Some(Cell {
                deg: 0.0,
                per_g,
                lat_g: 1.0,
                seconds: 1.0,
            })
        };
        let b = |slow: f64, fast: f64, entry: f64, power: f64| LapBalance {
            lap: 1,
            cells: [
                [cell(entry), None, None],
                [cell(slow), None, cell(fast)],
                [cell(power), None, None],
            ],
            parts: [None; 3],
        };
        let names = |s: Vec<Setup>| s.iter().map(|s| s.symptom).collect::<Vec<_>>();
        assert!(setup(&b(10.0, 12.9, 0.1, 12.9)).is_empty());
        assert_eq!(
            names(setup(&b(10.0, 13.0, 0.0, 13.0))),
            [
                "高速コーナーほどアンダー",
                "進入でオーバー",
                "立ち上がりでアンダー"
            ]
        );
        // A quarter of the slow corners' gradient where more than 3.
        let s = setup(&b(16.0, 12.0, 19.9, 0.0));
        assert_eq!(s[0].why, "旋回中 高速 12.0°/G、低速 16.0°/G");
        assert_eq!(
            names(s),
            ["高速コーナーほどリアが軽い", "立ち上がりでオーバー"]
        );
        assert_eq!(names(setup(&b(16.0, 12.1, 20.0, 0.1))), ["進入でアンダー"]);
    }

    #[test]
    fn advice_names_the_part_that_differs_most() {
        let c = CornerBalance {
            corner: "T1".into(),
            from_m: 0.0,
            to_m: 100.0,
            slip: vec![],
            laps: vec![
                [Some(5.0), Some(8.0), Some(3.0)],
                [Some(6.9), Some(9.9), None],
                [Some(5.0), Some(11.0), Some(2.0)],
                [Some(2.0), Some(8.0), Some(-0.5)],
            ],
        };
        assert_eq!(advice(&c, 1, &[]), None);
        let (p, said) = advice(&c, 2, &[]).unwrap();
        assert_eq!(p, "旋回");
        assert!(
            said.starts_with("アンダーが強い（11.0°/G、基準 8.0°/G）。切り足しても"),
            "{said}"
        );
        assert_eq!(advice(&c, 2, &[(1, true)]), None);
        // Less understeer on the way in is not a fault; oversteer out is.
        let (p, said) = advice(&c, 3, &[]).unwrap();
        assert_eq!(p, "立ち上がり");
        assert!(
            said.starts_with("オーバー（-0.5°/G、基準 3.0°/G）"),
            "{said}"
        );
        assert_eq!(advice(&c, 9, &[]), None);
        let three = vec![c.clone(), c.clone(), c];
        assert_eq!(shifts(&three, 2), [(1, true)]);
        assert_eq!(shifts(&three, 3), [(2, false)]);
        assert!(shifts(&three, 1).is_empty());
        assert!(shifts(&three[..2], 2).is_empty());
        assert_eq!(
            shift_text(1, true),
            "ほとんどのコーナーの旋回でアンダーが強い。運転より車かタイヤの違い"
        );
    }

    fn close(a: Option<(f64, f64, f64)>, b: (f64, f64, f64)) -> bool {
        a.is_some_and(|a| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9 && a.2 == b.2)
    }

    #[test]
    fn a_row_counts_from_its_thresholds() {
        // 54 km/h is 15 m/s: 30 °/s is 2 °/m.
        let at = |s: f64, y: f64, v: f64, g: f64, sign: f64, lat_sign: f64| {
            let (steer, yaw, speed, lat) = ([s], [y], [v], [g]);
            let r = Rows {
                steer: &steer,
                yaw: &yaw,
                speed: &speed,
                lat: &lat,
            };
            cornering(&r, 0, sign, lat_sign)
        };
        assert!(close(
            at(3.0, 30.0, MIN_KMH, CORNER_G, 1.0, 1.0),
            (2.0, 3.0, CORNER_G)
        ));
        assert_eq!(at(3.0, 30.0, MIN_KMH - 0.1, 1.0, 1.0, 1.0), None);
        assert_eq!(at(3.0, 30.0, 80.0, CORNER_G - 0.01, 1.0, 1.0), None);
        assert_eq!(at(3.0, 0.0, 80.0, 1.0, 1.0, 1.0), None);
        assert_eq!(at(f64::NAN, 30.0, 80.0, 1.0, 1.0, 1.0), None);
        // The other way round: the steering into the turn is still +3.
        assert!(close(
            at(-3.0, -30.0, MIN_KMH, -1.0, 1.0, 1.0),
            (2.0, 3.0, 1.0)
        ));
        // A car logging steering the other way.
        assert!(close(
            at(-3.0, 30.0, MIN_KMH, 1.0, -1.0, 1.0),
            (2.0, 3.0, 1.0)
        ));
        assert!(close(
            at(3.0, 30.0, MIN_KMH, 1.0, -1.0, 1.0),
            (2.0, -3.0, 1.0)
        ));
        // G logged the other way: it must pull against the yaw to count.
        assert!(close(
            at(3.0, 30.0, MIN_KMH, -1.0, 1.0, -1.0),
            (2.0, 3.0, 1.0)
        ));
        assert_eq!(at(3.0, 30.0, MIN_KMH, 1.0, 1.0, -1.0), None);
        assert_eq!(at(3.0, 30.0, MIN_KMH, -1.0, 1.0, 1.0), None);
    }

    #[test]
    fn the_fit_reads_only_the_middle_of_the_slow_corners() {
        // Each part leans its own way; only the middle is fitted.
        let f = fit(&lap(|p, _| [9.0, 5.0, 1.0][p], 1.0)).unwrap();
        assert!((f.gradient - 5.0).abs() < 1e-9, "{f:?}");
        // A missing row does not turn the steering round.
        let mut l = lap(|_, _| 5.0, -1.0);
        l.channels.get_mut("steer_deg").unwrap()[399] = f64::NAN;
        let f = fit(&l).unwrap();
        assert_eq!(f.sign, -1.0);
        assert!((f.gain - 40.0).abs() < 1e-9, "{f:?}");
        // A corner at exactly 100 km/h is not slow: read at the wrong
        // speed it would bend the fit.
        let mut l = lap(|_, _| 5.0, 1.0);
        l.channels.get_mut("speed_kmh").unwrap()[100..200].fill(100.0);
        let f = fit(&l).unwrap();
        assert!((f.gain - 40.0).abs() < 1e-9, "{f:?}");
        // The middle of one slow corner and nothing medium: too few.
        let mut l = lap(|_, _| 5.0, 1.0);
        l.channels.get_mut("steer_deg").unwrap()[325..350].fill(f64::NAN);
        l.channels.get_mut("steer_deg").unwrap()[125..150].fill(f64::NAN);
        assert_eq!(fit(&l), None);
        // One speed: curvature and G rise together and cannot be told
        // apart.
        // Speeds `kmh` row by row in turn.
        let at = |kmh: [f64; 2]| {
            let mut ch: BTreeMap<String, Vec<f64>> = BTreeMap::new();
            for i in 0..60 {
                let g = [0.5, 1.0, 2.0][i % 3];
                let v = kmh[i % 2];
                let y = g * (v / 3.6);
                for (k, x) in [
                    ("steer_deg", 3.0 * y),
                    ("yaw_dps", y),
                    ("speed_kmh", v),
                    ("lat_g", g),
                ] {
                    ch.entry(k.into()).or_default().push(x);
                }
            }
            Aligned {
                session: "s".into(),
                lap: 1,
                time_s: None,
                time: (0..60).map(|i| i as f64 * 0.05).collect(),
                channels: ch,
            }
        };
        assert_eq!(fit(&at([80.0, 80.0])), None);
        // Too close together to tell curvature from G; 10 km/h apart is
        // enough.
        assert_eq!(fit(&at([80.0, 89.9])), None);
        assert!(fit(&at([80.0, 90.0])).is_some());
    }

    #[test]
    fn bands_cells_and_seconds_at_their_edges() {
        assert_eq!([0.0, 99.9, 100.0, 159.9, 160.0].map(band), [0, 0, 1, 1, 2]);
        let sum = |lat: f64, s: f64| Sum { deg: 2.0, lat, s };
        assert_eq!(
            sum(4.0, 1.0).cell(1.0),
            Some(Cell {
                deg: 2.0,
                per_g: 0.5,
                lat_g: 4.0,
                seconds: 1.0
            })
        );
        assert_eq!(sum(4.0, 0.9).cell(1.0), None);
        assert_eq!(sum(0.0, 1.0).cell(0.5), None);
    }

    #[test]
    fn a_part_is_weighed_by_its_own_seconds() {
        let c = |per_g: f64, seconds: f64| {
            Some(Cell {
                deg: 0.0,
                per_g,
                lat_g: 1.0,
                seconds,
            })
        };
        assert_eq!(
            against(
                &[c(6.0, 2.0), c(3.0, 1.0), None],
                &[c(4.0, 9.0), c(1.0, 9.0), c(7.0, 9.0)]
            ),
            Some((5.0, 3.0))
        );
        assert_eq!(
            against(
                &[None, c(3.0, 1.0), None],
                &[c(4.0, 9.0), None, c(7.0, 9.0)]
            ),
            None
        );
        assert_eq!(differs(3.0, 0.0), None);
        assert_eq!(differs(3.0, -0.1), Some(false));
    }

    #[test]
    fn advice_for_each_part_and_way() {
        let c = CornerBalance {
            corner: "T1".into(),
            from_m: 0.0,
            to_m: 100.0,
            slip: vec![],
            laps: vec![
                [Some(5.0), Some(0.5), Some(26.5)],
                // 5 more at entry, 3.5 in the middle and out: the entry.
                [Some(10.0), Some(4.0), Some(30.0)],
                [Some(5.0), Some(0.5), Some(31.0)],
                [Some(-1.0), Some(0.5), Some(26.5)],
                [Some(5.0), Some(-3.0), Some(26.5)],
                // 10 over at entry but adding to nothing: still the most.
                [Some(-5.0), Some(4.5), None],
            ],
        };
        let said = |lap| advice(&c, lap, &[]).unwrap();
        assert_eq!(
            said(1),
            (
                "進入",
                "アンダーが強い（10.0°/G、基準 5.0°/G）。前が逃げている。ブレーキを少し残し、前に荷重を乗せたまま切り始める".to_string()
            )
        );
        assert_eq!(
            said(2),
            (
                "立ち上がり",
                "アンダーが強い（31.0°/G、基準 26.5°/G）。踏むのが早く前が逃げている。舵が戻ってから踏み増す".to_string()
            )
        );
        assert_eq!(
            said(3),
            (
                "進入",
                "オーバー（-1.0°/G、基準 5.0°/G）。リアが出ている。ブレーキをゆるやかに抜く"
                    .to_string()
            )
        );
        assert_eq!(
            said(4),
            (
                "旋回",
                "オーバー（-3.0°/G、基準 0.5°/G）。リアが出ている。アクセルで荷重を後ろに残す"
                    .to_string()
            )
        );
        assert_eq!(said(5).0, "進入");
    }
}
